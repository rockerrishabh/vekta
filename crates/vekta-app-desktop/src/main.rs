//! Native desktop entrypoint for Vekta (Windows first; Linux & macOS in Phase 6).

use vekta_ui::VektaApp;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Vekta — Offline Design Editor")
            .with_inner_size([1360.0, 820.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Vekta",
        options,
        Box::new(|cc| Ok(Box::new(VektaApp::new(cc)))),
    )
}
