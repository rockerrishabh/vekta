use vekta_core::{Document, EditorCommand, NodeId, RgbaColor, Transaction};
use vekta_wasm::VektaWasmEngine;

fn doc_to_css(cam: &serde_json::Value, doc_x: f64, doc_y: f64) -> (f64, f64) {
    let pan_x = cam["pan_x"].as_f64().unwrap();
    let pan_y = cam["pan_y"].as_f64().unwrap();
    let zoom = cam["zoom"].as_f64().unwrap();
    (pan_x + doc_x * zoom, pan_y + doc_y * zoom)
}

#[test]
fn cursor_color_syncs_with_surface_handles_and_space_pan_without_moving() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1280.0, 800.0, 1.0).unwrap();
    engine.zoom_100().unwrap();

    // Legacy bounded page fixture: the pasteboard-vs-board tone
    // assertions below describe legacy presentation (new defaults
    // are infinite pages with no pasteboard region).
    let page_id: NodeId = serde_json::from_str(&format!(
        "\"{}\"",
        engine
            .create_page(None, Some("legacy_bounded".to_string()))
            .unwrap()
    ))
    .unwrap();
    let view0: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let base_revision = view0["revision"].as_u64().unwrap();
    let dark_rect = NodeId::new();
    let locked_rect = NodeId::new();

    let tx = Transaction::new(
        base_revision,
        "Create Dark And Locked Rectangles",
        vec![
            EditorCommand::CreateRectangle {
                id: dark_rect,
                page_id,
                name: Some("Dark Box".into()),
                x: 200.0,
                y: 200.0,
                width: 160.0,
                height: 100.0,
                fill: RgbaColor::rgb(24, 24, 27),
            },
            EditorCommand::CreateRectangle {
                id: locked_rect,
                page_id,
                name: Some("Locked Box".into()),
                x: 500.0,
                y: 200.0,
                width: 120.0,
                height: 80.0,
                fill: RgbaColor::rgb(24, 24, 27),
            },
            EditorCommand::SetLocked {
                node_id: locked_rect,
                locked: true,
            },
        ],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&tx).unwrap())
        .unwrap();

    let cam: serde_json::Value =
        serde_json::from_str(&engine.camera_state_json().unwrap()).unwrap();

    // 1. White page background -> black arrow cursor; move onto dark rectangle -> white cursor
    let (white_x, white_y) = doc_to_css(&cam, 100.0, 100.0);
    let over_white: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(white_x, white_y).unwrap()).unwrap();
    assert_eq!(over_white["kind"], "arrow");
    assert_eq!(over_white["tone"], "black");

    let (dark_x, dark_y) = doc_to_css(&cam, 280.0, 250.0);
    // Selected movable rect interior shows move + white contrast over dark fill
    engine.select_node(Some(dark_rect.to_string())).unwrap();
    let over_dark: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(dark_x, dark_y).unwrap()).unwrap();
    assert_eq!(over_dark["kind"], "move");
    assert_eq!(over_dark["tone"], "white");

    // 2. Dark pasteboard outside page -> white contrast cursor
    let (pb_x, pb_y) = doc_to_css(&cam, -120.0, -40.0);
    let over_pb: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(pb_x, pb_y).unwrap()).unwrap();
    assert_eq!(over_pb["kind"], "arrow");
    assert_eq!(over_pb["tone"], "white");

    // 3. Tool switch to rectangle without moving -> crosshair synced to surface behind cursor
    engine.set_tool("rectangle");
    let rect_tool_white: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(white_x, white_y).unwrap()).unwrap();
    assert_eq!(rect_tool_white["kind"], "crosshair");
    assert_eq!(rect_tool_white["tone"], "black");
    let rect_tool_dark: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(dark_x, dark_y).unwrap()).unwrap();
    assert_eq!(rect_tool_dark["kind"], "crosshair");
    assert_eq!(rect_tool_dark["tone"], "white");
    engine.set_tool("select");

    // 4. Hold Space without moving, drag, then release -> hand_open -> hand_closed -> select tool cursor
    engine.set_space_pan(true);
    let hand_open: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(white_x, white_y).unwrap()).unwrap();
    assert_eq!(hand_open["kind"], "hand_open");
    engine.pointer_down(white_x, white_y, 0).unwrap();
    let hand_closed: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(white_x, white_y).unwrap()).unwrap();
    assert_eq!(hand_closed["kind"], "hand_closed");
    engine.pointer_up(white_x + 20.0, white_y).unwrap();
    engine.set_space_pan(false);
    let after_pan: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(white_x, white_y).unwrap()).unwrap();
    assert_eq!(after_pan["kind"], "arrow");

    // 5. Locked selected object must NEVER advertise move or resize
    engine.select_node(Some(locked_rect.to_string())).unwrap();
    let cam_now: serde_json::Value =
        serde_json::from_str(&engine.camera_state_json().unwrap()).unwrap();
    let (lk_x, lk_y) = doc_to_css(&cam_now, 560.0, 240.0);
    let over_locked: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(lk_x, lk_y).unwrap()).unwrap();
    assert_eq!(over_locked["kind"], "arrow");
    assert_eq!(over_locked["tone"], "white");

    // 6. Rotated resize handle (+35 deg) -> directional resize arrow matches screen angle; rotate zone -> rotate
    engine.select_node(Some(dark_rect.to_string())).unwrap();
    assert!(
        engine
            .transform_node_from_inspector(
                &dark_rect.to_string(),
                Some(10.1234),
                None,
                None,
                None,
                Some(35.0),
            )
            .unwrap()
    );
    let doc_rot: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!((doc_rot.node_pose(dark_rect).unwrap().x - 10.1234).abs() < 1e-12);

    // Edit ONLY width via Inspector helper -> X preserves exact 10.1234 and 1 undo reverts only width
    assert!(
        engine
            .transform_node_from_inspector(
                &dark_rect.to_string(),
                None,
                None,
                Some(200.0),
                None,
                None
            )
            .unwrap()
    );
    let doc_w: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!((doc_w.node_pose(dark_rect).unwrap().x - 10.1234).abs() < 1e-12);
    assert!((doc_w.node_pose(dark_rect).unwrap().width - 200.0).abs() < 1e-12);
    engine.undo().unwrap();
    let doc_u: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!((doc_u.node_pose(dark_rect).unwrap().width - 160.0).abs() < 1e-12);

    // Hover right-middle edge handle `(1.0, 0.5)` of rotated +35 deg rect -> angle_deg ~ 35 deg
    let world = doc_u.world_transform(dark_rect).unwrap();
    let pose = doc_u.node_pose(dark_rect).unwrap();
    let right_handle_doc = world * kurbo::Point::new(pose.width, pose.height * 0.5);
    let (rh_x, rh_y) = doc_to_css(&cam_now, right_handle_doc.x, right_handle_doc.y);
    let resize_cur: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(rh_x, rh_y).unwrap()).unwrap();
    assert_eq!(resize_cur["kind"], "resize");
    let angle_deg = resize_cur["angle_deg"].as_f64().unwrap();
    assert!((angle_deg - 35.0).abs() < 1e-3, "got {angle_deg}");

    // Hover rotation ring just outside top-right corner
    let tr_doc = world * kurbo::Point::new(pose.width, 0.0);
    let center_doc = world * kurbo::Point::new(pose.width * 0.5, pose.height * 0.5);
    let out_dir = (tr_doc - center_doc).normalize();
    let zoom = cam_now["zoom"].as_f64().unwrap();
    let rot_zone_doc = tr_doc + out_dir * (12.0 / zoom);
    let (rz_x, rz_y) = doc_to_css(&cam_now, rot_zone_doc.x, rot_zone_doc.y);
    let rot_cur: serde_json::Value =
        serde_json::from_str(&engine.canvas_cursor_json(rz_x, rz_y).unwrap()).unwrap();
    assert_eq!(rot_cur["kind"], "rotate");
}

#[test]
fn inspector_live_preview_updates_rendered_pixels_without_touching_history_or_journal() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(800.0, 600.0, 1.0).unwrap();
    engine.zoom_100().unwrap();

    let view0: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let page_id: NodeId = serde_json::from_value(view0["active_page_id"].clone()).unwrap();
    let rect_id = NodeId::new();

    let tx = Transaction::new(
        0,
        "Create Preview Target",
        vec![EditorCommand::CreateRectangle {
            id: rect_id,
            page_id,
            name: Some("Preview Box".into()),
            x: 100.0,
            y: 100.0,
            width: 80.0,
            height: 80.0,
            fill: RgbaColor::rgb(220, 40, 40),
        }],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&tx).unwrap())
        .unwrap();
    engine.select_node(Some(rect_id.to_string())).unwrap();

    let base_view: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let base_rev = base_view["revision"].as_u64().unwrap();
    let base_undo_label = base_view["undo_label"].as_str().map(str::to_owned);
    let base_dirty = base_view["dirty"].as_bool().unwrap();
    let base_journal = engine.pending_journal_count();
    let base_doc_json = engine.export_document_json().unwrap();
    let baseline_rgba = engine.render_cpu_rgba_snapshot();

    let cam: serde_json::Value =
        serde_json::from_str(&engine.camera_state_json().unwrap()).unwrap();
    let (sample_x, sample_y) = doc_to_css(&cam, 240.0, 140.0);
    let px_idx = ((sample_y.round() as usize) * 800 + (sample_x.round() as usize)) * 4;
    let base_pixel = &baseline_rgba[px_idx..px_idx + 4];
    // (240, 140) is initially the infinite canvas background (232 gray)
    // outside the (100..180) rect on the default infinite page.
    assert_eq!(base_pixel, &[232, 232, 232, 255]);

    // Live-preview expanding width from 80 -> 200 so (240, 140) becomes covered by red rect.
    assert!(
        engine
            .preview_inspector_transform(&rect_id.to_string(), None, None, Some(200.0), None, None,)
            .unwrap()
    );
    let preview_width_rgba = engine.render_cpu_rgba_snapshot();
    assert_eq!(&preview_width_rgba[px_idx..px_idx + 4], &[220, 40, 40, 255]);

    // Zero side-effects on committed state, revision, undo stack, dirty flag, or recovery journal.
    let mid_view: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(mid_view["revision"].as_u64().unwrap(), base_rev);
    assert_eq!(
        mid_view["undo_label"].as_str().map(str::to_owned),
        base_undo_label
    );
    assert_eq!(mid_view["dirty"].as_bool().unwrap(), base_dirty);
    assert_eq!(engine.pending_journal_count(), base_journal);
    assert_eq!(engine.export_document_json().unwrap(), base_doc_json);

    // Live-preview fill color change via command JSON at committed center (140, 140).
    let (center_x, center_y) = doc_to_css(&cam, 140.0, 140.0);
    let center_idx = ((center_y.round() as usize) * 800 + (center_x.round() as usize)) * 4;
    let fill_preview = vec![EditorCommand::SetFill {
        node_ids: vec![rect_id],
        fill: RgbaColor::rgb(20, 180, 90),
    }];
    assert!(
        engine
            .preview_inspector_commands_json(&serde_json::to_string(&fill_preview).unwrap())
            .unwrap()
    );
    let preview_fill_rgba = engine.render_cpu_rgba_snapshot();
    assert_eq!(
        &preview_fill_rgba[center_idx..center_idx + 4],
        &[20, 180, 90, 255]
    );
    assert_eq!(engine.pending_journal_count(), base_journal);

    // Cancelling (e.g. Escape) restores exact committed pixel buffer cleanly.
    assert!(engine.clear_inspector_preview().unwrap());
    assert_eq!(engine.render_cpu_rgba_snapshot(), baseline_rgba);
}
