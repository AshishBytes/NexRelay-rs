use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use anyhow::{Context, Result};
use eframe::egui;
use nexrelay_protocol::{FolderListing, Peer, RemoteRoot, SHARE_PORT, Share};
use nexrelay_transfer::{
    ProgressCallback,
    trusted::{self, Identity, IncomingShare, Pairing},
};
use tokio::{runtime::Runtime, sync::oneshot, time::timeout};

use crate::storage;

static NEXT_TRANSFER_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportKind {
    Hotspot,
    LocalWifi,
    LocalNetwork,
}

impl TransportKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Hotspot => "Hotspot",
            Self::LocalWifi => "Local Wi-Fi",
            Self::LocalNetwork => "Local network",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LocalInterface {
    pub name: String,
    pub ip: Ipv4Addr,
    pub likely_hotspot: bool,
}

pub fn local_interfaces() -> Vec<LocalInterface> {
    let mut out = Vec::new();
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if let if_addrs::IfAddr::V4(v4) = iface.addr {
                let ip = v4.ip;
                if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
                    continue;
                }
                let oct = ip.octets();
                let name_lower = iface.name.to_ascii_lowercase();
                let likely_hotspot =
                    (oct[0] == 192 && oct[1] == 168 && (oct[2] == 43 || oct[2] == 137))
                        || name_lower.contains("local area connection*")
                        || name_lower.contains("wi-fi direct")
                        || name_lower.contains("hotspot");
                out.push(LocalInterface {
                    name: iface.name,
                    ip,
                    likely_hotspot,
                });
            }
        }
    }
    out
}

pub fn classify_transport(peer_ip: Ipv4Addr) -> TransportKind {
    let oct = peer_ip.octets();
    let ifaces = local_interfaces();
    for iface in &ifaces {
        let local_oct = iface.ip.octets();
        if local_oct[0] == oct[0] && local_oct[1] == oct[1] && local_oct[2] == oct[2] {
            if iface.likely_hotspot
                || (oct[0] == 192 && oct[1] == 168 && (oct[2] == 43 || oct[2] == 137))
                || (oct[0] == 172 && oct[1] == 20 && oct[2] == 10)
            {
                return TransportKind::Hotspot;
            }
            let name_lower = iface.name.to_ascii_lowercase();
            if (name_lower.contains("wi-fi") || name_lower.contains("wlan"))
                && oct[3] == 1
                && oct[0] == 192
                && oct[1] == 168
                && oct[2] != 0
                && oct[2] != 1
            {
                return TransportKind::Hotspot;
            }
            if name_lower.contains("wi-fi")
                || name_lower.contains("wlan")
                || name_lower.contains("wireless")
            {
                return TransportKind::LocalWifi;
            }
        }
    }
    if oct[0] == 192 && oct[1] == 168 && (oct[2] == 43 || oct[2] == 137) {
        TransportKind::Hotspot
    } else {
        TransportKind::LocalNetwork
    }
}

pub enum AppEvent {
    Qr(qrcode::QrCode),
    Approval(String, oneshot::Sender<bool>),
    Paired {
        peer: Peer,
        remote_ip: Option<Ipv4Addr>,
    },
    Listening,
    PeerReachable {
        ip: Ipv4Addr,
        rtt_ms: Option<u64>,
        transport: TransportKind,
    },
    PeerUnreachable(String),
    InboxUpdated,
    ClipboardArrived(String),
    ClipboardUpdated,
    DownloadsUpdated,
    TransferProgress {
        id: u64,
        inbox_id: Option<i64>,
        label: String,
        transferred: u64,
        total: u64,
    },
    TransferItemUpdated {
        inbox_id: i64,
        receipt: String,
        detail: Option<String>,
    },
    TransferFinished {
        id: u64,
        ok: bool,
        detail: String,
    },
    PhoneRoots(Vec<RemoteRoot>),
    PhoneFolder(FolderListing),
    PhoneBrowseError(String),
    Error(String),
    ShareError(String),
}

#[derive(Clone)]
pub struct Events(pub mpsc::Sender<AppEvent>, pub egui::Context);

impl Events {
    pub fn send(&self, event: AppEvent) {
        let _ = self.0.send(event);
        self.1.request_repaint();
    }
}

pub fn spawn_pairing(
    runtime: &Runtime,
    address: Ipv4Addr,
    events: Events,
) -> tokio::task::JoinHandle<()> {
    runtime.spawn(async move {
        let result = async {
            let identity: Identity =
                storage::read_credential("identity")?.context("missing PC identity")?;
            let pairing = Pairing::bind(&identity, address)?;
            let payload = format!(
                "nexrelay-pair:{}",
                serde_json::to_string(&pairing.invitation)?
            );
            events.send(AppEvent::Qr(qrcode::QrCode::new(payload)?));
            let (peer, reply) = pairing.request().await?;
            let remote_ip = match reply.peer_address() {
                SocketAddr::V4(v4) => Some(*v4.ip()),
                SocketAddr::V6(_) => None,
            };
            let (approve, decision) = oneshot::channel();
            events.send(AppEvent::Approval(peer.name.clone(), approve));
            let approved = timeout(Duration::from_secs(60), decision).await??;
            anyhow::ensure!(approved, "Pairing declined.");
            storage::save_credential("phone", &peer)?;
            if let Some(ip) = remote_ip {
                let _ = storage::save_credential("peer_hint_ip", &ip.to_string());
            }
            let receipt = reply.approve(&identity.peer.name).await;
            events.send(AppEvent::Paired { peer, remote_ip });
            receipt
        }
        .await;
        if let Err(error) = result {
            events.send(AppEvent::Error(format!("{error:#}")));
        }
    })
}

pub fn spawn_listener(
    runtime: &Runtime,
    peer: Peer,
    root: PathBuf,
    events: Events,
) -> tokio::task::JoinHandle<()> {
    runtime.spawn(async move {
        let result = async {
            let identity: Identity =
                storage::read_credential("identity")?.context("missing PC identity")?;
            let address = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, SHARE_PORT);
            let listener = trusted::trusted_listener(&identity, &peer, address)?;
            let _discovery = trusted::advertise(&identity.peer, SHARE_PORT)?;
            events.send(AppEvent::Listening);
            while let Some(connection) = listener.accept().await {
                let peer_c = peer.clone();
                let root_c = root.clone();
                let events_c = events.clone();
                tokio::spawn(async move {
                    if let Ok(share) = IncomingShare::accept(connection, &peer_c).await {
                        if let SocketAddr::V4(v4) = share.remote_address() {
                            let ip = *v4.ip();
                            let _ = storage::save_credential("peer_hint_ip", &ip.to_string());
                            events_c.send(AppEvent::PeerReachable {
                                ip,
                                rtt_ms: None,
                                transport: classify_transport(ip),
                            });
                        }
                        if let Err(error) = handle_share(share, &peer_c, &root_c, &events_c).await {
                            events_c
                                .send(AppEvent::ShareError(format!("Receive failed. {error:#}")));
                        }
                    }
                });
            }
            Ok::<_, anyhow::Error>(())
        }
        .await;
        if let Err(error) = result {
            events.send(AppEvent::Error(format!("{error:#}")));
        }
    })
}

async fn handle_share(
    share: IncomingShare,
    peer: &Peer,
    root: &Path,
    events: &Events,
) -> Result<()> {
    match &share.item {
        Share::Probe => share.receive(None).await?.confirm().await,
        Share::Text { text } => {
            let text = text.clone();
            let reply = share.receive(None).await?;
            let db = storage::open_db(root)?;
            storage::insert_inbox_item(
                &db,
                &text,
                &peer.name,
                None,
                "text",
                "received",
                Some(text.len() as i64),
                "delivered",
            )?;
            events.send(AppEvent::InboxUpdated);
            reply.confirm().await
        }
        Share::Clipboard { text } => {
            let text = text.clone();
            let reply = share.receive(None).await?;
            let db = storage::open_db(root)?;
            storage::insert_clipboard(&db, "received", &text, &peer.name)?;
            storage::insert_inbox_item(
                &db,
                &text,
                &peer.name,
                None,
                "clipboard",
                "received",
                Some(text.len() as i64),
                "delivered",
            )?;
            events.send(AppEvent::ClipboardArrived(text));
            events.send(AppEvent::ClipboardUpdated);
            events.send(AppEvent::InboxUpdated);
            reply.confirm().await
        }
        Share::DownloadHandoff {
            url,
            filename,
            bytes_done,
            total_bytes,
            resumable,
        } => {
            let url = url.clone();
            let filename = filename.clone();
            let bytes_done = *bytes_done as i64;
            let total_bytes = total_bytes.map(|v| v as i64);
            let resumable = *resumable;
            let reply = share.receive(None).await?;
            let db = storage::open_db(root)?;
            storage::insert_download_handoff(
                &db,
                "received",
                &url,
                filename.as_deref(),
                bytes_done,
                total_bytes,
                resumable,
                "received_handoff",
            )?;
            let title = filename
                .as_deref()
                .map(|n| format!("Download: {n} ({url})"))
                .unwrap_or_else(|| url.clone());
            storage::insert_inbox_item(
                &db,
                &title,
                &peer.name,
                None,
                "download",
                "received",
                total_bytes,
                "delivered",
            )?;
            events.send(AppEvent::DownloadsUpdated);
            events.send(AppEvent::InboxUpdated);
            reply.confirm().await
        }
        Share::File { name } => {
            let display_name = name.clone();
            let (dir, dest) = storage::unique_file_destination(&root.join("files"), &display_name)?;
            let tid = NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed);
            let ev_prog = events.clone();
            let label = format!("Receiving {display_name}");
            let label_p = label.clone();
            let progress: ProgressCallback = Arc::new(move |done, total| {
                ev_prog.send(AppEvent::TransferProgress {
                    id: tid,
                    inbox_id: None,
                    label: label_p.clone(),
                    transferred: done,
                    total,
                });
            });
            let reply = share
                .receive_with_progress(Some(&dest), None, Some(progress))
                .await?;
            let size = std::fs::metadata(&dest).map(|m| m.len() as i64).ok();
            let db = storage::open_db(root)?;
            storage::insert_inbox_item(
                &db,
                &display_name,
                &peer.name,
                Some(&dest),
                "file",
                "received",
                size,
                "delivered",
            )?;
            let _ = dir.keep();
            events.send(AppEvent::InboxUpdated);
            events.send(AppEvent::TransferFinished {
                id: tid,
                ok: true,
                detail: format!("Saved {display_name}"),
            });
            reply.confirm().await
        }
        Share::ListRoots | Share::ListFolder { .. } | Share::PullFile { .. } => {
            // Desktop does not expose local filesystem roots to remote pull requests yet.
            let reply = share.receive(None).await?;
            reply.send_json(&Vec::<RemoteRoot>::new()).await
        }
    }
}

pub fn spawn_probe(runtime: &Runtime, peer: Peer, hint_ip: Option<Ipv4Addr>, events: Events) {
    runtime.spawn(async move {
        let res = async {
            let identity: Identity =
                storage::read_credential("identity")?.context("missing PC identity")?;
            trusted::probe_peer(&identity, &peer, hint_ip).await
        }
        .await;
        match res {
            Ok((addr, rtt_ms)) => {
                if let SocketAddr::V4(v4) = addr {
                    let ip = *v4.ip();
                    let _ = storage::save_credential("peer_hint_ip", &ip.to_string());
                    events.send(AppEvent::PeerReachable {
                        ip,
                        rtt_ms: Some(rtt_ms),
                        transport: classify_transport(ip),
                    });
                }
            }
            Err(err) => {
                events.send(AppEvent::PeerUnreachable(format!("{err:#}")));
            }
        }
    });
}

pub fn spawn_send_files(
    runtime: &Runtime,
    peer: Peer,
    hint_ip: Option<Ipv4Addr>,
    files: Vec<(i64, String, PathBuf)>,
    root: PathBuf,
    events: Events,
) -> (u64, Arc<AtomicBool>) {
    let tid = NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_c = cancel.clone();
    runtime.spawn(async move {
        let mut delivered_count = 0usize;
        let res = async {
            let identity: Identity =
                storage::read_credential("identity")?.context("missing PC identity")?;
            let total_files = files.len();
            for (idx, (inbox_id, name, path)) in files.iter().enumerate() {
                let inbox_id = *inbox_id;
                let label = if total_files > 1 {
                    format!("Sending {name} ({}/{total_files})", idx + 1)
                } else {
                    format!("Sending {name}")
                };
                let ev_p = events.clone();
                let label_p = label.clone();
                let awaiting_sent = Arc::new(AtomicBool::new(false));
                let root_p = root.clone();
                let progress: ProgressCallback = Arc::new(move |done, total| {
                    ev_p.send(AppEvent::TransferProgress {
                        id: tid,
                        inbox_id: Some(inbox_id),
                        label: label_p.clone(),
                        transferred: done,
                        total,
                    });
                    if total > 0 && done >= total && !awaiting_sent.swap(true, Ordering::Relaxed) {
                        if let Ok(db) = storage::open_db(&root_p) {
                            let _ = storage::update_inbox_receipt(
                                &db,
                                inbox_id,
                                "awaiting_confirmation",
                                None,
                            );
                        }
                        ev_p.send(AppEvent::TransferItemUpdated {
                            inbox_id,
                            receipt: "awaiting_confirmation".into(),
                            detail: None,
                        });
                    }
                });
                let remote = trusted::share_with_options(
                    &identity,
                    &peer,
                    &Share::File { name: name.clone() },
                    Some(path),
                    hint_ip,
                    Some(&cancel_c),
                    Some(progress),
                )
                .await?;
                if let SocketAddr::V4(v4) = remote {
                    let ip = *v4.ip();
                    let _ = storage::save_credential("peer_hint_ip", &ip.to_string());
                    events.send(AppEvent::PeerReachable {
                        ip,
                        rtt_ms: None,
                        transport: classify_transport(ip),
                    });
                }
                let db = storage::open_db(&root)?;
                storage::update_inbox_receipt(&db, inbox_id, "delivered", None)?;
                delivered_count += 1;
                events.send(AppEvent::TransferItemUpdated {
                    inbox_id,
                    receipt: "delivered".into(),
                    detail: None,
                });
                events.send(AppEvent::InboxUpdated);
            }
            Ok::<_, anyhow::Error>(())
        }
        .await;
        match res {
            Ok(()) => events.send(AppEvent::TransferFinished {
                id: tid,
                ok: true,
                detail: "Delivered".into(),
            }),
            Err(err) => {
                let detail = if cancel_c.load(Ordering::Relaxed) {
                    "Transfer cancelled.".to_string()
                } else {
                    format!("{err:#}")
                };
                if let Ok(db) = storage::open_db(&root) {
                    for (inbox_id, _, _) in &files[delivered_count..] {
                        let _ =
                            storage::update_inbox_receipt(&db, *inbox_id, "failed", Some(&detail));
                        events.send(AppEvent::TransferItemUpdated {
                            inbox_id: *inbox_id,
                            receipt: "failed".into(),
                            detail: Some(detail.clone()),
                        });
                    }
                }
                events.send(AppEvent::InboxUpdated);
                events.send(AppEvent::TransferFinished {
                    id: tid,
                    ok: false,
                    detail,
                });
            }
        }
    });
    (tid, cancel)
}

pub fn spawn_send_item(
    runtime: &Runtime,
    peer: Peer,
    hint_ip: Option<Ipv4Addr>,
    item: Share,
    inbox_id: Option<i64>,
    root: PathBuf,
    events: Events,
) -> (u64, Arc<AtomicBool>) {
    let tid = NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_c = cancel.clone();
    runtime.spawn(async move {
        let res = async {
            let identity: Identity =
                storage::read_credential("identity")?.context("missing PC identity")?;
            let remote = trusted::share_with_options(
                &identity,
                &peer,
                &item,
                None,
                hint_ip,
                Some(&cancel_c),
                None,
            )
            .await?;
            if let SocketAddr::V4(v4) = remote {
                let ip = *v4.ip();
                let _ = storage::save_credential("peer_hint_ip", &ip.to_string());
                events.send(AppEvent::PeerReachable {
                    ip,
                    rtt_ms: None,
                    transport: classify_transport(ip),
                });
            }
            let db = storage::open_db(&root)?;
            match &item {
                Share::Text { .. } => {
                    if let Some(id) = inbox_id {
                        storage::update_inbox_receipt(&db, id, "delivered", None)?;
                    }
                }
                Share::Clipboard { text } => {
                    storage::insert_clipboard(&db, "sent", text, &peer.name)?;
                    if let Some(id) = inbox_id {
                        storage::update_inbox_receipt(&db, id, "delivered", None)?;
                    }
                    events.send(AppEvent::ClipboardUpdated);
                }
                Share::DownloadHandoff {
                    url,
                    filename,
                    bytes_done,
                    total_bytes,
                    resumable,
                } => {
                    storage::insert_download_handoff(
                        &db,
                        "sent",
                        url,
                        filename.as_deref(),
                        *bytes_done as i64,
                        total_bytes.map(|v| v as i64),
                        *resumable,
                        "handed_off",
                    )?;
                    if let Some(id) = inbox_id {
                        storage::update_inbox_receipt(&db, id, "delivered", None)?;
                    }
                    events.send(AppEvent::DownloadsUpdated);
                }
                _ => {}
            }
            if let Some(id) = inbox_id {
                events.send(AppEvent::TransferItemUpdated {
                    inbox_id: id,
                    receipt: "delivered".into(),
                    detail: None,
                });
                events.send(AppEvent::InboxUpdated);
            }
            Ok::<_, anyhow::Error>(())
        }
        .await;
        match res {
            Ok(()) => events.send(AppEvent::TransferFinished {
                id: tid,
                ok: true,
                detail: "Delivered".into(),
            }),
            Err(err) => {
                let detail = if cancel_c.load(Ordering::Relaxed) {
                    "Transfer cancelled.".to_string()
                } else {
                    format!("{err:#}")
                };
                if let Some(id) = inbox_id {
                    if let Ok(db) = storage::open_db(&root) {
                        let _ = storage::update_inbox_receipt(&db, id, "failed", Some(&detail));
                    }
                    events.send(AppEvent::TransferItemUpdated {
                        inbox_id: id,
                        receipt: "failed".into(),
                        detail: Some(detail.clone()),
                    });
                    events.send(AppEvent::InboxUpdated);
                }
                events.send(AppEvent::TransferFinished {
                    id: tid,
                    ok: false,
                    detail,
                });
            }
        }
    });
    (tid, cancel)
}

pub fn spawn_list_roots(runtime: &Runtime, peer: Peer, hint_ip: Option<Ipv4Addr>, events: Events) {
    runtime.spawn(async move {
        let res = async {
            let identity: Identity =
                storage::read_credential("identity")?.context("missing PC identity")?;
            trusted::list_roots(&identity, &peer, hint_ip).await
        }
        .await;
        match res {
            Ok((roots, remote)) => {
                if let SocketAddr::V4(v4) = remote {
                    let ip = *v4.ip();
                    let _ = storage::save_credential("peer_hint_ip", &ip.to_string());
                    events.send(AppEvent::PeerReachable {
                        ip,
                        rtt_ms: None,
                        transport: classify_transport(ip),
                    });
                }
                events.send(AppEvent::PhoneRoots(roots));
            }
            Err(err) => events.send(AppEvent::PhoneBrowseError(format!("{err:#}"))),
        }
    });
}

pub fn spawn_list_folder(
    runtime: &Runtime,
    peer: Peer,
    hint_ip: Option<Ipv4Addr>,
    root_id: String,
    folder_id: Option<String>,
    events: Events,
) {
    runtime.spawn(async move {
        let res = async {
            let identity: Identity =
                storage::read_credential("identity")?.context("missing PC identity")?;
            trusted::list_folder(&identity, &peer, &root_id, folder_id.as_deref(), hint_ip).await
        }
        .await;
        match res {
            Ok((listing, _)) => events.send(AppEvent::PhoneFolder(listing)),
            Err(err) => events.send(AppEvent::PhoneBrowseError(format!("{err:#}"))),
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_pull_file(
    runtime: &Runtime,
    peer: Peer,
    hint_ip: Option<Ipv4Addr>,
    root_id: String,
    file_id: String,
    display_name: String,
    target_folder: Option<PathBuf>,
    root: PathBuf,
    events: Events,
) -> (u64, Arc<AtomicBool>) {
    let tid = NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_c = cancel.clone();
    runtime.spawn(async move {
        let label = format!("Copying {display_name}");
        let res = async {
            let identity: Identity =
                storage::read_credential("identity")?.context("missing PC identity")?;
            let (keep_dir, dest) = if let Some(folder) = target_folder {
                let safe = nexrelay_protocol::sanitize_local_filename(&display_name);
                let mut candidate = folder.join(&safe);
                if candidate.exists() {
                    let (dir, uniq) = storage::unique_file_destination(&folder, &display_name)?;
                    candidate = uniq;
                    (Some(dir), candidate)
                } else {
                    (None, candidate)
                }
            } else {
                let (dir, uniq) =
                    storage::unique_file_destination(&root.join("files"), &display_name)?;
                (Some(dir), uniq)
            };
            let ev_p = events.clone();
            let label_p = label.clone();
            let progress: ProgressCallback = Arc::new(move |done, total| {
                ev_p.send(AppEvent::TransferProgress {
                    id: tid,
                    inbox_id: None,
                    label: label_p.clone(),
                    transferred: done,
                    total,
                });
            });
            let (bytes, _) = trusted::pull_file(
                &identity,
                &peer,
                &root_id,
                &file_id,
                &dest,
                hint_ip,
                Some(&cancel_c),
                Some(progress),
            )
            .await?;
            if let Some(dir) = keep_dir {
                let _ = dir.keep();
            }
            let db = storage::open_db(&root)?;
            storage::insert_inbox_item(
                &db,
                &display_name,
                &peer.name,
                Some(&dest),
                "file",
                "received",
                Some(bytes as i64),
                "delivered",
            )?;
            events.send(AppEvent::InboxUpdated);
            Ok::<_, anyhow::Error>(dest)
        }
        .await;
        match res {
            Ok(dest) => events.send(AppEvent::TransferFinished {
                id: tid,
                ok: true,
                detail: format!("Copied to {}", dest.display()),
            }),
            Err(err) => events.send(AppEvent::TransferFinished {
                id: tid,
                ok: false,
                detail: format!("{err:#}"),
            }),
        }
    });
    (tid, cancel)
}
