use vekta_core::{EditorCommand, NodeId, RgbaColor, Transaction};
use vekta_wasm::VektaWasmEngine;

fn doc_to_css(cam: &serde_json::Value, doc_x: f64, doc_y: f64) -> (f64, f64) {
    let pan_x = cam["pan_x"].as_f64().unwrap();
    let pan_y = cam["pan_y"].as_f64().unwrap();
    let zoom = cam["zoom"].as_f64().unwrap();
    (pan_x + doc_x * zoom, pan_y + doc_y * zoom)
}

fn view(engine: &VektaWasmEngine) -> serde_json::Value {
    serde_json::from_str(&engine.view_state_json().unwrap()).unwrap()
}

fn center_pixel(engine: &mut VektaWasmEngine, cam: &serde_json::Value, x: f64, y: f64) -> [u8; 4] {
    let rgba = engine.render_cpu_rgba_snapshot();
    let (sx, sy) = doc_to_css(cam, x, y);
    let idx = ((sy.round() as usize) * 800 + (sx.round() as usize)) * 4;
    rgba[idx..idx + 4].try_into().unwrap()
}

/// Alpha.7 release blocker (fill/opacity flicker): a pending inspector
/// fill preview must be resolved — committed exactly once — before any
/// selection-driven render. Reselecting must never present the stale
/// committed fill, and reselecting with nothing pending must not touch
/// history. Escape (clear preview) must still cancel without committing.
#[test]
fn selection_resolves_pending_fill_preview_atomically() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(800.0, 600.0, 1.0).unwrap();
    engine.zoom_100().unwrap();

    let page_id: NodeId = serde_json::from_value(view(&engine)["active_page_id"].clone()).unwrap();
    let rect_id = NodeId::new();
    let other_id = NodeId::new();
    let tx = Transaction::new(
        0,
        "Create Preview Targets",
        vec![
            EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: Some("Target".into()),
                x: 100.0,
                y: 100.0,
                width: 80.0,
                height: 80.0,
                fill: RgbaColor::rgb(220, 40, 40),
            },
            EditorCommand::CreateRectangle {
                id: other_id,
                page_id,
                name: Some("Other".into()),
                x: 300.0,
                y: 100.0,
                width: 80.0,
                height: 80.0,
                fill: RgbaColor::rgb(40, 40, 220),
            },
        ],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&tx).unwrap())
        .unwrap();
    engine.select_node(Some(rect_id.to_string())).unwrap();

    let cam: serde_json::Value =
        serde_json::from_str(&engine.camera_state_json().unwrap()).unwrap();
    let base_rev = view(&engine)["revision"].as_u64().unwrap();
    let base_journal = engine.pending_journal_count();
    let committed_px = center_pixel(&mut engine, &cam, 140.0, 140.0);
    assert_eq!(committed_px, [220, 40, 40, 255]);

    // Pending opacity edit: RGB preserved, alpha 128 (preview only).
    let preview = vec![EditorCommand::SetFill {
        node_ids: vec![rect_id],
        fill: RgbaColor {
            r: 20,
            g: 180,
            b: 90,
            a: 128,
        },
    }];
    assert!(
        engine
            .preview_inspector_commands_json(&serde_json::to_string(&preview).unwrap())
            .unwrap()
    );
    let preview_px = center_pixel(&mut engine, &cam, 140.0, 140.0);
    assert_ne!(preview_px, committed_px);
    assert_eq!(view(&engine)["revision"].as_u64().unwrap(), base_rev);

    // Reselect the SAME layer: the very next rendered frame must show the
    // previewed color (resolved), never the stale committed fill.
    engine
        .toggle_select_node(&rect_id.to_string(), false)
        .unwrap();
    assert_eq!(
        center_pixel(&mut engine, &cam, 140.0, 140.0),
        preview_px,
        "selection render presented stale committed fill instead of resolving the pending preview"
    );
    assert_eq!(view(&engine)["revision"].as_u64().unwrap(), base_rev + 1);
    assert_eq!(engine.pending_journal_count(), base_journal + 1);

    // Reselecting again with nothing pending mutates no history.
    engine
        .toggle_select_node(&rect_id.to_string(), false)
        .unwrap();
    assert_eq!(view(&engine)["revision"].as_u64().unwrap(), base_rev + 1);
    assert_eq!(engine.pending_journal_count(), base_journal + 1);
    assert_eq!(center_pixel(&mut engine, &cam, 140.0, 140.0), preview_px);

    // Switching selection to a different layer also resolves the pending
    // preview on the originally edited node, as one transaction.
    let preview2 = vec![EditorCommand::SetFill {
        node_ids: vec![rect_id],
        fill: RgbaColor {
            r: 20,
            g: 180,
            b: 90,
            a: 64,
        },
    }];
    assert!(
        engine
            .preview_inspector_commands_json(&serde_json::to_string(&preview2).unwrap())
            .unwrap()
    );
    let preview2_px = center_pixel(&mut engine, &cam, 140.0, 140.0);
    engine.select_node(Some(other_id.to_string())).unwrap();
    assert_eq!(center_pixel(&mut engine, &cam, 140.0, 140.0), preview2_px);
    assert_eq!(view(&engine)["revision"].as_u64().unwrap(), base_rev + 2);

    // Deselecting (selection -> empty) resolves a pending preview too.
    engine.select_node(Some(rect_id.to_string())).unwrap();
    let preview3 = vec![EditorCommand::SetFill {
        node_ids: vec![rect_id],
        fill: RgbaColor {
            r: 20,
            g: 180,
            b: 90,
            a: 200,
        },
    }];
    assert!(
        engine
            .preview_inspector_commands_json(&serde_json::to_string(&preview3).unwrap())
            .unwrap()
    );
    let preview3_px = center_pixel(&mut engine, &cam, 140.0, 140.0);
    engine.select_node(None).unwrap();
    assert_eq!(center_pixel(&mut engine, &cam, 140.0, 140.0), preview3_px);
    assert_eq!(view(&engine)["revision"].as_u64().unwrap(), base_rev + 3);

    // Escape semantics preserved: clearing the preview cancels the edit,
    // renders the committed fill, and touches no history.
    let preview4 = vec![EditorCommand::SetFill {
        node_ids: vec![rect_id],
        fill: RgbaColor {
            r: 1,
            g: 2,
            b: 3,
            a: 255,
        },
    }];
    assert!(
        engine
            .preview_inspector_commands_json(&serde_json::to_string(&preview4).unwrap())
            .unwrap()
    );
    assert_ne!(center_pixel(&mut engine, &cam, 140.0, 140.0), preview3_px);
    assert!(engine.clear_inspector_preview().unwrap());
    assert_eq!(center_pixel(&mut engine, &cam, 140.0, 140.0), preview3_px);
    assert_eq!(view(&engine)["revision"].as_u64().unwrap(), base_rev + 3);

    // Exactly one history entry per resolved edit: undoing three times
    // walks back a=200 -> a=128 -> opaque red, redo walks forward again.
    engine.undo().unwrap();
    assert_eq!(center_pixel(&mut engine, &cam, 140.0, 140.0), preview2_px);
    engine.undo().unwrap();
    assert_eq!(center_pixel(&mut engine, &cam, 140.0, 140.0), preview_px);
    engine.undo().unwrap();
    assert_eq!(center_pixel(&mut engine, &cam, 140.0, 140.0), committed_px);
    engine.redo().unwrap();
    assert_eq!(center_pixel(&mut engine, &cam, 140.0, 140.0), preview_px);
}
