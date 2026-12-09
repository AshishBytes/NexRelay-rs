use std::{
    collections::HashMap,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use anyhow::Result;
use eframe::egui::{self, Color32, RichText, Stroke};
use nexrelay_protocol::{FolderListing, Peer, RemoteRoot, Share};
use nexrelay_transfer::trusted::{self, Identity};
use rusqlite::Connection;
use tokio::{runtime::Runtime, sync::oneshot, task::JoinHandle};
use walkdir::WalkDir;

use crate::{
    net::{self, AppEvent, Events, LocalInterface, TransportKind},
    storage::{
        self, ClipboardEntry, DownloadHandoffEntry, InboxItem, ItemCategory, SyncPair, format_bytes,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum NavTab {
    PairedPhone,
    Clipboard,
    PhoneFiles,
    FolderSync,
    Downloads,
    Devices,
}

impl NavTab {
    fn title(self, peer: Option<&Peer>) -> &str {
        match self {
            Self::PairedPhone => peer.map(|p| p.name.as_str()).unwrap_or("Paired phone"),
            Self::Clipboard => "Clipboard",
            Self::PhoneFiles => "Phone files",
            Self::FolderSync => "Folder sync",
            Self::Downloads => "Downloads",
            Self::Devices => "Devices",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InboxFilter {
    All,
    Files,
    Screenshots,
    Photos,
    NotesAndLinks,
    Clipboard,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DirectionFilter {
    All,
    Received,
    Sent,
}

struct ActiveTransfer {
    id: u64,
    label: String,
    transferred: u64,
    total: u64,
    cancel: Arc<AtomicBool>,
}

struct InFlightItem {
    transfer_id: u64,
    transferred: u64,
    total: u64,
    cancel: Arc<AtomicBool>,
}

#[derive(Clone, PartialEq, Eq)]
enum CopyFeedbackTarget {
    Timeline(i64),
    Clipboard(usize),
    Download(usize),
}

#[derive(Clone)]
struct SyncFolderStats {
    files: usize,
    bytes: u64,
}

pub struct NexRelayApp {
    runtime: Runtime,
    root: PathBuf,
    db: Connection,
    tab: NavTab,

    // Identity & peer state
    peer: Option<Peer>,
    peer_fingerprint: String,
    peer_hint_ip: Option<Ipv4Addr>,
    manual_ip_input: String,
    listening: bool,
    reachable_ip: Option<Ipv4Addr>,
    reachable_rtt_ms: Option<u64>,
    reachable_transport: Option<TransportKind>,
    last_seen: Option<Instant>,
    last_probe: Option<Instant>,
    probe_error: String,

    // Worker / pairing
    listener_worker: Option<JoinHandle<()>>,
    pairing_worker: Option<JoinHandle<()>>,
    event_tx: mpsc::Sender<AppEvent>,
    event_rx: mpsc::Receiver<AppEvent>,
    adding_device: bool,
    pairing_ip_input: String,
    local_ifaces: Vec<LocalInterface>,
    qr: Option<egui::TextureHandle>,
    approval: Option<(String, oneshot::Sender<bool>)>,

    // Timeline & composer
    inbox_items: Vec<InboxItem>,
    inbox_search: String,
    inbox_filter: InboxFilter,
    direction_filter: DirectionFilter,
    thumbnails: HashMap<i64, Option<egui::TextureHandle>>,
    staged_files: Vec<(String, PathBuf, u64)>,
    compose_text: String,
    active_transfer: Option<ActiveTransfer>,
    in_flight_items: HashMap<i64, InFlightItem>,
    copy_feedback: Option<(CopyFeedbackTarget, Instant)>,

    // Clipboard
    shared_clipboard: bool,
    last_clipboard_seen: Option<String>,
    last_clipboard_poll: Instant,
    clipboard_entries: Vec<ClipboardEntry>,

    // Phone files
    phone_roots: Vec<RemoteRoot>,
    phone_listing: Option<FolderListing>,
    phone_breadcrumbs: Vec<(String, String)>, // (folder_id, name)
    phone_current_root: Option<RemoteRoot>,
    phone_browse_loading: bool,
    phone_browse_error: String,

    // Folder sync
    sync_pairs: Vec<SyncPair>,
    sync_pc_folder_input: String,
    sync_phone_folder_idx: usize,
    sync_phone_manual_name: String,
    sync_direction_idx: usize,
    sync_conflict_idx: usize,
    sync_stats_cache: HashMap<String, SyncFolderStats>,

    // Downloads
    download_handoffs: Vec<DownloadHandoffEntry>,
    dl_url_input: String,
    dl_filename_input: String,

    error_banner: String,
}

impl NexRelayApp {
    pub fn new(runtime: Runtime) -> Result<Self> {
        if storage::read_credential::<Identity>("identity")?.is_none() {
            storage::save_credential("identity", &Identity::create("My PC".into())?)?;
        }
        let root = storage::app_root()?;
        let db = storage::open_db(&root)?;
        let peer: Option<Peer> = storage::read_credential("phone")?;
        let peer_fingerprint = peer
            .as_ref()
            .map(trusted::peer_fingerprint)
            .unwrap_or_default();
        let peer_hint_ip: Option<Ipv4Addr> =
            storage::read_credential::<String>("peer_hint_ip")?.and_then(|s| s.parse().ok());
        let manual_ip_input = storage::get_setting(&db, "manual_peer_ip")?.unwrap_or_default();
        let shared_clipboard =
            storage::get_setting(&db, "shared_clipboard")?.as_deref() == Some("true");

        let local_ifaces = net::local_interfaces();
        let default_pair_ip = local_ifaces
            .iter()
            .find(|i| !i.likely_hotspot)
            .or_else(|| local_ifaces.first())
            .map(|i| i.ip.to_string())
            .unwrap_or_default();

        storage::fail_stale_sending_items(&db)?;
        let inbox_items = storage::list_inbox(&db)?;
        let clipboard_entries = storage::list_clipboard(&db)?;
        let sync_pairs = storage::list_sync_pairs(&db)?;
        let download_handoffs = storage::list_download_handoffs(&db)?;

        let (event_tx, event_rx) = mpsc::channel();
        let initial_clip = arboard::Clipboard::new()
            .ok()
            .and_then(|mut c| c.get_text().ok());

        Ok(Self {
            runtime,
            root,
            db,
            tab: NavTab::PairedPhone,
            peer,
            peer_fingerprint,
            peer_hint_ip,
            manual_ip_input,
            listening: false,
            reachable_ip: None,
            reachable_rtt_ms: None,
            reachable_transport: None,
            last_seen: None,
            last_probe: None,
            probe_error: String::new(),
            listener_worker: None,
            pairing_worker: None,
            event_tx,
            event_rx,
            adding_device: false,
            pairing_ip_input: default_pair_ip,
            local_ifaces,
            qr: None,
            approval: None,
            inbox_items,
            inbox_search: String::new(),
            inbox_filter: InboxFilter::All,
            direction_filter: DirectionFilter::All,
            thumbnails: HashMap::new(),
            staged_files: Vec::new(),
            compose_text: String::new(),
            active_transfer: None,
            in_flight_items: HashMap::new(),
            copy_feedback: None,
            shared_clipboard,
            last_clipboard_seen: initial_clip,
            last_clipboard_poll: Instant::now(),
            clipboard_entries,
            phone_roots: Vec::new(),
            phone_listing: None,
            phone_breadcrumbs: Vec::new(),
            phone_current_root: None,
            phone_browse_loading: false,
            phone_browse_error: String::new(),
            sync_pairs,
            sync_pc_folder_input: String::new(),
            sync_phone_folder_idx: 0,
            sync_phone_manual_name: String::new(),
            sync_direction_idx: 0,
            sync_conflict_idx: 0,
            sync_stats_cache: HashMap::new(),
            download_handoffs,
            dl_url_input: String::new(),
            dl_filename_input: String::new(),
            error_banner: String::new(),
        })
    }

    fn events(&self, ctx: &egui::Context) -> Events {
        Events(self.event_tx.clone(), ctx.clone())
    }

    fn effective_hint_ip(&self) -> Option<Ipv4Addr> {
        self.manual_ip_input
            .trim()
            .parse::<Ipv4Addr>()
            .ok()
            .or(self.reachable_ip)
            .or(self.peer_hint_ip)
    }

    fn ensure_listener(&mut self, ctx: &egui::Context) {
        if let Some(peer) = self.peer.clone()
            && self.listener_worker.is_none()
            && self.error_banner.is_empty()
        {
            self.listener_worker = Some(net::spawn_listener(
                &self.runtime,
                peer,
                self.root.clone(),
                self.events(ctx),
            ));
            self.trigger_probe(ctx);
        }
    }

    fn stop_listener(&mut self) {
        if let Some(h) = self.listener_worker.take() {
            h.abort();
        }
        self.listening = false;
        self.reachable_ip = None;
        self.reachable_rtt_ms = None;
        self.reachable_transport = None;
        self.last_seen = None;
    }

    fn stop_pairing(&mut self) {
        if let Some(h) = self.pairing_worker.take() {
            h.abort();
        }
        self.qr = None;
        self.approval = None;
    }

    fn trigger_probe(&mut self, ctx: &egui::Context) {
        if let Some(peer) = self.peer.clone() {
            self.last_probe = Some(Instant::now());
            net::spawn_probe(
                &self.runtime,
                peer,
                self.effective_hint_ip(),
                self.events(ctx),
            );
        }
    }

    fn device_state_label(&self) -> (String, Color32) {
        if self.peer.is_none() {
            return ("Not paired".into(), Color32::from_rgb(148, 163, 184));
        }
        if let Some(seen) = self.last_seen
            && seen.elapsed() < Duration::from_secs(45)
        {
            let transport = self
                .reachable_transport
                .as_ref()
                .map(|t| t.label())
                .unwrap_or("Local network");
            return (
                format!("Reachable · {transport}"),
                Color32::from_rgb(34, 197, 94),
            );
        }
        if self.listening {
            return (
                "Listening · Waiting for peer".into(),
                Color32::from_rgb(245, 158, 11),
            );
        }
        (
            "Offline · Listener stopped".into(),
            Color32::from_rgb(239, 68, 68),
        )
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.event_rx.try_recv() {
            match event {
                AppEvent::Qr(qr) => {
                    let width = qr.width();
                    let side = width + 8;
                    let mut pixels = vec![Color32::WHITE; side * side];
                    for (i, color) in qr.into_colors().into_iter().enumerate() {
                        if color == qrcode::Color::Dark {
                            pixels[(i / width + 4) * side + i % width + 4] = Color32::BLACK;
                        }
                    }
                    self.qr = Some(ctx.load_texture(
                        "Pairing",
                        egui::ColorImage::new([side, side], pixels),
                        egui::TextureOptions::NEAREST,
                    ));
                }
                AppEvent::Approval(name, tx) => {
                    self.qr = None;
                    self.approval = Some((name, tx));
                }
                AppEvent::Paired { peer, remote_ip } => {
                    self.stop_pairing();
                    self.adding_device = false;
                    self.peer_fingerprint = trusted::peer_fingerprint(&peer);
                    self.peer = Some(peer);
                    self.peer_hint_ip = remote_ip;
                    self.reachable_ip = remote_ip;
                    self.reachable_transport = remote_ip.map(net::classify_transport);
                    self.last_seen = remote_ip.map(|_| Instant::now());
                    self.error_banner.clear();
                    self.stop_listener();
                    self.ensure_listener(ctx);
                }
                AppEvent::Listening => {
                    self.listening = true;
                }
                AppEvent::PeerReachable {
                    ip,
                    rtt_ms,
                    transport,
                } => {
                    self.reachable_ip = Some(ip);
                    self.peer_hint_ip = Some(ip);
                    if rtt_ms.is_some() {
                        self.reachable_rtt_ms = rtt_ms;
                    }
                    self.reachable_transport = Some(transport);
                    self.last_seen = Some(Instant::now());
                    self.probe_error.clear();
                }
                AppEvent::PeerUnreachable(msg) => {
                    self.probe_error = msg;
                    self.last_seen = None;
                }
                AppEvent::InboxUpdated => match storage::list_inbox(&self.db) {
                    Ok(items) => self.inbox_items = items,
                    Err(err) => self.error_banner = err.to_string(),
                },
                AppEvent::ClipboardArrived(text) => {
                    if self.shared_clipboard {
                        self.last_clipboard_seen = Some(text.clone());
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            let _ = cb.set_text(text);
                        }
                    }
                }
                AppEvent::ClipboardUpdated => {
                    if let Ok(entries) = storage::list_clipboard(&self.db) {
                        self.clipboard_entries = entries;
                    }
                }
                AppEvent::DownloadsUpdated => {
                    if let Ok(entries) = storage::list_download_handoffs(&self.db) {
                        self.download_handoffs = entries;
                    }
                }
                AppEvent::TransferProgress {
                    id,
                    inbox_id,
                    label,
                    transferred,
                    total,
                } => {
                    if let Some(active) = &mut self.active_transfer
                        && active.id == id
                    {
                        active.label = label;
                        active.transferred = transferred;
                        active.total = total;
                    }
                    if let Some(iid) = inbox_id
                        && let Some(item) = self.in_flight_items.get_mut(&iid)
                    {
                        item.transferred = transferred;
                        item.total = total;
                    }
                }
                AppEvent::TransferItemUpdated {
                    inbox_id,
                    receipt,
                    detail,
                } => {
                    self.in_flight_items.remove(&inbox_id);
                    if let Some(item) = self.inbox_items.iter_mut().find(|i| i.id == inbox_id) {
                        item.receipt = receipt;
                        item.receipt_detail = detail;
                    }
                }
                AppEvent::TransferFinished { id, ok, detail } => {
                    self.in_flight_items
                        .retain(|_, item| item.transfer_id != id);
                    if self.active_transfer.as_ref().is_some_and(|a| a.id == id) {
                        self.active_transfer = None;
                    }
                    if !ok && self.tab != NavTab::PairedPhone {
                        self.error_banner = detail;
                    }
                }
                AppEvent::PhoneRoots(roots) => {
                    self.phone_roots = roots;
                    self.phone_browse_loading = false;
                    self.phone_browse_error.clear();
                }
                AppEvent::PhoneFolder(listing) => {
                    self.phone_listing = Some(listing);
                    self.phone_browse_loading = false;
                    self.phone_browse_error.clear();
                }
                AppEvent::PhoneBrowseError(err) => {
                    self.phone_browse_loading = false;
                    self.phone_browse_error = err;
                }
                AppEvent::Error(err) => {
                    self.stop_pairing();
                    self.stop_listener();
                    self.error_banner = err;
                }
                AppEvent::ShareError(err) => {
                    self.error_banner = err;
                }
            }
        }
    }

    fn poll_shared_clipboard(&mut self, ctx: &egui::Context) {
        if !self.shared_clipboard || self.peer.is_none() {
            return;
        }
        if self.last_clipboard_poll.elapsed() < Duration::from_millis(900) {
            return;
        }
        self.last_clipboard_poll = Instant::now();
        if let Ok(mut cb) = arboard::Clipboard::new()
            && let Ok(text) = cb.get_text()
            && !text.is_empty()
            && text.len() <= nexrelay_protocol::CLIPBOARD_LIMIT
            && self.last_clipboard_seen.as_deref() != Some(text.as_str())
        {
            self.last_clipboard_seen = Some(text.clone());
            self.send_share_item(ctx, Share::Clipboard { text });
        }
    }

    fn send_clipboard_now(&mut self, ctx: &egui::Context) {
        self.error_banner.clear();
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(text) if !text.is_empty() => {
                if text.len() > nexrelay_protocol::CLIPBOARD_LIMIT {
                    self.error_banner = "Clipboard text exceeds 64 KiB limit.".into();
                } else {
                    self.last_clipboard_seen = Some(text.clone());
                    self.send_share_item(ctx, Share::Clipboard { text });
                }
            }
            Ok(_) => self.error_banner = "Windows clipboard has no text to send.".into(),
            Err(err) => self.error_banner = format!("Could not read clipboard: {err}"),
        }
    }

    fn send_share_item(&mut self, ctx: &egui::Context, item: Share) -> bool {
        self.error_banner.clear();
        let Some(peer) = self.peer.clone() else {
            self.error_banner = "Pair a device under Devices first.".into();
            return false;
        };
        if let Err(err) = item.validate() {
            self.error_banner = err.to_string();
            return false;
        }
        let pending_meta: Option<(String, &str, Option<i64>)> = match &item {
            Share::Text { text } => Some((text.clone(), "text", Some(text.len() as i64))),
            Share::Clipboard { text } => Some((text.clone(), "clipboard", Some(text.len() as i64))),
            Share::DownloadHandoff {
                url,
                filename,
                total_bytes,
                ..
            } => {
                let title = filename
                    .as_deref()
                    .map(|n| format!("Download: {n} ({url})"))
                    .unwrap_or_else(|| url.clone());
                Some((title, "download", total_bytes.map(|v| v as i64)))
            }
            _ => None,
        };
        let inbox_id = if let Some((title, kind, size)) = pending_meta {
            match storage::insert_inbox_item(
                &self.db, &title, &peer.name, None, kind, "sent", size, "sending",
            ) {
                Ok(id) => {
                    if let Ok(items) = storage::list_inbox(&self.db) {
                        self.inbox_items = items;
                    }
                    Some(id)
                }
                Err(err) => {
                    self.error_banner = err.to_string();
                    None
                }
            }
        } else {
            None
        };
        let label = match &item {
            Share::Clipboard { .. } => "Sending clipboard",
            Share::DownloadHandoff { .. } => "Sending download link",
            Share::Text { .. } => "Sending note / link",
            _ => "Sending item",
        }
        .to_string();
        let (id, cancel) = net::spawn_send_item(
            &self.runtime,
            peer,
            self.effective_hint_ip(),
            item,
            inbox_id,
            self.root.clone(),
            self.events(ctx),
        );
        if let Some(iid) = inbox_id {
            self.in_flight_items.insert(
                iid,
                InFlightItem {
                    transfer_id: id,
                    transferred: 0,
                    total: 0,
                    cancel: cancel.clone(),
                },
            );
        }
        self.active_transfer = Some(ActiveTransfer {
            id,
            label,
            transferred: 0,
            total: 0,
            cancel,
        });
        true
    }

    fn queue_paths(&mut self, paths: &[PathBuf]) {
        for path in paths {
            if path.is_file() {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    self.staged_files
                        .push((name.to_string(), path.clone(), size));
                }
            } else if path.is_dir() {
                let folder_name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("folder");
                for entry in WalkDir::new(path).into_iter().filter_map(|e| e.ok()) {
                    if entry.file_type().is_file() {
                        let rel = entry
                            .path()
                            .strip_prefix(path)
                            .ok()
                            .and_then(|p| p.to_str())
                            .unwrap_or("");
                        let display = if rel.is_empty() {
                            entry.file_name().to_str().unwrap_or("file").to_string()
                        } else {
                            format!("{folder_name}_{}", rel.replace(['/', '\\'], "_"))
                        };
                        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        self.staged_files
                            .push((display, entry.path().to_path_buf(), size));
                    }
                }
            }
        }
    }

    fn send_staged_files(&mut self, ctx: &egui::Context) {
        self.error_banner.clear();
        let Some(peer) = self.peer.clone() else {
            self.error_banner = "Pair a device under Devices first.".into();
            return;
        };
        if self.staged_files.is_empty() {
            return;
        }
        let staged = std::mem::take(&mut self.staged_files);
        let mut batch: Vec<(i64, String, PathBuf)> = Vec::with_capacity(staged.len());
        let mut sizes: Vec<(i64, u64)> = Vec::with_capacity(staged.len());
        for (name, path, size) in staged {
            match storage::insert_inbox_item(
                &self.db,
                &name,
                &peer.name,
                Some(&path),
                "file",
                "sent",
                Some(size as i64),
                "sending",
            ) {
                Ok(inbox_id) => {
                    sizes.push((inbox_id, size));
                    batch.push((inbox_id, name, path));
                }
                Err(err) => {
                    self.error_banner = err.to_string();
                    return;
                }
            }
        }
        if let Ok(items) = storage::list_inbox(&self.db) {
            self.inbox_items = items;
        }
        let first_label = batch
            .first()
            .map(|(_, n, _)| format!("Sending {n}"))
            .unwrap_or_else(|| "Sending files".into());
        let (id, cancel) = net::spawn_send_files(
            &self.runtime,
            peer,
            self.effective_hint_ip(),
            batch,
            self.root.clone(),
            self.events(ctx),
        );
        for (inbox_id, size) in sizes {
            self.in_flight_items.insert(
                inbox_id,
                InFlightItem {
                    transfer_id: id,
                    transferred: 0,
                    total: size,
                    cancel: cancel.clone(),
                },
            );
        }
        self.active_transfer = Some(ActiveTransfer {
            id,
            label: first_label,
            transferred: 0,
            total: 0,
            cancel,
        });
    }

    fn copy_text_with_feedback(
        &mut self,
        ctx: &egui::Context,
        text: String,
        target: CopyFeedbackTarget,
    ) {
        ctx.copy_text(text.clone());
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(text);
        }
        self.copy_feedback = Some((target, Instant::now()));
    }

    fn is_copied_recently(&self, target: &CopyFeedbackTarget) -> bool {
        self.copy_feedback
            .as_ref()
            .is_some_and(|(t, at)| t == target && at.elapsed() < Duration::from_secs(2))
    }

    fn peer_label(&self) -> &str {
        self.peer
            .as_ref()
            .map(|p| p.name.as_str())
            .unwrap_or("Paired phone")
    }

    fn thumbnail_for(
        &mut self,
        ctx: &egui::Context,
        item: &InboxItem,
    ) -> Option<egui::TextureHandle> {
        if let Some(cached) = self.thumbnails.get(&item.id) {
            return cached.clone();
        }
        let path = item.file.as_ref()?;
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
            self.thumbnails.insert(item.id, None);
            return None;
        }
        let loaded = std::fs::read(path)
            .ok()
            .and_then(|bytes| image::load_from_memory(&bytes).ok())
            .map(|img| {
                let thumb = img.thumbnail(96, 96).to_rgba8();
                let size = [thumb.width() as usize, thumb.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, thumb.as_raw());
                ctx.load_texture(
                    format!("thumb-{}", item.id),
                    color,
                    egui::TextureOptions::LINEAR,
                )
            });
        self.thumbnails.insert(item.id, loaded.clone());
        loaded
    }
}

impl eframe::App for NexRelayApp {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll_events(ctx);
        self.ensure_listener(ctx);
        self.poll_shared_clipboard(ctx);

        // Periodic background reachability refresh when paired
        if self.peer.is_some() {
            ctx.request_repaint_after(Duration::from_secs(2));
            if self
                .last_probe
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(18))
            {
                self.trigger_probe(ctx);
            }
        }

        // Global file drop support
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            self.queue_paths(&dropped);
            self.tab = NavTab::PairedPhone;
        }

        // Sidebar navigation
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(220.0)
            .show(ctx, |ui| {
                ui.add_space(12.0);
                ui.label(RichText::new("NexRelay").size(22.0).strong());
                ui.small("Offline local relay · No cloud");
                ui.add_space(10.0);

                // Paired device pill
                let (state_text, dot_color) = self.device_state_label();
                egui::Frame::group(ui.style())
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (rect, _) = ui
                                .allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 4.5, dot_color);
                            let name = self
                                .peer
                                .as_ref()
                                .map(|p| p.name.as_str())
                                .unwrap_or("No paired device");
                            ui.label(RichText::new(name).strong());
                        });
                        ui.small(state_text);
                    });

                ui.add_space(12.0);
                for nav in [
                    NavTab::PairedPhone,
                    NavTab::Clipboard,
                    NavTab::PhoneFiles,
                    NavTab::FolderSync,
                    NavTab::Downloads,
                    NavTab::Devices,
                ] {
                    let selected = self.tab == nav;
                    let label = nav.title(self.peer.as_ref());
                    let btn =
                        egui::Button::new(RichText::new(label).size(14.5).color(if selected {
                            Color32::WHITE
                        } else {
                            ui.visuals().text_color()
                        }))
                        .min_size(egui::vec2(ui.available_width(), 32.0))
                        .fill(if selected {
                            Color32::from_rgb(37, 99, 235)
                        } else {
                            Color32::TRANSPARENT
                        });
                    if ui.add(btn).clicked() {
                        self.tab = nav;
                        if nav == NavTab::PhoneFiles
                            && self.peer.is_some()
                            && self.phone_roots.is_empty()
                            && !self.phone_browse_loading
                        {
                            self.phone_browse_loading = true;
                            if let Some(peer) = self.peer.clone() {
                                net::spawn_list_roots(
                                    &self.runtime,
                                    peer,
                                    self.effective_hint_ip(),
                                    self.events(ctx),
                                );
                            }
                        }
                    }
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(8.0);
                    if let Some(active) = &self.active_transfer {
                        egui::Frame::group(ui.style())
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.small(RichText::new(&active.label).strong());
                                let frac = if active.total > 0 {
                                    (active.transferred as f32 / active.total as f32)
                                        .clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                ui.add(egui::ProgressBar::new(frac).show_percentage());
                                if ui.button("Cancel").clicked() {
                                    active.cancel.store(true, Ordering::Relaxed);
                                }
                            });
                    }
                });
            });

        // Main workspace panel
        egui::CentralPanel::default().show(ctx, |ui| {
            if !self.error_banner.is_empty() {
                let err = self.error_banner.clone();
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(185, 28, 28, 45))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(239, 68, 68)))
                    .corner_radius(6.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(err).color(Color32::from_rgb(254, 202, 202)));
                            if ui.small_button("Dismiss").clicked() {
                                self.error_banner.clear();
                            }
                        });
                    });
                ui.add_space(6.0);
            }

            match self.tab {
                NavTab::PairedPhone => self.render_paired_workspace(ui, ctx),
                NavTab::Clipboard => self.render_clipboard(ui, ctx),
                NavTab::PhoneFiles => self.render_phone_files(ui, ctx),
                NavTab::FolderSync => self.render_folder_sync(ui),
                NavTab::Downloads => self.render_downloads(ui, ctx),
                NavTab::Devices => self.render_devices(ui, ctx),
            }
        });
    }
}

impl NexRelayApp {
    fn render_paired_workspace(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let peer_title = self.peer_label().to_string();
        let (state_label, dot_color) = self.device_state_label();

        // Paired phone header with connection status
        egui::Frame::group(ui.style())
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 5.5, dot_color);
                    ui.label(RichText::new(&peer_title).size(19.0).strong());
                    ui.label(format!("· {state_label}"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.peer.is_some() {
                            if ui.button("Check connection").clicked() {
                                self.trigger_probe(ctx);
                            }
                        } else if ui.button("Pair phone").clicked() {
                            self.tab = NavTab::Devices;
                            self.adding_device = true;
                        }
                    });
                });
            });

        ui.add_space(8.0);

        // Unified attachment + text/link composer
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        egui::Frame::new()
            .fill(if hovering {
                Color32::from_rgba_unmultiplied(37, 99, 235, 40)
            } else {
                Color32::from_rgba_unmultiplied(148, 163, 184, 14)
            })
            .stroke(Stroke::new(
                if hovering { 1.5_f32 } else { 1.0_f32 },
                if hovering {
                    Color32::from_rgb(59, 130, 246)
                } else {
                    Color32::from_rgb(71, 85, 105)
                },
            ))
            .corner_radius(8.0)
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("Share to {peer_title}")).strong());
                    if ui.button("Choose files…").clicked()
                        && let Some(files) = rfd::FileDialog::new().pick_files()
                    {
                        self.queue_paths(&files);
                    }
                    if ui.button("Choose folder…").clicked()
                        && let Some(folder) = rfd::FileDialog::new().pick_folder()
                    {
                        self.queue_paths(&[folder]);
                    }
                    ui.small("or drag & drop files or folders here");
                });

                if !self.staged_files.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Attached ({} files)", self.staged_files.len()))
                                .strong(),
                        );
                        if ui.button("Send files").clicked() {
                            self.send_staged_files(ctx);
                        }
                        if ui.button("Clear").clicked() {
                            self.staged_files.clear();
                        }
                    });
                    let mut remove_idx = None;
                    egui::ScrollArea::vertical()
                        .id_salt("staged_files")
                        .max_height(105.0)
                        .show(ui, |ui| {
                            for (idx, (name, _, size)) in self.staged_files.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(format!("{name} ({})", format_bytes(*size)));
                                    if ui.small_button("Remove").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                });
                            }
                        });
                    if let Some(idx) = remove_idx {
                        self.staged_files.remove(idx);
                    }
                }

                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.compose_text)
                        .hint_text("Write a note or paste a link (https://...)…")
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("Paste").clicked()
                        && let Ok(mut cb) = arboard::Clipboard::new()
                        && let Ok(text) = cb.get_text()
                    {
                        self.compose_text = text;
                    }
                    let can_send = !self.compose_text.trim().is_empty();
                    if ui
                        .add_enabled(can_send, egui::Button::new("Send"))
                        .clicked()
                    {
                        let text = self.compose_text.trim().to_string();
                        if !text.is_empty() {
                            self.send_share_item(ctx, Share::Text { text });
                            self.compose_text.clear();
                        }
                    }
                    if self.peer.is_none() {
                        ui.small("Pair your phone under Devices to send.");
                    }
                });
            });

        ui.add_space(10.0);

        // Search & filters for unified timeline
        ui.horizontal(|ui| {
            ui.label("Search:");
            ui.add(
                egui::TextEdit::singleline(&mut self.inbox_search)
                    .hint_text("Search files, screenshots, links, notes, or clipboard…")
                    .desired_width(300.0),
            );
            if !self.inbox_search.is_empty() && ui.button("Clear").clicked() {
                self.inbox_search.clear();
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (f, label) in [
                (InboxFilter::All, "All"),
                (InboxFilter::Files, "Files"),
                (InboxFilter::Screenshots, "Screenshots"),
                (InboxFilter::Photos, "Photos"),
                (InboxFilter::NotesAndLinks, "Notes & Links"),
                (InboxFilter::Clipboard, "Clipboard"),
            ] {
                ui.selectable_value(&mut self.inbox_filter, f, label);
            }
            ui.separator();
            let to_label = format!("To {peer_title}");
            let from_label = format!("From {peer_title}");
            ui.selectable_value(&mut self.direction_filter, DirectionFilter::All, "All");
            ui.selectable_value(
                &mut self.direction_filter,
                DirectionFilter::Received,
                from_label,
            );
            ui.selectable_value(&mut self.direction_filter, DirectionFilter::Sent, to_label);
        });
        ui.separator();

        let query = self.inbox_search.trim().to_ascii_lowercase();
        let filtered: Vec<InboxItem> = self
            .inbox_items
            .iter()
            .filter(|item| {
                if !query.is_empty()
                    && !item.title.to_ascii_lowercase().contains(&query)
                    && !item.sender.to_ascii_lowercase().contains(&query)
                {
                    return false;
                }
                match self.direction_filter {
                    DirectionFilter::All => {}
                    DirectionFilter::Received if item.direction != "received" => return false,
                    DirectionFilter::Sent if item.direction != "sent" => return false,
                    _ => {}
                }
                let cat = item.category();
                match self.inbox_filter {
                    InboxFilter::All => true,
                    InboxFilter::Files => matches!(cat, ItemCategory::File),
                    InboxFilter::Screenshots => matches!(cat, ItemCategory::Screenshot),
                    InboxFilter::Photos => matches!(cat, ItemCategory::Photo),
                    InboxFilter::NotesAndLinks => {
                        matches!(cat, ItemCategory::Link | ItemCategory::Note)
                    }
                    InboxFilter::Clipboard => matches!(cat, ItemCategory::Clipboard),
                }
            })
            .cloned()
            .collect();

        egui::ScrollArea::vertical()
            .id_salt("timeline_scroll")
            .show(ui, |ui| {
                if filtered.is_empty() {
                    ui.label("No items yet. Send a file, screenshot, link, note, or clipboard item above.");
                }
                for item in &filtered {
                    self.render_timeline_row(ui, ctx, item);
                }
            });
    }

    fn render_timeline_row(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, item: &InboxItem) {
        let cat = item.category();
        let thumb = self.thumbnail_for(ctx, item);
        let peer_name = if item.sender.trim().is_empty() {
            self.peer_label().to_string()
        } else {
            item.sender.clone()
        };
        let direction_label = if item.direction == "sent" {
            format!("To {peer_name}")
        } else {
            format!("From {peer_name}")
        };
        let status_label = item.delivery_status_label();
        let status_color = if item.is_sending() {
            Color32::from_rgb(59, 130, 246)
        } else if item.is_failed() {
            Color32::from_rgb(239, 68, 68)
        } else {
            Color32::from_rgb(34, 197, 94)
        };

        egui::Frame::group(ui.style())
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(tex) = thumb {
                        ui.image((tex.id(), egui::vec2(52.0, 52.0)));
                    }
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&item.title).strong());
                            ui.small(format!("[{}]", cat.label()));
                            ui.small(direction_label);
                            ui.small(RichText::new(status_label).color(status_color).strong());
                        });

                        let size_str = item
                            .size_bytes
                            .map(|b| format!(" · {}", format_bytes(b.max(0) as u64)))
                            .unwrap_or_default();
                        ui.small(format!("{}{}", item.arrived, size_str));

                        if item.is_sending()
                            && let Some(inflight) = self.in_flight_items.get(&item.id)
                        {
                            let frac = if inflight.total > 0 {
                                (inflight.transferred as f32 / inflight.total as f32)
                                    .clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            ui.horizontal(|ui| {
                                if inflight.total > 0 {
                                    ui.add(
                                        egui::ProgressBar::new(frac)
                                            .desired_width(180.0)
                                            .show_percentage(),
                                    );
                                    ui.small(format!(
                                        "{} / {}",
                                        format_bytes(inflight.transferred),
                                        format_bytes(inflight.total)
                                    ));
                                } else {
                                    ui.spinner();
                                    ui.small("Sending…");
                                }
                                if ui.small_button("Cancel").clicked() {
                                    inflight.cancel.store(true, Ordering::Relaxed);
                                }
                            });
                        } else if item.is_failed()
                            && let Some(detail) = &item.receipt_detail
                            && !detail.is_empty()
                        {
                            ui.small(RichText::new(detail).color(Color32::from_rgb(248, 113, 113)));
                        }

                        ui.horizontal_wrapped(|ui| {
                            if let Some(path) = &item.file {
                                if path.exists() {
                                    if ui.button("Open").clicked()
                                        && let Err(e) = storage::open_local_file(path)
                                    {
                                        self.error_banner = e.to_string();
                                    }
                                    if ui.button("Show in folder").clicked()
                                        && let Err(e) = storage::reveal_local_file(path)
                                    {
                                        self.error_banner = e.to_string();
                                    }
                                } else {
                                    ui.small("File moved or removed from local storage.");
                                }
                            } else {
                                if cat == ItemCategory::Link
                                    && let Some(url) = item.link_url()
                                    && ui.button("Open link").clicked()
                                    && let Err(e) = storage::open_validated_url(url)
                                {
                                    self.error_banner = e.to_string();
                                }
                                let copy_target = CopyFeedbackTarget::Timeline(item.id);
                                if ui.button("Copy").clicked() {
                                    let text = item
                                        .link_url()
                                        .map(str::to_string)
                                        .unwrap_or_else(|| item.title.clone());
                                    self.copy_text_with_feedback(ctx, text, copy_target.clone());
                                }
                                if self.is_copied_recently(&copy_target) {
                                    ui.small(
                                        RichText::new("Copied")
                                            .color(Color32::from_rgb(34, 197, 94)),
                                    );
                                }
                            }
                        });
                    });
                });
            });
        ui.add_space(4.0);
    }

    fn render_clipboard(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Clipboard");
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Send clipboard").clicked() {
                self.send_clipboard_now(ctx);
            }
            let prev = self.shared_clipboard;
            ui.checkbox(
                &mut self.shared_clipboard,
                "Opt-in shared clipboard (auto-sync while NexRelay is open)",
            );
            if self.shared_clipboard != prev {
                let _ = storage::set_setting(
                    &self.db,
                    "shared_clipboard",
                    if self.shared_clipboard {
                        "true"
                    } else {
                        "false"
                    },
                );
                if self.shared_clipboard {
                    self.last_clipboard_seen = arboard::Clipboard::new()
                        .ok()
                        .and_then(|mut c| c.get_text().ok());
                }
            }
        });
        ui.small("Shared clipboard is opt-in and off by default. On Android 10+, background clipboard reads are restricted by the OS, so use the explicit Send clipboard button on the phone when needed.");
        ui.separator();

        egui::ScrollArea::vertical().show(ui, |ui| {
            if self.clipboard_entries.is_empty() {
                ui.label("No clipboard items sent or received yet.");
            }
            for (idx, entry) in self.clipboard_entries.clone().into_iter().enumerate() {
                let dir_label = if entry.direction == "sent" {
                    format!("To {}", entry.peer_name)
                } else {
                    format!("From {}", entry.peer_name)
                };
                egui::Frame::group(ui.style())
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.label(&entry.text);
                        ui.small(format!("{dir_label} · {}", entry.created_at));
                        ui.horizontal(|ui| {
                            let target = CopyFeedbackTarget::Clipboard(idx);
                            if ui.button("Copy").clicked() {
                                self.copy_text_with_feedback(
                                    ctx,
                                    entry.text.clone(),
                                    target.clone(),
                                );
                            }
                            if self.is_copied_recently(&target) {
                                ui.small(
                                    RichText::new("Copied").color(Color32::from_rgb(34, 197, 94)),
                                );
                            }
                            if ui.button("Send again").clicked() {
                                let text = entry.text.clone();
                                self.send_share_item(ctx, Share::Clipboard { text });
                            }
                        });
                    });
                ui.add_space(4.0);
            }
        });
    }

    fn render_phone_files(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Phone files");
        ui.add_space(6.0);
        if self.peer.is_none() {
            ui.label("Pair your phone under Devices to browse folders you grant on Android.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Refresh folders").clicked()
                && let Some(peer) = self.peer.clone()
            {
                self.phone_browse_loading = true;
                self.phone_current_root = None;
                self.phone_listing = None;
                self.phone_breadcrumbs.clear();
                net::spawn_list_roots(
                    &self.runtime,
                    peer,
                    self.effective_hint_ip(),
                    self.events(ctx),
                );
            }
            if self.phone_current_root.is_some() && ui.button("All granted folders").clicked() {
                self.phone_current_root = None;
                self.phone_listing = None;
                self.phone_breadcrumbs.clear();
            }
            if self.phone_browse_loading {
                ui.spinner();
                ui.small("Contacting phone…");
            }
        });
        if !self.phone_browse_error.is_empty() {
            ui.label(
                RichText::new(&self.phone_browse_error).color(Color32::from_rgb(248, 113, 113)),
            );
        }
        ui.separator();

        if let Some(root) = self.phone_current_root.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&root.name).strong());
                for (idx, (fid, fname)) in self.phone_breadcrumbs.clone().into_iter().enumerate() {
                    ui.label(">");
                    if ui.small_button(&fname).clicked()
                        && let Some(peer) = self.peer.clone()
                    {
                        self.phone_breadcrumbs.truncate(idx + 1);
                        self.phone_browse_loading = true;
                        net::spawn_list_folder(
                            &self.runtime,
                            peer,
                            self.effective_hint_ip(),
                            root.id.clone(),
                            Some(fid),
                            self.events(ctx),
                        );
                    }
                }
            });
            ui.add_space(4.0);
            if let Some(listing) = self.phone_listing.clone() {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if listing.entries.is_empty() {
                        ui.label("This folder is empty.");
                    }
                    for entry in listing.entries {
                        egui::Frame::group(ui.style())
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let kind = if entry.is_dir { "[Folder]" } else { "[File]" };
                                    ui.label(format!("{kind} {}", entry.name));
                                    if !entry.is_dir {
                                        ui.small(format_bytes(entry.size));
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if entry.is_dir {
                                                if ui.button("Open").clicked()
                                                    && let Some(peer) = self.peer.clone()
                                                {
                                                    self.phone_breadcrumbs.push((
                                                        entry.id.clone(),
                                                        entry.name.clone(),
                                                    ));
                                                    self.phone_browse_loading = true;
                                                    net::spawn_list_folder(
                                                        &self.runtime,
                                                        peer,
                                                        self.effective_hint_ip(),
                                                        root.id.clone(),
                                                        Some(entry.id.clone()),
                                                        self.events(ctx),
                                                    );
                                                }
                                            } else {
                                                if ui.button("Save to folder…").clicked()
                                                    && let Some(folder) =
                                                        rfd::FileDialog::new().pick_folder()
                                                    && let Some(peer) = self.peer.clone()
                                                {
                                                    let (id, cancel) = net::spawn_pull_file(
                                                        &self.runtime,
                                                        peer,
                                                        self.effective_hint_ip(),
                                                        root.id.clone(),
                                                        entry.id.clone(),
                                                        entry.name.clone(),
                                                        Some(folder),
                                                        self.root.clone(),
                                                        self.events(ctx),
                                                    );
                                                    self.active_transfer = Some(ActiveTransfer {
                                                        id,
                                                        label: format!("Copying {}", entry.name),
                                                        transferred: 0,
                                                        total: entry.size,
                                                        cancel,
                                                    });
                                                }
                                                if ui.button("Copy to PC").clicked()
                                                    && let Some(peer) = self.peer.clone()
                                                {
                                                    let (id, cancel) = net::spawn_pull_file(
                                                        &self.runtime,
                                                        peer,
                                                        self.effective_hint_ip(),
                                                        root.id.clone(),
                                                        entry.id.clone(),
                                                        entry.name.clone(),
                                                        None,
                                                        self.root.clone(),
                                                        self.events(ctx),
                                                    );
                                                    self.active_transfer = Some(ActiveTransfer {
                                                        id,
                                                        label: format!("Copying {}", entry.name),
                                                        transferred: 0,
                                                        total: entry.size,
                                                        cancel,
                                                    });
                                                }
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(4.0);
                    }
                });
            }
        } else {
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.phone_roots.is_empty() {
                    ui.label("No granted folders visible yet. On Android, open Files & Sync → Phone files and tap Grant folder access, then click Refresh folders.");
                }
                for root in self.phone_roots.clone() {
                    egui::Frame::group(ui.style())
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&root.name).strong());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Browse").clicked()
                                            && let Some(peer) = self.peer.clone()
                                        {
                                            self.phone_current_root = Some(root.clone());
                                            self.phone_breadcrumbs.clear();
                                            self.phone_browse_loading = true;
                                            net::spawn_list_folder(
                                                &self.runtime,
                                                peer,
                                                self.effective_hint_ip(),
                                                root.id.clone(),
                                                None,
                                                self.events(ctx),
                                            );
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(4.0);
                }
            });
        }
    }

    fn render_folder_sync(&mut self, ui: &mut egui::Ui) {
        ui.heading("Folder sync");
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(59, 130, 246, 22))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(59, 130, 246)))
            .corner_radius(6.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Automatic sync is coming")
                        .color(Color32::from_rgb(147, 197, 253))
                        .strong(),
                );
                ui.small("Choose your PC and phone folders, sync direction, and conflict rules now. Automatic background syncing will be enabled in an upcoming update.");
            });

        ui.add_space(10.0);
        egui::Frame::group(ui.style())
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.label(RichText::new("Pair a PC folder with a phone folder").strong());
                ui.horizontal(|ui| {
                    ui.label("PC folder:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.sync_pc_folder_input)
                            .desired_width(260.0),
                    );
                    if ui.button("Choose…").clicked()
                        && let Some(folder) = rfd::FileDialog::new().pick_folder()
                    {
                        self.sync_pc_folder_input = folder.to_string_lossy().into_owned();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Phone folder:");
                    if !self.phone_roots.is_empty() {
                        let current = self
                            .phone_roots
                            .get(self.sync_phone_folder_idx)
                            .map(|r| r.name.as_str())
                            .unwrap_or("Select phone folder");
                        egui::ComboBox::from_id_salt("sync_phone_root")
                            .selected_text(current)
                            .show_ui(ui, |ui| {
                                for (idx, r) in self.phone_roots.iter().enumerate() {
                                    ui.selectable_value(
                                        &mut self.sync_phone_folder_idx,
                                        idx,
                                        &r.name,
                                    );
                                }
                            });
                    } else {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.sync_phone_manual_name)
                                .hint_text("e.g. Pictures/Screenshots")
                                .desired_width(220.0),
                        );
                    }
                });
                let dirs = ["PC -> Phone", "Phone -> PC", "Two-way"];
                let policies = ["Keep newer", "Keep PC", "Keep phone", "Keep both"];
                ui.horizontal_wrapped(|ui| {
                    ui.label("Direction:");
                    egui::ComboBox::from_id_salt("sync_dir")
                        .selected_text(dirs[self.sync_direction_idx])
                        .show_ui(ui, |ui| {
                            for (i, d) in dirs.iter().enumerate() {
                                ui.selectable_value(&mut self.sync_direction_idx, i, *d);
                            }
                        });
                    ui.label("Conflicts:");
                    egui::ComboBox::from_id_salt("sync_conflict")
                        .selected_text(policies[self.sync_conflict_idx])
                        .show_ui(ui, |ui| {
                            for (i, p) in policies.iter().enumerate() {
                                ui.selectable_value(&mut self.sync_conflict_idx, i, *p);
                            }
                        });
                });
                if ui.button("Save sync pair").clicked() {
                    let pc_path = self.sync_pc_folder_input.trim().to_string();
                    let (rid, rname) =
                        if let Some(r) = self.phone_roots.get(self.sync_phone_folder_idx) {
                            (r.id.clone(), r.name.clone())
                        } else {
                            let manual = self.sync_phone_manual_name.trim().to_string();
                            (manual.clone(), manual)
                        };
                    if pc_path.is_empty() || rname.is_empty() {
                        self.error_banner = "Choose both a PC folder and a phone folder.".into();
                    } else if let Err(e) = storage::insert_sync_pair(
                        &self.db,
                        &pc_path,
                        &rid,
                        &rname,
                        dirs[self.sync_direction_idx],
                        policies[self.sync_conflict_idx],
                    ) {
                        self.error_banner = e.to_string();
                    } else {
                        self.sync_pairs = storage::list_sync_pairs(&self.db).unwrap_or_default();
                        self.sync_pc_folder_input.clear();
                        self.sync_phone_manual_name.clear();
                    }
                }
            });

        ui.add_space(8.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            if self.sync_pairs.is_empty() {
                ui.label("No folder sync pairs configured.");
            }
            for pair in self.sync_pairs.clone() {
                let stats = self
                    .sync_stats_cache
                    .entry(pair.pc_folder.clone())
                    .or_insert_with(|| {
                        let mut files = 0usize;
                        let mut bytes = 0u64;
                        if Path::new(&pair.pc_folder).is_dir() {
                            for entry in WalkDir::new(&pair.pc_folder)
                                .max_depth(4)
                                .into_iter()
                                .filter_map(|e| e.ok())
                            {
                                if entry.file_type().is_file() {
                                    files += 1;
                                    bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
                                }
                            }
                        }
                        SyncFolderStats { files, bytes }
                    })
                    .clone();
                egui::Frame::group(ui.style())
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{}  [{}]  {}",
                                    pair.pc_folder, pair.direction, pair.phone_folder_name
                                ))
                                .strong(),
                            );
                        });
                        ui.small(format!(
                            "PC folder scan: {} files ({}) · Status: {} · Conflict rule: {}",
                            stats.files,
                            format_bytes(stats.bytes),
                            if pair.paused {
                                "Paused"
                            } else {
                                "Automatic sync is coming"
                            },
                            pair.conflict_policy
                        ));
                        ui.horizontal(|ui| {
                            if ui
                                .button(if pair.paused {
                                    "Resume"
                                } else {
                                    "Pause syncing"
                                })
                                .clicked()
                            {
                                let _ =
                                    storage::set_sync_pair_paused(&self.db, pair.id, !pair.paused);
                                self.sync_pairs =
                                    storage::list_sync_pairs(&self.db).unwrap_or_default();
                            }
                            if ui.button("Remove").clicked() {
                                let _ = storage::delete_sync_pair(&self.db, pair.id);
                                self.sync_pairs =
                                    storage::list_sync_pairs(&self.db).unwrap_or_default();
                            }
                        });
                    });
                ui.add_space(4.0);
            }
        });
    }

    fn render_downloads(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Downloads");
        ui.add_space(4.0);
        ui.small("Send a download link to your phone or open links received from your phone in your browser.");

        ui.add_space(8.0);
        egui::Frame::group(ui.style())
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.label(RichText::new("Send a download link to your phone").strong());
                ui.horizontal(|ui| {
                    ui.label("URL:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.dl_url_input)
                            .hint_text("https://example.com/archive.zip")
                            .desired_width(340.0),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Filename:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.dl_filename_input)
                            .hint_text("Optional display filename")
                            .desired_width(240.0),
                    );
                });
                ui.add_space(4.0);
                let can_send = !self.dl_url_input.trim().is_empty();
                if ui
                    .add_enabled(can_send, egui::Button::new("Send download link"))
                    .clicked()
                {
                    let url = self.dl_url_input.trim().to_string();
                    let filename = {
                        let f = self.dl_filename_input.trim();
                        (!f.is_empty()).then(|| f.to_string())
                    };
                    if self.send_share_item(
                        ctx,
                        Share::DownloadHandoff {
                            url,
                            filename,
                            bytes_done: 0,
                            total_bytes: None,
                            resumable: false,
                        },
                    ) {
                        self.dl_url_input.clear();
                        self.dl_filename_input.clear();
                    }
                }
            });

        ui.add_space(8.0);
        let peer_name = self.peer_label().to_string();
        let handoffs = self.download_handoffs.clone();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if handoffs.is_empty() {
                ui.label("No download links shared yet.");
            }
            for (idx, dl) in handoffs.iter().enumerate() {
                egui::Frame::group(ui.style())
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        let title = dl.filename.as_deref().unwrap_or(&dl.url);
                        ui.label(RichText::new(title).strong());
                        ui.small(&dl.url);
                        let dir_label = if dl.direction == "sent" {
                            format!("To {peer_name}")
                        } else {
                            format!("From {peer_name}")
                        };
                        let total_str = dl
                            .total_bytes
                            .filter(|t| *t > 0)
                            .map(|t| {
                                if dl.bytes_done > 0 {
                                    format!(
                                        " · {} / {}",
                                        format_bytes(dl.bytes_done.max(0) as u64),
                                        format_bytes(t.max(0) as u64)
                                    )
                                } else {
                                    format!(" · {}", format_bytes(t.max(0) as u64))
                                }
                            })
                            .unwrap_or_default();
                        ui.small(format!("{dir_label}{total_str} · {}", dl.created_at));
                        ui.horizontal(|ui| {
                            if ui.button("Open in browser").clicked()
                                && let Err(e) = storage::open_validated_url(&dl.url)
                            {
                                self.error_banner = e.to_string();
                            }
                            let target = CopyFeedbackTarget::Download(idx);
                            if ui.button("Copy URL").clicked() {
                                self.copy_text_with_feedback(ctx, dl.url.clone(), target.clone());
                            }
                            if self.is_copied_recently(&target) {
                                ui.small(
                                    RichText::new("Copied").color(Color32::from_rgb(34, 197, 94)),
                                );
                            }
                        });
                    });
                ui.add_space(4.0);
            }
        });
    }

    fn render_devices(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Devices and connectivity");
        ui.add_space(6.0);

        let (state_label, dot_color) = self.device_state_label();
        if let Some(peer) = self.peer.clone() {
            egui::Frame::group(ui.style())
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                        ui.painter().circle_filled(rect.center(), 5.5, dot_color);
                        ui.label(RichText::new(&peer.name).size(18.0).strong());
                        ui.label(format!("· {state_label}"));
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Check connection").clicked() {
                            self.trigger_probe(ctx);
                        }
                        if self.listener_worker.is_none() && ui.button("Restart listener").clicked()
                        {
                            self.error_banner.clear();
                            self.ensure_listener(ctx);
                        }
                        if ui.button("Forget device").clicked() {
                            let _ = storage::delete_credential("phone");
                            let _ = storage::delete_credential("peer_hint_ip");
                            self.stop_listener();
                            self.peer = None;
                            self.peer_fingerprint.clear();
                            self.peer_hint_ip = None;
                            self.phone_roots.clear();
                            self.phone_listing = None;
                        }
                    });
                });

            ui.add_space(8.0);
            egui::Frame::group(ui.style())
                .inner_margin(10.0)
                .show(ui, |ui| {
                    egui::CollapsingHeader::new(RichText::new("Connection details").strong())
                        .default_open(false)
                        .show(ui, |ui| {
                            if let Some(ip) = self.reachable_ip.or(self.peer_hint_ip) {
                                ui.small(format!("Peer IP address: {ip}:46272"));
                            } else {
                                ui.small("Peer IP address: Discovering automatically");
                            }
                            let rtt_str = self
                                .reachable_rtt_ms
                                .map(|ms| format!("{ms} ms"))
                                .unwrap_or_else(|| "Not measured yet".to_string());
                            ui.small(format!("Latency (RTT): {rtt_str}"));
                            ui.small(format!(
                                "Certificate fingerprint: {}",
                                self.peer_fingerprint
                            ));
                            if !self.probe_error.is_empty() {
                                ui.small(format!("Last probe: {}", self.probe_error));
                            }

                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.small(RichText::new("This PC's IPv4 addresses:").strong());
                                if ui.small_button("Refresh IPs").clicked() {
                                    self.local_ifaces = net::local_interfaces();
                                }
                            });
                            if self.local_ifaces.is_empty() {
                                ui.small("No active IPv4 interfaces detected.");
                            } else {
                                for iface in &self.local_ifaces {
                                    let kind = if iface.likely_hotspot {
                                        "Hotspot"
                                    } else {
                                        "LAN/Wi-Fi"
                                    };
                                    ui.small(format!("{} ({kind}): {}", iface.name, iface.ip));
                                }
                            }

                            ui.add_space(8.0);
                            ui.label(RichText::new("Hotspot / LAN IPv4 fallback").strong());
                            ui.small("Optional: if your hotspot blocks mDNS multicast, enter the phone's IPv4 address (for example 192.168.43.1).");
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.manual_ip_input)
                                        .hint_text("Auto (mDNS + last seen)")
                                        .desired_width(180.0),
                                );
                                if ui.button("Save & probe").clicked() {
                                    let trimmed = self.manual_ip_input.trim().to_string();
                                    if trimmed.is_empty() || trimmed.parse::<Ipv4Addr>().is_ok() {
                                        let _ = storage::set_setting(
                                            &self.db,
                                            "manual_peer_ip",
                                            &trimmed,
                                        );
                                        self.trigger_probe(ctx);
                                    } else {
                                        self.error_banner = "Enter a valid IPv4 address.".into();
                                    }
                                }
                            });
                        });
                });
        } else {
            if ui
                .button(if self.adding_device {
                    "Close Add device"
                } else {
                    "Add device (Pair once)"
                })
                .clicked()
            {
                self.adding_device = !self.adding_device;
                if !self.adding_device {
                    self.stop_pairing();
                } else {
                    self.local_ifaces = net::local_interfaces();
                }
            }
            if self.adding_device {
                ui.add_space(8.0);
                self.render_pairing_panel(ui, ctx);
            }
        }

        ui.add_space(10.0);
        egui::Frame::group(ui.style())
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.label(RichText::new("Remote connectivity (different networks)").strong());
                ui.label(
                    RichText::new("Remote · Not configured (local-only offline mode)")
                        .color(Color32::from_rgb(148, 163, 184)),
                );
                ui.small("Local transfers stay 100% offline over hotspot or local Wi-Fi without cloud servers, accounts, or DNS. Remote connectivity across separate networks is a separate planned mode.");
            });
    }

    fn render_pairing_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::Frame::group(ui.style())
            .inner_margin(12.0)
            .show(ui, |ui| {
                if let Some((name, _)) = &self.approval {
                    ui.label(
                        RichText::new(format!("Allow {name} to pair with this PC?"))
                            .size(16.0)
                            .strong(),
                    );
                    ui.horizontal(|ui| {
                        let approve = ui.button("Approve").clicked();
                        let decline = ui.button("Decline").clicked();
                        if (approve || decline)
                            && let Some((_, tx)) = self.approval.take()
                        {
                            let _ = tx.send(approve);
                        }
                    });
                } else if let Some(tex) = &self.qr {
                    ui.label(RichText::new("Scan with Add device on Android").strong());
                    let modules = tex.size()[0] as f32;
                    let scale = ctx.pixels_per_point();
                    let side = (ui.available_width().min(320.0) * scale / modules)
                        .floor()
                        .max(1.0)
                        * modules
                        / scale;
                    ui.image((tex.id(), egui::Vec2::splat(side)));
                    if ui.button("Cancel QR").clicked() {
                        self.stop_pairing();
                    }
                } else {
                    ui.label("Select or enter this PC's hotspot or local Wi-Fi IPv4 address:");
                    ui.horizontal_wrapped(|ui| {
                        for iface in &self.local_ifaces {
                            let tag = if iface.likely_hotspot {
                                "Hotspot"
                            } else {
                                "LAN/Wi-Fi"
                            };
                            if ui
                                .button(format!("{} ({tag}: {})", iface.name, iface.ip))
                                .clicked()
                            {
                                self.pairing_ip_input = iface.ip.to_string();
                            }
                        }
                        if ui.small_button("Refresh IPs").clicked() {
                            self.local_ifaces = net::local_interfaces();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.pairing_ip_input)
                                .desired_width(180.0),
                        );
                        if ui.button("Show pairing QR").clicked() {
                            match self.pairing_ip_input.trim().parse::<Ipv4Addr>() {
                                Ok(addr) => {
                                    self.error_banner.clear();
                                    self.pairing_worker = Some(net::spawn_pairing(
                                        &self.runtime,
                                        addr,
                                        self.events(ctx),
                                    ));
                                }
                                Err(_) => {
                                    self.error_banner = "Enter a valid local IPv4 address.".into();
                                }
                            }
                        }
                    });
                }
            });
    }
}
