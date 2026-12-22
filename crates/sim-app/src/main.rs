mod app;
mod canvas;
mod event_log;
mod inspector;
mod palette;
mod theme;

use app::PacketForgeApp;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Packet Forge — Pure Network & Server Simulator")
            .with_inner_size([1420.0, 860.0])
            .with_min_inner_size([1000.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Packet Forge",
        options,
        Box::new(|cc| Ok(Box::new(PacketForgeApp::new(cc)))),
    )
}
