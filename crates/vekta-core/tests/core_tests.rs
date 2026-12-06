use std::collections::BTreeMap;
use std::io::Cursor;

use vekta_core::{
    COMMAND_SCHEMA_VERSION, CoreError, Document, EditorCommand, EditorSession, Node, NodeId,
    RecoveryRecord, RecoveryRecordKind, RgbaColor, Transaction, TransactionId,
    VEKTA_FORMAT_VERSION, VektaPackage, parse_recovery_journal, read_vekta_archive, sha256_hex,
    write_vekta_archive,
};

#[test]
fn rectangle_create_move_fill_undo_redo_cycle() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.document().active_page;
    let rect_id = NodeId::new();

    // Create rectangle
    let mut tx1 = Transaction::new(
        session.revision(),
        "Create Rectangle",
        vec![EditorCommand::CreateRectangle {
            id: rect_id,
            page_id,
            name: None,
            x: 100.0,
            y: 120.0,
            width: 240.0,
            height: 160.0,
            fill: RgbaColor::DEFAULT_RECT_FILL,
        }],
    );
    tx1.transaction_id = TransactionId::new();
    let m1 = session
        .apply_transaction(tx1)
        .expect("create should succeed");
    assert_eq!(m1.summary.resulting_revision, 1);
    assert!(session.is_dirty());
    assert_eq!(session.selection(), &[rect_id]);

    // Move rectangle
    let tx2 = Transaction::new(
        session.revision(),
        "Move Rectangle",
        vec![EditorCommand::MoveNodes {
            node_ids: vec![rect_id],
            dx: 45.0,
            dy: -20.0,
        }],
    );
    session.apply_transaction(tx2).expect("move should succeed");

    // Recolor rectangle
    let coral = RgbaColor::from_hex("#EF4444").expect("valid hex");
    let tx3 = Transaction::new(
        session.revision(),
        "Change Fill",
        vec![EditorCommand::SetFill {
            node_ids: vec![rect_id],
            fill: coral,
        }],
    );
    session.apply_transaction(tx3).expect("fill should succeed");

    let doc_after_edits = session.document().clone();
    match doc_after_edits.nodes.get(&rect_id) {
        Some(Node::Rect(r)) => {
            assert_eq!(r.x, 145.0);
            assert_eq!(r.y, 100.0);
            assert_eq!(r.fill, coral);
        }
        other => panic!("expected rect, got {other:?}"),
    }

    // Undo fill & move, then redo both -> equivalent geometry & fill
    session.undo().expect("undo fill");
    session.undo().expect("undo move");
    match session.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => {
            assert_eq!(r.x, 100.0);
            assert_eq!(r.y, 120.0);
            assert_eq!(r.fill, RgbaColor::DEFAULT_RECT_FILL);
        }
        other => panic!("expected rect, got {other:?}"),
    }

    session.redo().expect("redo move");
    session.redo().expect("redo fill");
    match session.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => {
            assert_eq!(r.x, 145.0);
            assert_eq!(r.y, 100.0);
            assert_eq!(r.fill, coral);
        }
        other => panic!("expected rect, got {other:?}"),
    }
}

#[test]
fn transaction_rolls_back_atomically_on_partial_failure() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.document().active_page;
    let rect_id = NodeId::new();
    let missing_id = NodeId::new();

    let snapshot_before = session.document().clone();
    let tx = Transaction::new(
        session.revision(),
        "Invalid Batch",
        vec![
            EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: Some("Should Roll Back".into()),
                x: 10.0,
                y: 10.0,
                width: 50.0,
                height: 50.0,
                fill: RgbaColor::BLACK,
            },
            EditorCommand::MoveNodes {
                node_ids: vec![missing_id],
                dx: 10.0,
                dy: 10.0,
            },
        ],
    );

    let err = session.apply_transaction(tx).expect_err("batch must fail");
    assert!(matches!(err, CoreError::NodeNotFound(id) if id == missing_id));
    assert_eq!(session.document(), &snapshot_before);
    assert!(!session.is_dirty());
}

#[test]
fn rejects_revision_mismatch_and_unsupported_command_schema() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.document().active_page;
    let rect_id = NodeId::new();

    let mut bad_rev = Transaction::new(
        99,
        "Stale",
        vec![EditorCommand::CreateRectangle {
            id: rect_id,
            page_id,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
            fill: RgbaColor::BLACK,
        }],
    );
    assert!(matches!(
        session.apply_transaction(bad_rev.clone()),
        Err(CoreError::RevisionMismatch {
            expected: 0,
            actual: 99
        })
    ));

    bad_rev.base_revision = 0;
    bad_rev.schema_version = COMMAND_SCHEMA_VERSION + 1;
    assert!(matches!(
        session.apply_transaction(bad_rev),
        Err(CoreError::UnsupportedCommandSchema { .. })
    ));
}

#[test]
fn hit_testing_picks_topmost_rectangle() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.document().active_page;
    let bottom = NodeId::new();
    let top = NodeId::new();

    let tx = Transaction::new(
        session.revision(),
        "Add two overlapping rects",
        vec![
            EditorCommand::CreateRectangle {
                id: bottom,
                page_id,
                name: Some("Bottom".into()),
                x: 50.0,
                y: 50.0,
                width: 200.0,
                height: 200.0,
                fill: RgbaColor::rgb(200, 0, 0),
            },
            EditorCommand::CreateRectangle {
                id: top,
                page_id,
                name: Some("Top".into()),
                x: 100.0,
                y: 100.0,
                width: 120.0,
                height: 120.0,
                fill: RgbaColor::rgb(0, 200, 0),
            },
        ],
    );
    session.apply_transaction(tx).expect("create rects");

    assert_eq!(
        session.document().hit_test_active_page(60.0, 60.0),
        Some(bottom)
    );
    assert_eq!(
        session.document().hit_test_active_page(150.0, 150.0),
        Some(top)
    );
    assert_eq!(session.document().hit_test_active_page(10.0, 10.0), None);
}

#[test]
fn vekta_archive_round_trip_and_newer_version_rejection() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.document().active_page;
    let rect_id = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Rect",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: Some("Hero Card".into()),
                x: 40.0,
                y: 80.0,
                width: 320.0,
                height: 180.0,
                fill: RgbaColor::from_hex("#10B981").unwrap(),
            }],
        ))
        .unwrap();

    let mut assets = BTreeMap::new();
    let sample_asset = b"sample-asset-bytes".to_vec();
    let digest = sha256_hex(&sample_asset);
    assets.insert(
        digest.clone(),
        ("application/octet-stream".to_string(), sample_asset.clone()),
    );

    let pkg = VektaPackage::from_document(
        session.document().clone(),
        "0.1.0",
        1_700_000_000_000,
        1_700_000_001_000,
        assets,
    );

    let mut buf = Cursor::new(Vec::new());
    write_vekta_archive(&mut buf, &pkg).expect("write archive");
    buf.set_position(0);

    let loaded = read_vekta_archive(buf).expect("read archive");
    assert_eq!(loaded.document, pkg.document);
    assert_eq!(loaded.assets.get(&digest), Some(&sample_asset));
    assert_eq!(loaded.manifest.format_version, VEKTA_FORMAT_VERSION);

    // Unsupported newer version must fail cleanly
    let mut newer_pkg = pkg;
    newer_pkg.manifest.format_version = VEKTA_FORMAT_VERSION + 5;
    let mut newer_buf = Cursor::new(Vec::new());
    write_vekta_archive(&mut newer_buf, &newer_pkg).unwrap();
    newer_buf.set_position(0);

    let err = read_vekta_archive(newer_buf).expect_err("newer format must be rejected");
    assert!(matches!(
        err,
        CoreError::UnsupportedNewerFormat {
            found: 6,
            max_supported: 1
        }
    ));
}

#[test]
fn recovery_journal_replays_deduplicates_and_ignores_incomplete_tail() {
    let mut live = EditorSession::new_untitled();
    let base_snapshot = live.to_recovery_snapshot(None, None);
    let page_id = live.document().active_page;
    let rect_id = NodeId::new();

    let m1 = live
        .apply_transaction(Transaction::new(
            live.revision(),
            "Create Rect",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 20.0,
                y: 30.0,
                width: 100.0,
                height: 60.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            }],
        ))
        .unwrap();
    let m2 = live
        .apply_transaction(Transaction::new(
            live.revision(),
            "Move Rect",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 55.0,
                dy: 25.0,
            }],
        ))
        .unwrap();
    let m3 = live.undo().unwrap();

    // Build JSONL with duplicate m1 and truncated final line
    let mut jsonl = String::new();
    for rec in [
        &m1.recovery_record,
        &m1.recovery_record,
        &m2.recovery_record,
        &m3.recovery_record,
    ] {
        jsonl.push_str(&serde_json::to_string(rec).unwrap());
        jsonl.push('\n');
    }
    jsonl.push_str("{\"document_id\":\"partial-crash-write");

    let parsed = parse_recovery_journal(&jsonl).expect("tail partial record ignored");
    assert_eq!(parsed.len(), 4);

    let recovered = EditorSession::from_recovery(base_snapshot, &parsed).expect("replay succeeds");
    assert_eq!(recovered.document().nodes, live.document().nodes);
    assert_eq!(recovered.document().revision, live.document().revision);
    assert!(recovered.is_dirty());

    // Middle-line corruption must error
    let bad_mid = format!(
        "{}\n{{broken\n{}\n",
        serde_json::to_string(&m1.recovery_record).unwrap(),
        serde_json::to_string(&m2.recovery_record).unwrap(),
    );
    assert!(parse_recovery_journal(&bad_mid).is_err());
}

#[test]
fn dirty_state_tracks_save_and_undo_back_to_saved_depth() {
    let mut session = EditorSession::from_document(Document::new_default("Design"), true);
    assert!(!session.is_dirty());

    let page_id = session.document().active_page;
    let r1 = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Add",
            vec![EditorCommand::CreateRectangle {
                id: r1,
                page_id,
                name: None,
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 40.0,
                fill: RgbaColor::BLACK,
            }],
        ))
        .unwrap();
    assert!(session.is_dirty());

    session.mark_saved(None);
    assert!(!session.is_dirty());

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Move",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![r1],
                dx: 10.0,
                dy: 0.0,
            }],
        ))
        .unwrap();
    assert!(session.is_dirty());

    session.undo().unwrap();
    assert!(!session.is_dirty());
}

#[test]
fn recovery_record_types_serialize_cleanly() {
    let rec = RecoveryRecord {
        document_id: Document::new_default("Test").id,
        transaction_id: TransactionId::new(),
        base_revision: 0,
        resulting_revision: 1,
        action: RecoveryRecordKind::Undo,
    };
    let s = serde_json::to_string(&rec).unwrap();
    let round: RecoveryRecord = serde_json::from_str(&s).unwrap();
    assert_eq!(rec, round);
}

#[test]
fn archive_reader_rejects_oversized_manifest() {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", opts).unwrap();
        let oversized = vec![b' '; (vekta_core::MAX_MANIFEST_BYTES as usize) + 64];
        std::io::Write::write_all(&mut zip, &oversized).unwrap();
        zip.finish().unwrap();
    }
    buf.set_position(0);
    let err = read_vekta_archive(buf).expect_err("oversized manifest must be rejected");
    assert!(matches!(err, CoreError::InvalidArchive(_)));
}

#[test]
fn recovery_replay_rejects_inconsistent_resulting_revision() {
    let mut live = EditorSession::new_untitled();
    let snap = live.to_recovery_snapshot(None, None);
    let page_id = live.document().active_page;
    let mut m1 = live
        .apply_transaction(Transaction::new(
            live.revision(),
            "Create",
            vec![EditorCommand::CreateRectangle {
                id: NodeId::new(),
                page_id,
                name: None,
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 40.0,
                fill: RgbaColor::BLACK,
            }],
        ))
        .unwrap();
    // Forge a mismatched resulting_revision
    m1.recovery_record.resulting_revision = 99;
    let err = EditorSession::from_recovery(snap, &[m1.recovery_record])
        .expect_err("inconsistent resulting_revision must fail");
    assert!(matches!(err, CoreError::RecoveryError(_)));
}

#[test]
fn mark_saved_at_revision_keeps_dirty_when_edit_occurs_during_save() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.document().active_page;
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create",
            vec![EditorCommand::CreateRectangle {
                id: NodeId::new(),
                page_id,
                name: None,
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 40.0,
                fill: RgbaColor::BLACK,
            }],
        ))
        .unwrap();
    // Simulate edit committed while async save of revision 1 was in flight
    session.mark_saved_at_revision(0, Some("SavedName".into()));
    assert!(session.is_dirty());
}

#[test]
fn archive_writer_rejects_oversized_manifest() {
    let mut pkg = VektaPackage::from_document(
        Document::new_default("TooBig"),
        "0.1.0",
        0,
        0,
        BTreeMap::new(),
    );
    pkg.manifest.app_version = "x".repeat(vekta_core::MAX_MANIFEST_BYTES as usize + 64);
    let mut buf = Cursor::new(Vec::new());
    let err = write_vekta_archive(&mut buf, &pkg)
        .expect_err("writer must reject manifest exceeding MAX_MANIFEST_BYTES");
    assert!(matches!(err, CoreError::InvalidArchive(_)));
}
