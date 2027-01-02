//! Web (WASM) entrypoint for Vekta hosted at `https://vekta.rockerrishabh.me/app/`.

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast;
    use vekta_ui::VektaApp;

    wasm_bindgen_futures::spawn_local(async {
        let canvas = eframe::web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("vekta-canvas"))
            .and_then(|e| e.dyn_into::<eframe::web_sys::HtmlCanvasElement>().ok())
            .expect("missing #vekta-canvas element");
        let _ = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| Ok(Box::new(VektaApp::new(cc)))),
            )
            .await;
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("vekta-app-web targets wasm32-unknown-unknown. Build with `trunk build --release`.");
}
