#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod net;
#[cfg(windows)]
mod storage;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1020.0, 680.0])
            .with_min_inner_size([740.0, 500.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "NexRelay",
        options,
        Box::new(move |_| Ok(Box::new(app::NexRelayApp::new(runtime)?))),
    )?;
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("NexRelay Desktop is available on Windows.");
}
