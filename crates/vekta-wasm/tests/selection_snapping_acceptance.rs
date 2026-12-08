use kurbo::Point;
use vekta_core::math::transformed_aabb;
use vekta_core::{Document, EditorCommand, GuideAxis, Node, NodeId, RgbaColor, Transaction};
use vekta_wasm::VektaWasmEngine;

#[derive(serde::Deserialize)]
struct CamJson {
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
}

fn doc_to_css(engine: &VektaWasmEngine, pt: Point) -> (f64, f64) {
    let cam: CamJson = serde_json::from_str(&engine.camera_state_json().unwrap()).unwrap();
    (cam.pan_x + pt.x * cam.zoom, cam.pan_y + pt.y * cam.zoom)
}

#[test]
fn anchor_live_drag_snap_in_90_deg_rotated_translated_frame_1_undo() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1400.0, 900.0, 1.0).unwrap();
    engine.zoom_100().unwrap();

    let view0: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let page_id: NodeId = serde_json::from_value(view0["active_page_id"].clone()).unwrap();
    let frame_id = NodeId::new();
    let r1_id = NodeId::new();
    let r2_id = NodeId::new();
    let guide_id = NodeId::new();

    let setup = Transaction::new(
        0,
        "Create Rotated 90 Frame + Two Rects",
        vec![
            EditorCommand::CreateFrame {
                id: frame_id,
                parent_id: page_id,
                name: Some("Frame 90".into()),
                x: 400.0,
                y: 300.0,
                width: 240.0,
                height: 160.0,
                rotation_deg: 90.0,
                fill: Some(RgbaColor::WHITE),
                clip_content: false,
            },
            EditorCommand::CreateRectangle {
                id: r1_id,
                page_id: frame_id,
                name: Some("R1".into()),
                x: 30.0,
                y: 40.0,
                width: 60.0,
                height: 40.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateRectangle {
                id: r2_id,
                page_id: frame_id,
                name: Some("R2".into()),
                x: 120.0,
                y: 60.0,
                width: 50.0,
                height: 30.0,
                fill: RgbaColor::BLACK,
            },
        ],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&setup).unwrap())
        .unwrap();

    let doc0: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let r1_corners_before = doc0.world_corners(r1_id).unwrap();
    let r2_corners_before = doc0.world_corners(r2_id).unwrap();
    let union_aabb = transformed_aabb(doc0.world_transform(r1_id).unwrap(), 60.0, 40.0).union(
        transformed_aabb(doc0.world_transform(r2_id).unwrap(), 50.0, 30.0),
    );

    // Place vertical guide at union_aabb.x1 + 10.0 so dragging right +7.5 snaps to exact +10.0
    let guide_tx = Transaction::new(
        1,
        "Create Vertical Guide",
        vec![EditorCommand::CreateGuide {
            id: guide_id,
            page_id,
            axis: GuideAxis::Vertical,
            position: union_aabb.x1 + 10.0,
        }],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&guide_tx).unwrap())
        .unwrap();
    engine.ack_journal_revision(&doc0.id.to_string(), 2);
    assert_eq!(engine.pending_journal_count(), 0);

    // Double-click inside frame over R1 -> enters frame scope and selects R1
    let r1_center = doc0.world_transform(r1_id).unwrap() * Point::new(30.0, 20.0);
    let (r1_cx, r1_cy) = doc_to_css(&engine, r1_center);
    engine
        .pointer_down_ex(r1_cx, r1_cy, 0, false, false, false, 2)
        .unwrap();
    engine
        .pointer_up_ex(r1_cx, r1_cy, false, false, false)
        .unwrap();
    let v_scope: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(
        v_scope["editing_scope_id"].as_str().unwrap(),
        frame_id.to_string()
    );

    // Shift+Click R2 -> both R1 and R2 selected in Frame scope
    let r2_center = doc0.world_transform(r2_id).unwrap() * Point::new(25.0, 15.0);
    let (r2_cx, r2_cy) = doc_to_css(&engine, r2_center);
    engine
        .pointer_down_ex(r2_cx, r2_cy, 0, true, false, false, 1)
        .unwrap();
    engine
        .pointer_up_ex(r2_cx, r2_cy, true, false, false)
        .unwrap();
    let v_sel: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(v_sel["selection"].as_array().unwrap().len(), 2);

    // Drag both +7.5 page units right -> snaps to guide at exact +10.0 page units right
    engine
        .pointer_down_ex(r1_cx, r1_cy, 0, false, false, false, 1)
        .unwrap();
    engine
        .pointer_move_ex(r1_cx + 7.5, r1_cy, false, false, false)
        .unwrap();
    assert_eq!(engine.pending_journal_count(), 0);
    let up: serde_json::Value = serde_json::from_str(
        &engine
            .pointer_up_ex(r1_cx + 7.5, r1_cy, false, false, false)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(up["committed"], true);
    assert_eq!(engine.pending_journal_count(), 1);

    let doc_after: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let Node::Rect(r1_after) = &doc_after.nodes[&r1_id] else {
        panic!("expected r1");
    };
    let Node::Rect(r2_after) = &doc_after.nodes[&r2_id] else {
        panic!("expected r2");
    };
    assert!((r1_after.y - 30.0).abs() < 1e-6);
    assert!((r2_after.y - 50.0).abs() < 1e-6);

    let r1_corners_after = doc_after.world_corners(r1_id).unwrap();
    let r2_corners_after = doc_after.world_corners(r2_id).unwrap();
    for i in 0..4 {
        assert!((r1_corners_after[i].x - (r1_corners_before[i].x + 10.0)).abs() < 1e-6);
        assert!((r1_corners_after[i].y - r1_corners_before[i].y).abs() < 1e-6);
        assert!((r2_corners_after[i].x - (r2_corners_before[i].x + 10.0)).abs() < 1e-6);
        assert!((r2_corners_after[i].y - r2_corners_before[i].y).abs() < 1e-6);
    }

    // 1 Undo restores both rects simultaneously; Redo reapplies
    engine.undo().unwrap();
    let doc_undone: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let Node::Rect(r1_u) = &doc_undone.nodes[&r1_id] else {
        panic!("expected r1");
    };
    let Node::Rect(r2_u) = &doc_undone.nodes[&r2_id] else {
        panic!("expected r2");
    };
    assert!((r1_u.y - 40.0).abs() < 1e-6);
    assert!((r2_u.y - 60.0).abs() < 1e-6);

    engine.redo().unwrap();
    let doc_redone: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let Node::Rect(r1_r) = &doc_redone.nodes[&r1_id] else {
        panic!("expected r1");
    };
    assert!((r1_r.y - 30.0).abs() < 1e-6);

    // Escape exits frame scope cleanly back to page scope without dirtying revision
    let rev_before_exit = doc_redone.revision;
    assert!(engine.exit_scope().unwrap());
    let v_exited: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(
        v_exited["editing_scope_id"].as_str().unwrap(),
        page_id.to_string()
    );
    assert_eq!(v_exited["revision"], rev_before_exit);
}

#[test]
fn zoom_50_and_200_snap_threshold_and_dynamic_ctrl_bypass() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1400.0, 900.0, 1.0).unwrap();

    let view0: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let page_id: NodeId = serde_json::from_value(view0["active_page_id"].clone()).unwrap();
    let rect_id = NodeId::new();
    let guide_id = NodeId::new();

    let setup = Transaction::new(
        0,
        "Snap Zoom Test Setup",
        vec![
            EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 100.0,
                y: 120.0,
                width: 60.0,
                height: 60.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateGuide {
                id: guide_id,
                page_id,
                axis: GuideAxis::Vertical,
                position: 300.0,
            },
        ],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&setup).unwrap())
        .unwrap();

    // 50% zoom -> 6 CSS px threshold == 12.0 doc units
    engine.zoom_to_at(0.0, 0.0, 0.5).unwrap();
    let (start_x, start_y) = doc_to_css(&engine, Point::new(130.0, 150.0));
    engine
        .pointer_down_ex(start_x, start_y, 0, false, false, false, 1)
        .unwrap();
    // Move +190 doc units (+95 CSS px at 0.5 zoom): left edge at 290, 10 <= 12 units from 300 -> snaps to 300
    engine
        .pointer_up_ex(start_x + 95.0, start_y, false, false, false)
        .unwrap();
    let doc50: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!((doc50.node_pose(rect_id).unwrap().x - 300.0).abs() < 1e-6);

    // Undo and zoom to 200% -> 6 CSS px threshold == 3.0 doc units
    engine.undo().unwrap();
    engine.zoom_to_at(0.0, 0.0, 2.0).unwrap();
    let (start_x2, start_y2) = doc_to_css(&engine, Point::new(130.0, 150.0));

    // +196 doc units (4.0 > 3.0 away) does NOT snap
    engine
        .pointer_down_ex(start_x2, start_y2, 0, false, false, false, 1)
        .unwrap();
    engine
        .pointer_up_ex(start_x2 + 196.0 * 2.0, start_y2, false, false, false)
        .unwrap();
    let doc200_miss: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!((doc200_miss.node_pose(rect_id).unwrap().x - 296.0).abs() < 1e-6);

    // Undo, then +198 doc units (2.0 <= 3.0) with Ctrl held dynamically bypasses snap!
    engine.undo().unwrap();
    engine
        .pointer_down_ex(start_x2, start_y2, 0, false, false, false, 1)
        .unwrap();
    engine
        .pointer_move_ex(start_x2 + 198.0 * 2.0, start_y2, false, true, false)
        .unwrap();
    engine
        .pointer_up_ex(start_x2 + 198.0 * 2.0, start_y2, false, true, false)
        .unwrap();
    let doc_ctrl: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!((doc_ctrl.node_pose(rect_id).unwrap().x - 298.0).abs() < 1e-6);
}

#[test]
fn obb_8_handle_resize_fixed_opposite_corner_and_15_deg_rotate_escape_cancel() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1200.0, 800.0, 1.0).unwrap();
    engine.zoom_100().unwrap();

    let view0: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let page_id: NodeId = serde_json::from_value(view0["active_page_id"].clone()).unwrap();
    let rect_id = NodeId::new();

    let setup = Transaction::new(
        0,
        "Create 35° Rect",
        vec![
            EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 200.0,
                y: 200.0,
                width: 120.0,
                height: 80.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::SetNodeTransform {
                node_id: rect_id,
                x: 200.0,
                y: 200.0,
                width: 120.0,
                height: 80.0,
                rotation_deg: 35.0,
            },
        ],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&setup).unwrap())
        .unwrap();

    let doc0: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let corners0 = doc0.world_corners(rect_id).unwrap();
    let tl0 = corners0[0];
    let br0 = corners0[2];

    // Grab Bottom-Right handle and drag +40, +25
    let (br_css_x, br_css_y) = doc_to_css(&engine, br0);
    let down_res: serde_json::Value = serde_json::from_str(
        &engine
            .pointer_down_ex(br_css_x, br_css_y, 0, false, false, false, 1)
            .unwrap(),
    )
    .unwrap();
    assert_ne!(down_res["cursor"], "move");
    assert_ne!(down_res["cursor"], "default");
    engine
        .pointer_move_ex(br_css_x + 40.0, br_css_y + 25.0, false, false, false)
        .unwrap();
    let up_res: serde_json::Value = serde_json::from_str(
        &engine
            .pointer_up_ex(br_css_x + 40.0, br_css_y + 25.0, false, false, false)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(up_res["committed"], true);

    let doc_resized: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let tl_after = doc_resized.world_corners(rect_id).unwrap()[0];
    assert!((tl_after.x - tl0.x).abs() < 1e-6);
    assert!((tl_after.y - tl0.y).abs() < 1e-6);
    assert!(doc_resized.node_pose(rect_id).unwrap().width > 120.0);

    // Grab outside TR corner rotate zone -> hover cursor is grab, Escape cancels live preview
    let tr_rot_world = doc_resized.world_transform(rect_id).unwrap()
        * Point::new(doc_resized.node_pose(rect_id).unwrap().width + 8.0, -8.0);
    let (rot_css_x, rot_css_y) = doc_to_css(&engine, tr_rot_world);
    assert_eq!(engine.hover_cursor(rot_css_x, rot_css_y), "grab");

    let rev_before_rot = doc_resized.revision;
    engine
        .pointer_down_ex(rot_css_x, rot_css_y, 0, true, false, false, 1)
        .unwrap();
    engine
        .pointer_move_ex(rot_css_x + 35.0, rot_css_y + 45.0, true, false, false)
        .unwrap();
    assert!(engine.cancel_gesture().unwrap());
    let doc_canceled: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert_eq!(doc_canceled.revision, rev_before_rot);

    // Complete Shift-constrained rotation -> snaps cleanly to 15° increment
    engine
        .pointer_down_ex(rot_css_x, rot_css_y, 0, true, false, false, 1)
        .unwrap();
    engine
        .pointer_up_ex(rot_css_x + 35.0, rot_css_y + 45.0, true, false, false)
        .unwrap();
    let doc_rotated: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let rot = doc_rotated.node_pose(rect_id).unwrap().rotation_deg;
    let rem = rot.rem_euclid(15.0);
    assert!(rem < 1e-6 || (15.0 - rem).abs() < 1e-6, "rot={rot}");
}

#[test]
fn ctrl_click_deepest_marquee_and_ruler_guide_interactions() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1200.0, 800.0, 1.0).unwrap();
    engine.zoom_100().unwrap();

    let view0: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let page_id: NodeId = serde_json::from_value(view0["active_page_id"].clone()).unwrap();
    let frame_id = NodeId::new();
    let deep_id = NodeId::new();
    let sib_id = NodeId::new();

    let setup = Transaction::new(
        0,
        "Nested Scope & Marquee Setup",
        vec![
            EditorCommand::CreateFrame {
                id: frame_id,
                parent_id: page_id,
                name: Some("F".into()),
                x: 100.0,
                y: 100.0,
                width: 220.0,
                height: 180.0,
                rotation_deg: 0.0,
                fill: Some(RgbaColor::WHITE),
                clip_content: false,
            },
            EditorCommand::CreateRectangle {
                id: deep_id,
                page_id: frame_id,
                name: Some("Deep".into()),
                x: 30.0,
                y: 40.0,
                width: 60.0,
                height: 50.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateRectangle {
                id: sib_id,
                page_id,
                name: Some("Sib".into()),
                x: 420.0,
                y: 120.0,
                width: 80.0,
                height: 60.0,
                fill: RgbaColor::BLACK,
            },
        ],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&setup).unwrap())
        .unwrap();

    // Ctrl+Click directly selects deep_id on pointer_down
    let (deep_cx, deep_cy) = doc_to_css(&engine, Point::new(160.0, 165.0));
    engine
        .pointer_down_ex(deep_cx, deep_cy, 0, false, true, false, 1)
        .unwrap();
    let v_ctrl: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(
        v_ctrl["selection"][0].as_str().unwrap(),
        deep_id.to_string()
    );
    engine
        .pointer_up_ex(deep_cx, deep_cy, false, true, false)
        .unwrap();

    // Marquee drag covering both frame_id and sib_id selects both in Page scope
    let (m0x, m0y) = doc_to_css(&engine, Point::new(50.0, 50.0));
    let (m1x, m1y) = doc_to_css(&engine, Point::new(520.0, 300.0));
    engine
        .pointer_down_ex(m0x, m0y, 0, false, false, false, 1)
        .unwrap();
    engine
        .pointer_move_ex(m1x, m1y, false, false, false)
        .unwrap();
    engine.pointer_up_ex(m1x, m1y, false, false, false).unwrap();
    let v_marq: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(v_marq["selection"].as_array().unwrap().len(), 2);

    // Ruler drag creates a guide, dragging it back to ruler (< 0) deletes it cleanly
    let (gx, gy) = doc_to_css(&engine, Point::new(260.0, 200.0));
    engine.start_ruler_guide("vertical", gx, -10.0).unwrap();
    engine.move_ruler_guide(gx, gy).unwrap();
    assert!(engine.finish_ruler_guide(gx, gy).unwrap());
    let doc_g: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert_eq!(doc_g.page_node(page_id).unwrap().guides.len(), 1);

    // Grab the guide at (gx, gy) and drag back onto left vertical ruler (css_x = -8.0) -> deletes
    engine
        .pointer_down_ex(gx, gy, 0, false, false, false, 1)
        .unwrap();
    engine
        .pointer_move_ex(-8.0, gy, false, false, false)
        .unwrap();
    engine.pointer_up_ex(-8.0, gy, false, false, false).unwrap();
    let doc_after_del: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!(doc_after_del.page_node(page_id).unwrap().guides.is_empty());
}

#[test]
fn selected_rectangle_behind_overlapping_frame_drags_on_drag_and_selects_frame_on_click() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1200.0, 800.0, 1.0).unwrap();
    engine.zoom_100().unwrap();

    let view0: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let page_id: NodeId = serde_json::from_value(view0["active_page_id"].clone()).unwrap();
    let rect_id = NodeId::new();
    let frame_id = NodeId::new();

    let setup = Transaction::new(
        0,
        "Create Overlapping Rect And Frame",
        vec![
            EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: Some("Rectangle 1".into()),
                x: 120.0,
                y: 120.0,
                width: 120.0,
                height: 80.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateFrame {
                id: frame_id,
                parent_id: page_id,
                name: Some("Frame 1".into()),
                x: 80.0,
                y: 80.0,
                width: 240.0,
                height: 180.0,
                rotation_deg: 0.0,
                fill: Some(RgbaColor::rgba(228, 228, 231, 102)),
                clip_content: false,
            },
        ],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&setup).unwrap())
        .unwrap();

    // 1. Select Rectangle 1 via Layers, press at overlap center, and release in place -> selects Frame 1
    engine.select_node(Some(rect_id.to_string())).unwrap();
    let (ov_x, ov_y) = doc_to_css(&engine, Point::new(180.0, 160.0));
    engine
        .pointer_down_ex(ov_x, ov_y, 0, false, false, false, 1)
        .unwrap();
    engine
        .pointer_up_ex(ov_x + 0.5, ov_y + 0.5, false, false, false)
        .unwrap();

    let v_after_click: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(
        v_after_click["selection"],
        serde_json::json!([frame_id.to_string()])
    );
    let doc_after_click: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!((doc_after_click.node_pose(rect_id).unwrap().x - 120.0).abs() < 1e-9);

    // 2. Re-select Rectangle 1 and drag from the EXACT same overlap point -> moves Rectangle 1 cleanly
    engine.select_node(Some(rect_id.to_string())).unwrap();
    engine
        .pointer_down_ex(ov_x, ov_y, 0, false, false, false, 1)
        .unwrap();
    engine
        .pointer_move_ex(ov_x + 30.0, ov_y + 20.0, false, true, false)
        .unwrap();
    let drag_up: serde_json::Value = serde_json::from_str(
        &engine
            .pointer_up_ex(ov_x + 30.0, ov_y + 20.0, false, true, false)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(drag_up["committed"], true);

    let v_after_drag: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(
        v_after_drag["selection"],
        serde_json::json!([rect_id.to_string()])
    );
    let doc_after_drag: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!((doc_after_drag.node_pose(rect_id).unwrap().x - 150.0).abs() < 1e-6);
    assert!((doc_after_drag.node_pose(rect_id).unwrap().y - 140.0).abs() < 1e-6);
    assert!((doc_after_drag.node_pose(frame_id).unwrap().x - 80.0).abs() < 1e-9);

    // One undo restores Rectangle 1 back to (120, 120)
    engine.undo().unwrap();
    let doc_undo: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!((doc_undo.node_pose(rect_id).unwrap().x - 120.0).abs() < 1e-9);

    // 3. Threshold is screen-pixel invariant across zooms:
    // At 50% zoom, 2.0 doc units == 1.0 screen px (< 1.5) -> click selects Frame 1
    engine.zoom_step(-1).unwrap();
    engine.zoom_step(-1).unwrap();
    engine.select_node(Some(rect_id.to_string())).unwrap();
    let cam50: serde_json::Value =
        serde_json::from_str(&engine.camera_state_json().unwrap()).unwrap();
    let zoom50 = cam50["zoom"].as_f64().unwrap();
    let (ov50_x, ov50_y) = doc_to_css(&engine, Point::new(180.0, 160.0));
    engine
        .pointer_down_ex(ov50_x, ov50_y, 0, false, false, false, 1)
        .unwrap();
    engine
        .pointer_up_ex(ov50_x + 1.0, ov50_y, false, false, false)
        .unwrap();
    let v_zoom50: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert!(zoom50 < 1.0);
    assert_eq!(
        v_zoom50["selection"],
        serde_json::json!([frame_id.to_string()])
    );

    // At 200% zoom, 2.0 screen px (1.0 doc unit >= 1.5 screen px) -> drags Rectangle 1
    engine.zoom_100().unwrap();
    engine.zoom_step(1).unwrap();
    engine.zoom_step(1).unwrap();
    engine.select_node(Some(rect_id.to_string())).unwrap();
    let cam200: serde_json::Value =
        serde_json::from_str(&engine.camera_state_json().unwrap()).unwrap();
    let zoom200 = cam200["zoom"].as_f64().unwrap();
    let (ov200_x, ov200_y) = doc_to_css(&engine, Point::new(180.0, 160.0));
    engine
        .pointer_down_ex(ov200_x, ov200_y, 0, false, false, false, 1)
        .unwrap();
    engine
        .pointer_move_ex(ov200_x + 2.0, ov200_y, false, true, false)
        .unwrap();
    engine
        .pointer_up_ex(ov200_x + 2.0, ov200_y, false, true, false)
        .unwrap();
    let v_zoom200: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert!(zoom200 > 1.0);
    assert_eq!(
        v_zoom200["selection"],
        serde_json::json!([rect_id.to_string()])
    );
}
