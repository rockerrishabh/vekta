use kurbo::Point;
use vekta_core::{Document, EditorCommand, Node, NodeId, RgbaColor, Transaction};
use vekta_wasm::VektaWasmEngine;

#[test]
fn reparent_30_frame_to_minus_20_group_ungroup_page_switch_1_undo() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1280.0, 800.0, 1.0).unwrap();
    engine.zoom_100().unwrap();

    let view0: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let page1_id: NodeId = serde_json::from_value(view0["active_page_id"].clone()).unwrap();

    // Create Page 2, switch without dirtying Document, reorder pages, test last-page guard
    let page2_str = engine
        .create_page(Some("Assets".into()), Some("legacy_bounded".to_string()))
        .unwrap();
    let _: NodeId = serde_json::from_str(&format!("\"{page2_str}\"")).unwrap();
    let doc_on_p2 = engine.export_document_json().unwrap();
    let rev_before_switch = serde_json::from_str::<serde_json::Value>(
        &engine.view_state_json().unwrap(),
    )
    .unwrap()["revision"]
        .as_u64()
        .unwrap();

    engine.switch_page(&page1_id.to_string()).unwrap();
    let v_after_switch: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(v_after_switch["active_page_id"], page1_id.to_string());
    assert_eq!(v_after_switch["revision"], rev_before_switch);
    assert_eq!(engine.export_document_json().unwrap(), doc_on_p2);

    // Reorder Page 2 to index 0, undo back
    engine.reorder_page(&page2_str, 0).unwrap();
    let v_reordered: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(v_reordered["pages"][0]["id"], page2_str);
    engine.undo().unwrap();
    let v_unreordered: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(v_unreordered["pages"][0]["id"], page1_id.to_string());

    // Delete Page 2 succeeds cleanly leaving 1 page; verify last-page guard in EditorSession
    engine.delete_page(&page2_str).unwrap();
    let v_one_page: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert_eq!(v_one_page["pages"].as_array().unwrap().len(), 1);
    let one_doc: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let mut guard_session = vekta_core::EditorSession::from_document(one_doc, true);
    let last_err = guard_session
        .apply_transaction(Transaction::new(
            guard_session.revision(),
            "Delete Last Page",
            vec![EditorCommand::DeletePage { page_id: page1_id }],
        ))
        .unwrap_err();
    assert!(matches!(
        last_err,
        vekta_core::CoreError::CannotDeleteLastPage
    ));

    // Setup +30° Frame containing Mover, plus -20° Group containing Sibling on Page 1
    let v_cur: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let cur_rev = v_cur["revision"].as_u64().unwrap();
    let f30_id = NodeId::new();
    let mover_id = NodeId::new();
    let grp_id = NodeId::new();
    let sib_id = NodeId::new();

    let setup = Transaction::new(
        cur_rev,
        "Create +30 Frame and -20 Group",
        vec![
            EditorCommand::CreateFrame {
                id: f30_id,
                parent_id: page1_id,
                name: Some("Frame +30".into()),
                x: 150.0,
                y: 120.0,
                width: 220.0,
                height: 160.0,
                rotation_deg: 30.0,
                fill: Some(RgbaColor::WHITE),
                clip_content: false,
            },
            EditorCommand::CreateRectangle {
                id: mover_id,
                page_id: f30_id,
                name: Some("Mover".into()),
                x: 35.0,
                y: 45.0,
                width: 70.0,
                height: 45.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateRectangle {
                id: sib_id,
                page_id: page1_id,
                name: Some("Sibling".into()),
                x: 520.0,
                y: 300.0,
                width: 90.0,
                height: 55.0,
                fill: RgbaColor::BLACK,
            },
            EditorCommand::CreateGroup {
                id: grp_id,
                parent_id: page1_id,
                name: Some("Group -20".into()),
                child_ids: vec![sib_id],
            },
        ],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&setup).unwrap())
        .unwrap();

    let doc_tmp: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let Node::Group(g_info) = &doc_tmp.nodes[&grp_id] else {
        panic!("expected group");
    };
    let rot_tx = Transaction::new(
        doc_tmp.revision,
        "Rotate Group -20",
        vec![EditorCommand::SetNodeTransform {
            node_id: grp_id,
            x: g_info.x,
            y: g_info.y,
            width: g_info.width,
            height: g_info.height,
            rotation_deg: -20.0,
        }],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&rot_tx).unwrap())
        .unwrap();

    let doc_before: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let mover_corners_before = doc_before.world_corners(mover_id).unwrap();
    let sib_corners_before = doc_before.world_corners(sib_id).unwrap();

    // Reparent Mover from +30° Frame into -20° Group -> world corners & sibling stay fixed within 1e-6
    engine
        .reparent_nodes(
            &serde_json::to_string(&vec![mover_id]).unwrap(),
            &grp_id.to_string(),
            None,
        )
        .unwrap();

    let doc_after_reparent: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let mover_corners_after = doc_after_reparent.world_corners(mover_id).unwrap();
    let sib_corners_after = doc_after_reparent.world_corners(sib_id).unwrap();
    for i in 0..4 {
        assert!((mover_corners_after[i].x - mover_corners_before[i].x).abs() < 1e-6);
        assert!((mover_corners_after[i].y - mover_corners_before[i].y).abs() < 1e-6);
        assert!((sib_corners_after[i].x - sib_corners_before[i].x).abs() < 1e-6);
        assert!((sib_corners_after[i].y - sib_corners_before[i].y).abs() < 1e-6);
    }

    // 1 Undo restores Mover back inside +30° Frame; Redo moves it back into -20° Group
    engine.undo().unwrap();
    let doc_undone: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert_eq!(doc_undone.parent_of(mover_id), Some(f30_id));
    engine.redo().unwrap();
    let doc_redone: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert_eq!(doc_redone.parent_of(mover_id), Some(grp_id));

    // Select Group and Ungroup -> children inserted at group's former layer index in original order
    let group_idx = match &doc_redone.nodes[&page1_id] {
        Node::Page(p) => p.children.iter().position(|&id| id == grp_id).unwrap(),
        _ => unreachable!(),
    };
    engine.select_node(Some(grp_id.to_string())).unwrap();
    assert!(engine.ungroup_selection().unwrap());

    let doc_ungrouped: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    match &doc_ungrouped.nodes[&page1_id] {
        Node::Page(p) => {
            assert_eq!(p.children[group_idx], sib_id);
            assert_eq!(p.children[group_idx + 1], mover_id);
        }
        _ => unreachable!(),
    }
    let mover_corners_ungrouped = doc_ungrouped.world_corners(mover_id).unwrap();
    for i in 0..4 {
        assert!((mover_corners_ungrouped[i].x - mover_corners_before[i].x).abs() < 1e-6);
        assert!((mover_corners_ungrouped[i].y - mover_corners_before[i].y).abs() < 1e-6);
    }

    // Undo Ungroup in 1 step restores group and parent relationship
    engine.undo().unwrap();
    let doc_final: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert!(doc_final.nodes.contains_key(&grp_id));
    assert_eq!(doc_final.parent_of(mover_id), Some(grp_id));
}

#[test]
fn frame_tool_mixed_parent_group_and_lock_hide_rules() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1280.0, 800.0, 1.0).unwrap();
    engine.zoom_100().unwrap();

    // Draw Frame with Frame tool
    engine.set_tool("frame");
    engine
        .pointer_down_ex(120.0, 120.0, 0, false, false, false, 1)
        .unwrap();
    let up: serde_json::Value = serde_json::from_str(
        &engine
            .pointer_up_ex(420.0, 340.0, false, false, false)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(up["committed"], true);
    assert_eq!(up["active_tool"], "select");

    let v1: serde_json::Value = serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let frame_id: NodeId = serde_json::from_value(v1["selection"][0].clone()).unwrap();
    let page_id: NodeId = serde_json::from_value(v1["active_page_id"].clone()).unwrap();
    assert_eq!(v1["selected_node"]["kind"], "frame");

    // Add child rect inside frame and sibling rect on page, group mixed-parent selection
    let child_id = NodeId::new();
    let sib_id = NodeId::new();
    let add_tx = Transaction::new(
        1,
        "Add Rects",
        vec![
            EditorCommand::CreateRectangle {
                id: child_id,
                page_id: frame_id,
                name: Some("Inner".into()),
                x: 20.0,
                y: 25.0,
                width: 60.0,
                height: 40.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateRectangle {
                id: sib_id,
                page_id,
                name: Some("Outer".into()),
                x: 500.0,
                y: 200.0,
                width: 70.0,
                height: 50.0,
                fill: RgbaColor::BLACK,
            },
        ],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&add_tx).unwrap())
        .unwrap();

    let doc_pre: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let inner_corners = doc_pre.world_corners(child_id).unwrap();

    // Select both mixed-parent items and Group in 1 undoable step
    engine
        .toggle_select_node(&child_id.to_string(), false)
        .unwrap();
    engine
        .toggle_select_node(&sib_id.to_string(), true)
        .unwrap();
    assert!(engine.group_selection().unwrap());

    let doc_grouped: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    let inner_after_group = doc_grouped.world_corners(child_id).unwrap();
    for i in 0..4 {
        assert!((inner_after_group[i].x - inner_corners[i].x).abs() < 1e-6);
        assert!((inner_after_group[i].y - inner_corners[i].y).abs() < 1e-6);
    }
    engine.undo().unwrap();

    // Test lock/hide semantics on canvas hit test vs Layers panel
    let cam: serde_json::Value =
        serde_json::from_str(&engine.camera_state_json().unwrap()).unwrap();
    let pan_x = cam["pan_x"].as_f64().unwrap();
    let pan_y = cam["pan_y"].as_f64().unwrap();
    let sib_center = Point::new(pan_x + 535.0, pan_y + 225.0);

    let v_pre_lock: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let lock_tx = Transaction::new(
        v_pre_lock["revision"].as_u64().unwrap(),
        "Lock Sibling",
        vec![EditorCommand::SetLocked {
            node_id: sib_id,
            locked: true,
        }],
    );
    engine
        .apply_transaction_json(&serde_json::to_string(&lock_tx).unwrap())
        .unwrap();
    engine.select_node(None).unwrap();
    engine
        .pointer_down_ex(sib_center.x, sib_center.y, 0, false, false, false, 1)
        .unwrap();
    engine
        .pointer_up_ex(sib_center.x, sib_center.y, false, false, false)
        .unwrap();
    let v_locked: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    assert!(v_locked["selection"].as_array().unwrap().is_empty());
    assert!(
        v_locked["layers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["id"] == sib_id.to_string() && l["locked"] == true)
    );
}
