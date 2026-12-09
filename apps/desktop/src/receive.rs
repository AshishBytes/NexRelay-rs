use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use anyhow::ensure;
use eframe::egui::{self, Color32, RichText};
use nexrelay_transfer::Receiver as TransferReceiver;
use tokio::{runtime::Runtime, task::JoinHandle};

enum Event {
    Pairing(SocketAddrV4, qrcode::QrCode),
    Finished(Result<(u64, SocketAddr), String>),
}

struct Session {
    events: Receiver<Event>,
    worker: JoinHandle<()>,
    destination: PathBuf,
    cancelling: bool,
}

pub struct ReceiveScreen {
    runtime: Runtime,
    session: Option<Session>,
    address: String,
    destination: Option<PathBuf>,
    pairing: Option<(SocketAddrV4, egui::TextureHandle)>,
    status: String,
}

impl ReceiveScreen {
    pub fn new(runtime: Runtime) -> Self {
        Self {
            runtime,
            session: None,
            address: String::new(),
            destination: None,
            pairing: None,
            status: String::new(),
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let Ok(ip) = self.address.trim().parse::<Ipv4Addr>() else {
            self.status = "Enter the IPv4 address of this PC on the hotspot.".into();
            return;
        };
        let Some(destination) = self.destination.clone() else {
            return;
        };
        let target = destination.clone();
        let (tx, events) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = self.runtime.spawn(async move {
            let result: anyhow::Result<_> = async {
                ensure!(
                    !target.try_exists()?,
                    "The destination already exists. Choose a new filename."
                );
                let receiver = TransferReceiver::bind(SocketAddrV4::new(ip, 46271))?;
                let qr = qrcode::QrCode::new(serde_json::to_vec(&receiver.invitation)?)?;
                tx.send(Event::Pairing(receiver.invitation.address, qr))
                    .map_err(|_| anyhow::anyhow!("The Receive screen closed."))?;
                ctx.request_repaint();
                receiver.receive_from(&target).await
            }
            .await;
            let result = result.map_err(|error| format!("{error:#}"));
            let _ = tx.send(Event::Finished(result));
            ctx.request_repaint();
        });
        self.status = "Starting receiver…".into();
        self.session = Some(Session {
            events,
            worker,
            destination,
            cancelling: false,
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(session) = &self.session else { return };
        loop {
            match session.events.try_recv() {
                Ok(Event::Pairing(address, qr)) if !session.cancelling => {
                    let width = qr.width();
                    let side = width + 8;
                    let mut pixels = vec![Color32::WHITE; side * side];
                    for (i, color) in qr.into_colors().into_iter().enumerate() {
                        if color == qrcode::Color::Dark {
                            pixels[(i / width + 4) * side + i % width + 4] = Color32::BLACK;
                        }
                    }
                    let image = egui::ColorImage::new([side, side], pixels);
                    let texture = ctx.load_texture("pairing", image, egui::TextureOptions::NEAREST);
                    self.pairing = Some((address, texture));
                    self.status = "Waiting for a file · invitation valid for five minutes".into();
                }
                Ok(Event::Pairing(..)) => {}
                Ok(Event::Finished(result)) => {
                    self.status = match result {
                        Ok((bytes, peer)) => format!(
                            "Received {bytes} bytes from {}\nSaved to {}",
                            peer.ip(),
                            session.destination.display()
                        ),
                        Err(error) => format!("Receive stopped. {error}"),
                    };
                    self.session = None;
                    self.pairing = None;
                    break;
                }
                Err(TryRecvError::Disconnected) => {
                    self.status = if session.cancelling {
                        "Receive cancelled."
                    } else {
                        "The receiver stopped unexpectedly."
                    }
                    .into();
                    self.session = None;
                    self.pairing = None;
                    break;
                }
                Err(TryRecvError::Empty) => {
                    if session.cancelling {
                        ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    }
                    break;
                }
            }
        }
    }
}

impl eframe::App for ReceiveScreen {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(14.0);
                ui.heading(RichText::new("Receive a file").size(28.0));
                ui.label("Scan the pairing QR with NexRelay on Android.");
                ui.add_space(14.0);
                ui.add_enabled_ui(self.session.is_none(), |ui| {
                    ui.label("Windows hotspot IPv4");
                    ui.text_edit_singleline(&mut self.address);
                    ui.add_space(8.0);
                    if ui.button("Choose save location…").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .set_file_name("received.bin")
                            .save_file()
                    {
                        self.destination = Some(path);
                    }
                    if let Some(path) = &self.destination {
                        ui.label(path.display().to_string());
                    }
                });
                ui.add_space(10.0);
                if let Some(session) = &mut self.session {
                    if ui
                        .add_enabled(!session.cancelling, egui::Button::new("Cancel receive"))
                        .clicked()
                    {
                        session.cancelling = true;
                        session.worker.abort();
                        self.pairing = None;
                        self.status = "Stopping receiver…".into();
                        ctx.request_repaint();
                    }
                } else if ui
                    .add_enabled(
                        self.destination.is_some(),
                        egui::Button::new("Start receiving"),
                    )
                    .clicked()
                {
                    self.start(ctx);
                }
                ui.add_space(16.0);
                if !self.status.is_empty() {
                    ui.label(RichText::new(&self.status).strong());
                }
                if let Some((address, texture)) = &self.pairing {
                    ui.monospace(address.to_string());
                    ui.add_space(10.0);
                    ui.vertical_centered(|ui| {
                        let modules = texture.size()[0] as f32;
                        let scale = ctx.pixels_per_point();
                        let physical = ui.available_width().min(420.0) * scale;
                        let side = (physical / modules).floor().max(1.0) * modules / scale;
                        ui.image((texture.id(), egui::Vec2::splat(side)));
                    });
                }
            });
        });
    }
}
