mod app;
mod canvas;
mod event_log;
mod inspector;
mod palette;
mod theme;

use app::PacketForgeApp;
use std::sync::Arc;

pub const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/packet-forge.png");

fn load_window_icon() -> Option<Arc<egui::IconData>> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Packet Forge — Pure Network & Server Simulator")
        .with_inner_size([1420.0, 860.0])
        .with_min_inner_size([1000.0, 620.0]);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Packet Forge",
        options,
        Box::new(|cc| Ok(Box::new(PacketForgeApp::new(cc)))),
    )
}
