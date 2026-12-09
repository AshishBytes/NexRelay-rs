#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod receive;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([560.0, 700.0])
            .with_min_inner_size([440.0, 400.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "NexRelay",
        options,
        Box::new(move |_| Ok(Box::new(receive::ReceiveScreen::new(runtime)))),
    )?;
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("NexRelay Desktop is available on Windows.");
}
