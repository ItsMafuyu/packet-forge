mod app;
mod canvas;
mod event_log;
mod file_dialog;
mod inspector;
mod noc_panel;
mod palette;
mod quick_jump;
mod templates;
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
    let initial_file = std::env::args_os()
        .nth(1)
        .filter(|arg| !arg.is_empty())
        .map(std::path::PathBuf::from);
    let initial_title = match initial_file
        .as_deref()
        .filter(|p| p.is_file())
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
    {
        Some(fname) => format!("{fname} — Packet Forge"),
        None => "Packet Forge — Starter Rack".to_string(),
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(initial_title)
        .with_inner_size([1600.0, 960.0])
        .with_min_inner_size([1000.0, 620.0])
        .with_maximized(true)
        .with_fullscreen(false);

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
        Box::new(move |cc| Ok(Box::new(PacketForgeApp::new(cc, initial_file)))),
    )
}
