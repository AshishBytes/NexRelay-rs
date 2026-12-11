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
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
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

// Light theme palette (Figma nextrelay tokens)
const BG_WORKSPACE: Color32 = Color32::from_rgb(248, 250, 252); // #F8FAFC
const BG_SURFACE: Color32 = Color32::from_rgb(255, 255, 255); // #FFFFFF
const BG_PILL: Color32 = Color32::from_rgb(241, 245, 249); // #F1F5F9
const BORDER_SUBTLE: Color32 = Color32::from_rgb(226, 232, 240); // #E2E8F0
const BORDER_CARD: Color32 = Color32::from_rgb(216, 224, 234); // #D8E0EA
const BORDER_STRONG: Color32 = Color32::from_rgb(203, 213, 225); // #CBD5E1
const TEXT_PRIMARY: Color32 = Color32::from_rgb(15, 23, 42); // #0F172A
const TEXT_SECONDARY: Color32 = Color32::from_rgb(71, 85, 105); // #475569
const TEXT_TAG: Color32 = Color32::from_rgb(82, 97, 121); // #526179
const TEXT_MUTED: Color32 = Color32::from_rgb(100, 116, 139); // #64748B
const BLUE_ACCENT: Color32 = Color32::from_rgb(37, 99, 235); // #2563EB
const BLUE_HOVER: Color32 = Color32::from_rgb(26, 74, 196); // #1A4AC4
const BLUE_DARK: Color32 = Color32::from_rgb(29, 78, 216); // #1D4ED8
const BLUE_SOFT_BG: Color32 = Color32::from_rgb(239, 246, 255); // #EFF6FF
const DROP_HOVER_BG: Color32 = Color32::from_rgb(217, 232, 255); // #D9E8FF
const BLUE_SOFT_BORDER: Color32 = Color32::from_rgb(191, 219, 254); // #BFDBFE
const HERO_BLUE_BG: Color32 = Color32::from_rgb(240, 247, 255); // #F0F7FF
const HERO_BLUE_BORDER: Color32 = Color32::from_rgb(204, 222, 245); // #CCDEF5
const THUMB_BG: Color32 = Color32::from_rgb(229, 240, 252); // #E5F0FC
const CLIP_PILL_BG: Color32 = Color32::from_rgb(232, 240, 255); // #E8F0FF
const CLIP_PILL_TEXT: Color32 = Color32::from_rgb(28, 48, 87); // #1C3057
const BTN_DISABLED_BG: Color32 = Color32::from_rgb(229, 235, 242); // #E5EBF2
const PAIRING_SURFACE: Color32 = Color32::from_rgb(242, 247, 252); // #F2F7FC
const PAIRING_BTN: Color32 = Color32::from_rgb(26, 71, 191); // #1A47BF
const EMERALD_BG: Color32 = Color32::from_rgb(236, 253, 245); // #ECFDF5
const EMERALD_BORDER: Color32 = Color32::from_rgb(167, 243, 208); // #A7F3D0
const EMERALD_ACCENT: Color32 = Color32::from_rgb(16, 185, 129); // #10B981
const EMERALD_TEXT: Color32 = Color32::from_rgb(6, 95, 70); // #065F46
const AMBER_BG: Color32 = Color32::from_rgb(255, 251, 235); // #FFFBEB
const AMBER_BORDER: Color32 = Color32::from_rgb(252, 211, 77); // #FCD34D
const AMBER_ACCENT: Color32 = Color32::from_rgb(217, 119, 6); // #D97706
const AMBER_TEXT: Color32 = Color32::from_rgb(146, 64, 14); // #92400E
const RED_BG: Color32 = Color32::from_rgb(254, 242, 242); // #FEF2F2
const RED_ACCENT: Color32 = Color32::from_rgb(239, 68, 68); // #EF4444
const RED_TEXT: Color32 = Color32::from_rgb(153, 27, 27); // #991B1B
const SLATE_DOT: Color32 = Color32::from_rgb(148, 163, 184); // #94A3B8

#[derive(Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Workspace,
    Files,
    Devices,
}

impl NavTab {
    fn label(self) -> &'static str {
        match self {
            Self::Workspace => "Workspace",
            Self::Files => "Files",
            Self::Devices => "Devices",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilesSubTab {
    SharedFromPeer,
    FolderSync,
    Downloads,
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

#[derive(Clone)]
enum RetryPayload {
    File {
        name: String,
        path: PathBuf,
        size: u64,
    },
    Text {
        text: String,
    },
    Clipboard {
        text: String,
    },
    DownloadHandoff {
        url: String,
        filename: Option<String>,
        bytes_done: u64,
        total_bytes: Option<u64>,
        resumable: bool,
    },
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

struct PreviewModal {
    title: String,
    path: PathBuf,
    size_bytes: Option<i64>,
    arrived: String,
    texture: Option<egui::TextureHandle>,
}

struct StatusBadge {
    text: String,
    bg: Color32,
    border: Color32,
    dot: Color32,
    text_color: Color32,
    sidebar_sub: String,
}

fn build_light_visuals() -> egui::Visuals {
    let mut v = egui::Visuals::light();
    v.dark_mode = false;
    v.override_text_color = Some(TEXT_PRIMARY);
    v.panel_fill = BG_WORKSPACE;
    v.window_fill = BG_SURFACE;
    v.faint_bg_color = BG_PILL;
    v.extreme_bg_color = BG_SURFACE;
    v.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.window_corner_radius = CornerRadius::same(12);
    v.selection.bg_fill = BLUE_SOFT_BG;
    v.selection.stroke = Stroke::new(1.0_f32, BLUE_ACCENT);

    v.widgets.noninteractive.bg_fill = BG_SURFACE;
    v.widgets.noninteractive.weak_bg_fill = BG_PILL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    v.widgets.inactive.bg_fill = BG_PILL;
    v.widgets.inactive.weak_bg_fill = BG_PILL;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.inactive.corner_radius = CornerRadius::same(8);

    v.widgets.hovered.bg_fill = BORDER_SUBTLE;
    v.widgets.hovered.weak_bg_fill = BORDER_SUBTLE;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.hovered.corner_radius = CornerRadius::same(8);

    v.widgets.active.bg_fill = BLUE_SOFT_BG;
    v.widgets.active.weak_bg_fill = BLUE_SOFT_BG;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, BLUE_ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, BLUE_DARK);
    v.widgets.active.corner_radius = CornerRadius::same(8);

    v.widgets.open.bg_fill = BG_SURFACE;
    v.widgets.open.weak_bg_fill = BG_PILL;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, BLUE_ACCENT);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
}

fn pill_badge(
    ui: &mut egui::Ui,
    text: &str,
    bg: Color32,
    border: Color32,
    text_color: Color32,
    dot_color: Option<Color32>,
) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if let Some(dot) = dot_color {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.5, dot);
                }
                ui.label(RichText::new(text).size(11.5).color(text_color).strong());
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn button_with_colors(
    ui: &mut egui::Ui,
    enabled: bool,
    label: impl Into<String>,
    text_size: f32,
    bold: bool,
    normal_fill: Color32,
    hover_fill: Color32,
    normal_stroke: Stroke,
    text_color: Color32,
    radius: u8,
    min_size: Vec2,
) -> egui::Response {
    let label = label.into();
    let rich = if bold {
        RichText::new(label)
            .size(text_size)
            .color(text_color)
            .strong()
    } else {
        RichText::new(label).size(text_size).color(text_color)
    };
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.widgets.inactive.bg_fill = normal_fill;
        visuals.widgets.inactive.weak_bg_fill = normal_fill;
        visuals.widgets.inactive.bg_stroke = normal_stroke;
        visuals.widgets.hovered.bg_fill = hover_fill;
        visuals.widgets.hovered.weak_bg_fill = hover_fill;
        visuals.widgets.hovered.bg_stroke = normal_stroke;
        visuals.widgets.active.bg_fill = hover_fill;
        visuals.widgets.active.weak_bg_fill = hover_fill;
        visuals.widgets.active.bg_stroke = normal_stroke;
        let btn = egui::Button::new(rich)
            .fill(normal_fill)
            .stroke(normal_stroke)
            .corner_radius(CornerRadius::same(radius))
            .min_size(min_size);
        let resp = ui.add_enabled(enabled, btn);
        if enabled && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp
    })
    .inner
}

fn primary_button(ui: &mut egui::Ui, enabled: bool, label: &str) -> egui::Response {
    let (fill, hover, text_color) = if enabled {
        (BLUE_ACCENT, BLUE_HOVER, Color32::WHITE)
    } else {
        (BTN_DISABLED_BG, BTN_DISABLED_BG, TEXT_MUTED)
    };
    button_with_colors(
        ui,
        enabled,
        label,
        12.5,
        true,
        fill,
        hover,
        Stroke::NONE,
        text_color,
        6,
        egui::vec2(0.0, 32.0),
    )
}

fn soft_blue_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    button_with_colors(
        ui,
        true,
        label,
        12.0,
        true,
        BLUE_SOFT_BG,
        DROP_HOVER_BG,
        Stroke::new(1.0_f32, BLUE_SOFT_BORDER),
        BLUE_DARK,
        6,
        egui::vec2(0.0, 30.0),
    )
}

fn clip_pill_button(ui: &mut egui::Ui, active: bool, label: &str) -> egui::Response {
    if active {
        button_with_colors(
            ui,
            true,
            label,
            12.0,
            true,
            BLUE_ACCENT,
            BLUE_HOVER,
            Stroke::NONE,
            Color32::WHITE,
            8,
            egui::vec2(0.0, 32.0),
        )
    } else {
        button_with_colors(
            ui,
            true,
            label,
            12.0,
            true,
            CLIP_PILL_BG,
            DROP_HOVER_BG,
            Stroke::NONE,
            CLIP_PILL_TEXT,
            8,
            egui::vec2(0.0, 32.0),
        )
    }
}

fn secondary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    button_with_colors(
        ui,
        true,
        label,
        12.0,
        false,
        BG_SURFACE,
        BG_PILL,
        Stroke::new(1.0_f32, BORDER_STRONG),
        TEXT_PRIMARY,
        6,
        egui::vec2(0.0, 30.0),
    )
}

fn file_type_tag(title: &str, kind: &str) -> &'static str {
    if kind == "clipboard" {
        return "CLIP";
    }
    let lower = title.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return "LINK";
    }
    if lower.ends_with(".pdf") {
        "PDF"
    } else if lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
    {
        "IMG"
    } else if lower.ends_with(".zip") || lower.ends_with(".tar") || lower.ends_with(".7z") {
        "ZIP"
    } else if kind == "file" {
        "FILE"
    } else if kind == "download" {
        "DL"
    } else {
        "NOTE"
    }
}

fn format_time_short(arrived: &str) -> String {
    if let Some(time_part) = arrived.split_whitespace().nth(1) {
        let mut parts = time_part.split(':');
        if let (Some(h), Some(m)) = (parts.next(), parts.next())
            && let Ok(hour) = h.parse::<u32>()
        {
            let suffix = if hour >= 12 { "PM" } else { "AM" };
            let h12 = match hour % 12 {
                0 => 12,
                n => n,
            };
            return format!("{h12}:{m} {suffix}");
        }
    }
    arrived.to_string()
}

fn filter_pill(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let (fill, stroke, color) = if selected {
        (
            BLUE_SOFT_BG,
            Stroke::new(1.0_f32, BLUE_SOFT_BORDER),
            BLUE_ACCENT,
        )
    } else {
        (BG_PILL, Stroke::new(1.0_f32, BORDER_SUBTLE), TEXT_MUTED)
    };
    let text = if selected {
        RichText::new(label).size(12.0).color(color).strong()
    } else {
        RichText::new(label).size(12.0).color(color)
    };
    let btn = egui::Button::new(text)
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(255))
        .min_size(egui::vec2(0.0, 25.0));
    ui.add(btn)
}

fn header_bar_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(Margin::symmetric(18, 10))
}

fn draw_bottom_border(ui: &egui::Ui) {
    let rect = ui.min_rect();
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
    );
}

pub struct NexRelayApp {
    runtime: Runtime,
    root: PathBuf,
    db: Connection,
    theme_applied: bool,
    tab: NavTab,
    files_tab: FilesSubTab,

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
    preview_modal: Option<PreviewModal>,
    staged_files: Vec<(String, PathBuf, u64)>,
    compose_text: String,
    active_transfer: Option<ActiveTransfer>,
    in_flight_items: HashMap<i64, InFlightItem>,
    retry_sources: HashMap<i64, RetryPayload>,
    pending_note_inbox_id: Option<i64>,
    attachment_removed_hint: bool,
    show_timeline_filters: bool,
    scroll_to_earlier_requested: bool,
    clipboard_modal: Option<String>,
    clipboard_submitted_at: Option<Instant>,
    copied_to_pc_toast: Option<(String, Instant)>,
    devices_details_open: bool,
    devices_clipboard_history_open: bool,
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
            theme_applied: false,
            tab: NavTab::Workspace,
            files_tab: FilesSubTab::SharedFromPeer,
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
            preview_modal: None,
            staged_files: Vec::new(),
            compose_text: String::new(),
            active_transfer: None,
            in_flight_items: HashMap::new(),
            retry_sources: HashMap::new(),
            pending_note_inbox_id: None,
            attachment_removed_hint: false,
            show_timeline_filters: false,
            scroll_to_earlier_requested: false,
            clipboard_modal: None,
            clipboard_submitted_at: None,
            copied_to_pc_toast: None,
            devices_details_open: false,
            devices_clipboard_history_open: false,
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

    fn maybe_fetch_phone_roots(&mut self, ctx: &egui::Context) {
        if self.peer.is_some()
            && self.phone_roots.is_empty()
            && !self.phone_browse_loading
            && let Some(peer) = self.peer.clone()
        {
            self.phone_browse_loading = true;
            net::spawn_list_roots(
                &self.runtime,
                peer,
                self.effective_hint_ip(),
                self.events(ctx),
            );
        }
    }

    fn status_badge(&self) -> StatusBadge {
        if self.peer.is_none() {
            return StatusBadge {
                text: "Not paired".into(),
                bg: BG_PILL,
                border: BORDER_SUBTLE,
                dot: SLATE_DOT,
                text_color: TEXT_MUTED,
                sidebar_sub: "Not paired".into(),
            };
        }
        let transport = self
            .reachable_transport
            .as_ref()
            .map(|t| t.label())
            .unwrap_or("Local Wi-Fi");
        let text = match self.reachable_rtt_ms {
            Some(ms) => format!("{transport} · {ms} ms"),
            None => transport.to_string(),
        };
        if let Some(seen) = self.last_seen
            && seen.elapsed() < Duration::from_secs(45)
        {
            return StatusBadge {
                text,
                bg: BG_SURFACE,
                border: BORDER_CARD,
                dot: EMERALD_ACCENT,
                text_color: EMERALD_TEXT,
                sidebar_sub: format!("{transport} · Paired"),
            };
        }
        if self.listening {
            return StatusBadge {
                text: "Connection lost".into(),
                bg: AMBER_BG,
                border: AMBER_BORDER,
                dot: AMBER_ACCENT,
                text_color: AMBER_TEXT,
                sidebar_sub: "Peer unreachable".into(),
            };
        }
        StatusBadge {
            text: "Offline".into(),
            bg: AMBER_BG,
            border: AMBER_BORDER,
            dot: AMBER_ACCENT,
            text_color: AMBER_TEXT,
            sidebar_sub: "Offline".into(),
        }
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
                    if !matches!(receipt.as_str(), "sending" | "awaiting_confirmation") {
                        self.in_flight_items.remove(&inbox_id);
                    }
                    if receipt == "delivered" {
                        self.retry_sources.remove(&inbox_id);
                        if self.pending_note_inbox_id == Some(inbox_id) {
                            self.compose_text.clear();
                            self.pending_note_inbox_id = None;
                        }
                    } else if receipt == "failed" && self.pending_note_inbox_id == Some(inbox_id) {
                        self.pending_note_inbox_id = None;
                    }
                    if let Some(item) = self.inbox_items.iter_mut().find(|i| i.id == inbox_id) {
                        item.receipt = receipt;
                        item.receipt_detail = detail;
                    }
                }
                AppEvent::TransferFinished { id, ok, detail } => {
                    self.in_flight_items
                        .retain(|_, item| item.transfer_id != id);
                    if let Some(active) = self.active_transfer.take()
                        && active.id == id
                        && ok
                        && active.label.starts_with("Copying ")
                    {
                        self.copied_to_pc_toast = Some((detail.clone(), Instant::now()));
                    }
                    if !ok && self.tab != NavTab::Workspace {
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
            self.send_share_item(ctx, Share::Clipboard { text }, None);
        }
    }

    fn open_clipboard_modal(&mut self) {
        self.error_banner.clear();
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(text) if !text.is_empty() => {
                if text.len() > nexrelay_protocol::CLIPBOARD_LIMIT {
                    self.error_banner = "Clipboard text exceeds 64 KiB limit.".into();
                } else {
                    self.clipboard_modal = Some(text);
                }
            }
            Ok(_) => self.error_banner = "Windows clipboard has no text to send.".into(),
            Err(err) => self.error_banner = format!("Could not read clipboard: {err}"),
        }
    }

    fn send_clipboard_text(&mut self, ctx: &egui::Context, text: String) {
        self.last_clipboard_seen = Some(text.clone());
        if self
            .send_share_item(ctx, Share::Clipboard { text }, None)
            .is_some()
        {
            self.clipboard_submitted_at = Some(Instant::now());
        }
    }

    fn send_share_item(
        &mut self,
        ctx: &egui::Context,
        item: Share,
        existing_inbox_id: Option<i64>,
    ) -> Option<i64> {
        self.error_banner.clear();
        let Some(peer) = self.peer.clone() else {
            self.error_banner = "Pair a device under Devices first.".into();
            return None;
        };
        if let Err(err) = item.validate() {
            self.error_banner = err.to_string();
            return None;
        }
        let pending_meta: Option<(String, &str, Option<i64>, RetryPayload)> = match &item {
            Share::Text { text } => Some((
                text.clone(),
                "text",
                Some(text.len() as i64),
                RetryPayload::Text { text: text.clone() },
            )),
            Share::Clipboard { text } => Some((
                text.clone(),
                "clipboard",
                Some(text.len() as i64),
                RetryPayload::Clipboard { text: text.clone() },
            )),
            Share::DownloadHandoff {
                url,
                filename,
                bytes_done,
                total_bytes,
                resumable,
            } => {
                let title = filename
                    .as_deref()
                    .map(|n| format!("Download: {n} ({url})"))
                    .unwrap_or_else(|| url.clone());
                Some((
                    title,
                    "download",
                    total_bytes.map(|v| v as i64),
                    RetryPayload::DownloadHandoff {
                        url: url.clone(),
                        filename: filename.clone(),
                        bytes_done: *bytes_done,
                        total_bytes: *total_bytes,
                        resumable: *resumable,
                    },
                ))
            }
            _ => None,
        };
        let inbox_id = if let Some((title, kind, size, retry_payload)) = pending_meta {
            let id = if let Some(eid) = existing_inbox_id {
                let _ = storage::update_inbox_receipt(&self.db, eid, "sending", None);
                Some(eid)
            } else {
                storage::insert_inbox_item(
                    &self.db, &title, &peer.name, None, kind, "sent", size, "sending",
                )
                .ok()
            };
            if let Some(id) = id {
                self.retry_sources.insert(id, retry_payload);
                if let Ok(items) = storage::list_inbox(&self.db) {
                    self.inbox_items = items;
                }
            }
            id
        } else {
            existing_inbox_id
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
        inbox_id
    }

    fn retry_failed_item(&mut self, ctx: &egui::Context, item: &InboxItem) {
        if let Some(payload) = self.retry_sources.get(&item.id).cloned() {
            match payload {
                RetryPayload::File { name, path, size } => {
                    self.resend_existing_file(ctx, item.id, name, path, size);
                }
                RetryPayload::Text { text } => {
                    self.send_share_item(ctx, Share::Text { text }, Some(item.id));
                }
                RetryPayload::Clipboard { text } => {
                    self.send_share_item(ctx, Share::Clipboard { text }, Some(item.id));
                }
                RetryPayload::DownloadHandoff {
                    url,
                    filename,
                    bytes_done,
                    total_bytes,
                    resumable,
                } => {
                    self.send_share_item(
                        ctx,
                        Share::DownloadHandoff {
                            url,
                            filename,
                            bytes_done,
                            total_bytes,
                            resumable,
                        },
                        Some(item.id),
                    );
                }
            }
            return;
        }
        if item.kind == "file" {
            if let Some(path) = &item.file
                && path.is_file()
            {
                let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                self.resend_existing_file(ctx, item.id, item.title.clone(), path.clone(), size);
            } else {
                self.error_banner = "Original local file is no longer available to retry.".into();
            }
        } else if item.kind == "clipboard" {
            self.send_share_item(
                ctx,
                Share::Clipboard {
                    text: item.title.clone(),
                },
                Some(item.id),
            );
        } else {
            self.send_share_item(
                ctx,
                Share::Text {
                    text: item.title.clone(),
                },
                Some(item.id),
            );
        }
    }

    fn resend_existing_file(
        &mut self,
        ctx: &egui::Context,
        inbox_id: i64,
        name: String,
        path: PathBuf,
        size: u64,
    ) {
        self.error_banner.clear();
        let Some(peer) = self.peer.clone() else {
            self.error_banner = "Pair a device under Devices first.".into();
            return;
        };
        let _ = storage::update_inbox_receipt(&self.db, inbox_id, "sending", None);
        self.retry_sources.insert(
            inbox_id,
            RetryPayload::File {
                name: name.clone(),
                path: path.clone(),
                size,
            },
        );
        if let Ok(items) = storage::list_inbox(&self.db) {
            self.inbox_items = items;
        }
        let label = format!("Sending {name}");
        let (id, cancel) = net::spawn_send_files(
            &self.runtime,
            peer,
            self.effective_hint_ip(),
            vec![(inbox_id, name, path)],
            self.root.clone(),
            self.events(ctx),
        );
        self.in_flight_items.insert(
            inbox_id,
            InFlightItem {
                transfer_id: id,
                transferred: 0,
                total: size,
                cancel: cancel.clone(),
            },
        );
        self.active_transfer = Some(ActiveTransfer {
            id,
            label,
            transferred: 0,
            total: size,
            cancel,
        });
    }

    fn queue_paths(&mut self, paths: &[PathBuf]) {
        for path in paths {
            if path.is_file() {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    self.staged_files
                        .push((name.to_string(), path.clone(), size));
                    self.attachment_removed_hint = false;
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
                        self.attachment_removed_hint = false;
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
        self.attachment_removed_hint = false;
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
                    self.retry_sources.insert(
                        inbox_id,
                        RetryPayload::File {
                            name: name.clone(),
                            path: path.clone(),
                            size,
                        },
                    );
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
                let thumb = img.thumbnail(112, 112).to_rgba8();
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

    fn open_preview_modal(&mut self, ctx: &egui::Context, item: &InboxItem, path: &Path) {
        let texture = std::fs::read(path)
            .ok()
            .and_then(|bytes| image::load_from_memory(&bytes).ok())
            .map(|img| {
                let preview = img.thumbnail(1024, 1024).to_rgba8();
                let size = [preview.width() as usize, preview.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, preview.as_raw());
                ctx.load_texture(
                    format!("preview-{}", item.id),
                    color,
                    egui::TextureOptions::LINEAR,
                )
            });
        self.preview_modal = Some(PreviewModal {
            title: item.title.clone(),
            path: path.to_path_buf(),
            size_bytes: item.size_bytes,
            arrived: item.arrived.clone(),
            texture,
        });
    }
}

impl eframe::App for NexRelayApp {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if !self.theme_applied {
            ctx.set_visuals(build_light_visuals());
            self.theme_applied = true;
        }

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
            self.tab = NavTab::Workspace;
        }

        self.render_sidebar(ctx);

        if self.tab == NavTab::Workspace {
            self.render_workspace_composer(ctx);
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG_WORKSPACE)
                    .inner_margin(Margin::ZERO),
            )
            .show(ctx, |ui| match self.tab {
                NavTab::Workspace => self.render_workspace_body(ui, ctx),
                NavTab::Files => self.render_files(ui, ctx),
                NavTab::Devices => self.render_devices(ui, ctx),
            });

        self.render_preview_modal(ctx);
        self.render_clipboard_modal(ctx);
    }
}

impl NexRelayApp {
    fn render_error_banner(&mut self, ui: &mut egui::Ui) {
        if self.error_banner.is_empty() {
            return;
        }
        let err = self.error_banner.clone();
        egui::Frame::new()
            .fill(RED_BG)
            .stroke(Stroke::new(1.0_f32, RED_ACCENT))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(err).size(12.5).color(RED_TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_button(ui, "Dismiss").clicked() {
                            self.error_banner.clear();
                        }
                    });
                });
            });
    }

    fn render_sidebar(&mut self, ctx: &egui::Context) {
        let badge = self.status_badge();
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(224.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_WORKSPACE)
                    .inner_margin(Margin::symmetric(12, 14)),
            )
            .show(ctx, |ui| {
                // Brand header: NR blue rounded badge (26x26 r=8) + NexRelay + Local Workspace
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(8), BLUE_ACCENT);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "NR",
                        egui::FontId::proportional(12.5),
                        Color32::WHITE,
                    );
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(
                            RichText::new("NexRelay")
                                .size(14.0)
                                .color(TEXT_PRIMARY)
                                .strong(),
                        );
                        ui.label(RichText::new("Local Workspace").size(11.0).color(TEXT_TAG));
                    });
                });

                ui.add_space(18.0);

                // 3 primary navigation items (r=12, active #EFF6FF + #BFDBFE + #2563EB)
                for nav in [NavTab::Workspace, NavTab::Files, NavTab::Devices] {
                    let selected = self.tab == nav;
                    let (fill, hover_fill, stroke, text_color) = if selected {
                        (
                            BLUE_SOFT_BG,
                            DROP_HOVER_BG,
                            Stroke::new(1.0_f32, BLUE_SOFT_BORDER),
                            BLUE_ACCENT,
                        )
                    } else {
                        (Color32::TRANSPARENT, BG_PILL, Stroke::NONE, TEXT_PRIMARY)
                    };
                    if button_with_colors(
                        ui,
                        true,
                        nav.label(),
                        13.0,
                        selected,
                        fill,
                        hover_fill,
                        stroke,
                        text_color,
                        12,
                        egui::vec2(ui.available_width(), 34.0),
                    )
                    .clicked()
                    {
                        self.tab = nav;
                        if nav == NavTab::Files && self.files_tab == FilesSubTab::SharedFromPeer {
                            self.maybe_fetch_phone_roots(ctx);
                        }
                    }
                    ui.add_space(4.0);
                }

                // Bottom paired-device card (Figma PairedPeerCard #FFFFFF, 1px #D8E0EA, r=12)
                let footer_h = if self.active_transfer.is_some() {
                    148.0
                } else {
                    60.0
                };
                let spacer = (ui.available_height() - footer_h).max(16.0);
                ui.add_space(spacer);

                if let Some(active) = &self.active_transfer {
                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .stroke(Stroke::new(1.0_f32, BLUE_SOFT_BORDER))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&active.label)
                                        .size(12.0)
                                        .color(TEXT_PRIMARY)
                                        .strong(),
                                )
                                .truncate(),
                            );
                            ui.add_space(4.0);
                            let frac = if active.total > 0 {
                                (active.transferred as f32 / active.total as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            ui.add(egui::ProgressBar::new(frac).show_percentage());
                            ui.add_space(4.0);
                            if secondary_button(ui, "Cancel").clicked() {
                                active.cancel.store(true, Ordering::Relaxed);
                            }
                        });
                    ui.add_space(8.0);
                }

                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_CARD))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 4.0, badge.dot);
                            let name = self
                                .peer
                                .as_ref()
                                .map(|p| p.name.as_str())
                                .unwrap_or("No device paired");
                            ui.add(
                                egui::Label::new(
                                    RichText::new(name).size(13.0).color(TEXT_PRIMARY).strong(),
                                )
                                .truncate(),
                            );
                        });
                        ui.add_space(2.0);
                        ui.label(RichText::new(&badge.sidebar_sub).size(11.0).color(TEXT_TAG));
                    });

                // 1px right divider line
                let panel_rect = ui.clip_rect();
                ui.painter().vline(
                    panel_rect.right(),
                    panel_rect.y_range(),
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                );
            });
    }

    fn today_local_date(&self) -> String {
        self.db
            .query_row("SELECT date('now', 'localtime')", [], |row| row.get(0))
            .unwrap_or_default()
    }

    fn render_workspace_body(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let peer_title = self.peer_label().to_string();
        let badge = self.status_badge();

        // White top header (63px, #FFFFFF, 1px #E2E8F0)
        egui::Frame::new()
            .fill(BG_SURFACE)
            .inner_margin(Margin::symmetric(20, 12))
            .show(ui, |ui| {
                ui.set_min_height(38.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(
                                RichText::new(&peer_title)
                                    .size(16.0)
                                    .color(TEXT_PRIMARY)
                                    .strong(),
                            );
                            pill_badge(
                                ui,
                                &badge.text,
                                badge.bg,
                                badge.border,
                                badge.text_color,
                                Some(badge.dot),
                            );
                        });
                        ui.label(RichText::new("Android Phone").size(11.0).color(TEXT_TAG));
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let filter_active = self.show_timeline_filters
                            || self.inbox_filter != InboxFilter::All
                            || self.direction_filter != DirectionFilter::All;
                        if filter_pill(ui, filter_active, "Filters").clicked() {
                            self.show_timeline_filters = !self.show_timeline_filters;
                        }
                        if !self.inbox_search.is_empty() && secondary_button(ui, "Clear").clicked()
                        {
                            self.inbox_search.clear();
                        }
                        let search_frame = egui::Frame::new()
                            .fill(BG_WORKSPACE)
                            .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(10, 6));
                        search_frame.show(ui, |ui| {
                            ui.add_sized(
                                [250.0, 20.0],
                                egui::TextEdit::singleline(&mut self.inbox_search)
                                    .frame(false)
                                    .hint_text("Search files, screenshots, notes, and links"),
                            );
                        });
                        if self.peer.is_none() && primary_button(ui, true, "Pair device").clicked()
                        {
                            self.tab = NavTab::Devices;
                            self.adding_device = true;
                            self.local_ifaces = net::local_interfaces();
                        }
                    });
                });
            });
        draw_bottom_border(ui);

        // Optional compact category & direction filter bar when opened or active
        if self.show_timeline_filters
            || self.inbox_filter != InboxFilter::All
            || self.direction_filter != DirectionFilter::All
        {
            egui::Frame::new()
                .fill(BG_SURFACE)
                .inner_margin(Margin::symmetric(20, 7))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (f, label) in [
                            (InboxFilter::All, "All"),
                            (InboxFilter::Files, "Files"),
                            (InboxFilter::Screenshots, "Screenshots"),
                            (InboxFilter::Photos, "Photos"),
                            (InboxFilter::NotesAndLinks, "Notes & Links"),
                            (InboxFilter::Clipboard, "Clipboard"),
                        ] {
                            if filter_pill(ui, self.inbox_filter == f, label).clicked() {
                                self.inbox_filter = f;
                            }
                        }
                        ui.separator();
                        let to_label = format!("To {peer_title}");
                        let from_label = format!("From {peer_title}");
                        if filter_pill(ui, self.direction_filter == DirectionFilter::All, "Both")
                            .clicked()
                        {
                            self.direction_filter = DirectionFilter::All;
                        }
                        if filter_pill(
                            ui,
                            self.direction_filter == DirectionFilter::Received,
                            &from_label,
                        )
                        .clicked()
                        {
                            self.direction_filter = DirectionFilter::Received;
                        }
                        if filter_pill(
                            ui,
                            self.direction_filter == DirectionFilter::Sent,
                            &to_label,
                        )
                        .clicked()
                        {
                            self.direction_filter = DirectionFilter::Sent;
                        }
                    });
                });
            draw_bottom_border(ui);
        }

        if !self.error_banner.is_empty() {
            egui::Frame::new()
                .fill(BG_WORKSPACE)
                .inner_margin(Margin::symmetric(20, 8))
                .show(ui, |ui| {
                    self.render_error_banner(ui);
                });
        }

        let query = self.inbox_search.trim().to_ascii_lowercase();
        let filtered: Vec<InboxItem> = self
            .inbox_items
            .iter()
            .filter(|item| {
                if !query.is_empty()
                    && !item.title.to_ascii_lowercase().contains(&query)
                    && !item.sender.to_ascii_lowercase().contains(&query)
                    && !item
                        .category()
                        .label()
                        .to_ascii_lowercase()
                        .contains(&query)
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

        let today_date = self.today_local_date();
        let (today_items, earlier_items): (Vec<InboxItem>, Vec<InboxItem>) = filtered
            .into_iter()
            .partition(|item| !today_date.is_empty() && item.arrived.starts_with(&today_date));
        let has_earlier = !earlier_items.is_empty();

        // Main scrollable timeline area (#F8FAFC, 568px centered column)
        let scroll_h = (ui.available_height() - 28.0).max(120.0);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), scroll_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::Frame::new()
                    .fill(BG_WORKSPACE)
                    .inner_margin(Margin::symmetric(24, 16))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("timeline_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let col_w = ui.available_width().min(568.0);
                                let side_pad = ((ui.available_width() - col_w) * 0.5).max(0.0);
                                ui.horizontal(|ui| {
                                    if side_pad > 0.0 {
                                        ui.add_space(side_pad);
                                    }
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(col_w, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            if today_items.is_empty() && earlier_items.is_empty() {
                                                egui::Frame::new()
                                                    .fill(BG_SURFACE)
                                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                                    .corner_radius(CornerRadius::same(16))
                                                    .inner_margin(Margin::same(16))
                                                    .show(ui, |ui| {
                                                        ui.set_width(ui.available_width());
                                                        let msg = if query.is_empty() {
                                                            "No items yet. Drop files below, write a note, or send from your phone."
                                                        } else {
                                                            "No items match your search."
                                                        };
                                                        ui.label(
                                                            RichText::new(msg)
                                                                .size(13.0)
                                                                .color(TEXT_MUTED),
                                                        );
                                                    });
                                                return;
                                            }

                                            if !today_items.is_empty() {
                                                pill_badge(
                                                    ui,
                                                    "Today",
                                                    BG_SURFACE,
                                                    BORDER_SUBTLE,
                                                    TEXT_SECONDARY,
                                                    None,
                                                );
                                                ui.add_space(12.0);
                                                for item in &today_items {
                                                    self.render_timeline_row(ui, ctx, item, false);
                                                }
                                            }

                                            if !earlier_items.is_empty() {
                                                if !today_items.is_empty() {
                                                    ui.add_space(4.0);
                                                }
                                                let earlier_hdr = ui.label(
                                                    RichText::new("Earlier in this workspace")
                                                        .size(12.0)
                                                        .color(TEXT_SECONDARY)
                                                        .strong(),
                                                );
                                                if self.scroll_to_earlier_requested {
                                                    earlier_hdr.scroll_to_me(Some(egui::Align::TOP));
                                                    self.scroll_to_earlier_requested = false;
                                                }
                                                ui.add_space(8.0);
                                                for item in &earlier_items {
                                                    self.render_timeline_row(ui, ctx, item, true);
                                                }
                                            } else {
                                                self.scroll_to_earlier_requested = false;
                                            }
                                        },
                                    );
                                });
                            });
                    });
            },
        );

        // Timeline scroll controls strip (26px, #F1F5F9, 1px #E2E8F0)
        egui::Frame::new()
            .fill(BG_PILL)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(Margin::symmetric(20, 4))
            .show(ui, |ui| {
                ui.set_min_height(18.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Scrollable timeline")
                            .size(11.0)
                            .color(TEXT_TAG),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if has_earlier {
                            let resp = ui.add(
                                egui::Button::new(
                                    RichText::new("Jump to older items v")
                                        .size(11.0)
                                        .color(BLUE_DARK)
                                        .strong(),
                                )
                                .frame(false),
                            );
                            if resp.hovered() {
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                self.scroll_to_earlier_requested = true;
                            }
                        } else {
                            ui.label(
                                RichText::new("All items in view")
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        }
                    });
                });
            });
    }

    fn render_timeline_row(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        item: &InboxItem,
        compact: bool,
    ) {
        let cat = item.category();
        let thumb = self.thumbnail_for(ctx, item);
        let peer_name = if item.sender.trim().is_empty() {
            self.peer_label().to_string()
        } else {
            item.sender.clone()
        };
        let is_sent = item.direction == "sent";
        let direction_label = if is_sent {
            format!("To {peer_name}")
        } else {
            format!("From {peer_name}")
        };
        let time_short = format_time_short(&item.arrived);

        if compact {
            egui::Frame::new()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{} · {direction_label}", cat.label()))
                                .size(10.5)
                                .color(TEXT_TAG),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(&item.arrived).size(10.5).color(TEXT_MUTED));
                        });
                    });
                    ui.add_space(3.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&item.title)
                                .size(13.0)
                                .color(TEXT_PRIMARY)
                                .strong(),
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0);
                    self.render_item_actions(ui, ctx, item, cat, false);
                });
            ui.add_space(10.0);
            return;
        }

        // Figma state cards: Waiting (#EFF6FF/#BFDBFE), Connection lost (#FFFBEB/#FCD34D + Retry), Delivered/Received (#FFFFFF)
        let (card_fill, card_border) = if item.is_sending() {
            (BLUE_SOFT_BG, BLUE_SOFT_BORDER)
        } else if item.is_failed() {
            (AMBER_BG, AMBER_BORDER)
        } else if is_sent {
            (BG_SURFACE, BORDER_STRONG)
        } else {
            (BG_SURFACE, BORDER_SUBTLE)
        };

        egui::Frame::new()
            .fill(card_fill)
            .stroke(Stroke::new(1.0_f32, card_border))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // Top header strip (status + direction + time)
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if is_sent {
                        pill_badge(
                            ui,
                            &direction_label,
                            BLUE_SOFT_BG,
                            BLUE_SOFT_BORDER,
                            BLUE_DARK,
                            None,
                        );
                    } else {
                        pill_badge(
                            ui,
                            &direction_label,
                            BG_PILL,
                            BORDER_SUBTLE,
                            TEXT_PRIMARY,
                            None,
                        );
                    }
                    pill_badge(
                        ui,
                        cat.label(),
                        BG_PILL,
                        BORDER_SUBTLE,
                        TEXT_SECONDARY,
                        None,
                    );
                    let status_label = item.delivery_status_label();
                    if item.is_sending() {
                        pill_badge(
                            ui,
                            status_label,
                            BG_SURFACE,
                            BLUE_SOFT_BORDER,
                            BLUE_DARK,
                            Some(BLUE_ACCENT),
                        );
                    } else if item.is_failed() {
                        pill_badge(
                            ui,
                            status_label,
                            BG_SURFACE,
                            AMBER_BORDER,
                            AMBER_TEXT,
                            Some(AMBER_ACCENT),
                        );
                    } else {
                        pill_badge(
                            ui,
                            status_label,
                            EMERALD_BG,
                            EMERALD_BORDER,
                            EMERALD_TEXT,
                            Some(EMERALD_ACCENT),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{time_short} · {}",
                                if is_sent { "Sent" } else { "Received" }
                            ))
                            .size(10.5)
                            .color(TEXT_TAG),
                        );
                    });
                });

                ui.add_space(10.0);

                // Content block: image preview container (#E5F0FC) OR type badge + title
                if let Some(tex) = thumb {
                    egui::Frame::new()
                        .fill(THUMB_BG)
                        .stroke(Stroke::new(1.0_f32, BORDER_CARD))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::same(6))
                        .show(ui, |ui| {
                            let img = egui::Image::new((tex.id(), egui::vec2(224.0, 92.0)))
                                .maintain_aspect_ratio(true)
                                .corner_radius(CornerRadius::same(8))
                                .sense(egui::Sense::click());
                            let resp = ui.add(img).on_hover_text("Click to preview");
                            if resp.hovered() {
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if resp.clicked()
                                && let Some(path) = item.file.as_deref()
                            {
                                self.open_preview_modal(ctx, item, path);
                            }
                        });
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&item.title)
                                .size(13.5)
                                .color(TEXT_PRIMARY)
                                .strong(),
                        )
                        .wrap(),
                    );
                    if let Some(b) = item.size_bytes {
                        ui.label(
                            RichText::new(format!(
                                "{} · {}",
                                item.arrived,
                                format_bytes(b.max(0) as u64)
                            ))
                            .size(11.5)
                            .color(TEXT_MUTED),
                        );
                    }
                } else {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let tag = file_type_tag(&item.title, &item.kind);
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(36.0, 34.0), egui::Sense::hover());
                        ui.painter().rect(
                            rect,
                            CornerRadius::same(8),
                            BG_PILL,
                            Stroke::new(1.0_f32, BORDER_STRONG),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            tag,
                            egui::FontId::proportional(10.0),
                            TEXT_SECONDARY,
                        );
                        ui.vertical(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&item.title)
                                        .size(13.5)
                                        .color(TEXT_PRIMARY)
                                        .strong(),
                                )
                                .wrap(),
                            );
                            let size_str = item
                                .size_bytes
                                .map(|b| format!(" · {}", format_bytes(b.max(0) as u64)))
                                .unwrap_or_default();
                            ui.label(
                                RichText::new(format!("{}{}", item.arrived, size_str))
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
                }

                // In-flight confirmation / progress or Connection lost + Retry banner
                if item.is_awaiting_confirmation() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "Keep this workspace open while {peer_name} confirms receipt."
                        ))
                        .size(12.0)
                        .color(BLUE_DARK),
                    );
                    if let Some(inflight) = self.in_flight_items.get(&item.id) {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            if secondary_button(ui, "Cancel").clicked() {
                                inflight.cancel.store(true, Ordering::Relaxed);
                            }
                        });
                    }
                } else if item.is_sending()
                    && let Some(inflight) = self.in_flight_items.get(&item.id)
                {
                    ui.add_space(8.0);
                    let frac = if inflight.total > 0 {
                        (inflight.transferred as f32 / inflight.total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    ui.horizontal(|ui| {
                        if inflight.total > 0 {
                            ui.add(
                                egui::ProgressBar::new(frac)
                                    .desired_width(200.0)
                                    .show_percentage(),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} / {}",
                                    format_bytes(inflight.transferred),
                                    format_bytes(inflight.total)
                                ))
                                .size(11.5)
                                .color(TEXT_MUTED),
                            );
                        } else {
                            ui.spinner();
                            ui.label(
                                RichText::new(format!("Waiting for {peer_name} confirmation…"))
                                    .size(11.5)
                                    .color(BLUE_DARK),
                            );
                        }
                        if secondary_button(ui, "Cancel").clicked() {
                            inflight.cancel.store(true, Ordering::Relaxed);
                        }
                    });
                } else if item.is_failed() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let msg = if is_sent && !self.compose_text.trim().is_empty() {
                            "Your note draft is kept below. Retry when the device reconnects."
                        } else {
                            item.receipt_detail
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("Retry when the device reconnects.")
                        };
                        ui.add(
                            egui::Label::new(RichText::new(msg).size(12.0).color(AMBER_TEXT))
                                .wrap(),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if is_sent && primary_button(ui, true, "Retry").clicked() {
                                self.retry_failed_item(ctx, item);
                            }
                        });
                    });
                }

                ui.add_space(8.0);
                self.render_item_actions(ui, ctx, item, cat, true);
            });
        ui.add_space(12.0);
    }

    fn render_item_actions(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        item: &InboxItem,
        cat: ItemCategory,
        allow_view_primary: bool,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(path) = &item.file {
                if path.exists() {
                    let is_img = matches!(cat, ItemCategory::Screenshot | ItemCategory::Photo);
                    if allow_view_primary && is_img && primary_button(ui, true, "View").clicked() {
                        self.open_preview_modal(ctx, item, path);
                    }
                    let open_clicked = if allow_view_primary && !is_img {
                        primary_button(ui, true, "Open").clicked()
                    } else {
                        secondary_button(ui, "Open").clicked()
                    };
                    if open_clicked && let Err(e) = storage::open_local_file(path) {
                        self.error_banner = e.to_string();
                    }
                    if secondary_button(ui, "Show in folder").clicked()
                        && let Err(e) = storage::reveal_local_file(path)
                    {
                        self.error_banner = e.to_string();
                    }
                } else if !item.is_failed() {
                    ui.label(
                        RichText::new("File moved or removed from local storage.")
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                }
            } else {
                if cat == ItemCategory::Link
                    && let Some(url) = item.link_url()
                    && soft_blue_button(ui, "Open link").clicked()
                    && let Err(e) = storage::open_validated_url(url)
                {
                    self.error_banner = e.to_string();
                }
                let copy_target = CopyFeedbackTarget::Timeline(item.id);
                if secondary_button(ui, "Copy").clicked() {
                    let text = item
                        .link_url()
                        .map(str::to_string)
                        .unwrap_or_else(|| item.title.clone());
                    self.copy_text_with_feedback(ctx, text, copy_target.clone());
                }
                if self.is_copied_recently(&copy_target) {
                    ui.label(
                        RichText::new("Copied")
                            .size(12.0)
                            .color(EMERALD_TEXT)
                            .strong(),
                    );
                }
            }
        });
    }

    fn render_workspace_composer(&mut self, ctx: &egui::Context) {
        let os_hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let border_color = if os_hovering {
            BLUE_ACCENT
        } else {
            BORDER_CARD
        };

        egui::TopBottomPanel::bottom("workspace_composer")
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, border_color))
                    .inner_margin(Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                let col_w = ui.available_width().min(568.0);
                let side_pad = ((ui.available_width() - col_w) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    if side_pad > 0.0 {
                        ui.add_space(side_pad);
                    }
                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            // Staged attachment card (Figma 4:442: #EFF6FF, 1px #BFDBFE, r=12)
                            if !self.staged_files.is_empty() {
                                let total_size: u64 =
                                    self.staged_files.iter().map(|(_, _, s)| *s).sum();
                                egui::Frame::new()
                                    .fill(BLUE_SOFT_BG)
                                    .stroke(Stroke::new(1.0_f32, BLUE_SOFT_BORDER))
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::symmetric(12, 8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        if self.staged_files.len() == 1 {
                                            let name = self.staged_files[0].0.clone();
                                            let size = self.staged_files[0].2;
                                            let tag = file_type_tag(&name, "file");
                                            let mut remove_clicked = false;
                                            ui.horizontal(|ui| {
                                                let (rect, _) = ui.allocate_exact_size(
                                                    egui::vec2(38.0, 34.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().rect(
                                                    rect,
                                                    CornerRadius::same(8),
                                                    BG_SURFACE,
                                                    Stroke::new(1.0_f32, BLUE_SOFT_BORDER),
                                                    egui::StrokeKind::Inside,
                                                );
                                                ui.painter().text(
                                                    rect.center(),
                                                    egui::Align2::CENTER_CENTER,
                                                    tag,
                                                    egui::FontId::proportional(10.0),
                                                    BLUE_DARK,
                                                );
                                                ui.vertical(|ui| {
                                                    ui.label(
                                                        RichText::new(name)
                                                            .size(12.5)
                                                            .color(TEXT_PRIMARY)
                                                            .strong(),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "Staged · {}",
                                                            format_bytes(size)
                                                        ))
                                                        .size(11.0)
                                                        .color(BLUE_DARK),
                                                    );
                                                });
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if primary_button(ui, true, "Send")
                                                            .clicked()
                                                        {
                                                            self.send_staged_files(ctx);
                                                        }
                                                        if secondary_button(ui, "Remove").clicked()
                                                        {
                                                            remove_clicked = true;
                                                        }
                                                    },
                                                );
                                            });
                                            if remove_clicked {
                                                self.staged_files.clear();
                                                if !self.compose_text.trim().is_empty() {
                                                    self.attachment_removed_hint = true;
                                                }
                                            }
                                        } else {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Staged: {} files ({})",
                                                        self.staged_files.len(),
                                                        format_bytes(total_size)
                                                    ))
                                                    .size(12.5)
                                                    .color(BLUE_DARK)
                                                    .strong(),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if primary_button(ui, true, "Send")
                                                            .clicked()
                                                        {
                                                            self.send_staged_files(ctx);
                                                        }
                                                        if secondary_button(ui, "Clear").clicked() {
                                                            self.staged_files.clear();
                                                            if !self.compose_text.trim().is_empty()
                                                            {
                                                                self.attachment_removed_hint = true;
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(4.0);
                                            let mut remove_idx = None;
                                            egui::ScrollArea::vertical()
                                                .id_salt("staged_files")
                                                .max_height(72.0)
                                                .show(ui, |ui| {
                                                    for (idx, (name, _, size)) in
                                                        self.staged_files.iter().enumerate()
                                                    {
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{name} ({})",
                                                                    format_bytes(*size)
                                                                ))
                                                                .size(11.5)
                                                                .color(TEXT_PRIMARY),
                                                            );
                                                            if secondary_button(ui, "Remove")
                                                                .clicked()
                                                            {
                                                                remove_idx = Some(idx);
                                                            }
                                                        });
                                                    }
                                                });
                                            if let Some(idx) = remove_idx {
                                                self.staged_files.remove(idx);
                                                if self.staged_files.is_empty()
                                                    && !self.compose_text.trim().is_empty()
                                                {
                                                    self.attachment_removed_hint = true;
                                                }
                                            }
                                        }
                                    });
                                ui.add_space(8.0);
                            }

                            // Draft / feedback banner (4:575 / 4:577 / Clipboard submitted)
                            if self.pending_note_inbox_id.is_some() {
                                ui.label(
                                    RichText::new("Draft kept until receiver confirmation")
                                        .size(11.5)
                                        .color(BLUE_DARK)
                                        .strong(),
                                );
                                ui.add_space(4.0);
                            } else if self.attachment_removed_hint
                                && !self.compose_text.trim().is_empty()
                            {
                                ui.label(
                                    RichText::new("Attachment removed · Your note is still here")
                                        .size(11.5)
                                        .color(TEXT_SECONDARY),
                                );
                                ui.add_space(4.0);
                            } else if self
                                .clipboard_submitted_at
                                .is_some_and(|t| t.elapsed() < Duration::from_secs(4))
                            {
                                pill_badge(
                                    ui,
                                    "Clipboard submitted",
                                    EMERALD_BG,
                                    EMERALD_BORDER,
                                    EMERALD_TEXT,
                                    Some(EMERALD_ACCENT),
                                );
                                ui.add_space(6.0);
                            }

                            // Figma Drop files here bar (33px tall, #EFF6FF -> #D9E8FF on hover, 1px #2563EB, r=8)
                            let (drop_rect, drop_resp) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 33.0),
                                egui::Sense::click(),
                            );
                            let drop_bg = if os_hovering || drop_resp.hovered() {
                                DROP_HOVER_BG
                            } else {
                                BLUE_SOFT_BG
                            };
                            if drop_resp.hovered() {
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            ui.painter().rect(
                                drop_rect,
                                CornerRadius::same(8),
                                drop_bg,
                                Stroke::new(1.0_f32, BLUE_ACCENT),
                                egui::StrokeKind::Inside,
                            );
                            ui.painter().text(
                                egui::pos2(drop_rect.left() + 12.0, drop_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                "Drop files here",
                                egui::FontId::proportional(12.0),
                                BLUE_DARK,
                            );
                            ui.painter().text(
                                egui::pos2(drop_rect.right() - 12.0, drop_rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                "Photos, documents, and other files",
                                egui::FontId::proportional(11.0),
                                TEXT_SECONDARY,
                            );
                            if drop_resp.clicked()
                                && let Some(files) = rfd::FileDialog::new().pick_files()
                            {
                                self.queue_paths(&files);
                            }

                            ui.add_space(8.0);

                            // Figma Note and Send row: Attach files | Folder | Send clipboard | Input (Ctrl+V) | Send ↵
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if button_with_colors(
                                    ui,
                                    true,
                                    "Attach files",
                                    12.0,
                                    false,
                                    BG_PILL,
                                    BORDER_SUBTLE,
                                    Stroke::NONE,
                                    TEXT_PRIMARY,
                                    6,
                                    egui::vec2(0.0, 34.0),
                                )
                                .clicked()
                                    && let Some(files) = rfd::FileDialog::new().pick_files()
                                {
                                    self.queue_paths(&files);
                                }
                                if button_with_colors(
                                    ui,
                                    true,
                                    "Folder…",
                                    12.0,
                                    false,
                                    BG_PILL,
                                    BORDER_SUBTLE,
                                    Stroke::NONE,
                                    TEXT_PRIMARY,
                                    6,
                                    egui::vec2(0.0, 34.0),
                                )
                                .clicked()
                                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                                {
                                    self.queue_paths(&[folder]);
                                }
                                if soft_blue_button(ui, "Send clipboard").clicked() {
                                    self.open_clipboard_modal();
                                }

                                let input_w = (ui.available_width() - 80.0).max(140.0);
                                let input_frame = egui::Frame::new()
                                    .fill(BG_WORKSPACE)
                                    .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::symmetric(10, 7));
                                input_frame.show(ui, |ui| {
                                    ui.add_sized(
                                        [input_w - 22.0, 22.0],
                                        egui::TextEdit::multiline(&mut self.compose_text)
                                            .frame(false)
                                            .hint_text("Write a note or paste a link · Ctrl+V")
                                            .desired_rows(1),
                                    );
                                });
                                let has_text = !self.compose_text.trim().is_empty();
                                let has_files = !self.staged_files.is_empty();
                                let send_enabled = has_text || has_files;
                                let enter_submit = send_enabled
                                    && ctx.input(|i| {
                                        i.modifiers.ctrl && i.key_pressed(egui::Key::Enter)
                                    });
                                if primary_button(ui, send_enabled, "Send").clicked()
                                    || enter_submit
                                {
                                    if has_files {
                                        self.send_staged_files(ctx);
                                    }
                                    if has_text {
                                        let text = self.compose_text.trim().to_string();
                                        if !text.is_empty() {
                                            self.pending_note_inbox_id = self.send_share_item(
                                                ctx,
                                                Share::Text { text },
                                                None,
                                            );
                                        }
                                    }
                                }
                            });
                            if self.peer.is_none() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("Pair a device under Devices to send.")
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                            }
                        },
                    );
                });
            });
    }

    fn render_clipboard_modal(&mut self, ctx: &egui::Context) {
        let Some(preview_text) = self.clipboard_modal.clone() else {
            return;
        };
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut submit = false;
        let screen = ctx.viewport_rect();

        egui::Area::new(egui::Id::new("clipboard_backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter()
                    .rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(110));
                if resp.clicked() {
                    close = true;
                }
            });

        egui::Window::new("Send clipboard")
            .id(egui::Id::new("clipboard_review_window"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(
                    RichText::new("Send clipboard")
                        .size(16.0)
                        .color(TEXT_PRIMARY)
                        .strong(),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Review the current Windows clipboard text before sending to {}.",
                        self.peer_label()
                    ))
                    .size(12.0)
                    .color(TEXT_MUTED),
                );
                ui.add_space(10.0);
                egui::Frame::new()
                    .fill(BG_WORKSPACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical()
                            .id_salt("clip_modal_scroll")
                            .max_height(160.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&preview_text).size(12.5).color(TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                            });
                    });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, true, "Send clipboard").clicked() {
                            submit = true;
                        }
                        if secondary_button(ui, "Cancel").clicked() {
                            close = true;
                        }
                    });
                });
            });

        if submit {
            self.clipboard_modal = None;
            self.send_clipboard_text(ctx, preview_text);
        } else if close {
            self.clipboard_modal = None;
        }
    }

    fn render_preview_modal(&mut self, ctx: &egui::Context) {
        let Some(modal) = &self.preview_modal else {
            return;
        };

        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let screen = ctx.viewport_rect();

        egui::Area::new(egui::Id::new("preview_backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter()
                    .rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(120));
                if resp.clicked() {
                    close = true;
                }
            });

        let title = modal.title.clone();
        let path = modal.path.clone();
        let size_str = modal
            .size_bytes
            .map(|b| format!(" · {}", format_bytes(b.max(0) as u64)))
            .unwrap_or_default();
        let meta = format!("{}{}", modal.arrived, size_str);
        let tex_info = modal.texture.as_ref().map(|t| (t.id(), t.size_vec2()));

        egui::Window::new("Image preview")
            .id(egui::Id::new("preview_window"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(16)),
            )
            .show(ctx, |ui| {
                let max_w = (screen.width() * 0.78).clamp(320.0, 760.0);
                let max_h = (screen.height() * 0.62).clamp(200.0, 520.0);
                ui.set_max_width(max_w);

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(&title)
                                .size(15.0)
                                .color(TEXT_PRIMARY)
                                .strong(),
                        );
                        ui.label(RichText::new(&meta).size(11.5).color(TEXT_MUTED));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_button(ui, "Close").clicked() {
                            close = true;
                        }
                    });
                });

                ui.add_space(10.0);

                if let Some((tex_id, orig)) = tex_info {
                    let scale = (max_w / orig.x.max(1.0))
                        .min(max_h / orig.y.max(1.0))
                        .min(1.0);
                    let display_size = orig * scale;
                    ui.centered_and_justified(|ui| {
                        ui.add(
                            egui::Image::new((tex_id, display_size))
                                .corner_radius(CornerRadius::same(8)),
                        );
                    });
                } else {
                    ui.label(
                        RichText::new("Preview unavailable for this file.")
                            .size(13.0)
                            .color(TEXT_MUTED),
                    );
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if path.exists() {
                        if primary_button(ui, true, "Open in system app").clicked()
                            && let Err(e) = storage::open_local_file(&path)
                        {
                            self.error_banner = e.to_string();
                        }
                        if secondary_button(ui, "Show in folder").clicked()
                            && let Err(e) = storage::reveal_local_file(&path)
                        {
                            self.error_banner = e.to_string();
                        }
                    } else {
                        ui.label(
                            RichText::new("File moved or removed from local storage.")
                                .size(12.0)
                                .color(TEXT_MUTED),
                        );
                    }
                });
            });

        if close {
            self.preview_modal = None;
        }
    }

    fn render_files(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let peer_name = self.peer_label().to_string();
        let badge = self.status_badge();
        let is_online = self.peer.is_some()
            && self
                .last_seen
                .is_some_and(|s| s.elapsed() < Duration::from_secs(45));

        // Top white header (61px) with centered Figma sub-tabs + right Connected badge
        egui::Frame::new()
            .fill(BG_SURFACE)
            .inner_margin(Margin::symmetric(20, 12))
            .show(ui, |ui| {
                ui.set_min_height(37.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Files")
                            .size(17.0)
                            .color(TEXT_PRIMARY)
                            .strong(),
                    );
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (sub, label) in [
                            (FilesSubTab::SharedFromPeer, "Shared"),
                            (FilesSubTab::FolderSync, "Folder sync"),
                            (FilesSubTab::Downloads, "Downloads"),
                        ] {
                            let active = self.files_tab == sub;
                            let (fill, hover_fill, stroke, color) = if active {
                                (
                                    BLUE_SOFT_BG,
                                    DROP_HOVER_BG,
                                    Stroke::new(1.0_f32, BLUE_SOFT_BORDER),
                                    BLUE_ACCENT,
                                )
                            } else {
                                (BG_PILL, BORDER_SUBTLE, Stroke::NONE, TEXT_SECONDARY)
                            };
                            if button_with_colors(
                                ui,
                                true,
                                label,
                                12.5,
                                active,
                                fill,
                                hover_fill,
                                stroke,
                                color,
                                10,
                                egui::vec2(0.0, 30.0),
                            )
                            .clicked()
                            {
                                self.files_tab = sub;
                                if sub == FilesSubTab::SharedFromPeer {
                                    self.maybe_fetch_phone_roots(ctx);
                                }
                            }
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let status_text = if self.peer.is_none() {
                            "Not paired".to_string()
                        } else if is_online {
                            format!("Connected to {peer_name}")
                        } else {
                            format!("{peer_name} · Offline")
                        };
                        pill_badge(
                            ui,
                            &status_text,
                            badge.bg,
                            badge.border,
                            badge.text_color,
                            Some(badge.dot),
                        );
                    });
                });
            });
        draw_bottom_border(ui);

        if let Some((detail, at)) = self.copied_to_pc_toast.clone()
            && at.elapsed() < Duration::from_secs(5)
        {
            egui::Frame::new()
                .fill(BG_WORKSPACE)
                .inner_margin(Margin::symmetric(20, 8))
                .show(ui, |ui| {
                    pill_badge(
                        ui,
                        &format!("Copied to PC · {detail}"),
                        EMERALD_BG,
                        EMERALD_BORDER,
                        EMERALD_TEXT,
                        Some(EMERALD_ACCENT),
                    );
                });
        }

        if !self.error_banner.is_empty() {
            egui::Frame::new()
                .fill(BG_WORKSPACE)
                .inner_margin(Margin::symmetric(18, 8))
                .show(ui, |ui| {
                    self.render_error_banner(ui);
                });
        }

        match self.files_tab {
            FilesSubTab::SharedFromPeer => self.render_shared_from_peer(ui, ctx),
            FilesSubTab::FolderSync => self.render_folder_sync(ui),
            FilesSubTab::Downloads => self.render_downloads(ui, ctx),
        }
    }

    fn render_shared_from_peer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.peer.is_none() {
            egui::Frame::new()
                .fill(BG_WORKSPACE)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("Pair your phone under Devices to browse folders you grant on Android.")
                                .size(13.5)
                                .color(TEXT_MUTED),
                        );
                    });
                });
            return;
        }

        let peer_name = self.peer_label().to_string();
        let avail_h = ui.available_height();
        let avail_w = ui.available_width();
        let left_w = 240.0_f32.min((avail_w * 0.38).max(180.0));
        let right_w = (avail_w - left_w).max(200.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;

            // Left column (~240px, #F8FAFC)
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, avail_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(BG_WORKSPACE)
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_min_height(avail_h - 28.0);
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("Folders on {peer_name}"))
                                            .size(13.0)
                                            .color(TEXT_PRIMARY)
                                            .strong(),
                                    )
                                    .truncate(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if secondary_button(ui, "Refresh").clicked()
                                            && let Some(peer) = self.peer.clone()
                                        {
                                            self.phone_browse_loading = true;
                                            self.phone_browse_error.clear();
                                            net::spawn_list_roots(
                                                &self.runtime,
                                                peer,
                                                self.effective_hint_ip(),
                                                self.events(ctx),
                                            );
                                        }
                                    },
                                );
                            });
                            ui.add_space(10.0);

                            egui::ScrollArea::vertical()
                                .id_salt("phone_roots_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    if self.phone_roots.is_empty() {
                                        ui.label(
                                            RichText::new("No granted folders visible yet. On Android, open Files & Sync → Phone files and tap Grant folder access, then click Refresh.")
                                                .size(12.0)
                                                .color(TEXT_MUTED),
                                        );
                                        return;
                                    }
                                    for root in self.phone_roots.clone() {
                                        let selected = self
                                            .phone_current_root
                                            .as_ref()
                                            .is_some_and(|r| r.id == root.id);
                                        let (fill, stroke, color) = if selected {
                                            (
                                                BLUE_SOFT_BG,
                                                Stroke::new(1.0_f32, BLUE_SOFT_BORDER),
                                                BLUE_ACCENT,
                                            )
                                        } else {
                                            (BG_SURFACE, Stroke::new(1.0_f32, BORDER_SUBTLE), TEXT_PRIMARY)
                                        };
                                        let text = if selected {
                                            RichText::new(&root.name)
                                                .size(13.0)
                                                .color(color)
                                                .strong()
                                        } else {
                                            RichText::new(&root.name).size(13.0).color(color)
                                        };
                                        let btn = egui::Button::new(text)
                                            .min_size(egui::vec2(ui.available_width(), 34.0))
                                            .fill(fill)
                                            .stroke(stroke)
                                            .corner_radius(CornerRadius::same(8));
                                        if ui.add(btn).clicked()
                                            && let Some(peer) = self.peer.clone()
                                        {
                                            self.phone_current_root = Some(root.clone());
                                            self.phone_breadcrumbs.clear();
                                            self.phone_browse_loading = true;
                                            self.phone_browse_error.clear();
                                            net::spawn_list_folder(
                                                &self.runtime,
                                                peer,
                                                self.effective_hint_ip(),
                                                root.id.clone(),
                                                None,
                                                self.events(ctx),
                                            );
                                        }
                                        ui.add_space(4.0);
                                    }
                                });
                        });
                    let r = ui.min_rect();
                    ui.painter().vline(
                        r.right(),
                        r.y_range(),
                        Stroke::new(1.0_f32, BORDER_SUBTLE),
                    );
                },
            );

            // Right column (#FFFFFF)
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, avail_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.set_min_size(egui::vec2(right_w - 32.0, avail_h - 32.0));

                            if !self.phone_browse_error.is_empty() {
                                egui::Frame::new()
                                    .fill(RED_BG)
                                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(254, 202, 202)))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(10, 7))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            RichText::new(&self.phone_browse_error)
                                                .size(12.5)
                                                .color(RED_TEXT),
                                        );
                                    });
                                ui.add_space(8.0);
                            }

                            if let Some(root) = self.phone_current_root.clone() {
                                // Breadcrumbs bar
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if secondary_button(ui, &root.name).clicked()
                                        && let Some(peer) = self.peer.clone()
                                    {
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
                                    for (idx, (fid, fname)) in
                                        self.phone_breadcrumbs.clone().into_iter().enumerate()
                                    {
                                        ui.label(RichText::new(">").color(TEXT_MUTED));
                                        if secondary_button(ui, &fname).clicked()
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
                                    if self.phone_browse_loading {
                                        ui.spinner();
                                        ui.label(
                                            RichText::new("Contacting phone…")
                                                .size(12.0)
                                                .color(TEXT_MUTED),
                                        );
                                    }
                                });

                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(6.0);

                                if let Some(listing) = self.phone_listing.clone() {
                                    egui::ScrollArea::vertical()
                                        .id_salt("phone_listing_scroll")
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            if listing.entries.is_empty() {
                                                ui.label(
                                                    RichText::new("This folder is empty.")
                                                        .size(13.0)
                                                        .color(TEXT_MUTED),
                                                );
                                                return;
                                            }
                                            for entry in listing.entries {
                                                egui::Frame::new()
                                                    .fill(BG_WORKSPACE)
                                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                                    .corner_radius(CornerRadius::same(8))
                                                    .inner_margin(Margin::symmetric(12, 8))
                                                    .show(ui, |ui| {
                                                        ui.set_width(ui.available_width());
                                                        ui.horizontal(|ui| {
                                                            if entry.is_dir {
                                                                pill_badge(
                                                                    ui,
                                                                    "Folder",
                                                                    BLUE_SOFT_BG,
                                                                    BLUE_SOFT_BORDER,
                                                                    BLUE_DARK,
                                                                    None,
                                                                );
                                                            } else {
                                                                pill_badge(
                                                                    ui,
                                                                    "File",
                                                                    BG_PILL,
                                                                    BORDER_SUBTLE,
                                                                    TEXT_MUTED,
                                                                    None,
                                                                );
                                                            }
                                                            ui.label(
                                                                RichText::new(&entry.name)
                                                                    .size(13.0)
                                                                    .color(TEXT_PRIMARY)
                                                                    .strong(),
                                                            );
                                                            if !entry.is_dir {
                                                                ui.label(
                                                                    RichText::new(format_bytes(
                                                                        entry.size,
                                                                    ))
                                                                    .size(12.0)
                                                                    .color(TEXT_MUTED),
                                                                );
                                                            }
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if entry.is_dir {
                                                                        if secondary_button(
                                                                            ui, "Open",
                                                                        )
                                                                        .clicked()
                                                                            && let Some(peer) =
                                                                                self.peer.clone()
                                                                        {
                                                                            self.phone_breadcrumbs
                                                                                .push((
                                                                                    entry
                                                                                        .id
                                                                                        .clone(),
                                                                                    entry
                                                                                        .name
                                                                                        .clone(),
                                                                                ));
                                                                            self.phone_browse_loading =
                                                                                true;
                                                                            net::spawn_list_folder(
                                                                                &self.runtime,
                                                                                peer,
                                                                                self.effective_hint_ip(),
                                                                                root.id.clone(),
                                                                                Some(
                                                                                    entry
                                                                                        .id
                                                                                        .clone(),
                                                                                ),
                                                                                self.events(ctx),
                                                                            );
                                                                        }
                                                                    } else {
                                                                        if secondary_button(
                                                                            ui,
                                                                            "Save to folder…",
                                                                        )
                                                                        .clicked()
                                                                            && let Some(folder) =
                                                                                rfd::FileDialog::new()
                                                                                    .pick_folder()
                                                                            && let Some(peer) =
                                                                                self.peer.clone()
                                                                        {
                                                                            let (id, cancel) =
                                                                                net::spawn_pull_file(
                                                                                    &self.runtime,
                                                                                    peer,
                                                                                    self.effective_hint_ip(),
                                                                                    root.id.clone(),
                                                                                    entry
                                                                                        .id
                                                                                        .clone(),
                                                                                    entry
                                                                                        .name
                                                                                        .clone(),
                                                                                    Some(folder),
                                                                                    self.root
                                                                                        .clone(),
                                                                                    self.events(
                                                                                        ctx,
                                                                                    ),
                                                                                );
                                                                            self.active_transfer =
                                                                                Some(ActiveTransfer {
                                                                                    id,
                                                                                    label: format!(
                                                                                        "Copying {}",
                                                                                        entry.name
                                                                                    ),
                                                                                    transferred: 0,
                                                                                    total: entry
                                                                                        .size,
                                                                                    cancel,
                                                                                });
                                                                        }
                                                                        if soft_blue_button(
                                                                            ui,
                                                                            "Copy to PC",
                                                                        )
                                                                        .clicked()
                                                                            && let Some(peer) =
                                                                                self.peer.clone()
                                                                        {
                                                                            let (id, cancel) =
                                                                                net::spawn_pull_file(
                                                                                    &self.runtime,
                                                                                    peer,
                                                                                    self.effective_hint_ip(),
                                                                                    root.id.clone(),
                                                                                    entry
                                                                                        .id
                                                                                        .clone(),
                                                                                    entry
                                                                                        .name
                                                                                        .clone(),
                                                                                    None,
                                                                                    self.root
                                                                                        .clone(),
                                                                                    self.events(
                                                                                        ctx,
                                                                                    ),
                                                                                );
                                                                            self.active_transfer =
                                                                                Some(ActiveTransfer {
                                                                                    id,
                                                                                    label: format!(
                                                                                        "Copying {}",
                                                                                        entry.name
                                                                                    ),
                                                                                    transferred: 0,
                                                                                    total: entry
                                                                                        .size,
                                                                                    cancel,
                                                                                });
                                                                        }
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    });
                                                ui.add_space(6.0);
                                            }
                                        });
                                }
                            } else {
                                ui.horizontal(|ui| {
                                    if self.phone_browse_loading {
                                        ui.spinner();
                                        ui.label(
                                            RichText::new("Loading granted folders…")
                                                .size(13.0)
                                                .color(TEXT_MUTED),
                                        );
                                    } else {
                                        ui.label(
                                            RichText::new("Select a folder on the left to browse files shared from your phone.")
                                                .size(13.0)
                                                .color(TEXT_MUTED),
                                        );
                                    }
                                });
                            }
                        });
                },
            );
        });
    }

    fn render_folder_sync(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(BG_WORKSPACE)
            .inner_margin(Margin::same(20))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("folder_sync_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("FOLDER SYNC")
                                .size(10.5)
                                .color(TEXT_TAG)
                                .strong(),
                        );
                        ui.label(
                            RichText::new("Folder pair")
                                .size(17.0)
                                .color(TEXT_PRIMARY)
                                .strong(),
                        );
                        ui.add_space(10.0);
                        egui::Frame::new()
                            .fill(BLUE_SOFT_BG)
                            .stroke(Stroke::new(1.0_f32, BLUE_SOFT_BORDER))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new("Pair saved · Automatic sync coming")
                                        .size(13.5)
                                        .color(BLUE_DARK)
                                        .strong(),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new("Choose your local PC folder, phone folder, sync direction, and conflict rules now. Automatic background syncing will be enabled in an upcoming update.")
                                        .size(12.0)
                                        .color(TEXT_PRIMARY),
                                );
                            });

                        ui.add_space(12.0);
                        card_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Pair a PC folder with a phone folder")
                                    .size(14.5)
                                    .color(TEXT_PRIMARY)
                                    .strong(),
                            );
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("PC folder:").size(12.5).color(TEXT_MUTED));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.sync_pc_folder_input)
                                        .hint_text("Choose a local PC folder…")
                                        .desired_width(280.0),
                                );
                                if secondary_button(ui, "Choose…").clicked()
                                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                                {
                                    self.sync_pc_folder_input =
                                        folder.to_string_lossy().into_owned();
                                }
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Phone folder:").size(12.5).color(TEXT_MUTED),
                                );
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
                                        egui::TextEdit::singleline(
                                            &mut self.sync_phone_manual_name,
                                        )
                                        .hint_text("e.g. Pictures/Screenshots")
                                        .desired_width(220.0),
                                    );
                                }
                            });
                            ui.add_space(6.0);
                            let dirs = ["PC -> Phone", "Phone -> PC", "Two-way"];
                            let policies = ["Keep newer", "Keep PC", "Keep phone", "Keep both"];
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Direction:").size(12.5).color(TEXT_MUTED));
                                egui::ComboBox::from_id_salt("sync_dir")
                                    .selected_text(dirs[self.sync_direction_idx])
                                    .show_ui(ui, |ui| {
                                        for (i, d) in dirs.iter().enumerate() {
                                            ui.selectable_value(
                                                &mut self.sync_direction_idx,
                                                i,
                                                *d,
                                            );
                                        }
                                    });
                                ui.label(RichText::new("Conflicts:").size(12.5).color(TEXT_MUTED));
                                egui::ComboBox::from_id_salt("sync_conflict")
                                    .selected_text(policies[self.sync_conflict_idx])
                                    .show_ui(ui, |ui| {
                                        for (i, p) in policies.iter().enumerate() {
                                            ui.selectable_value(
                                                &mut self.sync_conflict_idx,
                                                i,
                                                *p,
                                            );
                                        }
                                    });
                            });
                            ui.add_space(10.0);
                            if primary_button(ui, true, "Save sync pair").clicked() {
                                let pc_path = self.sync_pc_folder_input.trim().to_string();
                                let (rid, rname) = if let Some(r) =
                                    self.phone_roots.get(self.sync_phone_folder_idx)
                                {
                                    (r.id.clone(), r.name.clone())
                                } else {
                                    let manual = self.sync_phone_manual_name.trim().to_string();
                                    (manual.clone(), manual)
                                };
                                if pc_path.is_empty() || rname.is_empty() {
                                    self.error_banner =
                                        "Choose both a PC folder and a phone folder.".into();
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
                                    self.sync_pairs =
                                        storage::list_sync_pairs(&self.db).unwrap_or_default();
                                    self.sync_pc_folder_input.clear();
                                    self.sync_phone_manual_name.clear();
                                }
                            }
                        });

                        ui.add_space(12.0);
                        if self.sync_pairs.is_empty() {
                            card_frame().show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new("No folder sync pairs configured.")
                                        .size(13.0)
                                        .color(TEXT_MUTED),
                                );
                            });
                            return;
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
                                                bytes +=
                                                    entry.metadata().map(|m| m.len()).unwrap_or(0);
                                            }
                                        }
                                    }
                                    SyncFolderStats { files, bytes }
                                })
                                .clone();

                            card_frame().show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{}  →  {}",
                                            pair.pc_folder, pair.phone_folder_name
                                        ))
                                        .size(13.5)
                                        .color(TEXT_PRIMARY)
                                        .strong(),
                                    );
                                    pill_badge(
                                        ui,
                                        &pair.direction,
                                        BLUE_SOFT_BG,
                                        BLUE_SOFT_BORDER,
                                        BLUE_DARK,
                                        None,
                                    );
                                    if pair.paused {
                                        pill_badge(
                                            ui,
                                            "Paused",
                                            AMBER_BG,
                                            Color32::from_rgb(253, 230, 138),
                                            AMBER_TEXT,
                                            None,
                                        );
                                    }
                                });
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "PC folder scan: {} files ({}) · Status: {} · Conflict rule: {}",
                                        stats.files,
                                        format_bytes(stats.bytes),
                                        if pair.paused {
                                            "Paused"
                                        } else {
                                            "Automatic sync is coming"
                                        },
                                        pair.conflict_policy
                                    ))
                                    .size(12.0)
                                    .color(TEXT_MUTED),
                                );
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    let toggle_label = if pair.paused {
                                        "Resume"
                                    } else {
                                        "Pause syncing"
                                    };
                                    if secondary_button(ui, toggle_label).clicked() {
                                        let _ = storage::set_sync_pair_paused(
                                            &self.db,
                                            pair.id,
                                            !pair.paused,
                                        );
                                        self.sync_pairs =
                                            storage::list_sync_pairs(&self.db).unwrap_or_default();
                                    }
                                    if secondary_button(ui, "Remove").clicked() {
                                        let _ = storage::delete_sync_pair(&self.db, pair.id);
                                        self.sync_pairs =
                                            storage::list_sync_pairs(&self.db).unwrap_or_default();
                                    }
                                });
                            });
                            ui.add_space(8.0);
                        }
                    });
            });
    }

    fn render_downloads(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::Frame::new()
            .fill(BG_WORKSPACE)
            .inner_margin(Margin::same(20))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("downloads_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("DOWNLOADS")
                                .size(10.5)
                                .color(TEXT_TAG)
                                .strong(),
                        );
                        ui.label(
                            RichText::new("Send a download link")
                                .size(17.0)
                                .color(TEXT_PRIMARY)
                                .strong(),
                        );
                        ui.add_space(10.0);
                        card_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Link handoff")
                                    .size(14.5)
                                    .color(TEXT_PRIMARY)
                                    .strong(),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new("Send a download link to your phone or open links received from your phone in your browser. No file bytes are downloaded automatically.")
                                    .size(12.0)
                                    .color(TEXT_MUTED),
                            );
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("URL:").size(12.5).color(TEXT_MUTED));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.dl_url_input)
                                        .hint_text("https://example.com/archive.zip")
                                        .desired_width(360.0),
                                );
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Filename:").size(12.5).color(TEXT_MUTED));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.dl_filename_input)
                                        .hint_text("Optional display filename")
                                        .desired_width(260.0),
                                );
                            });
                            ui.add_space(10.0);
                            let can_send = !self.dl_url_input.trim().is_empty();
                            if primary_button(ui, can_send, "Send download link").clicked() {
                                let url = self.dl_url_input.trim().to_string();
                                let filename = {
                                    let f = self.dl_filename_input.trim();
                                    (!f.is_empty()).then(|| f.to_string())
                                };
                                if self
                                    .send_share_item(
                                        ctx,
                                        Share::DownloadHandoff {
                                            url,
                                            filename,
                                            bytes_done: 0,
                                            total_bytes: None,
                                            resumable: false,
                                        },
                                        None,
                                    )
                                    .is_some()
                                {
                                    self.dl_url_input.clear();
                                    self.dl_filename_input.clear();
                                }
                            }
                        });

                        ui.add_space(12.0);
                        let peer_name = self.peer_label().to_string();
                        let handoffs = self.download_handoffs.clone();
                        if handoffs.is_empty() {
                            card_frame().show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new("No download links shared yet.")
                                        .size(13.0)
                                        .color(TEXT_MUTED),
                                );
                            });
                            return;
                        }
                        for (idx, dl) in handoffs.iter().enumerate() {
                            card_frame().show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let title = dl.filename.as_deref().unwrap_or(&dl.url);
                                ui.label(
                                    RichText::new(title)
                                        .size(13.5)
                                        .color(TEXT_PRIMARY)
                                        .strong(),
                                );
                                ui.label(RichText::new(&dl.url).size(12.0).color(BLUE_DARK));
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
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(format!(
                                        "{dir_label}{total_str} · {}",
                                        dl.created_at
                                    ))
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                                );
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    if soft_blue_button(ui, "Open in browser").clicked()
                                        && let Err(e) = storage::open_validated_url(&dl.url)
                                    {
                                        self.error_banner = e.to_string();
                                    }
                                    let target = CopyFeedbackTarget::Download(idx);
                                    if secondary_button(ui, "Copy URL").clicked() {
                                        self.copy_text_with_feedback(
                                            ctx,
                                            dl.url.clone(),
                                            target.clone(),
                                        );
                                    }
                                    if self.is_copied_recently(&target) {
                                        ui.label(
                                            RichText::new("Copied")
                                                .size(12.0)
                                                .color(EMERALD_TEXT)
                                                .strong(),
                                        );
                                    }
                                });
                            });
                            ui.add_space(8.0);
                        }
                    });
            });
    }

    fn render_devices(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        header_bar_frame().show(ui, |ui| {
            ui.set_min_height(37.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Devices")
                        .size(17.0)
                        .color(TEXT_PRIMARY)
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.peer.is_none() {
                        let label = if self.adding_device {
                            "Close Add device"
                        } else {
                            "Add device"
                        };
                        if primary_button(ui, true, label).clicked() {
                            self.adding_device = !self.adding_device;
                            if !self.adding_device {
                                self.stop_pairing();
                            } else {
                                self.local_ifaces = net::local_interfaces();
                            }
                        }
                    }
                });
            });
        });
        draw_bottom_border(ui);

        egui::Frame::new()
            .fill(BG_WORKSPACE)
            .inner_margin(Margin::same(20))
            .show(ui, |ui| {
                if !self.error_banner.is_empty() {
                    self.render_error_banner(ui);
                    ui.add_space(10.0);
                }

                egui::ScrollArea::vertical()
                    .id_salt("devices_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let badge = self.status_badge();
                        let is_online = self.peer.is_some()
                            && self
                                .last_seen
                                .is_some_and(|s| s.elapsed() < Duration::from_secs(45));

                        if let Some(peer) = self.peer.clone() {
                            let (hero_bg, hero_border) = if is_online {
                                (HERO_BLUE_BG, HERO_BLUE_BORDER)
                            } else {
                                (AMBER_BG, AMBER_BORDER)
                            };
                            egui::Frame::new()
                                .fill(hero_bg)
                                .stroke(Stroke::new(1.0_f32, hero_border))
                                .corner_radius(CornerRadius::same(16))
                                .inner_margin(Margin::same(16))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label(
                                                    RichText::new(&peer.name)
                                                        .size(16.5)
                                                        .color(TEXT_PRIMARY)
                                                        .strong(),
                                                );
                                                pill_badge(
                                                    ui,
                                                    &badge.text,
                                                    badge.bg,
                                                    badge.border,
                                                    badge.text_color,
                                                    Some(badge.dot),
                                                );
                                            });
                                            ui.add_space(4.0);
                                            ui.label(
                                                RichText::new("Paired once · Auto-reconnects on Wi-Fi / Hotspot")
                                                    .size(12.0)
                                                    .color(TEXT_SECONDARY),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if secondary_button(ui, "Forget").clicked() {
                                                    let _ = storage::delete_credential("phone");
                                                    let _ =
                                                        storage::delete_credential("peer_hint_ip");
                                                    self.stop_listener();
                                                    self.peer = None;
                                                    self.peer_fingerprint.clear();
                                                    self.peer_hint_ip = None;
                                                    self.phone_roots.clear();
                                                    self.phone_listing = None;
                                                }
                                                if is_online {
                                                    if secondary_button(ui, "Check connection")
                                                        .clicked()
                                                    {
                                                        self.trigger_probe(ctx);
                                                    }
                                                } else if primary_button(ui, true, "Reconnect")
                                                    .clicked()
                                                {
                                                    self.error_banner.clear();
                                                    if self.listener_worker.is_none() {
                                                        self.ensure_listener(ctx);
                                                    }
                                                    self.trigger_probe(ctx);
                                                }
                                            },
                                        );
                                    });
                                });
                        } else {
                            card_frame().show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new("No device paired yet")
                                                .size(15.0)
                                                .color(TEXT_PRIMARY)
                                                .strong(),
                                        );
                                        ui.label(
                                            RichText::new("Pair your Android phone once via QR code to transfer files, notes, and clipboard locally.")
                                                .size(12.5)
                                                .color(TEXT_MUTED),
                                        );
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if !self.adding_device
                                                && primary_button(ui, true, "+ Add device")
                                                    .clicked()
                                            {
                                                self.adding_device = true;
                                                self.local_ifaces = net::local_interfaces();
                                            }
                                        },
                                    );
                                });
                            });

                            if self.adding_device {
                                ui.add_space(10.0);
                                self.render_pairing_panel(ui, ctx);
                            }
                        }

                        ui.add_space(12.0);

                        // Clipboard preference & Connection details card (Figma 36:2 / 36:104 / 36:155)
                        card_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Clipboard preference & Connection details")
                                    .size(14.5)
                                    .color(TEXT_PRIMARY)
                                    .strong(),
                            );
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let clip_label = if self.shared_clipboard {
                                    "Shared clipboard · On"
                                } else {
                                    "Shared clipboard · Off"
                                };
                                if clip_pill_button(ui, self.shared_clipboard, clip_label).clicked()
                                {
                                    self.shared_clipboard = !self.shared_clipboard;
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
                                let details_label = if self.devices_details_open {
                                    "Connection details ^"
                                } else {
                                    "Connection details v"
                                };
                                if clip_pill_button(ui, self.devices_details_open, details_label)
                                    .clicked()
                                {
                                    self.devices_details_open = !self.devices_details_open;
                                }
                                if soft_blue_button(ui, "Send clipboard").clicked() {
                                    self.open_clipboard_modal();
                                }
                            });
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Shared clipboard is opt-in and off by default. On Android 10+, background clipboard reads are restricted by the OS, so use the explicit Send clipboard action whenever needed.")
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );

                            if self.devices_details_open {
                                ui.add_space(10.0);
                                egui::Frame::new()
                                    .fill(BG_WORKSPACE)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        if let Some(ip) = self.reachable_ip.or(self.peer_hint_ip) {
                                            ui.label(
                                                RichText::new(format!("Local IP · {ip}:46272"))
                                                    .size(12.0)
                                                    .color(TEXT_PRIMARY),
                                            );
                                        } else {
                                            ui.label(
                                                RichText::new("Local IP · Discovering automatically")
                                                    .size(12.0)
                                                    .color(TEXT_MUTED),
                                            );
                                        }
                                        ui.label(
                                            RichText::new("Transport · QUIC / mutual TLS")
                                                .size(12.0)
                                                .color(TEXT_PRIMARY),
                                        );
                                        let rtt_str = self
                                            .reachable_rtt_ms
                                            .map(|ms| format!("{ms} ms"))
                                            .unwrap_or_else(|| "Not measured yet".to_string());
                                        ui.label(
                                            RichText::new(format!("Latency (RTT) · {rtt_str}"))
                                                .size(12.0)
                                                .color(TEXT_MUTED),
                                        );
                                        if !self.peer_fingerprint.is_empty() {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Key fingerprint · {}",
                                                    self.peer_fingerprint
                                                ))
                                                .size(12.0)
                                                .color(TEXT_MUTED),
                                            );
                                        }
                                        if !self.probe_error.is_empty() {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Last probe · {}",
                                                    self.probe_error
                                                ))
                                                .size(12.0)
                                                .color(AMBER_TEXT),
                                            );
                                        }

                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new("This PC's IPv4 addresses:")
                                                    .size(12.0)
                                                    .color(TEXT_PRIMARY)
                                                    .strong(),
                                            );
                                            if secondary_button(ui, "Refresh IPs").clicked() {
                                                self.local_ifaces = net::local_interfaces();
                                            }
                                        });
                                        for iface in &self.local_ifaces {
                                            let kind = if iface.likely_hotspot {
                                                "Hotspot"
                                            } else {
                                                "LAN/Wi-Fi"
                                            };
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} ({kind}): {}",
                                                    iface.name, iface.ip
                                                ))
                                                .size(12.0)
                                                .color(TEXT_MUTED),
                                            );
                                        }

                                        ui.add_space(8.0);
                                        ui.label(
                                            RichText::new("Hotspot / LAN IPv4 fallback")
                                                .size(12.0)
                                                .color(TEXT_PRIMARY)
                                                .strong(),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.manual_ip_input,
                                                )
                                                .hint_text("Auto (mDNS + last seen)")
                                                .desired_width(190.0),
                                            );
                                            if primary_button(ui, true, "Save & probe").clicked() {
                                                let trimmed =
                                                    self.manual_ip_input.trim().to_string();
                                                if trimmed.is_empty()
                                                    || trimmed.parse::<Ipv4Addr>().is_ok()
                                                {
                                                    let _ = storage::set_setting(
                                                        &self.db,
                                                        "manual_peer_ip",
                                                        &trimmed,
                                                    );
                                                    self.trigger_probe(ctx);
                                                } else {
                                                    self.error_banner =
                                                        "Enter a valid IPv4 address.".into();
                                                }
                                            }
                                        });
                                    });
                            }

                            ui.add_space(10.0);
                            if secondary_button(
                                ui,
                                &format!(
                                    "{} Clipboard history ({})",
                                    if self.devices_clipboard_history_open {
                                        "Hide"
                                    } else {
                                        "Show"
                                    },
                                    self.clipboard_entries.len()
                                ),
                            )
                            .clicked()
                            {
                                self.devices_clipboard_history_open =
                                    !self.devices_clipboard_history_open;
                            }

                            if self.devices_clipboard_history_open {
                                ui.add_space(6.0);
                                if self.clipboard_entries.is_empty() {
                                    ui.label(
                                        RichText::new("No clipboard items sent or received yet.")
                                            .size(12.0)
                                            .color(TEXT_MUTED),
                                    );
                                } else {
                                    egui::ScrollArea::vertical()
                                        .id_salt("clipboard_history_scroll")
                                        .max_height(220.0)
                                        .show(ui, |ui| {
                                            for (idx, entry) in self
                                                .clipboard_entries
                                                .clone()
                                                .into_iter()
                                                .enumerate()
                                            {
                                                let dir_label = if entry.direction == "sent" {
                                                    format!("To {}", entry.peer_name)
                                                } else {
                                                    format!("From {}", entry.peer_name)
                                                };
                                                egui::Frame::new()
                                                    .fill(BG_WORKSPACE)
                                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                                    .corner_radius(CornerRadius::same(8))
                                                    .inner_margin(Margin::same(10))
                                                    .show(ui, |ui| {
                                                        ui.set_width(ui.available_width());
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&entry.text)
                                                                    .size(12.5)
                                                                    .color(TEXT_PRIMARY),
                                                            )
                                                            .wrap(),
                                                        );
                                                        ui.add_space(2.0);
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "{dir_label} · {}",
                                                                entry.created_at
                                                            ))
                                                            .size(11.5)
                                                            .color(TEXT_MUTED),
                                                        );
                                                        ui.add_space(6.0);
                                                        ui.horizontal(|ui| {
                                                            let target =
                                                                CopyFeedbackTarget::Clipboard(idx);
                                                            if secondary_button(ui, "Copy")
                                                                .clicked()
                                                            {
                                                                self.copy_text_with_feedback(
                                                                    ctx,
                                                                    entry.text.clone(),
                                                                    target.clone(),
                                                                );
                                                            }
                                                            if self.is_copied_recently(&target) {
                                                                ui.label(
                                                                    RichText::new("Copied")
                                                                        .size(12.0)
                                                                        .color(EMERALD_TEXT)
                                                                        .strong(),
                                                                );
                                                            }
                                                            if soft_blue_button(ui, "Send again")
                                                                .clicked()
                                                            {
                                                                let text = entry.text.clone();
                                                                self.send_share_item(
                                                                    ctx,
                                                                    Share::Clipboard { text },
                                                                    None,
                                                                );
                                                            }
                                                        });
                                                    });
                                                ui.add_space(6.0);
                                            }
                                        });
                                }
                            }
                        });

                        ui.add_space(12.0);

                        // Remote connectivity card
                        card_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Remote connectivity (different networks)")
                                        .size(14.5)
                                        .color(TEXT_PRIMARY)
                                        .strong(),
                                );
                                pill_badge(
                                    ui,
                                    "Remote · Not configured (local-only offline mode)",
                                    BG_PILL,
                                    BORDER_SUBTLE,
                                    TEXT_MUTED,
                                    None,
                                );
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Local transfers stay 100% offline over hotspot or local Wi-Fi without cloud servers, accounts, or DNS. Remote connectivity across separate networks is a separate planned mode.")
                                    .size(12.0)
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
            });
    }

    fn render_pairing_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::Frame::new()
            .fill(PAIRING_SURFACE)
            .stroke(Stroke::new(1.0_f32, HERO_BLUE_BORDER))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::same(20))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let card_w = ui.available_width().min(440.0);
                let side_pad = ((ui.available_width() - card_w) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    if side_pad > 0.0 {
                        ui.add_space(side_pad);
                    }
                    ui.allocate_ui_with_layout(
                        egui::vec2(card_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::Frame::new()
                                .fill(BG_SURFACE)
                                .stroke(Stroke::new(1.0_f32, BORDER_CARD))
                                .corner_radius(CornerRadius::same(16))
                                .inner_margin(Margin::same(18))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    if let Some((name, _)) = &self.approval {
                                        ui.label(
                                            RichText::new(format!("Pair with {name}?"))
                                                .size(16.0)
                                                .color(TEXT_PRIMARY)
                                                .strong(),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new("Confirm this matches the device scanning your pairing QR code.")
                                                .size(12.0)
                                                .color(TEXT_MUTED),
                                        );
                                        ui.add_space(10.0);
                                        ui.horizontal(|ui| {
                                            let approve = button_with_colors(
                                                ui,
                                                true,
                                                "Approve",
                                                13.0,
                                                true,
                                                PAIRING_BTN,
                                                BLUE_HOVER,
                                                Stroke::NONE,
                                                Color32::WHITE,
                                                8,
                                                egui::vec2(0.0, 34.0),
                                            )
                                            .clicked();
                                            let decline =
                                                secondary_button(ui, "Decline").clicked();
                                            if (approve || decline)
                                                && let Some((_, tx)) = self.approval.take()
                                            {
                                                let _ = tx.send(approve);
                                            }
                                        });
                                    } else if let Some(tex) = &self.qr {
                                        ui.label(
                                            RichText::new("Pair your phone")
                                                .size(16.0)
                                                .color(TEXT_PRIMARY)
                                                .strong(),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new("Scan with + Add device in NexRelay on Android.")
                                                .size(12.0)
                                                .color(TEXT_MUTED),
                                        );
                                        ui.add_space(10.0);
                                        let modules = tex.size()[0] as f32;
                                        let scale = ctx.pixels_per_point();
                                        let side = (ui.available_width().min(300.0) * scale
                                            / modules)
                                            .floor()
                                            .max(1.0)
                                            * modules
                                            / scale;
                                        ui.image((tex.id(), egui::Vec2::splat(side)));
                                        ui.add_space(10.0);
                                        if secondary_button(ui, "Cancel QR").clicked() {
                                            self.stop_pairing();
                                        }
                                    } else {
                                        ui.label(
                                            RichText::new("Pair your phone")
                                                .size(16.0)
                                                .color(TEXT_PRIMARY)
                                                .strong(),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new("Select or enter this PC's hotspot or local Wi-Fi IPv4 address:")
                                                .size(12.5)
                                                .color(TEXT_MUTED),
                                        );
                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            for iface in &self.local_ifaces {
                                                let tag = if iface.likely_hotspot {
                                                    "Hotspot"
                                                } else {
                                                    "LAN/Wi-Fi"
                                                };
                                                if secondary_button(
                                                    ui,
                                                    &format!(
                                                        "{} ({tag}: {})",
                                                        iface.name, iface.ip
                                                    ),
                                                )
                                                .clicked()
                                                {
                                                    self.pairing_ip_input = iface.ip.to_string();
                                                }
                                            }
                                            if secondary_button(ui, "Refresh IPs").clicked() {
                                                self.local_ifaces = net::local_interfaces();
                                            }
                                        });
                                        ui.add_space(8.0);
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.pairing_ip_input,
                                                )
                                                .desired_width(180.0),
                                            );
                                            if button_with_colors(
                                                ui,
                                                true,
                                                "Show pairing QR",
                                                12.5,
                                                true,
                                                PAIRING_BTN,
                                                BLUE_HOVER,
                                                Stroke::NONE,
                                                Color32::WHITE,
                                                8,
                                                egui::vec2(0.0, 34.0),
                                            )
                                            .clicked()
                                            {
                                                match self
                                                    .pairing_ip_input
                                                    .trim()
                                                    .parse::<Ipv4Addr>()
                                                {
                                                    Ok(addr) => {
                                                        self.error_banner.clear();
                                                        self.pairing_worker =
                                                            Some(net::spawn_pairing(
                                                                &self.runtime,
                                                                addr,
                                                                self.events(ctx),
                                                            ));
                                                    }
                                                    Err(_) => {
                                                        self.error_banner =
                                                            "Enter a valid local IPv4 address."
                                                                .into();
                                                    }
                                                }
                                            }
                                        });
                                    }
                                });
                        },
                    );
                });
            });
    }
}
