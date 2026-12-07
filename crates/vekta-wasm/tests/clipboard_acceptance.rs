use vekta_core::{Document, EditorCommand, Node, NodeId, RgbaColor, Transaction};
use vekta_wasm::VektaWasmEngine;

#[test]
fn cross_document_copy_paste_into_rotated_frame_duplicate_and_unsupported_noop() {
    // 1. Source document with a rotated Group holding 2 child rectangles
    let mut engine_a = VektaWasmEngine::new();
    engine_a.resize(1280.0, 800.0, 1.0).unwrap();

    let view_a: serde_json::Value =
        serde_json::from_str(&engine_a.view_state_json().unwrap()).unwrap();
    let page_a: NodeId = serde_json::from_value(view_a["active_page_id"].clone()).unwrap();
    let r1 = NodeId::new();
    let r2 = NodeId::new();
    let grp = NodeId::new();

    let setup_a = Transaction::new(
        0,
        "Setup Source Group",
        vec![
            EditorCommand::CreateRectangle {
                id: r1,
                page_id: page_a,
                name: Some("Box 1".into()),
                x: 120.0,
                y: 90.0,
                width: 80.0,
                height: 50.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateRectangle {
                id: r2,
                page_id: page_a,
                name: Some("Box 2".into()),
                x: 220.0,
                y: 160.0,
                width: 60.0,
                height: 40.0,
                fill: RgbaColor::BLACK,
            },
            EditorCommand::CreateGroup {
                id: grp,
                parent_id: page_a,
                name: Some("Source Group".into()),
                child_ids: vec![r1, r2],
            },
        ],
    );
    engine_a
        .apply_transaction_json(&serde_json::to_string(&setup_a).unwrap())
        .unwrap();

    let doc_a0: Document = serde_json::from_str(&engine_a.export_document_json().unwrap()).unwrap();
    let g_pose = doc_a0.node_pose(grp).unwrap();
    let rot_a = Transaction::new(
        1,
        "Rotate Group +25",
        vec![EditorCommand::SetNodeTransform {
            node_id: grp,
            x: g_pose.x,
            y: g_pose.y,
            width: g_pose.width,
            height: g_pose.height,
            rotation_deg: 25.0,
        }],
    );
    engine_a
        .apply_transaction_json(&serde_json::to_string(&rot_a).unwrap())
        .unwrap();

    engine_a.select_node(Some(grp.to_string())).unwrap();
    let clipboard_json = engine_a
        .copy_selection_json()
        .unwrap()
        .expect("copy must produce versioned payload");

    let doc_a: Document = serde_json::from_str(&engine_a.export_document_json().unwrap()).unwrap();
    let src_grp_corners = doc_a.world_corners(grp).unwrap();
    let src_r1_corners = doc_a.world_corners(r1).unwrap();
    let src_r2_corners = doc_a.world_corners(r2).unwrap();

    // 2. Destination document with a -35 deg rotated Frame entered as editing scope
    let mut engine_b = VektaWasmEngine::new();
    engine_b.resize(1280.0, 800.0, 1.0).unwrap();
    let view_b0: serde_json::Value =
        serde_json::from_str(&engine_b.view_state_json().unwrap()).unwrap();
    let page_b: NodeId = serde_json::from_value(view_b0["active_page_id"].clone()).unwrap();
    let dst_frame = NodeId::new();

    let setup_b = Transaction::new(
        0,
        "Create Rotated Frame",
        vec![EditorCommand::CreateFrame {
            id: dst_frame,
            parent_id: page_b,
            name: Some("Dest Frame".into()),
            x: 340.0,
            y: 240.0,
            width: 520.0,
            height: 420.0,
            rotation_deg: -35.0,
            fill: Some(RgbaColor::WHITE),
            clip_content: false,
        }],
    );
    engine_b
        .apply_transaction_json(&serde_json::to_string(&setup_b).unwrap())
        .unwrap();
    engine_b.enter_scope(&dst_frame.to_string()).unwrap();

    // Unsupported clipboard payloads must return false and leave revision/document intact
    let doc_before_bad = engine_b.export_document_json().unwrap();
    assert!(
        !engine_b
            .paste_clipboard_json(Some("not a vekta payload".into()))
            .unwrap()
    );
    assert!(
        !engine_b
            .paste_clipboard_json(Some(r#"{"format":"other/v2","items":[]}"#.into()))
            .unwrap()
    );
    assert_eq!(engine_b.export_document_json().unwrap(), doc_before_bad);

    // Valid paste preserves source world poses inside differently rotated Frame in 1 undo step
    assert!(engine_b.paste_clipboard_json(Some(clipboard_json)).unwrap());
    let view_after_paste: serde_json::Value =
        serde_json::from_str(&engine_b.view_state_json().unwrap()).unwrap();
    let sel = view_after_paste["selection"].as_array().unwrap();
    assert_eq!(sel.len(), 1);
    let pasted_grp: NodeId = serde_json::from_value(sel[0].clone()).unwrap();
    assert_ne!(pasted_grp, grp);

    let doc_b: Document = serde_json::from_str(&engine_b.export_document_json().unwrap()).unwrap();
    assert_eq!(doc_b.parent_of(pasted_grp), Some(dst_frame));
    let (pasted_r1, pasted_r2) = match doc_b.nodes.get(&pasted_grp).unwrap() {
        Node::Group(g) => {
            assert_eq!(g.children.len(), 2);
            assert_ne!(g.children[0], r1);
            assert_ne!(g.children[1], r2);
            (g.children[0], g.children[1])
        }
        other => panic!("expected pasted Group, got {other:?}"),
    };

    let dst_grp_corners = doc_b.world_corners(pasted_grp).unwrap();
    let dst_r1_corners = doc_b.world_corners(pasted_r1).unwrap();
    let dst_r2_corners = doc_b.world_corners(pasted_r2).unwrap();
    for i in 0..4 {
        assert!((dst_grp_corners[i].x - src_grp_corners[i].x).abs() < 1e-6);
        assert!((dst_grp_corners[i].y - src_grp_corners[i].y).abs() < 1e-6);
        assert!((dst_r1_corners[i].x - src_r1_corners[i].x).abs() < 1e-6);
        assert!((dst_r1_corners[i].y - src_r1_corners[i].y).abs() < 1e-6);
        assert!((dst_r2_corners[i].x - src_r2_corners[i].x).abs() < 1e-6);
        assert!((dst_r2_corners[i].y - src_r2_corners[i].y).abs() < 1e-6);
    }

    // 3. Duplicate selected pasted group inside rotated Frame -> (+10, +10) page-unit offset above source
    assert!(engine_b.duplicate_selection().unwrap());
    let view_after_dup: serde_json::Value =
        serde_json::from_str(&engine_b.view_state_json().unwrap()).unwrap();
    let dup_grp: NodeId =
        serde_json::from_value(view_after_dup["selection"].as_array().unwrap()[0].clone()).unwrap();
    assert_ne!(dup_grp, pasted_grp);

    let doc_b_dup: Document =
        serde_json::from_str(&engine_b.export_document_json().unwrap()).unwrap();
    let frame_children = doc_b_dup.nodes.get(&dst_frame).unwrap().children().unwrap();
    assert_eq!(frame_children, &[pasted_grp, dup_grp]);

    let dup_corners = doc_b_dup.world_corners(dup_grp).unwrap();
    for i in 0..4 {
        assert!((dup_corners[i].x - (dst_grp_corners[i].x + 10.0)).abs() < 1e-6);
        assert!((dup_corners[i].y - (dst_grp_corners[i].y + 10.0)).abs() < 1e-6);
    }

    // 1 Undo removes duplicate, 2nd Undo removes paste cleanly
    engine_b.undo().unwrap();
    let doc_after_undo1: Document =
        serde_json::from_str(&engine_b.export_document_json().unwrap()).unwrap();
    assert!(!doc_after_undo1.nodes.contains_key(&dup_grp));
    assert!(doc_after_undo1.nodes.contains_key(&pasted_grp));

    engine_b.undo().unwrap();
    let doc_after_undo2: Document =
        serde_json::from_str(&engine_b.export_document_json().unwrap()).unwrap();
    assert!(!doc_after_undo2.nodes.contains_key(&pasted_grp));
}
