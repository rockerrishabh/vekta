use vekta_core::{Document, EditorCommand, EditorSession, Node, NodeId, RgbaColor, Transaction};

#[test]
fn page_ownership_is_unique_and_children_resolve() {
    let original = Document::new_default("Test");
    let page = original.pages[0];
    let mut repeated = original.clone();
    repeated.pages.push(page);
    assert!(repeated.validate().is_err());
    for child in [page, NodeId::new()] {
        let mut doc = original.clone();
        if let Node::Page(p) = doc.nodes.get_mut(&page).unwrap() {
            p.children.push(child);
        }
        assert!(doc.validate().is_err());
    }
}

#[test]
fn recovery_checks_inverse_against_the_historical_document() {
    let mut session = EditorSession::new_untitled();
    let id = NodeId::new();
    let create = EditorCommand::CreateRectangle {
        id,
        page_id: session.active_page(),
        name: None,
        x: 0.,
        y: 0.,
        width: 10.,
        height: 10.,
        fill: RgbaColor::WHITE,
    };
    session
        .apply_transaction(Transaction::new(0, "create", vec![create]))
        .unwrap();
    session
        .apply_transaction(Transaction::new(
            1,
            "delete",
            vec![EditorCommand::DeleteNodes { node_ids: vec![id] }],
        ))
        .unwrap();
    let snapshot = session.to_recovery_snapshot(None, None);
    EditorSession::from_recovery(snapshot.clone(), &[])
        .expect("deleted nodes are valid in undo history");
    let mut broken = serde_json::to_value(snapshot).unwrap();
    broken["undo_stack"][1]["inverse"] = serde_json::json!([]);
    assert!(EditorSession::from_recovery(serde_json::from_value(broken).unwrap(), &[]).is_err());
}
