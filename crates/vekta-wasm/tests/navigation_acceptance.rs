use vekta_core::{Document, EditorCommand, Node, NodeId, PageNode, RgbaColor, Transaction};
use vekta_wasm::VektaWasmEngine;

#[derive(serde::Deserialize)]
struct CamJson {
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
    dpr: f64,
    css_width: f64,
    css_height: f64,
}

fn read_cam(engine: &VektaWasmEngine) -> CamJson {
    serde_json::from_str(&engine.camera_state_json().unwrap()).unwrap()
}

fn screen_to_doc(cam: &CamJson, css_x: f64, css_y: f64) -> (f64, f64) {
    (
        (css_x - cam.pan_x) / cam.zoom,
        (css_y - cam.pan_y) / cam.zoom,
    )
}

#[test]
fn cursor_zoom_invariant_at_100_and_200_dpi_and_camera_leaves_document_clean() {
    for dpr in [1.0_f64, 2.0_f64] {
        let mut engine = VektaWasmEngine::new();
        engine.resize(1280.0, 800.0, dpr).unwrap();
        engine.fit_page(1280.0, 800.0).unwrap();

        let cursor_x = 812.5;
        let cursor_y = 347.25;
        let cam_before = read_cam(&engine);
        assert!((cam_before.dpr - dpr).abs() < 1e-12);
        assert!((cam_before.css_width - 1280.0).abs() < 1e-9);
        assert!((cam_before.css_height - 800.0).abs() < 1e-9);

        let doc_before = screen_to_doc(&cam_before, cursor_x, cursor_y);

        // Wheel zoom in & out centered on cursor at both 100% and 200% scaling
        for factor in [1.35, 1.5, 0.6, 2.2, 0.8] {
            engine.zoom_at(cursor_x, cursor_y, factor).unwrap();
            let cam_now = read_cam(&engine);
            let doc_now = screen_to_doc(&cam_now, cursor_x, cursor_y);
            assert!(
                (doc_now.0 - doc_before.0).abs() < 1e-9 && (doc_now.1 - doc_before.1).abs() < 1e-9,
                "dpr={dpr}: cursor doc point drifted from {doc_before:?} to {doc_now:?}"
            );
        }

        // Exercise Space+Drag pan, middle-drag pan, Ctrl+=/− steps, Ctrl+1 100%, Ctrl+0 fit
        engine.set_space_pan(true);
        let down: serde_json::Value =
            serde_json::from_str(&engine.pointer_down(400.0, 300.0, 0).unwrap()).unwrap();
        assert_eq!(down["cursor"], "grabbing");
        assert_eq!(down["selection_changed"], false);
        engine.pointer_move(460.0, 345.0).unwrap();
        let up: serde_json::Value =
            serde_json::from_str(&engine.pointer_up(460.0, 345.0).unwrap()).unwrap();
        assert_eq!(up["committed"], false);
        assert_eq!(up["view_changed"], false);
        assert_eq!(up["camera_changed"], true);
        engine.set_space_pan(false);

        let middle_down: serde_json::Value =
            serde_json::from_str(&engine.pointer_down(500.0, 300.0, 1).unwrap()).unwrap();
        assert_eq!(middle_down["cursor"], "grabbing");
        engine.pointer_move(480.0, 290.0).unwrap();
        engine.pointer_up(480.0, 290.0).unwrap();

        engine.pan_by(-20.0, 15.0).unwrap();
        engine.zoom_step(1).unwrap();
        engine.zoom_step(-1).unwrap();
        engine.zoom_100().unwrap();
        assert!((read_cam(&engine).zoom - 1.0).abs() < 1e-12);
        engine.fit_active_page().unwrap();

        // Camera navigation must leave document clean, revision 0, zero undo/redo, zero journal!
        let view: serde_json::Value =
            serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
        assert_eq!(view["revision"], 0);
        assert_eq!(view["dirty"], false);
        assert_eq!(view["can_undo"], false);
        assert_eq!(view["can_redo"], false);
        assert_eq!(engine.pending_journal_count(), 0);
    }
}

#[test]
fn zoom_selection_fits_selected_rect_without_touching_history() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1200.0, 800.0, 2.0).unwrap();
    engine.fit_active_page().unwrap();

    // Empty selection -> no-op returning false
    assert!(!engine.zoom_selection().unwrap());

    let view_before: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let page_id: NodeId = serde_json::from_value(view_before["active_page_id"].clone()).unwrap();
    let rect_id = NodeId::new();
    let tx = Transaction::new(
        0,
        "Create Small Rect",
        vec![EditorCommand::CreateRectangle {
            id: rect_id,
            page_id,
            name: None,
            x: 900.0,
            y: 620.0,
            width: 80.0,
            height: 60.0,
            fill: RgbaColor::DEFAULT_RECT_FILL,
        }],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&tx).unwrap())
        .unwrap();

    assert!(engine.zoom_selection().unwrap());
    let cam = read_cam(&engine);
    let center = screen_to_doc(&cam, 600.0, 400.0);
    assert!((center.0 - 940.0).abs() < 1e-9);
    assert!((center.1 - 650.0).abs() < 1e-9);
    assert!(cam.zoom > 2.0);

    // Zoom selection left revision at 1 (from CreateRectangle) and did not push another history entry.
    let view_after: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(view_after["revision"], 1);
    assert_eq!(view_after["undo_label"], "Create Small Rect");
    assert_eq!(engine.pending_journal_count(), 1);
}

#[test]
fn per_page_camera_state_persists_and_restores_without_document_mutation() {
    let mut doc = Document::new_default("Two Pages");
    let page1_id = doc.initial_active_page().unwrap();
    let page2_id = NodeId::new();
    doc.pages.push(page2_id);
    doc.nodes.insert(
        page2_id,
        Node::Page(PageNode {
            id: page2_id,
            name: "Page 2".to_string(),
            width: 800.0,
            height: 600.0,
            background: RgbaColor::WHITE,
            surface: vekta_core::PageSurface::LegacyBounded,
            children: Vec::new(),
            guides: Vec::new(),
        }),
    );

    let mut engine = VektaWasmEngine::new();
    engine.resize(1280.0, 800.0, 1.0).unwrap();
    engine
        .load_document_json(&serde_json::to_string(&doc).unwrap(), true)
        .unwrap();

    // Customize Page 1 camera
    engine.zoom_to_at(640.0, 400.0, 2.5).unwrap();
    engine.pan_by(123.0, -45.0).unwrap();
    let cam_p1 = read_cam(&engine);

    // Switch to Page 2 -> first visit fits Page 2 cleanly, then customize Page 2
    assert!(engine.switch_camera_page(page2_id));
    engine.zoom_to_at(300.0, 200.0, 0.5).unwrap();
    engine.pan_by(-30.0, 70.0).unwrap();
    let cam_p2 = read_cam(&engine);
    assert!((cam_p2.zoom - 0.5).abs() < 1e-12);

    // Switch back to Page 1 -> exact Page 1 camera restored!
    assert!(engine.switch_camera_page(page1_id));
    let cam_p1_restored = read_cam(&engine);
    assert!((cam_p1_restored.pan_x - cam_p1.pan_x).abs() < 1e-9);
    assert!((cam_p1_restored.pan_y - cam_p1.pan_y).abs() < 1e-9);
    assert!((cam_p1_restored.zoom - cam_p1.zoom).abs() < 1e-12);

    // Switch back to Page 2 -> exact Page 2 camera restored!
    assert!(engine.switch_camera_page(page2_id));
    let cam_p2_restored = read_cam(&engine);
    assert!((cam_p2_restored.pan_x - cam_p2.pan_x).abs() < 1e-9);
    assert!((cam_p2_restored.pan_y - cam_p2.pan_y).abs() < 1e-9);
    assert!((cam_p2_restored.zoom - cam_p2.zoom).abs() < 1e-12);

    // Zero document dirtying, revision bump, or journal entry!
    let view: serde_json::Value = serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(view["revision"], 0);
    assert_eq!(view["dirty"], false);
    assert_eq!(view["can_undo"], false);
    assert_eq!(engine.pending_journal_count(), 0);
}

#[test]
fn drag_inside_translated_and_rotated_90_frame_updates_local_y_by_minus_10() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1400.0, 900.0, 1.0).unwrap();
    engine.zoom_100().unwrap();

    let view0: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let page_id: NodeId = serde_json::from_value(view0["active_page_id"].clone()).unwrap();
    let frame_id = NodeId::new();
    let rect_id = NodeId::new();

    let setup = Transaction::new(
        0,
        "Create Rotated Frame & Child",
        vec![
            EditorCommand::CreateFrame {
                id: frame_id,
                parent_id: page_id,
                name: Some("F90".into()),
                x: 400.0,
                y: 300.0,
                width: 240.0,
                height: 160.0,
                rotation_deg: 90.0,
                fill: Some(RgbaColor::WHITE),
                clip_content: false,
            },
            EditorCommand::CreateRectangle {
                id: rect_id,
                page_id: frame_id,
                name: Some("Child".into()),
                x: 40.0,
                y: 50.0,
                width: 60.0,
                height: 40.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
        ],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&setup).unwrap())
        .unwrap();

    let doc: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let parent_world = doc.parent_world_transform(rect_id).unwrap();
    let delta = vekta_core::math::world_delta_to_local(parent_world, 10.0, 0.0).unwrap();
    let drag_tx = Transaction::new(
        1,
        "Drag +10 Page Right",
        vec![EditorCommand::MoveNodes {
            node_ids: vec![rect_id],
            dx: delta.x,
            dy: delta.y,
        }],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&drag_tx).unwrap())
        .unwrap();

    let doc_after: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let Node::Rect(r_after) = doc_after.nodes.get(&rect_id).unwrap() else {
        panic!("expected child rect");
    };
    assert!((r_after.y - 40.0).abs() < 1e-9);
}
