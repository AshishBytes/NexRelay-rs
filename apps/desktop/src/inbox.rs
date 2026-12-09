use std::{
    net::{Ipv4Addr, SocketAddrV4},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use eframe::egui::{self, Color32};
use nexrelay_protocol::{Peer, SHARE_PORT, Share};
use nexrelay_transfer::trusted::{self, Identity, IncomingShare, Pairing};
use rusqlite::{Connection, params};
use tokio::{runtime::Runtime, sync::oneshot, task::JoinHandle, time::timeout};

fn credential(name: &str) -> Result<keyring::Entry> {
    Ok(keyring::Entry::new("NexRelay", name)?)
}

fn read_credential<T: serde::de::DeserializeOwned>(name: &str) -> Result<Option<T>> {
    match credential(name)?.get_secret() {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn save_credential(name: &str, value: &impl serde::Serialize) -> Result<()> {
    credential(name)?.set_secret(&serde_json::to_vec(value)?)?;
    Ok(())
}

struct Item {
    title: String,
    sender: String,
    time: String,
    file: Option<PathBuf>,
}

fn history(db: &Connection) -> Result<Vec<Item>> {
    let mut query = db.prepare(
        "SELECT title,sender,datetime(arrived,'localtime'),file FROM inbox ORDER BY id DESC",
    )?;
    let rows = query.query_map([], |row| {
        Ok(Item {
            title: row.get(0)?,
            sender: row.get(1)?,
            time: row.get(2)?,
            file: row.get::<_, Option<String>>(3)?.map(PathBuf::from),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

enum Event {
    Qr(qrcode::QrCode),
    Approval(String, oneshot::Sender<bool>),
    Paired(Peer),
    Listening,
    Seen,
    Arrived,
    Error(String),
    ShareError(String),
}

#[derive(Clone)]
struct Events(mpsc::Sender<Event>, egui::Context);

impl Events {
    fn send(&self, event: Event) {
        let _ = self.0.send(event);
        self.1.request_repaint();
    }
}

pub struct Inbox {
    runtime: Runtime,
    root: PathBuf,
    db: Connection,
    history: Vec<Item>,
    peer: Option<Peer>,
    worker: Option<JoinHandle<()>>,
    events: Option<mpsc::Receiver<Event>>,
    qr: Option<egui::TextureHandle>,
    approval: Option<(String, oneshot::Sender<bool>)>,
    adding: bool,
    address: String,
    listening: bool,
    seen: Option<Instant>,
    error: String,
}

impl Inbox {
    pub fn new(runtime: Runtime) -> Result<Self> {
        if read_credential::<Identity>("identity")?.is_none() {
            save_credential("identity", &Identity::create("My PC".into())?)?;
        }
        let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("missing LOCALAPPDATA")?)
            .join("NexRelay");
        std::fs::create_dir_all(root.join("files"))?;
        let db = Connection::open(root.join("inbox.sqlite3"))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS inbox (
            id INTEGER PRIMARY KEY, title TEXT NOT NULL, sender TEXT NOT NULL,
            arrived TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, file TEXT
        )",
        )?;
        let history = history(&db)?;
        let peer = read_credential("phone")?;
        Ok(Self {
            runtime,
            root,
            db,
            history,
            peer,
            worker: None,
            events: None,
            qr: None,
            approval: None,
            adding: false,
            address: String::new(),
            listening: false,
            seen: None,
            error: String::new(),
        })
    }

    fn stop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.abort();
        }
        self.events = None;
        self.qr = None;
        self.approval = None;
        self.listening = false;
        self.seen = None;
    }

    fn start(&mut self, ctx: &egui::Context, pairing: Option<Ipv4Addr>) {
        let peer = self.peer.clone();
        let root = self.root.clone();
        let (tx, rx) = mpsc::channel();
        let events = Events(tx, ctx.clone());
        self.events = Some(rx);
        self.error.clear();
        self.worker = Some(self.runtime.spawn(async move {
            let result = async {
                let identity: Identity =
                    read_credential("identity")?.context("missing PC identity")?;
                if let Some(address) = pairing {
                    let pairing = Pairing::bind(&identity, address)?;
                    let payload = format!(
                        "nexrelay-pair:{}",
                        serde_json::to_string(&pairing.invitation)?
                    );
                    events.send(Event::Qr(qrcode::QrCode::new(payload)?));
                    let (peer, reply) = pairing.request().await?;
                    let (approve, decision) = oneshot::channel();
                    events.send(Event::Approval(peer.name.clone(), approve));
                    let approved = timeout(Duration::from_secs(60), decision).await??;
                    anyhow::ensure!(approved, "Pairing declined.");
                    save_credential("phone", &peer)?;
                    let receipt = reply.approve(&identity.peer.name).await;
                    events.send(Event::Paired(peer));
                    receipt
                } else {
                    serve(
                        &identity,
                        &peer.context("missing paired phone")?,
                        &root,
                        &events,
                    )
                    .await
                }
            }
            .await;
            if let Err(error) = result {
                events.send(Event::Error(format!("{error:#}")));
            }
        }));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Some(event) = self.events.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match event {
                Event::Qr(qr) => {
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
                Event::Approval(name, decision) => {
                    self.qr = None;
                    self.approval = Some((name, decision));
                }
                Event::Paired(peer) => {
                    self.stop();
                    self.peer = Some(peer);
                    self.adding = false;
                    self.start(ctx, None);
                }
                Event::Listening => self.listening = true,
                Event::Seen => self.seen = Some(Instant::now()),
                Event::Arrived => match history(&self.db) {
                    Ok(items) => self.history = items,
                    Err(error) => self.error = error.to_string(),
                },
                Event::Error(error) => {
                    self.stop();
                    self.error = error;
                }
                Event::ShareError(error) => self.error = error,
            }
        }
    }
}

impl eframe::App for Inbox {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll(ctx);
        if self.peer.is_some() && self.worker.is_none() && self.error.is_empty() {
            self.start(ctx, None);
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Inbox");
            if let Some(peer) = &self.peer {
                let state = if self
                    .seen
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(20))
                {
                    ctx.request_repaint_after(Duration::from_secs(1));
                    "Recently connected"
                } else if self.listening {
                    "Waiting for phone"
                } else {
                    "Receiver unavailable"
                };
                ui.label(format!("{} · {state}", peer.name));
                if ui.button("Forget device").clicked() {
                    match credential("phone").and_then(|entry| Ok(entry.delete_credential()?)) {
                        Ok(()) => {
                            self.stop();
                            self.peer = None;
                        }
                        Err(error) => self.error = error.to_string(),
                    }
                }
                if self.worker.is_none()
                    && self.peer.is_some()
                    && ui.button("Restart receiver").clicked()
                {
                    self.start(ctx, None);
                }
            } else if ui
                .button(if self.adding {
                    "Close Add device"
                } else {
                    "Add device"
                })
                .clicked()
            {
                self.adding = !self.adding;
                if !self.adding {
                    self.stop();
                }
            }
            if self.adding {
                self.pairing_ui(ui, ctx);
            }
            if !self.error.is_empty() {
                ui.label(&self.error);
            }
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.history.is_empty() {
                    ui.label("Shared files and links will appear here.");
                }
                for item in &self.history {
                    ui.label(egui::RichText::new(&item.title).strong());
                    ui.small(format!("{} · {}", item.sender, item.time));
                    if let Some(path) = &item.file {
                        if ui.button("Open").clicked()
                            && let Err(error) =
                                std::process::Command::new("explorer.exe").arg(path).spawn()
                        {
                            self.error = error.to_string();
                        }
                    } else if ui.button("Copy").clicked() {
                        ctx.copy_text(item.title.clone());
                    }
                    ui.separator();
                }
            });
        });
    }
}

impl Inbox {
    fn pairing_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if let Some((name, _)) = &self.approval {
            ui.label(format!("Allow {name} to send items to this inbox?"));
            let approve = ui.button("Approve").clicked();
            if (approve || ui.button("Decline").clicked())
                && let Some((_, decision)) = self.approval.take()
            {
                let _ = decision.send(approve);
            }
        } else if let Some(texture) = &self.qr {
            ui.label("Scan with Add device on Android.");
            let modules = texture.size()[0] as f32;
            let scale = ctx.pixels_per_point();
            let side = (ui.available_width().min(400.0) * scale / modules)
                .floor()
                .max(1.0)
                * modules
                / scale;
            ui.image((texture.id(), egui::Vec2::splat(side)));
        } else if self.worker.is_none() {
            ui.label("Windows IPv4 address on your local network or hotspot");
            ui.text_edit_singleline(&mut self.address);
            if ui.button("Show pairing QR").clicked() {
                match self.address.trim().parse() {
                    Ok(address) => self.start(ctx, Some(address)),
                    Err(_) => self.error = "Enter a local IPv4 address.".into(),
                }
            }
        }
    }
}

async fn serve(identity: &Identity, peer: &Peer, root: &Path, events: &Events) -> Result<()> {
    let address = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, SHARE_PORT);
    let listener = trusted::trusted_listener(identity, peer, address)?;
    let _discovery = trusted::advertise(&identity.peer, SHARE_PORT)?;
    let mut db = Connection::open(root.join("inbox.sqlite3"))?;
    events.send(Event::Listening);
    while let Some(connection) = listener.accept().await {
        if let Ok(share) = IncomingShare::accept(connection, peer).await {
            events.send(Event::Seen);
            // A bad share ends its session. Later authenticated items can still arrive.
            if let Err(error) = store(share, peer, root, &mut db, events).await {
                events.send(Event::ShareError(format!("Receive failed. {error:#}")));
            }
        }
    }
    Ok(())
}

async fn store(
    share: IncomingShare,
    peer: &Peer,
    root: &Path,
    db: &mut Connection,
    events: &Events,
) -> Result<()> {
    let (title, directory, path) = match &share.item {
        Share::Probe => return share.receive(None).await?.confirm().await,
        Share::Text { text } => (text.clone(), None, None),
        Share::File { name } => {
            let directory = tempfile::tempdir_in(root.join("files"))?;
            let extension = Path::new(name)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let extension = match extension.as_str() {
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "heic" | "pdf" => extension.as_str(),
                _ => "bin",
            };
            let path = directory.path().join(format!("shared.{extension}"));
            (name.clone(), Some(directory), Some(path))
        }
    };
    let reply = share.receive(path.as_deref()).await?;
    db.execute(
        "INSERT INTO inbox(title,sender,file) VALUES (?1,?2,?3)",
        params![title, peer.name, path.as_ref().map(|p| p.to_string_lossy())],
    )?;
    if let Some(directory) = directory {
        let _ = directory.keep();
    }
    events.send(Event::Arrived);
    reply.confirm().await
}
