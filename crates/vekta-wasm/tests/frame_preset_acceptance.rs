use vekta_core::{Document, Node, NodeId};
use vekta_wasm::VektaWasmEngine;

fn frame_pose(engine: &VektaWasmEngine, id_str: &str) -> (f64, f64, f64, f64) {
    let doc: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let id: NodeId = serde_json::from_str(&format!("\"{id_str}\"")).unwrap();
    match doc.nodes.get(&id) {
        Some(Node::Frame(f)) => (f.x, f.y, f.width, f.height),
        other => panic!("expected frame, got {other:?}"),
    }
}

#[test]
fn preset_frames_cascade_placement_and_size() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1280.0, 800.0, 1.0).unwrap();

    let first = engine
        .create_frame_preset(1440.0, 900.0, Some("Desktop".to_string()))
        .unwrap();
    let (x1, y1, w1, h1) = frame_pose(&engine, &first);
    assert_eq!((w1, h1), (1440.0, 900.0));

    // Cascade: second sibling frame shifts by exactly +24/+24.
    let second = engine.create_frame_preset(1440.0, 900.0, None).unwrap();
    let (x2, y2, w2, h2) = frame_pose(&engine, &second);
    assert_eq!((w2, h2), (1440.0, 900.0));
    assert_eq!((x2 - x1, y2 - y1), (24.0, 24.0));

    // Invalid dimensions are rejected by core geometry validation
    // (covered in core tests; exercising the JsValue error path on a
    // host target panics inside wasm-bindgen, so it is not asserted here).
}
