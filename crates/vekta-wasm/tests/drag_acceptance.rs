use vekta_core::{EditorSession, Node, parse_recovery_journal};
use vekta_wasm::VektaWasmEngine;

#[test]
fn drag_through_500_pointer_moves_creates_one_journal_record_and_recovers() {
    let mut engine = VektaWasmEngine::new();
    engine.resize(1280.0, 800.0, 1.0).unwrap();
    engine.fit_page(1280.0, 800.0).unwrap();

    // Draw a rectangle via Rectangle tool
    engine.set_tool("rectangle");
    engine.pointer_down(300.0, 220.0, 0).unwrap();
    let up_res: serde_json::Value =
        serde_json::from_str(&engine.pointer_up(500.0, 360.0).unwrap()).unwrap();
    assert_eq!(up_res["active_tool"], "select");
    assert_eq!(engine.pending_journal_count(), 1);

    let view_after_create: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let initial_x = view_after_create["selected_rect"]["x"].as_f64().unwrap();
    let initial_y = view_after_create["selected_rect"]["y"].as_f64().unwrap();
    let rect_id: vekta_core::NodeId =
        serde_json::from_value(view_after_create["selected_rect"]["id"].clone()).unwrap();
    let doc_id = view_after_create["document_id"].as_str().unwrap();

    // Acknowledge creation record, then capture base snapshot
    let create_records: Vec<vekta_core::RecoveryRecord> =
        serde_json::from_str(&engine.unacked_journal_records_json().unwrap()).unwrap();
    assert_eq!(create_records.len(), 1);
    engine.ack_journal_revision(doc_id, create_records[0].resulting_revision);
    assert_eq!(engine.pending_journal_count(), 0);

    let base_snapshot: vekta_core::RecoverySnapshot =
        serde_json::from_str(&engine.export_snapshot_json(None, None).unwrap()).unwrap();

    // Drag the rectangle across 500 pointer moves: zero journal records committed during drag!
    engine.set_tool("select");
    engine.pointer_down(400.0, 290.0, 0).unwrap();
    for step in 1..=500 {
        let x = 400.0 + f64::from(step) * 0.25;
        let y = 290.0 + f64::from(step) * 0.15;
        engine.pointer_move(x, y).unwrap();
        assert_eq!(
            engine.pending_journal_count(),
            0,
            "pointer_move step {step} must not queue any journal/IPC record"
        );
    }
    engine.pointer_up(400.0 + 125.0, 290.0 + 75.0).unwrap();

    // Exactly ONE journal record queued after commit!
    assert_eq!(engine.pending_journal_count(), 1);
    let drag_records_json = engine.unacked_journal_records_json().unwrap();
    let drag_records: Vec<vekta_core::RecoveryRecord> =
        serde_json::from_str(&drag_records_json).unwrap();
    assert_eq!(drag_records.len(), 1);

    // Simulate JSONL durability + crash recovery
    let jsonl = format!("{}\n", serde_json::to_string(&drag_records[0]).unwrap());
    let parsed = parse_recovery_journal(&jsonl).unwrap();
    let recovered = EditorSession::from_recovery(base_snapshot, &parsed).unwrap();

    let view_after_drag: serde_json::Value =
        serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let final_x = view_after_drag["selected_rect"]["x"].as_f64().unwrap();
    let final_y = view_after_drag["selected_rect"]["y"].as_f64().unwrap();
    assert!(final_x > initial_x);
    assert!(final_y > initial_y);

    match recovered.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => {
            assert!((r.x - final_x).abs() < 1e-6);
            assert!((r.y - final_y).abs() < 1e-6);
        }
        other => panic!("expected recovered rect, got {other:?}"),
    }
}
