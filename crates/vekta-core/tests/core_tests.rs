use std::collections::BTreeMap;
use std::io::Cursor;

use vekta_core::math::{NodePose, resize_with_fixed_anchor, world_delta_to_local};
use vekta_core::{
    COMMAND_SCHEMA_VERSION, CoreError, DEFAULT_CORNER_RADIUS, DEFAULT_OPACITY_ALPHA,
    DEFAULT_STROKE, Document, EditorCommand, EditorSession, FrameNode, MAX_HIERARCHY_DEPTH, Node,
    NodeId, PageSurface, RecoveryRecord, RecoveryRecordKind, RecoverySnapshot, RgbaColor,
    Transaction, TransactionId, VEKTA_FORMAT_VERSION, VektaManifest, VektaPackage,
    parse_recovery_journal, read_vekta_archive, sha256_hex, write_vekta_archive,
    write_vekta_archive_json,
};

#[test]
fn rectangle_create_move_fill_undo_redo_cycle() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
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
            assert_eq!(r.fill, Some(coral));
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
            assert_eq!(r.fill, Some(RgbaColor::DEFAULT_RECT_FILL));
        }
        other => panic!("expected rect, got {other:?}"),
    }

    session.redo().expect("redo move");
    session.redo().expect("redo fill");
    match session.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => {
            assert_eq!(r.x, 145.0);
            assert_eq!(r.y, 100.0);
            assert_eq!(r.fill, Some(coral));
        }
        other => panic!("expected rect, got {other:?}"),
    }
}

#[test]
fn hex_parser_rejects_malformed_unicode_instead_of_panicking() {
    // Valid inputs keep their existing behavior.
    assert_eq!(
        RgbaColor::from_hex("#EF4444").expect("valid RRGGBB"),
        RgbaColor::rgb(0xEF, 0x44, 0x44)
    );
    assert_eq!(
        RgbaColor::from_hex("#abc").expect("valid RGB"),
        RgbaColor::rgb(0xAA, 0xBB, 0xCC)
    );
    assert_eq!(
        RgbaColor::from_hex("EF444480").expect("valid RRGGBBAA"),
        RgbaColor::rgba(0xEF, 0x44, 0x44, 0x80)
    );

    // Reproducers from the pre-M03 pilot: 6-byte strings whose first
    // chars are multi-byte used to panic on char-boundary slicing.
    for input in [
        "\u{20ac}abc",
        "\u{20ac}\u{20ac}",
        "abc\u{20ac}",
        "#\u{20ac}abc",
    ] {
        assert!(
            matches!(RgbaColor::from_hex(input), Err(CoreError::InvalidColor(s)) if s == input),
            "{input:?} must be a typed InvalidColor error, not a panic"
        );
    }

    // Other malformed classes stay typed errors.
    for input in ["", "12", "12345", "1234567", "gggggg", "#gggggg", "12 456"] {
        assert!(
            matches!(RgbaColor::from_hex(input), Err(CoreError::InvalidColor(s)) if s == input),
            "{input:?} must be a typed InvalidColor error"
        );
    }
}

#[test]
fn checked_in_sample_project_is_a_valid_v2_archive() {
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/getting-started.vekta"
    ));
    let package = read_vekta_archive(Cursor::new(bytes)).expect("sample archive should load");
    assert_eq!(package.manifest.format_version, VEKTA_FORMAT_VERSION);
    assert_eq!(package.document.title, "First Steps - Dashboard");
    assert!(package.document.nodes.len() >= 30);
}

#[test]
fn transaction_rolls_back_atomically_on_partial_failure() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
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
    let page_id = session.active_page();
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
    let page_id = session.active_page();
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
        session.document().hit_test_page(page_id, 60.0, 60.0),
        Some(bottom)
    );
    assert_eq!(
        session.document().hit_test_page(page_id, 150.0, 150.0),
        Some(top)
    );
    assert_eq!(session.document().hit_test_page(page_id, 10.0, 10.0), None);
}

#[test]
fn vekta_archive_round_trip_and_newer_version_rejection() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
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
            found: 7,
            max_supported: VEKTA_FORMAT_VERSION
        }
    ));
}

#[test]
fn recovery_journal_replays_deduplicates_and_ignores_incomplete_tail() {
    let mut live = EditorSession::new_untitled();
    let base_snapshot = live.to_recovery_snapshot(None, None);
    let page_id = live.active_page();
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

    let page_id = session.active_page();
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
fn document_validation_rejects_dangling_ownership_and_non_finite_geometry() {
    let mut dangling = Document::new_default("Dangling");
    let page_id = dangling.pages[0];
    let missing_id = NodeId::new();
    let Some(Node::Page(page)) = dangling.nodes.get_mut(&page_id) else {
        unreachable!();
    };
    page.children.push(missing_id);
    assert!(matches!(
        dangling.validate(),
        Err(CoreError::InvalidDocument(_))
    ));

    let mut non_finite = Document::new_default("Non-finite");
    let page_id = non_finite.pages[0];
    let Some(Node::Page(page)) = non_finite.nodes.get_mut(&page_id) else {
        unreachable!();
    };
    page.width = f64::INFINITY;
    assert!(matches!(
        non_finite.validate(),
        Err(CoreError::InvalidGeometry { .. })
    ));
}

#[test]
fn document_validation_rejects_orphan_cycles_and_excessive_depth() {
    let mut cyclic = Document::new_default("Cyclic");
    let frame_id = NodeId::new();
    cyclic.nodes.insert(
        frame_id,
        Node::Frame(FrameNode {
            id: frame_id,
            name: "Orphan cycle".to_string(),
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            rotation_deg: 0.0,
            fill: None,
            clip_content: true,
            visible: true,
            locked: false,
            children: vec![frame_id],
        }),
    );
    assert!(matches!(
        cyclic.validate(),
        Err(CoreError::InvalidDocument(message)) if message.contains("cycle")
    ));

    let mut deep = Document::new_default("Deep");
    let mut parent_id = deep.pages[0];
    for _ in 0..=MAX_HIERARCHY_DEPTH {
        let frame_id = NodeId::new();
        deep.nodes.insert(
            frame_id,
            Node::Frame(FrameNode {
                id: frame_id,
                name: "Nested".to_string(),
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                rotation_deg: 0.0,
                fill: None,
                clip_content: true,
                visible: true,
                locked: false,
                children: Vec::new(),
            }),
        );
        deep.nodes
            .get_mut(&parent_id)
            .and_then(Node::children_mut)
            .unwrap()
            .push(frame_id);
        parent_id = frame_id;
    }
    assert!(matches!(
        deep.validate(),
        Err(CoreError::InvalidDocument(message)) if message.contains("maximum depth")
    ));
}

#[test]
fn archive_reader_rejects_manifest_scene_metadata_mismatch() {
    let package = VektaPackage::from_document(
        Document::new_default("Metadata"),
        "test",
        1,
        2,
        BTreeMap::new(),
    );
    let mut manifest = serde_json::to_value(&package.manifest).unwrap();
    manifest["saved_revision"] = serde_json::json!(package.manifest.saved_revision + 1);
    let scene = serde_json::to_value(&package.document).unwrap();
    let mut archive = Cursor::new(Vec::new());
    write_vekta_archive_json(&mut archive, &manifest, &scene, &BTreeMap::new()).unwrap();
    archive.set_position(0);

    assert!(matches!(
        read_vekta_archive(archive),
        Err(CoreError::InvalidArchive(message)) if message.contains("saved_revision")
    ));
}

#[test]
fn recovery_replay_rejects_inconsistent_resulting_revision() {
    let mut live = EditorSession::new_untitled();
    let snap = live.to_recovery_snapshot(None, None);
    let page_id = live.active_page();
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
fn recovery_replay_rejects_gapped_and_cross_document_journals() {
    let session = EditorSession::new_untitled();
    let snapshot = session.to_recovery_snapshot(None, None);
    let document_id = session.document().id;
    let first = RecoveryRecord {
        document_id,
        transaction_id: TransactionId::new(),
        base_revision: 0,
        resulting_revision: 1,
        action: RecoveryRecordKind::Undo,
    };
    let after_gap = RecoveryRecord {
        document_id,
        transaction_id: TransactionId::new(),
        base_revision: 2,
        resulting_revision: 3,
        action: RecoveryRecordKind::Redo,
    };
    assert!(matches!(
        EditorSession::from_recovery(snapshot.clone(), std::slice::from_ref(&first)),
        Err(CoreError::NothingToUndo)
    ));
    assert!(matches!(
        EditorSession::from_recovery(snapshot.clone(), &[first, after_gap]),
        Err(CoreError::RecoveryError(_))
    ));

    let wrong_document = RecoveryRecord {
        document_id: Document::new_default("Other").id,
        transaction_id: TransactionId::new(),
        base_revision: 0,
        resulting_revision: 1,
        action: RecoveryRecordKind::Undo,
    };
    assert!(matches!(
        EditorSession::from_recovery(snapshot, &[wrong_document]),
        Err(CoreError::RecoveryError(_))
    ));
}

#[test]
fn recovery_snapshot_replays_deleted_and_reparented_history_before_activation() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let frame_id = NodeId::new();
    let rect_id = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Frame",
            vec![EditorCommand::CreateFrame {
                id: frame_id,
                parent_id: page_id,
                name: None,
                x: 100.0,
                y: 100.0,
                width: 300.0,
                height: 300.0,
                rotation_deg: 0.0,
                fill: None,
                clip_content: true,
            }],
        ))
        .unwrap();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Rectangle",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 150.0,
                y: 150.0,
                width: 50.0,
                height: 50.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            }],
        ))
        .unwrap();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Reparent Rectangle",
            vec![EditorCommand::ReparentNodes {
                node_ids: vec![rect_id],
                new_parent_id: frame_id,
                index: None,
            }],
        ))
        .unwrap();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Delete Rectangle",
            vec![EditorCommand::DeleteNodes {
                node_ids: vec![rect_id],
            }],
        ))
        .unwrap();

    let snapshot = session.to_recovery_snapshot(None, None);
    let restored = EditorSession::from_recovery(snapshot.clone(), &[]).unwrap();
    assert_eq!(restored.document(), session.document());

    let mut invalid_json = serde_json::to_value(snapshot).unwrap();
    invalid_json["undo_stack"][3]["inverse"] = serde_json::json!([]);
    let invalid_snapshot: RecoverySnapshot = serde_json::from_value(invalid_json).unwrap();
    assert!(matches!(
        EditorSession::from_recovery(invalid_snapshot, &[]),
        Err(CoreError::RecoveryError(_))
    ));
}

#[test]
fn mark_saved_at_revision_keeps_dirty_when_edit_occurs_during_save() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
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

#[test]
fn v1_fixture_migration_and_alpha3_forward_rejection_gate() {
    let doc_id = vekta_core::DocumentId::new();
    let page1_id = NodeId::new();
    let page2_id = NodeId::new();
    let rect_id = NodeId::new();
    let asset_bytes = b"\x89PNG\r\n\x1a\nV1_FIXTURE_ASSET".to_vec();
    let asset_sha = sha256_hex(&asset_bytes);

    let v1_manifest = serde_json::json!({
        "format_version": 1,
        "app_version": "0.1.0-alpha.3",
        "document_id": doc_id,
        "title": "Legacy M01 Doc",
        "saved_revision": 4,
        "created_at_unix_ms": 1_700_000_000_000u64,
        "updated_at_unix_ms": 1_700_000_001_000u64,
        "assets": {
            asset_sha.clone(): {
                "sha256": asset_sha.clone(),
                "mime_type": "image/png",
                "byte_len": asset_bytes.len() as u64
            }
        }
    });
    let v1_scene = serde_json::json!({
        "schema_version": 1,
        "id": doc_id,
        "title": "Legacy M01 Doc",
        "revision": 4,
        "active_page": page2_id,
        "pages": [page1_id, page2_id],
        "nodes": {
            page1_id.to_string(): {
                "kind": "page",
                "id": page1_id,
                "name": "Page 1",
                "width": 1440.0,
                "height": 900.0,
                "background": { "r": 255, "g": 255, "b": 255, "a": 255 },
                "children": []
            },
            page2_id.to_string(): {
                "kind": "page",
                "id": page2_id,
                "name": "Page 2",
                "width": 1000.0,
                "height": 700.0,
                "background": { "r": 250, "g": 250, "b": 250, "a": 255 },
                "children": [rect_id]
            },
            rect_id.to_string(): {
                "kind": "rect",
                "id": rect_id,
                "name": "Legacy Card",
                "x": 50.0,
                "y": 60.0,
                "width": 200.0,
                "height": 120.0,
                "fill": { "r": 59, "g": 130, "b": 246, "a": 255 }
            }
        }
    });

    let mut v1_buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut v1_buf);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", opts).unwrap();
        std::io::Write::write_all(&mut zip, &serde_json::to_vec(&v1_manifest).unwrap()).unwrap();
        zip.start_file("scene.json", opts).unwrap();
        std::io::Write::write_all(&mut zip, &serde_json::to_vec(&v1_scene).unwrap()).unwrap();
        zip.start_file(format!("assets/{asset_sha}"), opts).unwrap();
        std::io::Write::write_all(&mut zip, &asset_bytes).unwrap();
        zip.finish().unwrap();
    }
    v1_buf.set_position(0);

    // M02 opens v1 cleanly: defaults applied, active_page seeded, assets preserved
    let pkg_loaded = read_vekta_archive(v1_buf).expect("M02 must open v1 fixture");
    assert_eq!(pkg_loaded.manifest.format_version, 1);
    assert_eq!(
        pkg_loaded.document.schema_version,
        vekta_core::CURRENT_DOCUMENT_SCHEMA_VERSION
    );
    let session = EditorSession::from_document(pkg_loaded.document.clone(), true);
    assert_eq!(session.active_page(), page2_id);
    assert_eq!(pkg_loaded.assets.get(&asset_sha), Some(&asset_bytes));
    match session.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => {
            assert_eq!(r.rotation_deg, 0.0);
            assert!(r.visible);
            assert!(!r.locked);
        }
        other => panic!("expected migrated RectNode, got {other:?}"),
    }
    match session.document().nodes.get(&page2_id) {
        Some(Node::Page(p)) => assert!(p.guides.is_empty()),
        other => panic!("expected migrated PageNode, got {other:?}"),
    }

    // Upgrade save always writes v2 and drops serialized active_page while keeping assets
    let mut upgraded_assets = BTreeMap::new();
    upgraded_assets.insert(
        asset_sha.clone(),
        ("image/png".to_string(), asset_bytes.clone()),
    );
    let v2_pkg = VektaPackage::from_document(
        session.document().clone(),
        "0.2.0-alpha.1",
        1_700_000_000_000,
        1_700_000_002_000,
        upgraded_assets,
    );
    assert_eq!(v2_pkg.manifest.format_version, 2);
    let v2_scene_value = serde_json::to_value(&v2_pkg.document).unwrap();
    assert!(
        v2_scene_value.get("active_page").is_none(),
        "v2 Document must not serialize active_page"
    );

    let mut v2_buf = Cursor::new(Vec::new());
    write_vekta_archive(&mut v2_buf, &v2_pkg).unwrap();
    v2_buf.set_position(0);
    let v2_roundtrip = read_vekta_archive(v2_buf).unwrap();
    assert_eq!(v2_roundtrip.manifest.format_version, 2);
    assert_eq!(v2_roundtrip.assets.get(&asset_sha), Some(&asset_bytes));

    // Confirm an alpha.3 (v1) manifest check rejects format_version 2 BEFORE reading scene.json
    let v2_manifest_from_disk: VektaManifest = v2_pkg.manifest;
    let alpha3_max = 1u32;
    let alpha3_check = if v2_manifest_from_disk.format_version > alpha3_max {
        Err(CoreError::UnsupportedNewerFormat {
            found: v2_manifest_from_disk.format_version,
            max_supported: alpha3_max,
        })
    } else {
        Ok(())
    };
    assert!(matches!(
        alpha3_check,
        Err(CoreError::UnsupportedNewerFormat {
            found: 2,
            max_supported: 1
        })
    ));
}

#[test]
fn active_page_ownership_isolation_and_last_page_guard() {
    let mut session = EditorSession::new_untitled();
    let page1_id = session.active_page();
    let rect1_id = NodeId::new();
    let page2_id = NodeId::new();
    let rect2_id = NodeId::new();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Add Rect1 and Page2",
            vec![
                EditorCommand::CreateRectangle {
                    id: rect1_id,
                    page_id: page1_id,
                    name: None,
                    x: 20.0,
                    y: 30.0,
                    width: 100.0,
                    height: 80.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreatePage {
                    id: page2_id,
                    name: Some("Page 2".into()),
                    width: 800.0,
                    height: 600.0,
                    background: RgbaColor::WHITE,
                    surface: PageSurface::LegacyBounded,
                },
                EditorCommand::CreateRectangle {
                    id: rect2_id,
                    page_id: page2_id,
                    name: None,
                    x: 40.0,
                    y: 50.0,
                    width: 120.0,
                    height: 90.0,
                    fill: RgbaColor::BLACK,
                },
            ],
        ))
        .unwrap();
    session.set_selection(vec![rect1_id]);

    let doc_json_before = serde_json::to_string(session.document()).unwrap();
    let rev_before = session.revision();
    let undo_before = session.undo_depth();

    // Switch to Page 2 and set selection on Page 2 -> Document, revision, undo_depth stay identical!
    session.switch_page(page2_id).unwrap();
    assert_eq!(session.active_page(), page2_id);
    assert!(session.selection().is_empty());
    session.set_selection(vec![rect2_id]);
    assert_eq!(
        serde_json::to_string(session.document()).unwrap(),
        doc_json_before
    );
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);

    // Switch back to Page 1 -> rect1 selection restores cleanly without mutating Document
    session.switch_page(page1_id).unwrap();
    assert_eq!(session.selection(), &[rect1_id]);
    assert_eq!(
        serde_json::to_string(session.document()).unwrap(),
        doc_json_before
    );

    // Delete Page 2 works; deleting last remaining Page 1 must return CannotDeleteLastPage
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Delete Page 2",
            vec![EditorCommand::DeletePage { page_id: page2_id }],
        ))
        .unwrap();
    assert_eq!(session.document().pages, vec![page1_id]);

    let err = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Delete Last Page",
            vec![EditorCommand::DeletePage { page_id: page1_id }],
        ))
        .expect_err("must reject deleting last page");
    assert!(matches!(err, CoreError::CannotDeleteLastPage));
}

#[test]
fn rotated_drag_resize_anchor_reparent_and_nested_group_refit() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let frame_id = NodeId::new();
    let r1_id = NodeId::new();
    let r2_id = NodeId::new();

    // 1. Frame translated (400, 300) and rotated 90 deg CW with two child rectangles
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Rotated Frame with Rects",
            vec![
                EditorCommand::CreateFrame {
                    id: frame_id,
                    parent_id: page_id,
                    name: Some("Rotated 90 Frame".into()),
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
                    width: 50.0,
                    height: 30.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreateRectangle {
                    id: r2_id,
                    page_id: frame_id,
                    name: Some("R2".into()),
                    x: 100.0,
                    y: 55.0,
                    width: 40.0,
                    height: 25.0,
                    fill: RgbaColor::BLACK,
                },
            ],
        ))
        .unwrap();

    let r1_world_before = session.document().world_corners(r1_id).unwrap();
    let r2_world_before = session.document().world_corners(r2_id).unwrap();

    // Drag both children +10 page units right using ONLY linear inverse of frame world transform
    let parent_world = session.document().parent_world_transform(r1_id).unwrap();
    let local_delta = world_delta_to_local(parent_world, 10.0, 0.0).unwrap();
    assert!(local_delta.x.abs() < 1e-12);
    assert!((local_delta.y - (-10.0)).abs() < 1e-12);

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Drag +10 Right in Rotated Frame",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![r1_id, r2_id],
                dx: local_delta.x,
                dy: local_delta.y,
            }],
        ))
        .unwrap();

    let Node::Rect(r1) = session.document().nodes.get(&r1_id).unwrap() else {
        panic!("expected r1");
    };
    let Node::Rect(r2) = session.document().nodes.get(&r2_id).unwrap() else {
        panic!("expected r2");
    };
    assert!((r1.y - 30.0).abs() < 1e-9);
    assert!((r2.y - 45.0).abs() < 1e-9);

    let r1_world_after = session.document().world_corners(r1_id).unwrap();
    let r2_world_after = session.document().world_corners(r2_id).unwrap();
    for i in 0..4 {
        assert!((r1_world_after[i].x - (r1_world_before[i].x + 10.0)).abs() < 1e-6);
        assert!((r1_world_after[i].y - r1_world_before[i].y).abs() < 1e-6);
        assert!((r2_world_after[i].x - (r2_world_before[i].x + 10.0)).abs() < 1e-6);
        assert!((r2_world_after[i].y - r2_world_before[i].y).abs() < 1e-6);
    }

    // Undo restores exact local coordinates in 1 step
    session.undo().unwrap();
    let Node::Rect(r1_undone) = session.document().nodes.get(&r1_id).unwrap() else {
        panic!("expected r1");
    };
    assert!((r1_undone.y - 40.0).abs() < 1e-9);

    // 2. Rotated resize keeping opposite corner fixed in page space
    let (new_rx, new_ry) = resize_with_fixed_anchor(
        NodePose {
            x: 120.0,
            y: 80.0,
            width: 100.0,
            height: 60.0,
            rotation_deg: 35.0,
        },
        (0.0, 0.0),
        (170.0, 95.0),
    );
    let old_tl =
        vekta_core::math::local_affine(120.0, 80.0, 100.0, 60.0, 35.0) * kurbo::Point::ZERO;
    let new_tl =
        vekta_core::math::local_affine(new_rx, new_ry, 170.0, 95.0, 35.0) * kurbo::Point::ZERO;
    assert!((new_tl.x - old_tl.x).abs() < 1e-9);
    assert!((new_tl.y - old_tl.y).abs() < 1e-9);

    // 3. Reparent from +30 deg Frame into -20 deg Group -> world corners & untouched siblings fixed
    let f30_id = NodeId::new();
    let grp_id = NodeId::new();
    let sib_id = NodeId::new();
    let mover_id = NodeId::new();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Setup +30 Frame & Group Target",
            vec![
                EditorCommand::CreateFrame {
                    id: f30_id,
                    parent_id: page_id,
                    name: Some("Frame +30".into()),
                    x: 200.0,
                    y: 150.0,
                    width: 200.0,
                    height: 150.0,
                    rotation_deg: 30.0,
                    fill: None,
                    clip_content: false,
                },
                EditorCommand::CreateRectangle {
                    id: mover_id,
                    page_id: f30_id,
                    name: Some("Mover".into()),
                    x: 25.0,
                    y: 35.0,
                    width: 60.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreateRectangle {
                    id: sib_id,
                    page_id,
                    name: Some("Sibling".into()),
                    x: 600.0,
                    y: 400.0,
                    width: 80.0,
                    height: 50.0,
                    fill: RgbaColor::BLACK,
                },
                EditorCommand::CreateGroup {
                    id: grp_id,
                    parent_id: page_id,
                    name: Some("Group -20".into()),
                    child_ids: vec![sib_id],
                },
            ],
        ))
        .unwrap();

    // Rotate Group to -20 deg while keeping sibling stationary via reparenting/transform
    let Node::Group(g_cur) = session.document().nodes.get(&grp_id).unwrap().clone() else {
        panic!("expected group");
    };
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Rotate Group -20",
            vec![EditorCommand::SetNodeTransform {
                node_id: grp_id,
                x: g_cur.x,
                y: g_cur.y,
                width: g_cur.width,
                height: g_cur.height,
                rotation_deg: -20.0,
            }],
        ))
        .unwrap();

    let mover_world_before = session.document().world_corners(mover_id).unwrap();
    let sib_world_before = session.document().world_corners(sib_id).unwrap();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Reparent Mover into Group -20",
            vec![EditorCommand::ReparentNodes {
                node_ids: vec![mover_id],
                new_parent_id: grp_id,
                index: None,
            }],
        ))
        .unwrap();

    let mover_world_after = session.document().world_corners(mover_id).unwrap();
    let sib_world_after = session.document().world_corners(sib_id).unwrap();
    for i in 0..4 {
        assert!((mover_world_after[i].x - mover_world_before[i].x).abs() < 1e-6);
        assert!((mover_world_after[i].y - mover_world_before[i].y).abs() < 1e-6);
        assert!((sib_world_after[i].x - sib_world_before[i].x).abs() < 1e-6);
        assert!((sib_world_after[i].y - sib_world_before[i].y).abs() < 1e-6);
    }

    // Ungroup restores children at group's layer index in original order with world corners intact
    let idx_before_ungroup = match session.document().nodes.get(&page_id).unwrap() {
        Node::Page(p) => p.children.iter().position(|&id| id == grp_id).unwrap(),
        _ => unreachable!(),
    };
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Ungroup",
            vec![EditorCommand::Ungroup { group_id: grp_id }],
        ))
        .unwrap();

    match session.document().nodes.get(&page_id).unwrap() {
        Node::Page(p) => {
            assert_eq!(p.children[idx_before_ungroup], sib_id);
            assert_eq!(p.children[idx_before_ungroup + 1], mover_id);
        }
        _ => unreachable!(),
    }
    let mover_after_ungroup = session.document().world_corners(mover_id).unwrap();
    for i in 0..4 {
        assert!((mover_after_ungroup[i].x - mover_world_before[i].x).abs() < 1e-6);
        assert!((mover_after_ungroup[i].y - mover_world_before[i].y).abs() < 1e-6);
    }

    // Undo Ungroup restores group intact
    session.undo().unwrap();
    assert!(session.document().nodes.contains_key(&grp_id));
}

#[test]
fn guide_lifecycle_undo_redo_and_v2_archive_persistence() {
    use vekta_core::{GuideAxis, read_vekta_archive, write_vekta_archive};

    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let g_vert = NodeId::new();
    let g_horiz = NodeId::new();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Guides",
            vec![
                EditorCommand::CreateGuide {
                    id: g_vert,
                    page_id,
                    axis: GuideAxis::Vertical,
                    position: 320.0,
                },
                EditorCommand::CreateGuide {
                    id: g_horiz,
                    page_id,
                    axis: GuideAxis::Horizontal,
                    position: 180.0,
                },
            ],
        ))
        .unwrap();
    assert_eq!(session.active_page_node().unwrap().guides.len(), 2);

    // Toggle guide visibility -> zero revision bump, zero dirtying
    let rev_before = session.revision();
    session.set_guides_visible(false);
    assert!(!session.view_state().guides_visible);
    assert_eq!(session.revision(), rev_before);

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Move Guide",
            vec![EditorCommand::MoveGuide {
                page_id,
                guide_id: g_vert,
                position: 480.0,
            }],
        ))
        .unwrap();
    assert!(
        (session
            .active_page_node()
            .unwrap()
            .guides
            .iter()
            .find(|g| g.id == g_vert)
            .unwrap()
            .position
            - 480.0)
            .abs()
            < 1e-9
    );

    // Undo MoveGuide in 1 step
    session.undo().unwrap();
    assert!(
        (session
            .active_page_node()
            .unwrap()
            .guides
            .iter()
            .find(|g| g.id == g_vert)
            .unwrap()
            .position
            - 320.0)
            .abs()
            < 1e-9
    );
    session.redo().unwrap();

    // Persist in .vekta v2 archive and reopen
    let pkg = vekta_core::VektaPackage::from_document(
        session.document().clone(),
        "0.1.0-alpha.3",
        1,
        1,
        std::collections::BTreeMap::new(),
    );
    let mut buf = Vec::new();
    write_vekta_archive(std::io::Cursor::new(&mut buf), &pkg).unwrap();
    let reopened = read_vekta_archive(std::io::Cursor::new(&buf)).unwrap();
    assert_eq!(
        reopened.document.page_node(page_id).unwrap().guides.len(),
        2
    );

    // DeleteGuide and undo
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Delete Guide",
            vec![EditorCommand::DeleteGuide {
                page_id,
                guide_id: g_horiz,
            }],
        ))
        .unwrap();
    assert_eq!(session.active_page_node().unwrap().guides.len(), 1);
    session.undo().unwrap();
    assert_eq!(session.active_page_node().unwrap().guides.len(), 2);
}

#[test]
fn align_top_and_distribute_in_30_deg_frame_and_mixed_parents() {
    use vekta_core::math::transformed_aabb;
    use vekta_core::ops::{
        AlignOption, DistributeAxis, build_align_commands, build_distribute_commands,
    };

    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let f30_id = NodeId::new();
    let r1_id = NodeId::new();
    let r2_id = NodeId::new();
    let r3_id = NodeId::new();
    let outside_id = NodeId::new();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Setup 30 deg Frame Children",
            vec![
                EditorCommand::CreateFrame {
                    id: f30_id,
                    parent_id: page_id,
                    name: Some("Frame 30".into()),
                    x: 300.0,
                    y: 200.0,
                    width: 500.0,
                    height: 300.0,
                    rotation_deg: 30.0,
                    fill: Some(RgbaColor::WHITE),
                    clip_content: false,
                },
                EditorCommand::CreateRectangle {
                    id: r1_id,
                    page_id: f30_id,
                    name: Some("R1".into()),
                    x: 20.0,
                    y: 30.0,
                    width: 60.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreateRectangle {
                    id: r2_id,
                    page_id: f30_id,
                    name: Some("R2".into()),
                    x: 150.0,
                    y: 90.0,
                    width: 80.0,
                    height: 50.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreateRectangle {
                    id: r3_id,
                    page_id: f30_id,
                    name: Some("R3".into()),
                    x: 340.0,
                    y: 60.0,
                    width: 60.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::SetNodeTransform {
                    node_id: r2_id,
                    x: 150.0,
                    y: 90.0,
                    width: 80.0,
                    height: 50.0,
                    rotation_deg: 15.0,
                },
                EditorCommand::CreateRectangle {
                    id: outside_id,
                    page_id,
                    name: Some("Outside".into()),
                    x: 900.0,
                    y: 80.0,
                    width: 60.0,
                    height: 40.0,
                    fill: RgbaColor::BLACK,
                },
            ],
        ))
        .unwrap();

    // Shared-parent Align Top inside 30° frame aligns transformed local y0 along frame's local X axis
    let align_cmds = build_align_commands(
        session.document(),
        page_id,
        &[r1_id, r2_id, r3_id],
        AlignOption::Top,
    );
    assert!(!align_cmds.is_empty());
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Align Top",
            align_cmds,
        ))
        .unwrap();

    let a1 = transformed_aabb(session.document().nodes[&r1_id].local_affine(), 60.0, 40.0);
    let a2 = transformed_aabb(session.document().nodes[&r2_id].local_affine(), 80.0, 50.0);
    let a3 = transformed_aabb(session.document().nodes[&r3_id].local_affine(), 60.0, 40.0);
    assert!((a1.y0 - a2.y0).abs() < 1e-9);
    assert!((a1.y0 - a3.y0).abs() < 1e-9);

    // Distribute Horizontal inside 30° frame keeps outermost two (r1, r3) fixed and equalizes gaps
    let x1_before = a1.x0;
    let x3_before = a3.x1;
    let dist_cmds = build_distribute_commands(
        session.document(),
        page_id,
        &[r1_id, r2_id, r3_id],
        DistributeAxis::Horizontal,
    );
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Distribute H",
            dist_cmds,
        ))
        .unwrap();
    let d1 = transformed_aabb(session.document().nodes[&r1_id].local_affine(), 60.0, 40.0);
    let d2 = transformed_aabb(session.document().nodes[&r2_id].local_affine(), 80.0, 50.0);
    let d3 = transformed_aabb(session.document().nodes[&r3_id].local_affine(), 60.0, 40.0);
    assert!((d1.x0 - x1_before).abs() < 1e-9);
    assert!((d3.x1 - x3_before).abs() < 1e-9);
    let gap12 = d2.x0 - d1.x1;
    let gap23 = d3.x0 - d2.x1;
    assert!((gap12 - gap23).abs() < 1e-9, "gap12={gap12} gap23={gap23}");

    // Undo Distribute in 1 step
    session.undo().unwrap();
    let a2_undone = transformed_aabb(session.document().nodes[&r2_id].local_affine(), 80.0, 50.0);
    assert!((a2_undone.x0 - a2.x0).abs() < 1e-9);

    // Mixed-parent Align Top aligns world page-space y0 across frame child and page child
    let mixed_cmds = build_align_commands(
        session.document(),
        page_id,
        &[r1_id, outside_id],
        AlignOption::Top,
    );
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Mixed Align Top",
            mixed_cmds,
        ))
        .unwrap();
    let w_r1 = transformed_aabb(
        session.document().world_transform(r1_id).unwrap(),
        60.0,
        40.0,
    );
    let w_out = transformed_aabb(
        session.document().world_transform(outside_id).unwrap(),
        60.0,
        40.0,
    );
    assert!((w_r1.y0 - w_out.y0).abs() < 1e-6);
}

#[test]
fn drag_snap_zoom_thresholds_locked_visible_hidden_and_group_resize() {
    use vekta_core::ops::{build_resize_node_commands, snap_drag_delta};

    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let target_locked = NodeId::new();
    let hidden_id = NodeId::new();
    let mover_id = NodeId::new();
    let grp_id = NodeId::new();
    let g_child1 = NodeId::new();
    let g_child2 = NodeId::new();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Snap & Group Fixture",
            vec![
                EditorCommand::CreateRectangle {
                    id: target_locked,
                    page_id,
                    name: None,
                    x: 300.0,
                    y: 100.0,
                    width: 200.0,
                    height: 80.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::SetLocked {
                    node_id: target_locked,
                    locked: true,
                },
                EditorCommand::CreateRectangle {
                    id: hidden_id,
                    page_id,
                    name: None,
                    x: 700.0,
                    y: 100.0,
                    width: 80.0,
                    height: 80.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::SetVisibility {
                    node_id: hidden_id,
                    visible: false,
                },
                EditorCommand::CreateRectangle {
                    id: mover_id,
                    page_id,
                    name: None,
                    x: 100.0,
                    y: 100.0,
                    width: 60.0,
                    height: 60.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreateRectangle {
                    id: g_child1,
                    page_id,
                    name: None,
                    x: 200.0,
                    y: 400.0,
                    width: 50.0,
                    height: 50.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreateRectangle {
                    id: g_child2,
                    page_id,
                    name: None,
                    x: 250.0,
                    y: 400.0,
                    width: 50.0,
                    height: 50.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreateGroup {
                    id: grp_id,
                    parent_id: page_id,
                    name: Some("G".into()),
                    child_ids: vec![g_child1, g_child2],
                },
            ],
        ))
        .unwrap();

    let mover_aabb = kurbo::Rect::new(100.0, 100.0, 160.0, 160.0);
    // Align mover's left edge (100 + dx) toward locked target_locked.x0 (300) -> exact delta = 200.
    // At 50% zoom (tol = 12.0), raw_dx = 188.5 (dist 11.5 <= 12) snaps to 200.0.
    let s50 = snap_drag_delta(
        session.document(),
        page_id,
        &[mover_id],
        mover_aabb,
        188.5,
        0.0,
        0.5,
        true,
        false,
    );
    assert!((s50.dx - 200.0).abs() < 1e-9);
    assert!(!s50.guides.is_empty());

    // At 200% zoom (tol = 3.0), raw_dx = 196.5 (dist 3.5 > 3.0) does NOT snap; 197.5 snaps.
    let no200 = snap_drag_delta(
        session.document(),
        page_id,
        &[mover_id],
        mover_aabb,
        196.5,
        0.0,
        2.0,
        true,
        false,
    );
    assert!((no200.dx - 196.5).abs() < 1e-9);
    let yes200 = snap_drag_delta(
        session.document(),
        page_id,
        &[mover_id],
        mover_aabb,
        197.5,
        0.0,
        2.0,
        true,
        false,
    );
    assert!((yes200.dx - 200.0).abs() < 1e-9);

    // Hidden node at x=700 must NOT attract snap
    let hidden_miss = snap_drag_delta(
        session.document(),
        page_id,
        &[mover_id],
        mover_aabb,
        598.0,
        0.0,
        1.0,
        true,
        false,
    );
    assert!((hidden_miss.dx - 598.0).abs() < 1e-9);

    // Ctrl bypass disables snapping dynamically
    let bypassed = snap_drag_delta(
        session.document(),
        page_id,
        &[mover_id],
        mover_aabb,
        197.5,
        0.0,
        2.0,
        true,
        true,
    );
    assert!((bypassed.dx - 197.5).abs() < 1e-9);

    // Rotate g_child1 25° -> Group now requires proportional corner handles only!
    let pose_c1 = session.document().node_pose(g_child1).unwrap();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Rotate Child",
            vec![EditorCommand::SetNodeTransform {
                node_id: g_child1,
                x: pose_c1.x,
                y: pose_c1.y,
                width: pose_c1.width,
                height: pose_c1.height,
                rotation_deg: 25.0,
            }],
        ))
        .unwrap();
    assert!(
        session
            .document()
            .selection_requires_proportional_resize(&[grp_id])
    );

    // Resize rotated group proportionally 2x from top-left anchor -> children scale without shear and undo in 1 step
    let g_pose = session.document().node_pose(grp_id).unwrap();
    let tl_before = session.document().world_corners(grp_id).unwrap()[0];
    let resize_cmds = build_resize_node_commands(
        session.document(),
        grp_id,
        (0.0, 0.0),
        (g_pose.width * 2.0, g_pose.height * 2.0),
    );
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Resize Group 2x",
            resize_cmds,
        ))
        .unwrap();
    let tl_after = session.document().world_corners(grp_id).unwrap()[0];
    assert!((tl_after.x - tl_before.x).abs() < 1e-6);
    assert!((tl_after.y - tl_before.y).abs() < 1e-6);
    assert!((session.document().node_pose(g_child1).unwrap().width - 100.0).abs() < 1e-6);

    session.undo().unwrap();
    assert!((session.document().node_pose(g_child1).unwrap().width - 50.0).abs() < 1e-6);
}

#[test]
fn page_reorder_and_layer_tree_view_metadata() {
    let mut session = EditorSession::new_untitled();
    let p1 = session.active_page();
    let p2 = NodeId::new();
    let p3 = NodeId::new();
    let frame_id = NodeId::new();
    let child_id = NodeId::new();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Pages & Hierarchy",
            vec![
                EditorCommand::CreatePage {
                    id: p2,
                    name: Some("P2".into()),
                    width: 800.0,
                    height: 600.0,
                    background: RgbaColor::WHITE,
                    surface: PageSurface::LegacyBounded,
                },
                EditorCommand::CreatePage {
                    id: p3,
                    name: Some("P3".into()),
                    width: 800.0,
                    height: 600.0,
                    background: RgbaColor::WHITE,
                    surface: PageSurface::LegacyBounded,
                },
                EditorCommand::CreateFrame {
                    id: frame_id,
                    parent_id: p1,
                    name: Some("Container".into()),
                    x: 10.0,
                    y: 20.0,
                    width: 200.0,
                    height: 150.0,
                    rotation_deg: 0.0,
                    fill: Some(RgbaColor::WHITE),
                    clip_content: true,
                },
                EditorCommand::CreateRectangle {
                    id: child_id,
                    page_id: frame_id,
                    name: Some("Inner".into()),
                    x: 15.0,
                    y: 20.0,
                    width: 50.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::SetLocked {
                    node_id: frame_id,
                    locked: true,
                },
            ],
        ))
        .unwrap();

    // Verify Layers panel tree metadata includes parent_id, index_in_parent, effective lock inheritance
    let view0 = session.view_state();
    assert_eq!(view0.layers.len(), 2);
    assert_eq!(view0.layers[0].id, frame_id);
    assert_eq!(view0.layers[0].parent_id, p1);
    assert_eq!(view0.layers[0].index_in_parent, 0);
    assert!(view0.layers[0].has_children);
    assert!(view0.layers[0].effectively_locked);
    assert_eq!(view0.layers[1].id, child_id);
    assert_eq!(view0.layers[1].parent_id, frame_id);
    assert_eq!(view0.layers[1].depth, 1);
    assert!(!view0.layers[1].locked);
    assert!(view0.layers[1].effectively_locked);

    // Reorder P3 to index 0 -> [p3, p1, p2], undo -> [p1, p2, p3]
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Reorder P3 First",
            vec![EditorCommand::ReorderPage {
                page_id: p3,
                new_index: 0,
            }],
        ))
        .unwrap();
    assert_eq!(session.document().pages, vec![p3, p1, p2]);
    session.undo().unwrap();
    assert_eq!(session.document().pages, vec![p1, p2, p3]);
    session.redo().unwrap();
    assert_eq!(session.document().pages, vec![p3, p1, p2]);
}

#[test]
fn duplicate_clones_subtree_above_source_with_10_page_offset_in_1_undo() {
    use vekta_core::build_duplicate_commands;

    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let rect_bottom = NodeId::new();
    let g_child = NodeId::new();
    let grp_top = NodeId::new();
    let sibling_above = NodeId::new();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Setup Duplicate Layers",
            vec![
                EditorCommand::CreateRectangle {
                    id: rect_bottom,
                    page_id,
                    name: Some("Bottom".into()),
                    x: 40.0,
                    y: 50.0,
                    width: 80.0,
                    height: 60.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreateRectangle {
                    id: g_child,
                    page_id,
                    name: Some("Inner".into()),
                    x: 150.0,
                    y: 120.0,
                    width: 90.0,
                    height: 50.0,
                    fill: RgbaColor::BLACK,
                },
                EditorCommand::CreateGroup {
                    id: grp_top,
                    parent_id: page_id,
                    name: Some("Grp".into()),
                    child_ids: vec![g_child],
                },
                EditorCommand::CreateRectangle {
                    id: sibling_above,
                    page_id,
                    name: Some("TopSibling".into()),
                    x: 400.0,
                    y: 50.0,
                    width: 40.0,
                    height: 40.0,
                    fill: RgbaColor::WHITE,
                },
            ],
        ))
        .unwrap();

    let orig_bottom_corners = session.document().world_corners(rect_bottom).unwrap();
    let orig_grp_corners = session.document().world_corners(grp_top).unwrap();
    let orig_child_corners = session.document().world_corners(g_child).unwrap();

    let (dup_cmds, dup_roots) =
        build_duplicate_commands(session.document(), page_id, &[grp_top, rect_bottom]);
    assert_eq!(dup_roots.len(), 2);
    assert!(!dup_roots.contains(&rect_bottom));
    assert!(!dup_roots.contains(&grp_top));

    session
        .apply_transaction(Transaction::new(session.revision(), "Duplicate", dup_cmds))
        .unwrap();

    let copy_bottom = dup_roots[0];
    let copy_grp = dup_roots[1];

    // Each copy must sit immediately above its source in layer order.
    let children = match session.document().nodes.get(&page_id).unwrap() {
        Node::Page(p) => p.children.clone(),
        _ => unreachable!(),
    };
    assert_eq!(
        children,
        vec![rect_bottom, copy_bottom, grp_top, copy_grp, sibling_above]
    );

    // Duplicated group must have a freshly allocated child node inside its subtree.
    let copy_child = match session.document().nodes.get(&copy_grp).unwrap() {
        Node::Group(g) => {
            assert_eq!(g.children.len(), 1);
            assert_ne!(g.children[0], g_child);
            g.children[0]
        }
        other => panic!("expected group, got {other:?}"),
    };

    // (+10, +10) page-unit offset verified on all world corners of both roots and subtree child.
    let c_bottom = session.document().world_corners(copy_bottom).unwrap();
    let c_grp = session.document().world_corners(copy_grp).unwrap();
    let c_child = session.document().world_corners(copy_child).unwrap();
    for i in 0..4 {
        assert!((c_bottom[i].x - (orig_bottom_corners[i].x + 10.0)).abs() < 1e-6);
        assert!((c_bottom[i].y - (orig_bottom_corners[i].y + 10.0)).abs() < 1e-6);
        assert!((c_grp[i].x - (orig_grp_corners[i].x + 10.0)).abs() < 1e-6);
        assert!((c_grp[i].y - (orig_grp_corners[i].y + 10.0)).abs() < 1e-6);
        assert!((c_child[i].x - (orig_child_corners[i].x + 10.0)).abs() < 1e-6);
        assert!((c_child[i].y - (orig_child_corners[i].y + 10.0)).abs() < 1e-6);
    }

    // Undo reverts the entire duplicate batch in 1 step.
    session.undo().unwrap();
    let restored = match session.document().nodes.get(&page_id).unwrap() {
        Node::Page(p) => p.children.clone(),
        _ => unreachable!(),
    };
    assert_eq!(restored, vec![rect_bottom, grp_top, sibling_above]);
    assert!(!session.document().nodes.contains_key(&copy_bottom));
    assert!(!session.document().nodes.contains_key(&copy_grp));
    assert!(!session.document().nodes.contains_key(&copy_child));
}

#[test]
fn copy_paste_rotated_group_across_documents_and_rejects_unsupported_payload() {
    use vekta_core::{
        CLIPBOARD_FORMAT, build_paste_commands, copy_selection_to_clipboard,
        parse_clipboard_payload,
    };

    let mut src = EditorSession::new_untitled();
    let src_page = src.active_page();
    let r1 = NodeId::new();
    let r2 = NodeId::new();
    let grp = NodeId::new();

    src.apply_transaction(Transaction::new(
        src.revision(),
        "Build Source Group",
        vec![
            EditorCommand::CreateRectangle {
                id: r1,
                page_id: src_page,
                name: Some("Child 1".into()),
                x: 100.0,
                y: 80.0,
                width: 80.0,
                height: 50.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateRectangle {
                id: r2,
                page_id: src_page,
                name: Some("Child 2".into()),
                x: 200.0,
                y: 140.0,
                width: 60.0,
                height: 40.0,
                fill: RgbaColor::BLACK,
            },
            EditorCommand::CreateGroup {
                id: grp,
                parent_id: src_page,
                name: Some("Rotated Group".into()),
                child_ids: vec![r1, r2],
            },
        ],
    ))
    .unwrap();

    let g_pose = src.document().node_pose(grp).unwrap();
    src.apply_transaction(Transaction::new(
        src.revision(),
        "Rotate Group 28 deg",
        vec![EditorCommand::SetNodeTransform {
            node_id: grp,
            x: g_pose.x,
            y: g_pose.y,
            width: g_pose.width,
            height: g_pose.height,
            rotation_deg: 28.0,
        }],
    ))
    .unwrap();

    let src_grp_corners = src.document().world_corners(grp).unwrap();
    let src_r1_corners = src.document().world_corners(r1).unwrap();
    let src_r2_corners = src.document().world_corners(r2).unwrap();

    let payload = copy_selection_to_clipboard(src.document(), src_page, &[grp]).unwrap();
    assert_eq!(payload.format, CLIPBOARD_FORMAT);
    let json = serde_json::to_string(&payload).unwrap();
    let parsed = parse_clipboard_payload(&json).unwrap();

    // Destination document with a differently rotated Frame container
    let mut dst = EditorSession::new_untitled();
    let dst_page = dst.active_page();
    let dst_frame = NodeId::new();
    dst.apply_transaction(Transaction::new(
        dst.revision(),
        "Create Rotated Dest Frame",
        vec![EditorCommand::CreateFrame {
            id: dst_frame,
            parent_id: dst_page,
            name: Some("Target Frame".into()),
            x: 320.0,
            y: 210.0,
            width: 500.0,
            height: 400.0,
            rotation_deg: -35.0,
            fill: Some(RgbaColor::WHITE),
            clip_content: false,
        }],
    ))
    .unwrap();

    let (paste_cmds, pasted_roots) =
        build_paste_commands(dst.document(), dst_frame, &parsed, (0.0, 0.0));
    assert_eq!(pasted_roots.len(), 1);
    let pasted_grp = pasted_roots[0];
    assert_ne!(pasted_grp, grp);

    dst.apply_transaction(Transaction::new(dst.revision(), "Paste", paste_cmds))
        .unwrap();

    let (pasted_r1, pasted_r2) = match dst.document().nodes.get(&pasted_grp).unwrap() {
        Node::Group(g) => {
            assert_eq!(g.children.len(), 2);
            assert_ne!(g.children[0], r1);
            assert_ne!(g.children[1], r2);
            (g.children[0], g.children[1])
        }
        other => panic!("expected pasted group, got {other:?}"),
    };

    let dst_grp_corners = dst.document().world_corners(pasted_grp).unwrap();
    let dst_r1_corners = dst.document().world_corners(pasted_r1).unwrap();
    let dst_r2_corners = dst.document().world_corners(pasted_r2).unwrap();
    for i in 0..4 {
        assert!((dst_grp_corners[i].x - src_grp_corners[i].x).abs() < 1e-6);
        assert!((dst_grp_corners[i].y - src_grp_corners[i].y).abs() < 1e-6);
        assert!((dst_r1_corners[i].x - src_r1_corners[i].x).abs() < 1e-6);
        assert!((dst_r1_corners[i].y - src_r1_corners[i].y).abs() < 1e-6);
        assert!((dst_r2_corners[i].x - src_r2_corners[i].x).abs() < 1e-6);
        assert!((dst_r2_corners[i].y - src_r2_corners[i].y).abs() < 1e-6);
    }

    // Undo paste in 1 step
    dst.undo().unwrap();
    assert!(!dst.document().nodes.contains_key(&pasted_grp));
    assert!(!dst.document().nodes.contains_key(&pasted_r1));
    assert!(!dst.document().nodes.contains_key(&pasted_r2));

    // Reject unsupported payloads cleanly
    assert!(matches!(
        parse_clipboard_payload("plain text from os"),
        Err(CoreError::UnsupportedClipboardFormat(_))
    ));
    let wrong_fmt = serde_json::json!({
        "format": "vekta/clipboard.v99",
        "source_document_id": dst.document().id,
        "items": []
    });
    assert!(matches!(
        parse_clipboard_payload(&wrong_fmt.to_string()),
        Err(CoreError::UnsupportedClipboardFormat(_))
    ));
}

#[test]
fn inspector_precision_group_transforms_frame_clear_fill_locked_reject_and_page_resize() {
    use vekta_core::build_inspector_transform_commands;

    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let r_exact = NodeId::new();
    let frame_id = NodeId::new();
    let gc1 = NodeId::new();
    let gc2 = NodeId::new();
    let grp_id = NodeId::new();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Setup Inspector Targets",
            vec![
                EditorCommand::CreateRectangle {
                    id: r_exact,
                    page_id,
                    name: Some("PreciseRect".into()),
                    x: 10.1234,
                    y: 25.5678,
                    width: 80.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreateFrame {
                    id: frame_id,
                    parent_id: page_id,
                    name: Some("Card".into()),
                    x: 200.0,
                    y: 100.0,
                    width: 240.0,
                    height: 160.0,
                    rotation_deg: 0.0,
                    fill: None,
                    clip_content: true,
                },
                EditorCommand::CreateRectangle {
                    id: gc1,
                    page_id,
                    name: None,
                    x: 300.0,
                    y: 300.0,
                    width: 40.0,
                    height: 40.0,
                    fill: RgbaColor::BLACK,
                },
                EditorCommand::CreateRectangle {
                    id: gc2,
                    page_id,
                    name: None,
                    x: 360.0,
                    y: 300.0,
                    width: 40.0,
                    height: 40.0,
                    fill: RgbaColor::WHITE,
                },
                EditorCommand::CreateGroup {
                    id: grp_id,
                    parent_id: page_id,
                    name: Some("BoxGroup".into()),
                    child_ids: vec![gc1, gc2],
                },
            ],
        ))
        .unwrap();

    // 1. Edit only W on rectangle at X = 10.1234 -> X preserves 10.1234 exact and 1 undo restores only W.
    let w_cmds = build_inspector_transform_commands(
        session.document(),
        r_exact,
        None,
        None,
        Some(175.5),
        None,
        None,
    );
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Transform Node",
            w_cmds,
        ))
        .unwrap();
    let p_after = session.document().node_pose(r_exact).unwrap();
    assert!((p_after.x - 10.1234).abs() < 1e-12);
    assert!((p_after.y - 25.5678).abs() < 1e-12);
    assert!((p_after.width - 175.5).abs() < 1e-12);
    assert!((p_after.height - 40.0).abs() < 1e-12);
    session.undo().unwrap();
    let p_undone = session.document().node_pose(r_exact).unwrap();
    assert!((p_undone.x - 10.1234).abs() < 1e-12);
    assert!((p_undone.width - 80.0).abs() < 1e-12);

    // 2. Group Move + Rotate + Resize scale children accurately once in 1 undo each.
    let grp_pose0 = session.document().node_pose(grp_id).unwrap();
    let c1_world0 = session.document().world_corners(gc1).unwrap();
    let move_grp_cmds = build_inspector_transform_commands(
        session.document(),
        grp_id,
        Some(grp_pose0.x + 50.0),
        None,
        None,
        None,
        None,
    );
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Move Group Inspector",
            move_grp_cmds,
        ))
        .unwrap();
    let c1_after_move = session.document().world_corners(gc1).unwrap();
    for i in 0..4 {
        assert!((c1_after_move[i].x - (c1_world0[i].x + 50.0)).abs() < 1e-9);
        assert!((c1_after_move[i].y - c1_world0[i].y).abs() < 1e-9);
    }

    let resize_grp_cmds = build_inspector_transform_commands(
        session.document(),
        grp_id,
        None,
        None,
        Some(grp_pose0.width * 2.0),
        None,
        None,
    );
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Resize Group Inspector",
            resize_grp_cmds,
        ))
        .unwrap();
    assert!((session.document().node_pose(gc1).unwrap().width - 80.0).abs() < 1e-6);
    session.undo().unwrap();
    assert!((session.document().node_pose(gc1).unwrap().width - 40.0).abs() < 1e-6);

    // 3. Frame fill: None -> Solid -> None (ClearFill), plus locked node fill rejection
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Set Frame Fill",
            vec![EditorCommand::SetFill {
                node_ids: vec![frame_id],
                fill: RgbaColor::rgb(16, 185, 129),
            }],
        ))
        .unwrap();
    match session.document().nodes.get(&frame_id).unwrap() {
        Node::Frame(f) => assert_eq!(f.fill, Some(RgbaColor::rgb(16, 185, 129))),
        other => panic!("expected frame, got {other:?}"),
    }
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Clear Frame Fill",
            vec![EditorCommand::ClearFill {
                node_ids: vec![frame_id],
            }],
        ))
        .unwrap();
    match session.document().nodes.get(&frame_id).unwrap() {
        Node::Frame(f) => assert_eq!(f.fill, None),
        other => panic!("expected frame, got {other:?}"),
    }

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Lock Frame",
            vec![EditorCommand::SetLocked {
                node_id: frame_id,
                locked: true,
            }],
        ))
        .unwrap();
    let lock_err = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Set Fill Locked",
            vec![EditorCommand::SetFill {
                node_ids: vec![frame_id],
                fill: RgbaColor::BLACK,
            }],
        ))
        .unwrap_err();
    assert!(matches!(lock_err, CoreError::NodeLocked(id) if id == frame_id));

    // 4. Multi-select mixed fill summary & Page ResizePage undoable
    session.set_selection(vec![r_exact, gc1]);
    let multi_view = session.view_state();
    assert_eq!(multi_view.selection_fillable_count, 2);
    assert!(multi_view.selection_fill_mixed);
    assert_eq!(multi_view.selection_fill, None);

    // The default page is now infinite: resizing it is rejected.
    // Page resize applies to legacy bounded pages (explicit fixture below).
    assert!(matches!(
        session.apply_transaction(Transaction::new(
            session.revision(),
            "Resize Infinite Page",
            vec![EditorCommand::ResizePage {
                page_id,
                width: 1920.0,
                height: 1080.0,
            }],
        )),
        Err(CoreError::InvalidDocument(_))
    ));
    let legacy_page_id = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Add Legacy Page",
            vec![EditorCommand::CreatePage {
                id: legacy_page_id,
                name: Some("Legacy".to_string()),
                width: 1440.0,
                height: 900.0,
                background: RgbaColor::WHITE,
                surface: PageSurface::LegacyBounded,
            }],
        ))
        .unwrap();
    session.switch_page(legacy_page_id).unwrap();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Resize Page",
            vec![EditorCommand::ResizePage {
                page_id: legacy_page_id,
                width: 1920.0,
                height: 1080.0,
            }],
        ))
        .unwrap();
    assert_eq!(session.active_page_node().unwrap().width, 1920.0);
    assert_eq!(session.active_page_node().unwrap().height, 1080.0);
    session.undo().unwrap();
    assert_eq!(session.active_page_node().unwrap().width, 1440.0);
    assert_eq!(session.active_page_node().unwrap().height, 900.0);
}

// ---------------------------------------------------------- S02 revision / history atomicity

fn s02_doc_at_revision(revision: u64) -> (Document, NodeId, NodeId) {
    let mut doc = Document::new_default("S02 fixture");
    let page_id = doc.pages[0];
    let rect_id = NodeId::new();
    doc.nodes.insert(
        rect_id,
        Node::Rect(vekta_core::RectNode {
            id: rect_id,
            name: "before".to_string(),
            x: 10.0,
            y: 10.0,
            width: 100.0,
            height: 100.0,
            rotation_deg: 0.0,
            fill: Some(RgbaColor::DEFAULT_RECT_FILL),
            stroke: None,
            opacity: 1.0,
            corner_radii: [0.0; 4],
            visible: true,
            locked: false,
        }),
    );
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.push(rect_id);
    }
    doc.revision = revision;
    assert!(doc.validate().is_ok(), "fixture must be valid");
    (doc, page_id, rect_id)
}

fn s02_rename(session: &EditorSession, rect_id: NodeId, name: &str) -> Transaction {
    let mut tx = Transaction::new(
        session.revision(),
        "rename",
        vec![EditorCommand::RenameNode {
            node_id: rect_id,
            name: name.to_string(),
        }],
    );
    tx.transaction_id = TransactionId::new();
    tx
}

#[test]
fn forward_transaction_at_revision_max_is_rejected_without_state_change() {
    let (doc, _page, rect_id) = s02_doc_at_revision(u64::MAX);
    let mut session = EditorSession::from_document(doc.clone(), true);
    let before_doc = session.document().clone();
    let before_selection = session.selection().to_vec();
    let before_page = session.active_page();

    let result = session.apply_transaction(s02_rename(&session, rect_id, "after"));
    assert!(
        matches!(result, Err(CoreError::RevisionExhausted(u64::MAX))),
        "expected RevisionExhausted, got {result:?}"
    );
    assert_eq!(session.document(), &before_doc);
    assert_eq!(session.revision(), u64::MAX);
    assert_eq!(session.selection(), before_selection.as_slice());
    assert_eq!(session.active_page(), before_page);
    assert_eq!(session.undo_depth(), 0);
    assert!(!session.is_dirty(), "saved checkpoint must be preserved");
}

#[test]
fn transition_into_revision_max_succeeds_then_next_mutation_is_rejected() {
    let (doc, _page, rect_id) = s02_doc_at_revision(u64::MAX - 1);
    let mut session = EditorSession::from_document(doc, false);

    session
        .apply_transaction(s02_rename(&session, rect_id, "after"))
        .expect("MAX-1 -> MAX must succeed in debug and release alike");
    assert_eq!(session.revision(), u64::MAX);
    let at_max = session.document().clone();

    let result = session.apply_transaction(s02_rename(&session, rect_id, "again"));
    assert!(matches!(result, Err(CoreError::RevisionExhausted(_))));
    assert_eq!(session.document(), &at_max);
    assert_eq!(session.revision(), u64::MAX);
    assert_eq!(session.undo_depth(), 1);
}

#[test]
fn failed_undo_at_revision_max_preserves_history_state_and_checkpoint() {
    let (doc, _page, rect_id) = s02_doc_at_revision(u64::MAX - 1);
    let mut session = EditorSession::from_document(doc, false);
    session
        .apply_transaction(s02_rename(&session, rect_id, "after"))
        .expect("transition into MAX");
    session.mark_saved(None);
    assert!(!session.is_dirty());
    let before_doc = session.document().clone();
    let before_selection = session.selection().to_vec();
    let before_page = session.active_page();

    let result = session.undo();
    assert!(
        matches!(result, Err(CoreError::RevisionExhausted(u64::MAX))),
        "expected RevisionExhausted, got {result:?}"
    );
    assert_eq!(session.document(), &before_doc);
    assert_eq!(session.revision(), u64::MAX);
    assert_eq!(
        session.undo_depth(),
        1,
        "failed undo must not consume history"
    );
    let view = session.view_state();
    assert!(view.can_undo);
    assert!(!view.can_redo);
    assert_eq!(session.selection(), before_selection.as_slice());
    assert_eq!(session.active_page(), before_page);
    assert!(!session.is_dirty(), "saved checkpoint must be preserved");
}

#[test]
fn failed_redo_at_revision_max_preserves_history_and_state() {
    // Build a genuine rename history entry in a temp session, then craft a
    // snapshot at u64::MAX whose redo stack holds that entry.
    let (doc0, _page0, rect_id) = s02_doc_at_revision(0);
    let rect_node = doc0.nodes.get(&rect_id).cloned().expect("rect node");
    let mut temp = EditorSession::from_document(doc0, false);
    temp.apply_transaction(s02_rename(&temp, rect_id, "after"))
        .unwrap();
    let entry = temp
        .to_recovery_snapshot(None, None)
        .undo_stack
        .into_iter()
        .next()
        .expect("one history entry");

    let (mut fixture, page_id, _rect) = s02_doc_at_revision(u64::MAX);
    fixture.nodes.insert(rect_id, rect_node);
    if let Some(Node::Page(page)) = fixture.nodes.get_mut(&page_id)
        && !page.children.contains(&rect_id)
    {
        page.children.push(rect_id);
    }
    assert!(fixture.validate().is_ok());

    let mut snapshot = temp.to_recovery_snapshot(None, None);
    snapshot.document_id = fixture.id;
    snapshot.document = fixture;
    snapshot.undo_stack = Vec::new();
    snapshot.redo_stack = vec![entry];
    snapshot.saved_undo_depth = None;
    snapshot.active_page = Some(page_id);

    // Historical validation with a redo entry at MAX must succeed.
    snapshot
        .validate()
        .expect("snapshot at MAX with redo history validates");

    let mut session = EditorSession::from_recovery(snapshot, &[]).expect("session at MAX");
    assert_eq!(session.revision(), u64::MAX);
    assert!(session.view_state().can_redo);
    let before_doc = session.document().clone();

    let result = session.redo();
    assert!(
        matches!(result, Err(CoreError::RevisionExhausted(u64::MAX))),
        "expected RevisionExhausted, got {result:?}"
    );
    assert_eq!(session.document(), &before_doc);
    assert_eq!(session.revision(), u64::MAX);
    assert_eq!(session.undo_depth(), 0);
    assert!(
        session.view_state().can_redo,
        "failed redo must not consume history"
    );
    assert!(!session.view_state().can_undo);
}

#[test]
fn maximum_revision_document_validates_and_round_trips_archive() {
    let (doc, _page, _rect) = s02_doc_at_revision(u64::MAX);
    assert!(doc.validate().is_ok());
    let pkg = VektaPackage::from_document(
        doc.clone(),
        "0.2.0-alpha.6",
        1_700_000_000_000,
        1_700_000_001_000,
        BTreeMap::new(),
    );
    let mut buf = Cursor::new(Vec::new());
    write_vekta_archive(&mut buf, &pkg).expect("MAX-revision doc must remain saveable");
    buf.set_position(0);
    let loaded = read_vekta_archive(buf).expect("MAX-revision doc must reload");
    assert_eq!(loaded.document, doc);
}

#[test]
fn snapshot_validation_with_history_near_revision_exhaustion() {
    let (doc, _page, rect_id) = s02_doc_at_revision(u64::MAX - 2);
    let mut session = EditorSession::from_document(doc, false);
    session
        .apply_transaction(s02_rename(&session, rect_id, "mid"))
        .unwrap();
    session
        .apply_transaction(s02_rename(&session, rect_id, "after"))
        .unwrap();
    assert_eq!(session.revision(), u64::MAX);

    let snapshot = session.to_recovery_snapshot(None, None);
    snapshot
        .validate()
        .expect("historical reconstruction must not need live-revision headroom");

    let restored = EditorSession::from_recovery(snapshot, &[]).expect("recovery at MAX");
    assert_eq!(restored.document(), session.document());
    assert_eq!(restored.revision(), u64::MAX);
    assert_eq!(restored.undo_depth(), 2);
}

#[test]
fn recovery_replay_ending_at_revision_max_and_wrapped_record_rejected() {
    let (doc, _page, rect_id) = s02_doc_at_revision(u64::MAX - 2);
    let document_id = doc.id;
    let mut session = EditorSession::from_document(doc, false);
    let snapshot0 = session.to_recovery_snapshot(None, None);

    let m1 = session
        .apply_transaction(s02_rename(&session, rect_id, "mid"))
        .unwrap();
    let m2 = session
        .apply_transaction(s02_rename(&session, rect_id, "after"))
        .unwrap();
    let records = vec![m1.recovery_record.clone(), m2.recovery_record.clone()];

    let restored = EditorSession::from_recovery(snapshot0, &records)
        .expect("replay ending exactly at MAX must succeed");
    assert_eq!(restored.document(), session.document());
    assert_eq!(restored.revision(), u64::MAX);

    // A wrapped transition (MAX -> 0) is not a valid journal record.
    let mut wrapped_tx = s02_rename(&restored, rect_id, "wrapped");
    wrapped_tx.base_revision = u64::MAX;
    let wrapped = RecoveryRecord {
        document_id,
        transaction_id: wrapped_tx.transaction_id,
        base_revision: u64::MAX,
        resulting_revision: 0,
        action: RecoveryRecordKind::ApplyTransaction {
            transaction: wrapped_tx,
        },
    };
    let err = vekta_core::validate_recovery_records(
        &[wrapped],
        document_id,
        u64::MAX - 2,
        &mut vekta_core::RecoveryWorkMeter::new(),
    )
    .expect_err("wrapped revision transition must be rejected");
    assert!(matches!(err, CoreError::RecoveryError(_)), "got {err:?}");
}

#[test]
fn rejected_forward_mutation_emits_no_recovery_record_and_keeps_dirty_state() {
    let (doc, _page, rect_id) = s02_doc_at_revision(u64::MAX - 1);
    let mut session = EditorSession::from_document(doc, true);
    session
        .apply_transaction(s02_rename(&session, rect_id, "after"))
        .unwrap();
    assert!(session.is_dirty());
    let before_doc = session.document().clone();

    // Err carries no CommittedMutation, hence no recovery record exists
    // for the rejected mutation; session state must be byte-identical.
    let result = session.apply_transaction(s02_rename(&session, rect_id, "again"));
    assert!(matches!(result, Err(CoreError::RevisionExhausted(_))));
    assert_eq!(session.document(), &before_doc);
    assert!(session.is_dirty(), "dirty state preserved across rejection");
    assert_eq!(session.undo_depth(), 1);
}

// ---------------------------------------------------------- PR3A structural preflight

fn pr3a_rect(id: NodeId, name: &str) -> Node {
    Node::Rect(vekta_core::RectNode {
        id,
        name: name.to_string(),
        x: 0.0,
        y: 0.0,
        width: 10.0,
        height: 10.0,
        rotation_deg: 0.0,
        fill: Some(RgbaColor::DEFAULT_RECT_FILL),
        stroke: None,
        opacity: 1.0,
        corner_radii: [0.0; 4],
        visible: true,
        locked: false,
    })
}

fn pr3a_frame(id: NodeId, children: Vec<NodeId>) -> Node {
    Node::Frame(FrameNode {
        id,
        name: format!("f-{id}"),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        rotation_deg: 0.0,
        fill: None,
        clip_content: true,
        visible: true,
        locked: false,
        children,
    })
}

fn pr3a_chain(n: usize) -> (NodeId, NodeId, Vec<Node>) {
    let ids: Vec<NodeId> = (0..n).map(|_| NodeId::new()).collect();
    let nodes = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let children = if i + 1 < n {
                vec![ids[i + 1]]
            } else {
                Vec::new()
            };
            pr3a_frame(*id, children)
        })
        .collect();
    (ids[0], ids[n - 1], nodes)
}

fn pr3a_flat_doc(n_rects: usize) -> (Document, Vec<NodeId>) {
    let mut doc = Document::new_default("pr3a-fixture");
    let page_id = doc.pages[0];
    let ids: Vec<NodeId> = (0..n_rects).map(|_| NodeId::new()).collect();
    for id in &ids {
        doc.nodes.insert(*id, pr3a_rect(*id, "r"));
    }
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.extend(ids.iter().copied());
    }
    (doc, ids)
}

fn pr3a_apply(
    session: &mut EditorSession,
    label: &str,
    commands: Vec<EditorCommand>,
) -> Result<vekta_core::CommittedMutation, CoreError> {
    let mut tx = Transaction::new(session.revision(), label, commands);
    tx.transaction_id = TransactionId::new();
    session.apply_transaction(tx)
}

fn pr3a_assert_session_unchanged(
    session: &EditorSession,
    before_doc: &Document,
    before_revision: u64,
    before_undo_depth: usize,
    before_dirty: bool,
) {
    assert_eq!(session.document(), before_doc, "document must be unchanged");
    assert_eq!(session.revision(), before_revision);
    assert_eq!(session.undo_depth(), before_undo_depth);
    assert_eq!(session.is_dirty(), before_dirty);
}

#[test]
fn depth_256_subtree_insert_commits_and_undo_redo_at_boundary() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let (root, _deepest, nodes) = pr3a_chain(256);
    let m = pr3a_apply(
        &mut session,
        "insert-256",
        vec![EditorCommand::InsertSubtree {
            parent_id: page_id,
            index: None,
            root_id: root,
            nodes,
        }],
    )
    .expect("depth exactly 256 must commit");
    assert_eq!(m.summary.resulting_revision, 1);
    assert!(session.document().validate().is_ok());

    session.undo().expect("undo at boundary");
    assert!(session.document().validate().is_ok());
    session.redo().expect("redo at boundary");
    assert!(session.document().validate().is_ok());
    assert!(session.document().nodes.contains_key(&root));
}

#[test]
fn depth_257_subtree_insert_rejected_atomically() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let before = session.document().clone();
    let (root, _deepest, nodes) = pr3a_chain(257);
    let r = pr3a_apply(
        &mut session,
        "insert-257",
        vec![EditorCommand::InsertSubtree {
            parent_id: page_id,
            index: None,
            root_id: root,
            nodes,
        }],
    );
    assert!(
        matches!(r, Err(CoreError::InvalidGeometry { .. })),
        "expected depth rejection, got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &before, 0, 0, false);
}

#[test]
fn depth_10000_subtree_insert_rejected_without_stack_overflow() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let before = session.document().clone();
    let (root, _deepest, nodes) = pr3a_chain(10_000);
    // Previously this aborted the process with STATUS_STACK_OVERFLOW
    // during apply; reaching the assertion is itself the regression check.
    let r = pr3a_apply(
        &mut session,
        "insert-10000",
        vec![EditorCommand::InsertSubtree {
            parent_id: page_id,
            index: None,
            root_id: root,
            nodes,
        }],
    );
    assert!(
        matches!(r, Err(CoreError::InvalidGeometry { .. })),
        "got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &before, 0, 0, false);
}

#[test]
fn reparent_to_combined_depth_300_rejected_and_shallow_reparent_succeeds() {
    // 200-deep destination chain + 100-deep moved chain = depth 300.
    let build = |b_depth: usize| {
        let mut doc = Document::new_default("pr3a-fixture");
        let page_id = doc.pages[0];
        let (a_root, a_deepest, a_nodes) = pr3a_chain(200);
        let (b_root, _b_deepest, b_nodes) = pr3a_chain(b_depth);
        for n in a_nodes.iter().chain(b_nodes.iter()) {
            doc.nodes.insert(n.id(), n.clone());
        }
        if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
            page.children.push(a_root);
            page.children.push(b_root);
        }
        assert!(doc.validate().is_ok());
        (doc, a_deepest, b_root)
    };

    let (doc, dest, b_root) = build(100);
    let mut session = EditorSession::from_document(doc.clone(), true);
    let r = pr3a_apply(
        &mut session,
        "reparent-300",
        vec![EditorCommand::ReparentNodes {
            node_ids: vec![b_root],
            new_parent_id: dest,
            index: None,
        }],
    );
    assert!(
        matches!(r, Err(CoreError::InvalidGeometry { .. })),
        "got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &doc, 0, 0, false);

    // Positive control: 200 + 50-deep subtree = deepest 250, within limit.
    let (doc, dest, b_root) = build(50);
    let mut session = EditorSession::from_document(doc, false);
    pr3a_apply(
        &mut session,
        "reparent-250",
        vec![EditorCommand::ReparentNodes {
            node_ids: vec![b_root],
            new_parent_id: dest,
            index: None,
        }],
    )
    .expect("resulting depth 250 must succeed");
    assert!(session.document().validate().is_ok());
}

#[test]
fn clipboard_paste_depth_300_rejected() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let before = session.document().clone();
    let (root, _deepest, nodes) = pr3a_chain(300);
    let payload = vekta_core::VektaClipboardPayload {
        format: vekta_core::CLIPBOARD_FORMAT.to_string(),
        source_document_id: session.document().id,
        items: vec![vekta_core::ClipboardItem {
            root_id: root,
            source_page_x: 0.0,
            source_page_y: 0.0,
            source_page_rotation_deg: 0.0,
            nodes,
        }],
    };
    let (commands, _roots) =
        vekta_core::build_paste_commands(session.document(), page_id, &payload, (0.0, 0.0));
    let r = pr3a_apply(&mut session, "paste-300", commands);
    assert!(
        matches!(r, Err(CoreError::InvalidGeometry { .. })),
        "got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &before, 0, 0, false);
}

#[test]
fn grouping_that_would_exceed_depth_limit_rejected() {
    let mut doc = Document::new_default("pr3a-fixture");
    let page_id = doc.pages[0];
    let (a_root, a_deepest, a_nodes) = pr3a_chain(200);
    // B (56 frames, height 55) under the 200-deep chain puts the fixture
    // deepest node at exactly depth 256 — valid. Grouping B under a new
    // group at that parent pushes it to 257.
    let (b_root, _b_deepest, b_nodes) = pr3a_chain(56);
    let rect_id = NodeId::new();
    for n in a_nodes.iter().chain(b_nodes.iter()) {
        doc.nodes.insert(n.id(), n.clone());
    }
    doc.nodes.insert(rect_id, pr3a_rect(rect_id, "leaf"));
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.push(a_root);
    }
    if let Some(Node::Frame(deepest)) = doc.nodes.get_mut(&a_deepest) {
        deepest.children.push(rect_id);
        deepest.children.push(b_root);
    }
    assert!(
        doc.validate().is_ok(),
        "fixture deepest node is exactly depth 256"
    );
    assert_eq!(doc.nodes.len(), 1 + 200 + 56 + 1);
    let mut session = EditorSession::from_document(doc.clone(), true);
    let r = pr3a_apply(
        &mut session,
        "group-300",
        vec![EditorCommand::CreateGroup {
            id: NodeId::new(),
            parent_id: a_deepest,
            name: None,
            child_ids: vec![rect_id, b_root],
        }],
    );
    assert!(
        matches!(r, Err(CoreError::InvalidGeometry { .. })),
        "got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &doc, 0, 0, false);
}

#[test]
fn create_frame_at_depth_boundary_commits_then_next_is_rejected() {
    let mut doc = Document::new_default("pr3a-fixture");
    let page_id = doc.pages[0];
    let (a_root, a_deepest, a_nodes) = pr3a_chain(255);
    for n in &a_nodes {
        doc.nodes.insert(n.id(), n.clone());
    }
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.push(a_root);
    }
    assert!(doc.validate().is_ok());
    let mut session = EditorSession::from_document(doc, false);

    let f256 = NodeId::new();
    pr3a_apply(
        &mut session,
        "create-256",
        vec![EditorCommand::CreateFrame {
            id: f256,
            parent_id: a_deepest,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            rotation_deg: 0.0,
            fill: None,
            clip_content: true,
        }],
    )
    .expect("depth 256 create must succeed");
    assert!(session.document().validate().is_ok());

    let before = session.document().clone();
    let rev = session.revision();
    let depth = session.undo_depth();
    let r = pr3a_apply(
        &mut session,
        "create-257",
        vec![EditorCommand::CreateFrame {
            id: NodeId::new(),
            parent_id: f256,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            rotation_deg: 0.0,
            fill: None,
            clip_content: true,
        }],
    );
    assert!(
        matches!(r, Err(CoreError::InvalidGeometry { .. })),
        "got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &before, rev, depth, session.is_dirty());
}

#[test]
fn cumulative_depth_overflow_across_commands_rejected_atomically() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let before = session.document().clone();
    let ids: Vec<NodeId> = (0..300).map(|_| NodeId::new()).collect();
    let mut commands = Vec::with_capacity(300);
    let mut parent = page_id;
    for id in &ids {
        commands.push(EditorCommand::CreateFrame {
            id: *id,
            parent_id: parent,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            rotation_deg: 0.0,
            fill: None,
            clip_content: true,
        });
        parent = *id;
    }
    let r = pr3a_apply(&mut session, "nest-300", commands);
    assert!(
        matches!(r, Err(CoreError::InvalidGeometry { .. })),
        "got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &before, 0, 0, false);
}

#[test]
fn exact_node_limit_document_accepted_and_next_node_rejected() {
    // 99,999 rects + 1 page = 100,000 total nodes (the documented bound).
    let (doc, ids) = pr3a_flat_doc(99_999);
    assert!(doc.validate().is_ok());
    let mut session = EditorSession::from_document(doc, false);
    pr3a_apply(
        &mut session,
        "rename-at-limit",
        vec![EditorCommand::RenameNode {
            node_id: ids[0],
            name: "still-editable".to_string(),
        }],
    )
    .expect("ordinary edit at exactly MAX_DOCUMENT_NODES must succeed");

    let before = session.document().clone();
    let rev = session.revision();
    let depth = session.undo_depth();
    let dirty = session.is_dirty();
    let page_id = session.active_page();
    let r = pr3a_apply(
        &mut session,
        "one-too-many",
        vec![EditorCommand::CreateRectangle {
            id: NodeId::new(),
            page_id,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            fill: RgbaColor::DEFAULT_RECT_FILL,
        }],
    );
    assert!(
        matches!(r, Err(CoreError::InvalidDocument(_))),
        "expected node-count rejection, got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &before, rev, depth, dirty);
}

#[test]
fn oversized_insert_payload_and_aggregate_count_overflow_rejected() {
    // Single oversized payload (100,001 nodes) into an empty document.
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let before = session.document().clone();
    let root = NodeId::new();
    let mut nodes = Vec::with_capacity(100_001);
    let kids: Vec<NodeId> = (0..100_000).map(|_| NodeId::new()).collect();
    nodes.push(pr3a_frame(root, kids.clone()));
    for kid in &kids {
        nodes.push(pr3a_rect(*kid, "k"));
    }
    let r = pr3a_apply(
        &mut session,
        "insert-oversized",
        vec![EditorCommand::InsertSubtree {
            parent_id: page_id,
            index: None,
            root_id: root,
            nodes,
        }],
    );
    assert!(
        matches!(r, Err(CoreError::InvalidDocument(_))),
        "expected count rejection, got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &before, 0, 0, false);

    // Aggregate across commands: at 99,999 total, a two-create transaction
    // must fail atomically on the second create.
    let (doc, _ids) = pr3a_flat_doc(99_998);
    let mut session = EditorSession::from_document(doc.clone(), true);
    let page_id = session.active_page();
    let mk = |page_id| EditorCommand::CreateRectangle {
        id: NodeId::new(),
        page_id,
        name: None,
        x: 0.0,
        y: 0.0,
        width: 10.0,
        height: 10.0,
        fill: RgbaColor::DEFAULT_RECT_FILL,
    };
    let r = pr3a_apply(&mut session, "two-creates", vec![mk(page_id), mk(page_id)]);
    assert!(
        matches!(r, Err(CoreError::InvalidDocument(_))),
        "expected aggregate count rejection, got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &doc, 0, 0, false);
}

#[test]
fn cyclic_disconnected_and_multiply_owned_payloads_rejected() {
    // Cyclic: A -> B -> A.
    let a = NodeId::new();
    let b = NodeId::new();
    let cyclic = vec![pr3a_frame(a, vec![b]), pr3a_frame(b, vec![a])];
    // Disconnected: reachable root plus an orphan rect.
    let root = NodeId::new();
    let orphan = NodeId::new();
    let disconnected = vec![pr3a_frame(root, Vec::new()), pr3a_rect(orphan, "orphan")];
    // Multiply owned: root lists the same child twice.
    let root2 = NodeId::new();
    let child = NodeId::new();
    let multiply = vec![
        pr3a_frame(root2, vec![child, child]),
        pr3a_rect(child, "child"),
    ];

    for (label, root_id, nodes) in [
        ("cyclic", a, cyclic),
        ("disconnected", root, disconnected),
        ("multiply-owned", root2, multiply),
    ] {
        let mut session = EditorSession::new_untitled();
        let page_id = session.active_page();
        let before = session.document().clone();
        let r = pr3a_apply(
            &mut session,
            &format!("insert-{label}"),
            vec![EditorCommand::InsertSubtree {
                parent_id: page_id,
                index: None,
                root_id,
                nodes,
            }],
        );
        assert!(r.is_err(), "{label} payload must be rejected, got {r:?}");
        pr3a_assert_session_unchanged(&session, &before, 0, 0, false);
    }
}

#[test]
fn valid_command_followed_by_structurally_invalid_command_rolls_back() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let before = session.document().clone();
    let (root, _deepest, nodes) = pr3a_chain(257);
    let r = pr3a_apply(
        &mut session,
        "valid-then-invalid",
        vec![
            EditorCommand::CreateRectangle {
                id: NodeId::new(),
                page_id,
                name: None,
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::InsertSubtree {
                parent_id: page_id,
                index: None,
                root_id: root,
                nodes,
            },
        ],
    );
    assert!(r.is_err(), "got {r:?}");
    pr3a_assert_session_unchanged(&session, &before, 0, 0, false);
}

#[test]
fn wide_sibling_subtree_insert_succeeds() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let root = NodeId::new();
    let kids: Vec<NodeId> = (0..20_000).map(|_| NodeId::new()).collect();
    let mut nodes = vec![pr3a_frame(root, kids.clone())];
    for kid in &kids {
        nodes.push(pr3a_rect(*kid, "k"));
    }
    pr3a_apply(
        &mut session,
        "insert-wide",
        vec![EditorCommand::InsertSubtree {
            parent_id: page_id,
            index: None,
            root_id: root,
            nodes,
        }],
    )
    .expect("wide shallow subtree must commit");
    assert!(session.document().validate().is_ok());
    assert_eq!(session.document().nodes.len(), 20_002);
}

#[test]
fn large_multi_selection_reparent_succeeds() {
    let (doc, ids) = pr3a_flat_doc(5_000);
    let mut session = EditorSession::from_document(doc, false);
    let page_id = session.active_page();
    let frame_id = NodeId::new();
    pr3a_apply(
        &mut session,
        "make-frame",
        vec![EditorCommand::CreateFrame {
            id: frame_id,
            parent_id: page_id,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
            rotation_deg: 0.0,
            fill: None,
            clip_content: true,
        }],
    )
    .unwrap();
    pr3a_apply(
        &mut session,
        "reparent-all",
        vec![EditorCommand::ReparentNodes {
            node_ids: ids.clone(),
            new_parent_id: frame_id,
            index: None,
        }],
    )
    .expect("large shallow reparent must succeed");
    assert!(session.document().validate().is_ok());
    if let Some(Node::Frame(f)) = session.document().nodes.get(&frame_id) {
        assert_eq!(f.children.len(), 5_000);
    } else {
        panic!("frame missing");
    }
}

#[test]
fn malformed_historical_forward_and_recovery_replay_structural_rejection() {
    // A snapshot whose recorded undo entry forwards a too-deep insert must
    // fail historical validation (replay hits PR3A preflight).
    let (doc, _page, rect_id) = s02_doc_at_revision(0);
    let mut session = EditorSession::from_document(doc, false);
    session
        .apply_transaction(s02_rename(&session, rect_id, "after"))
        .unwrap();
    let mut snapshot = session.to_recovery_snapshot(None, None);
    let mut bad_entry = snapshot.undo_stack.remove(0);
    let (root, _deepest, nodes) = pr3a_chain(300);
    bad_entry.forward = {
        let mut t = Transaction::new(
            0,
            "bad-insert",
            vec![EditorCommand::InsertSubtree {
                parent_id: snapshot.document.pages[0],
                index: None,
                root_id: root,
                nodes,
            }],
        );
        t.transaction_id = TransactionId::new();
        t
    };
    // The recorded inverse is left as-is: historical forward replay hits
    // the PR3A depth preflight before any inverse comparison.
    snapshot.undo_stack = vec![bad_entry];
    snapshot.saved_undo_depth = None;
    assert!(
        snapshot.validate().is_err(),
        "historical replay of a too-deep insert must be rejected"
    );

    // Journal replay of the same mutation from a clean snapshot also fails.
    let (root2, _d2, nodes2) = pr3a_chain(300);
    let mut tx = Transaction::new(
        0,
        "bad-insert",
        vec![EditorCommand::InsertSubtree {
            parent_id: snapshot.document.pages[0],
            index: None,
            root_id: root2,
            nodes: nodes2,
        }],
    );
    tx.transaction_id = TransactionId::new();
    let record = RecoveryRecord {
        document_id: snapshot.document.id,
        transaction_id: tx.transaction_id,
        base_revision: 0,
        resulting_revision: 1,
        action: RecoveryRecordKind::ApplyTransaction { transaction: tx },
    };
    let clean = {
        let (d, _p, _r) = s02_doc_at_revision(0);
        let s = EditorSession::from_document(d, true);
        let mut snap = s.to_recovery_snapshot(None, None);
        snap.document_id = snapshot.document.id;
        snap.document = snapshot.document.clone();
        // The record transitions revision 0 -> 1; the snapshot must sit at
        // revision 0 or replay would skip it as already applied.
        snap.document.revision = 0;
        snap.active_page = Some(snap.document.pages[0]);
        snap
    };
    assert!(
        EditorSession::from_recovery(clean, &[record]).is_err(),
        "journal replay of a too-deep insert must be rejected"
    );
}

#[test]
fn clipboard_preorder_and_delete_undo_ordering_preserved() {
    // Fixture: page -> F -> [A, G -> [B, C]]
    let mut doc = Document::new_default("pr3a-fixture");
    let page_id = doc.pages[0];
    let f_id = NodeId::new();
    let g_id = NodeId::new();
    let (a, b, c) = (NodeId::new(), NodeId::new(), NodeId::new());
    doc.nodes.insert(f_id, pr3a_frame(f_id, vec![a, g_id]));
    doc.nodes.insert(
        g_id,
        Node::Group(vekta_core::GroupNode {
            id: g_id,
            name: "G".to_string(),
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            rotation_deg: 0.0,
            visible: true,
            locked: false,
            children: vec![b, c],
        }),
    );
    doc.nodes.insert(a, pr3a_rect(a, "A"));
    doc.nodes.insert(b, pr3a_rect(b, "B"));
    doc.nodes.insert(c, pr3a_rect(c, "C"));
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.push(f_id);
    }
    assert!(doc.validate().is_ok());

    let payload =
        vekta_core::copy_selection_to_clipboard(&doc, page_id, &[f_id]).expect("copy payload");
    let order: Vec<NodeId> = payload.items[0]
        .nodes
        .iter()
        .map(vekta_core::Node::id)
        .collect();
    assert_eq!(
        order,
        vec![f_id, a, g_id, b, c],
        "preorder must be preserved"
    );

    let original = doc.clone();
    let mut session = EditorSession::from_document(doc, false);
    pr3a_apply(
        &mut session,
        "delete-tree",
        vec![EditorCommand::DeleteNodes {
            node_ids: vec![f_id],
        }],
    )
    .expect("delete subtree");
    session.undo().expect("undo delete");
    // Revision legitimately differs (0 -> delete 1 -> undo 2); node content
    // and page structure must be restored exactly.
    assert_eq!(
        session.document().nodes,
        original.nodes,
        "iterative deletion must preserve inverse ordering exactly"
    );
    assert_eq!(session.document().pages, original.pages);
}

#[test]
fn dedup_selected_roots_large_selection_matches_scan_semantics() {
    // Page with 20 flat rects + a frame holding 3 rects. Selection mixes
    // ancestors, covered descendants, and a duplicate; length > 16 puts
    // dedup on the parent-map path (PR3B), which must match scan semantics.
    let mut doc = Document::new_default("pr3b-fixture");
    let page_id = doc.pages[0];
    let rects: Vec<NodeId> = (0..20).map(|_| NodeId::new()).collect();
    let frame_id = NodeId::new();
    let inner: Vec<NodeId> = (0..3).map(|_| NodeId::new()).collect();
    for id in &rects {
        doc.nodes.insert(*id, pr3a_rect(*id, "r"));
    }
    doc.nodes
        .insert(frame_id, pr3a_frame(frame_id, inner.clone()));
    for id in &inner {
        doc.nodes.insert(*id, pr3a_rect(*id, "i"));
    }
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.extend(rects.iter().copied());
        page.children.push(frame_id);
    }
    assert!(doc.validate().is_ok());

    let mut selection: Vec<NodeId> = rects.clone();
    selection.push(frame_id);
    selection.push(inner[0]); // covered by frame_id ancestor
    selection.push(rects[0]); // duplicate
    selection.push(inner[2]); // covered by frame_id ancestor
    assert!(selection.len() > 16);

    let mut expected: Vec<NodeId> = rects.clone();
    expected.push(frame_id);
    assert_eq!(doc.dedup_selected_roots(&selection), expected);

    // Descendants of a selected ancestor are dropped regardless of input
    // order; surviving roots keep first-seen input order in both directions.
    let mut reversed = selection.clone();
    reversed.reverse();
    let got = doc.dedup_selected_roots(&reversed);
    assert_eq!(got.first(), Some(&rects[0]));
    assert_eq!(got.len(), expected.len());
    assert!(got.contains(&frame_id));
    assert!(!got.contains(&inner[0]) && !got.contains(&inner[2]));
}

// ---------------------------------------------------------- S06 multi-insert placement

fn s06_world_xy(doc: &Document, id: NodeId) -> (f64, f64) {
    let c = doc
        .world_transform(id)
        .expect("world transform")
        .as_coeffs();
    (c[4], c[5])
}

fn s06_assert_world(doc: &Document, id: NodeId, expected: (f64, f64), label: &str) {
    let (x, y) = s06_world_xy(doc, id);
    assert!(
        (x - expected.0).abs() < 1e-6 && (y - expected.1).abs() < 1e-6,
        "{label}: expected world ({}, {}), got ({x}, {y})",
        expected.0,
        expected.1
    );
}

fn s06_group_doc(rotation_deg: f64) -> (Document, NodeId, NodeId, NodeId) {
    let mut doc = Document::new_default("s06-fixture");
    let page_id = doc.pages[0];
    let group_id = NodeId::new();
    let inner_id = NodeId::new();
    doc.nodes.insert(
        group_id,
        Node::Group(vekta_core::GroupNode {
            id: group_id,
            name: "G".to_string(),
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            rotation_deg,
            visible: true,
            locked: false,
            children: vec![inner_id],
        }),
    );
    doc.nodes.insert(inner_id, pr3a_rect(inner_id, "inner"));
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.push(group_id);
    }
    assert!(doc.validate().is_ok());
    (doc, page_id, group_id, inner_id)
}

fn s06_payload(
    source_document_id: vekta_core::DocumentId,
    targets: &[(f64, f64)],
) -> vekta_core::VektaClipboardPayload {
    let items = targets
        .iter()
        .map(|&(x, y)| {
            let src_id = NodeId::new();
            vekta_core::ClipboardItem {
                root_id: src_id,
                source_page_x: x,
                source_page_y: y,
                source_page_rotation_deg: 0.0,
                nodes: vec![pr3a_rect(src_id, "pasted")],
            }
        })
        .collect();
    vekta_core::VektaClipboardPayload {
        format: vekta_core::CLIPBOARD_FORMAT.to_string(),
        source_document_id,
        items,
    }
}

#[test]
fn s06_exact_reproduced_60_lands_at_60_after_negative_expansion() {
    let (doc, _page, group_id, inner_id) = s06_group_doc(0.0);
    let payload = s06_payload(doc.id, &[(-50.0, 0.0), (60.0, 0.0)]);
    let (commands, roots) = vekta_core::build_paste_commands(&doc, group_id, &payload, (0.0, 0.0));
    let mut session = EditorSession::from_document(doc, false);
    pr3a_apply(&mut session, "paste", commands).expect("paste must commit");

    // Independently derived intent: item worlds are (-50, 0) and (60, 0).
    s06_assert_world(session.document(), roots[0], (-50.0, 0.0), "first pasted");
    s06_assert_world(
        session.document(),
        roots[1],
        (60.0, 0.0),
        "second pasted (was 10)",
    );
    // Untouched sibling stays stationary in world space.
    s06_assert_world(session.document(), inner_id, (0.0, 0.0), "existing sibling");
    if let Some(Node::Group(g)) = session.document().nodes.get(&group_id) {
        assert!((g.x + 50.0).abs() < 1e-6 && (g.width - 120.0).abs() < 1e-6);
    } else {
        panic!("group missing");
    }
    assert!(session.document().validate().is_ok());
}

#[test]
fn s06_expansion_positive_and_both_axes_preserved() {
    let (doc, _page, group_id, _inner) = s06_group_doc(0.0);
    let payload = s06_payload(doc.id, &[(-30.0, -40.0), (60.0, 0.0), (0.0, 60.0)]);
    let (commands, roots) = vekta_core::build_paste_commands(&doc, group_id, &payload, (0.0, 0.0));
    let mut session = EditorSession::from_document(doc, false);
    pr3a_apply(&mut session, "paste3", commands).unwrap();

    s06_assert_world(session.document(), roots[0], (-30.0, -40.0), "neg-neg");
    s06_assert_world(session.document(), roots[1], (60.0, 0.0), "pos-x");
    s06_assert_world(session.document(), roots[2], (0.0, 60.0), "pos-y");
    if let Some(Node::Group(g)) = session.document().nodes.get(&group_id) {
        // Union of 10x10 items: x -30..70 (w=100), y -40..70 (h=110).
        assert!((g.x + 30.0).abs() < 1e-6 && (g.y + 40.0).abs() < 1e-6);
        assert!((g.width - 100.0).abs() < 1e-6 && (g.height - 110.0).abs() < 1e-6);
    }
    assert!(session.document().validate().is_ok());
}

#[test]
fn s06_rotated_destination_group_preserves_intended_worlds() {
    let (doc, _page, group_id, inner_id) = s06_group_doc(30.0);
    let inner_before = s06_world_xy(&doc, inner_id);
    let payload = s06_payload(doc.id, &[(-50.0, 10.0), (60.0, 20.0)]);
    let (commands, roots) = vekta_core::build_paste_commands(&doc, group_id, &payload, (0.0, 0.0));
    let mut session = EditorSession::from_document(doc, false);
    pr3a_apply(&mut session, "paste-rotated", commands).unwrap();

    s06_assert_world(session.document(), roots[0], (-50.0, 10.0), "rotated first");
    s06_assert_world(session.document(), roots[1], (60.0, 20.0), "rotated second");
    let inner_after = s06_world_xy(session.document(), inner_id);
    assert!(
        (inner_after.0 - inner_before.0).abs() < 1e-6
            && (inner_after.1 - inner_before.1).abs() < 1e-6,
        "existing sibling must stay stationary under rotated refit"
    );
    assert!(session.document().validate().is_ok());
}

#[test]
fn s06_nested_group_paste_preserves_worlds_and_expands_ancestors() {
    let mut doc = Document::new_default("s06-nested");
    let page_id = doc.pages[0];
    let (g1, g2, inner) = (NodeId::new(), NodeId::new(), NodeId::new());
    doc.nodes.insert(
        g1,
        Node::Group(vekta_core::GroupNode {
            id: g1,
            name: "G1".to_string(),
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            rotation_deg: 0.0,
            visible: true,
            locked: false,
            children: vec![g2],
        }),
    );
    doc.nodes.insert(
        g2,
        Node::Group(vekta_core::GroupNode {
            id: g2,
            name: "G2".to_string(),
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            rotation_deg: 0.0,
            visible: true,
            locked: false,
            children: vec![inner],
        }),
    );
    doc.nodes.insert(inner, pr3a_rect(inner, "inner"));
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.push(g1);
    }
    assert!(doc.validate().is_ok());

    let payload = s06_payload(doc.id, &[(-50.0, 0.0), (60.0, 0.0)]);
    let (commands, roots) = vekta_core::build_paste_commands(&doc, g2, &payload, (0.0, 0.0));
    let mut session = EditorSession::from_document(doc, false);
    pr3a_apply(&mut session, "paste-nested", commands).unwrap();

    s06_assert_world(session.document(), roots[0], (-50.0, 0.0), "nested first");
    s06_assert_world(session.document(), roots[1], (60.0, 0.0), "nested second");
    s06_assert_world(session.document(), inner, (0.0, 0.0), "nested sibling");
    // Ancestor group expands to the union as well: x=-50, w=120.
    if let Some(Node::Group(g)) = session.document().nodes.get(&g1) {
        assert!((g.x + 50.0).abs() < 1e-6 && (g.width - 120.0).abs() < 1e-6);
    } else {
        panic!("outer group missing");
    }
    assert!(session.document().validate().is_ok());
}

#[test]
fn s06_multi_object_duplication_offsets_preserved() {
    let mut doc = Document::new_default("s06-dup");
    let page_id = doc.pages[0];
    let group_id = NodeId::new();
    let (s1, s2) = (NodeId::new(), NodeId::new());
    doc.nodes.insert(
        group_id,
        Node::Group(vekta_core::GroupNode {
            id: group_id,
            name: "G".to_string(),
            x: 0.0,
            y: 0.0,
            width: 15.0,
            height: 15.0,
            rotation_deg: 0.0,
            visible: true,
            locked: false,
            children: vec![s1, s2],
        }),
    );
    let mut r1 = pr3a_rect(s1, "s1");
    if let Node::Rect(r) = &mut r1 {
        r.x = 0.0;
        r.y = 0.0;
    }
    let mut r2 = pr3a_rect(s2, "s2");
    if let Node::Rect(r) = &mut r2 {
        r.x = 5.0;
        r.y = 5.0;
    }
    doc.nodes.insert(s1, r1);
    doc.nodes.insert(s2, r2);
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.push(group_id);
    }
    assert!(doc.validate().is_ok());
    let w1 = s06_world_xy(&doc, s1);
    let w2 = s06_world_xy(&doc, s2);

    let (commands, roots) = vekta_core::build_duplicate_commands(&doc, page_id, &[s1, s2]);
    assert_eq!(roots.len(), 2);
    let mut session = EditorSession::from_document(doc, false);
    pr3a_apply(&mut session, "duplicate", commands).unwrap();

    // Each copy sits at its source world position + (10, 10).
    s06_assert_world(
        session.document(),
        roots[0],
        (w1.0 + 10.0, w1.1 + 10.0),
        "copy of s1",
    );
    s06_assert_world(
        session.document(),
        roots[1],
        (w2.0 + 10.0, w2.1 + 10.0),
        "copy of s2",
    );
    s06_assert_world(session.document(), s1, w1, "source s1 stationary");
    s06_assert_world(session.document(), s2, w2, "source s2 stationary");
    assert!(session.document().validate().is_ok());
}

#[test]
fn s06_insertion_at_index_within_expanding_group_order_and_worlds() {
    let (doc, _page, group_id, inner_id) = s06_group_doc(0.0);
    let (a_id, b_id) = (NodeId::new(), NodeId::new());
    let mut a = pr3a_rect(a_id, "A");
    if let Node::Rect(r) = &mut a {
        r.x = -50.0;
    }
    let mut b = pr3a_rect(b_id, "B");
    if let Node::Rect(r) = &mut b {
        r.x = 60.0;
    }
    let mut session = EditorSession::from_document(doc, false);
    pr3a_apply(
        &mut session,
        "indexed-inserts",
        vec![
            EditorCommand::InsertSubtree {
                parent_id: group_id,
                index: Some(0),
                root_id: a_id,
                nodes: vec![a],
            },
            EditorCommand::InsertSubtree {
                parent_id: group_id,
                index: Some(0),
                root_id: b_id,
                nodes: vec![b],
            },
        ],
    )
    .unwrap();

    s06_assert_world(session.document(), a_id, (-50.0, 0.0), "indexed A");
    s06_assert_world(session.document(), b_id, (60.0, 0.0), "indexed B");
    if let Some(Node::Group(g)) = session.document().nodes.get(&group_id) {
        assert_eq!(g.children, vec![b_id, a_id, inner_id]);
    } else {
        panic!("group missing");
    }
}

#[test]
fn s06_mixed_insert_move_insert_shares_one_basis() {
    let (doc, _page, group_id, inner_id) = s06_group_doc(0.0);
    let (a_id, b_id) = (NodeId::new(), NodeId::new());
    let mut a = pr3a_rect(a_id, "A");
    if let Node::Rect(r) = &mut a {
        r.x = -50.0;
    }
    let mut b = pr3a_rect(b_id, "B");
    if let Node::Rect(r) = &mut b {
        r.x = 60.0;
    }
    let mut session = EditorSession::from_document(doc, false);
    pr3a_apply(
        &mut session,
        "mixed",
        vec![
            EditorCommand::InsertSubtree {
                parent_id: group_id,
                index: None,
                root_id: a_id,
                nodes: vec![a],
            },
            EditorCommand::MoveNodes {
                node_ids: vec![inner_id],
                dx: 5.0,
                dy: 0.0,
            },
            EditorCommand::InsertSubtree {
                parent_id: group_id,
                index: None,
                root_id: b_id,
                nodes: vec![b],
            },
        ],
    )
    .unwrap();

    s06_assert_world(session.document(), a_id, (-50.0, 0.0), "mixed A");
    s06_assert_world(session.document(), b_id, (60.0, 0.0), "mixed B");
    s06_assert_world(session.document(), inner_id, (5.0, 0.0), "moved sibling");
    assert!(session.document().validate().is_ok());
}

#[test]
fn s06_paste_undo_redo_and_recovery_replay_equivalence() {
    let (doc, _page, group_id, _inner) = s06_group_doc(0.0);
    let payload = s06_payload(doc.id, &[(-50.0, 0.0), (60.0, 0.0)]);
    let (commands, roots) = vekta_core::build_paste_commands(&doc, group_id, &payload, (0.0, 0.0));
    let mut session = EditorSession::from_document(doc.clone(), false);
    let snapshot0 = session.to_recovery_snapshot(None, None);
    let m = pr3a_apply(&mut session, "paste", commands).unwrap();
    let live_after_paste = session.document().clone();
    s06_assert_world(
        &live_after_paste,
        roots[1],
        (60.0, 0.0),
        "post-paste second",
    );

    session.undo().expect("undo paste");
    assert_eq!(session.document().nodes, doc.nodes);
    assert_eq!(session.document().pages, doc.pages);

    session.redo().expect("redo paste");
    assert_eq!(session.document().nodes, live_after_paste.nodes);
    s06_assert_world(
        session.document(),
        roots[1],
        (60.0, 0.0),
        "post-redo second",
    );

    // Journal replay from the pre-paste snapshot reproduces the live doc.
    let restored =
        EditorSession::from_recovery(snapshot0, std::slice::from_ref(&m.recovery_record))
            .expect("replay");
    assert_eq!(restored.document(), &live_after_paste);
}

#[test]
fn s06_invalid_final_insertion_preserves_complete_session_state() {
    let (doc, _page, group_id, _inner) = s06_group_doc(0.0);
    let payload = s06_payload(doc.id, &[(-50.0, 0.0), (60.0, 0.0)]);
    let (mut commands, _roots) =
        vekta_core::build_paste_commands(&doc, group_id, &payload, (0.0, 0.0));
    let (ca, cb) = (NodeId::new(), NodeId::new());
    commands.push(EditorCommand::InsertSubtree {
        parent_id: group_id,
        index: None,
        root_id: ca,
        nodes: vec![pr3a_frame(ca, vec![cb]), pr3a_frame(cb, vec![ca])],
    });

    let mut session = EditorSession::from_document(doc.clone(), true);
    let selection_before = session.selection().to_vec();
    let page_before = session.active_page();
    let r = pr3a_apply(&mut session, "paste-plus-cyclic", commands);
    assert!(
        r.is_err(),
        "cyclic final insert must reject whole batch, got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &doc, 0, 0, false);
    assert_eq!(session.selection(), selection_before.as_slice());
    assert_eq!(session.active_page(), page_before);
}

// ---------------------------------------------------------- S05 geometry magnitude policy

#[test]
fn authored_geometry_beyond_supported_magnitude_rejected_at_boundary() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();

    // Exactly at the bound: accepted (inclusive policy).
    let at_bound = NodeId::new();
    pr3a_apply(
        &mut session,
        "at-bound",
        vec![EditorCommand::CreateRectangle {
            id: at_bound,
            page_id,
            name: None,
            x: 1.0e15,
            y: -1.0e15,
            width: 1.0e15,
            height: 10.0,
            fill: RgbaColor::DEFAULT_RECT_FILL,
        }],
    )
    .expect("geometry exactly at MAX_GEOMETRY_MAGNITUDE must commit");
    assert!(session.document().validate().is_ok());

    let before = session.document().clone();
    let rev = session.revision();
    let depth = session.undo_depth();
    for (label, cmd) in [
        (
            "x-beyond",
            EditorCommand::CreateRectangle {
                id: NodeId::new(),
                page_id,
                name: None,
                x: 2.0e15,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
        ),
        (
            "width-beyond",
            EditorCommand::CreateRectangle {
                id: NodeId::new(),
                page_id,
                name: None,
                x: 0.0,
                y: 0.0,
                width: 1.1e15,
                height: 10.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
        ),
        (
            "set-beyond",
            EditorCommand::SetRectGeometry {
                node_id: at_bound,
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 2.0e15,
            },
        ),
        (
            "resize-page-beyond",
            EditorCommand::ResizePage {
                page_id,
                width: 2.0e15,
                height: 10.0,
            },
        ),
        (
            "move-result-beyond",
            EditorCommand::MoveNodes {
                node_ids: vec![at_bound],
                dx: 1.0,
                dy: 0.0,
            },
        ),
    ] {
        let r = pr3a_apply(&mut session, label, vec![cmd]);
        assert!(
            matches!(r, Err(CoreError::InvalidGeometry { .. })),
            "{label} must be rejected, got {r:?}"
        );
        pr3a_assert_session_unchanged(&session, &before, rev, depth, session.is_dirty());
    }
}

#[test]
fn legacy_extreme_document_still_validates_and_round_trips() {
    // Persisted-document compatibility: finite-only load validation is
    // unchanged, so a historical file with extreme finite geometry
    // loads, validates, and archive round-trips byte-semantically.
    let mut doc = Document::new_default("legacy-extreme");
    let page_id = doc.pages[0];
    let rect_id = NodeId::new();
    let mut extreme = pr3a_rect(rect_id, "legacy");
    if let Node::Rect(r) = &mut extreme {
        r.x = 1.7e308;
    }
    doc.nodes.insert(rect_id, extreme);
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.push(rect_id);
    }
    assert!(
        doc.validate().is_ok(),
        "legacy finite extreme geometry stays loadable"
    );

    let pkg = VektaPackage::from_document(doc.clone(), "0.2.0-alpha.6", 1, 2, BTreeMap::new());
    let mut buf = Cursor::new(Vec::new());
    write_vekta_archive(&mut buf, &pkg).expect("legacy extreme doc must remain saveable");
    buf.set_position(0);
    let loaded = read_vekta_archive(buf).expect("legacy extreme doc must reload");
    assert_eq!(loaded.document, doc);

    // But *editing* it to new extreme geometry is rejected, and grouping
    // it into an extreme derived frame is rejected.
    let mut session = EditorSession::from_document(doc.clone(), true);
    let r = pr3a_apply(
        &mut session,
        "group-legacy-extreme",
        vec![EditorCommand::CreateGroup {
            id: NodeId::new(),
            parent_id: page_id,
            name: None,
            child_ids: vec![rect_id],
        }],
    );
    assert!(
        matches!(r, Err(CoreError::InvalidGeometry { .. })),
        "derived group frame beyond supported magnitude must reject, got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &doc, 0, 0, false);
}

#[test]
fn grouping_opposite_bound_extremes_within_span_policy_succeeds() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let (r1, r2) = (NodeId::new(), NodeId::new());
    pr3a_apply(
        &mut session,
        "extremes",
        vec![
            EditorCommand::CreateRectangle {
                id: r1,
                page_id,
                name: None,
                x: -1.0e15,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateRectangle {
                id: r2,
                page_id,
                name: None,
                x: 1.0e15,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
        ],
    )
    .unwrap();
    let group_id = NodeId::new();
    pr3a_apply(
        &mut session,
        "group-extremes",
        vec![EditorCommand::CreateGroup {
            id: group_id,
            parent_id: page_id,
            name: None,
            child_ids: vec![r1, r2],
        }],
    )
    .expect("span of two bounded positions is within derived span policy");
    if let Some(Node::Group(g)) = session.document().nodes.get(&group_id) {
        assert!((g.x + 1.0e15).abs() < 1.0 && g.width > 1.9e15 && g.width <= 4.0e15);
    } else {
        panic!("group missing");
    }
    assert!(session.document().validate().is_ok());
}

// ---------------------------------------------------------- PR3C authoritative validation

#[test]
fn guide_collision_transaction_rejected_at_commit_boundary() {
    let (doc, page_id, rect_id) = s02_doc_at_revision(0);
    let mut session = EditorSession::from_document(doc.clone(), true);
    let r = pr3a_apply(
        &mut session,
        "colliding-guide",
        vec![EditorCommand::CreateGuide {
            id: rect_id,
            page_id,
            axis: vekta_core::GuideAxis::Vertical,
            position: 100.0,
        }],
    );
    assert!(
        matches!(r, Err(CoreError::InvalidDocument(_))),
        "expected authoritative validation rejection, got {r:?}"
    );
    pr3a_assert_session_unchanged(&session, &doc, 0, 0, false);
}

#[test]
fn extreme_refit_producing_non_finite_geometry_rejected_atomically() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let (r1, r2, group_id) = (NodeId::new(), NodeId::new(), NodeId::new());
    pr3a_apply(
        &mut session,
        "setup",
        vec![
            EditorCommand::CreateRectangle {
                id: r1,
                page_id,
                name: None,
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateRectangle {
                id: r2,
                page_id,
                name: None,
                x: 20.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateGroup {
                id: group_id,
                parent_id: page_id,
                name: None,
                child_ids: vec![r1, r2],
            },
        ],
    )
    .unwrap();
    // With the S05 supported-magnitude policy in place, the extreme
    // authored values are rejected at the command-input boundary before
    // they can reach refit arithmetic at all (previously PR3C caught the
    // derived inf/NaN). Both moves must reject with state preserved.
    let before = session.document().clone();
    let rev = session.revision();
    let depth = session.undo_depth();
    let dirty = session.is_dirty();
    for (label, node_id, x) in [
        ("first-extreme", r1, 1.7e308),
        ("second-extreme", r2, 1.6e308),
    ] {
        let r = pr3a_apply(
            &mut session,
            label,
            vec![EditorCommand::SetRectGeometry {
                node_id,
                x,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            }],
        );
        assert!(
            matches!(r, Err(CoreError::InvalidGeometry { .. })),
            "{label} must be rejected, got {r:?}"
        );
        pr3a_assert_session_unchanged(&session, &before, rev, depth, dirty);
    }
}

// ---------------------------------------------------------- PR4B recovery metering / atomicity

#[test]
fn recovery_work_meter_exact_limit_overflow_and_fail_closed() {
    let mut meter = vekta_core::RecoveryWorkMeter::with_limit(10);
    meter.charge(6).unwrap();
    assert_eq!(meter.consumed(), 6);
    meter.charge(4).unwrap();
    assert_eq!(meter.consumed(), 10, "exactly at limit must succeed");
    let err = meter.charge(1).unwrap_err();
    assert!(matches!(
        err,
        CoreError::RecoveryBudgetExhausted {
            consumed: 10,
            limit: 10
        }
    ));
    assert_eq!(meter.consumed(), 10, "failed charge consumes nothing");

    let mut fresh = vekta_core::RecoveryWorkMeter::with_limit(100);
    assert!(matches!(
        fresh.charge(u64::MAX),
        Err(CoreError::RecoveryBudgetExhausted { .. })
    ));
    assert_eq!(fresh.consumed(), 0, "overflow must fail closed, never wrap");
    fresh.charge(0).unwrap();
}

#[test]
fn snapshot_validate_exact_budget_boundary_is_deterministic() {
    // Fixture doc: page + 1 rect = 2 nodes, 1 edge, 0 guides => 3 units.
    // Charges: initial validate 3; one rename entry reservation
    // 4*3 + command work 4 + inverse 1 = 17. Total exactly 20.
    let (doc, _page, rect_id) = s02_doc_at_revision(0);
    let mut session = EditorSession::from_document(doc, false);
    session
        .apply_transaction(s02_rename(&session, rect_id, "after"))
        .unwrap();
    let snapshot = session.to_recovery_snapshot(None, None);

    let mut at_limit = vekta_core::RecoveryWorkMeter::with_limit(20);
    snapshot.validate_with_meter(&mut at_limit).unwrap();
    assert_eq!(at_limit.consumed(), 20);

    // Determinism: identical data, identical outcome and consumption.
    for _ in 0..2 {
        let mut under = vekta_core::RecoveryWorkMeter::with_limit(19);
        let err = snapshot.validate_with_meter(&mut under).unwrap_err();
        assert!(matches!(err, CoreError::RecoveryBudgetExhausted { .. }));
        assert_eq!(under.consumed(), 3, "entry charge fails before consuming");
    }
}

#[test]
fn snapshot_validate_default_budget_rejects_oversized_crafted_history() {
    // 2,000-node document (units ~=3,999) with 3,000 cloned rename
    // entries: reservation alone crosses the default 16M budget during
    // the metadata loop, before any replay traversal.
    let (mut doc, _ids) = pr3a_flat_doc(1_999);
    let page_id = doc.pages[0];
    let (doc0, _page0, temp_rect) = s02_doc_at_revision(0);
    let mut temp = EditorSession::from_document(doc0, false);
    temp.apply_transaction(s02_rename(&temp, temp_rect, "after"))
        .unwrap();
    let entry = temp
        .to_recovery_snapshot(None, None)
        .undo_stack
        .into_iter()
        .next()
        .unwrap();

    doc.revision = 3_000;
    let mut snapshot = temp.to_recovery_snapshot(None, None);
    snapshot.document_id = doc.id;
    snapshot.document = doc;
    snapshot.undo_stack = (0..3_000)
        .map(|_| {
            let mut e = entry.clone();
            e.forward.transaction_id = TransactionId::new();
            e
        })
        .collect();
    snapshot.redo_stack = Vec::new();
    snapshot.saved_undo_depth = None;
    snapshot.active_page = Some(page_id);

    let err = snapshot.validate().unwrap_err();
    assert!(
        matches!(err, CoreError::RecoveryBudgetExhausted { .. }),
        "expected budget rejection, got {err:?}"
    );
}

#[test]
fn journal_replay_exact_budget_and_atomic_rejection() {
    // Base session: 1 rect selected. Charges for one-record replay:
    // candidate clone 3 (doc units; stacks empty) + record validation
    // (2 per record + 4 per command = 6) + replay reservation
    // 2*3 + selection 1 = 7. Total exactly 16.
    let (doc, page_id, rect_id) = s02_doc_at_revision(0);
    let mut session = EditorSession::from_document(doc.clone(), false);
    session.set_selection(vec![rect_id]);
    let m = pr3a_apply(
        &mut session,
        "rename",
        vec![EditorCommand::RenameNode {
            node_id: rect_id,
            name: "after".to_string(),
        }],
    )
    .unwrap();
    let record = m.recovery_record.clone();

    let make_base = || {
        let mut s = EditorSession::from_document(doc.clone(), false);
        s.set_selection(vec![rect_id]);
        s
    };

    let mut ok_session = make_base();
    let mut meter = vekta_core::RecoveryWorkMeter::with_limit(16);
    let replayed = ok_session
        .replay_recovery_records_with_meter(std::slice::from_ref(&record), &mut meter)
        .unwrap();
    assert_eq!(replayed, 1);
    assert_eq!(meter.consumed(), 16);
    assert_eq!(ok_session.revision(), 1);

    // One unit under: rejection must leave the base session untouched.
    let mut rejected = make_base();
    let before_doc = rejected.document().clone();
    let before_view = rejected.view_state();
    let mut short = vekta_core::RecoveryWorkMeter::with_limit(15);
    let err = rejected
        .replay_recovery_records_with_meter(std::slice::from_ref(&record), &mut short)
        .unwrap_err();
    assert!(matches!(err, CoreError::RecoveryBudgetExhausted { .. }));
    assert_eq!(rejected.document(), &before_doc);
    assert_eq!(rejected.revision(), 0);
    assert_eq!(rejected.selection(), before_view.selection.as_slice());
    assert_eq!(rejected.active_page(), page_id);
    assert_eq!(rejected.undo_depth(), 0);
    assert_eq!(rejected.is_dirty(), before_view.dirty);
}

#[test]
fn replay_atomicity_invalid_final_record_and_failed_undo_record() {
    let (doc, _page, rect_id) = s02_doc_at_revision(0);
    let mut session = EditorSession::from_document(doc.clone(), false);
    session.set_selection(vec![rect_id]);
    let m1 = pr3a_apply(
        &mut session,
        "rename",
        vec![EditorCommand::RenameNode {
            node_id: rect_id,
            name: "mid".to_string(),
        }],
    )
    .unwrap();
    // Bad final record: renames a nonexistent node at base revision 1.
    let mut bad_tx = Transaction::new(
        1,
        "bad",
        vec![EditorCommand::RenameNode {
            node_id: NodeId::new(),
            name: "ghost".to_string(),
        }],
    );
    bad_tx.transaction_id = TransactionId::new();
    let bad_record = RecoveryRecord {
        document_id: doc.id,
        transaction_id: bad_tx.transaction_id,
        base_revision: 1,
        resulting_revision: 2,
        action: RecoveryRecordKind::ApplyTransaction {
            transaction: bad_tx,
        },
    };

    let mut base = EditorSession::from_document(doc.clone(), false);
    base.set_selection(vec![rect_id]);
    let before_doc = base.document().clone();
    let before_view = base.view_state();
    let err = base
        .replay_recovery_records(&[m1.recovery_record.clone(), bad_record])
        .unwrap_err();
    assert!(matches!(err, CoreError::NodeNotFound(_)), "got {err:?}");
    assert_eq!(base.document(), &before_doc);
    assert_eq!(base.revision(), 0, "good prefix must not remain applied");
    assert_eq!(base.undo_depth(), 0);
    assert_eq!(base.selection(), before_view.selection.as_slice());
    assert_eq!(
        base.view_state().editing_scope_id,
        before_view.editing_scope_id
    );
    assert_eq!(base.is_dirty(), before_view.dirty);

    // Failed Undo record (empty undo stack) is likewise atomic.
    let undo_record = RecoveryRecord {
        document_id: doc.id,
        transaction_id: TransactionId::new(),
        base_revision: 0,
        resulting_revision: 1,
        action: RecoveryRecordKind::Undo,
    };
    let mut base2 = EditorSession::from_document(doc.clone(), false);
    let err = base2
        .replay_recovery_records(std::slice::from_ref(&undo_record))
        .unwrap_err();
    assert!(matches!(err, CoreError::NothingToUndo), "got {err:?}");
    assert_eq!(base2.document(), &before_doc);
    assert_eq!(base2.revision(), 0);
}

#[test]
fn journal_replay_growth_delta_is_charged() {
    // Insert a 5,001-node subtree, then rename inside it. The second
    // record's candidate (~10,005 units) far exceeds the initial
    // document (3 units); delta charging must account for the growth.
    let (doc, page_id, _rect_id) = s02_doc_at_revision(0);
    let mut session = EditorSession::from_document(doc.clone(), false);
    let root = NodeId::new();
    let kids: Vec<NodeId> = (0..5_000).map(|_| NodeId::new()).collect();
    let mut nodes = vec![pr3a_frame(root, kids.clone())];
    for kid in &kids {
        nodes.push(pr3a_rect(*kid, "k"));
    }
    let m1 = pr3a_apply(
        &mut session,
        "insert-big",
        vec![EditorCommand::InsertSubtree {
            parent_id: page_id,
            index: None,
            root_id: root,
            nodes,
        }],
    )
    .unwrap();
    let m2 = pr3a_apply(
        &mut session,
        "rename-kid",
        vec![EditorCommand::RenameNode {
            node_id: kids[0],
            name: "renamed".to_string(),
        }],
    )
    .unwrap();
    let live = session.document().clone();

    let mut base = EditorSession::from_document(doc, false);
    let mut meter = vekta_core::RecoveryWorkMeter::new();
    let replayed = base
        .replay_recovery_records_with_meter(
            &[m1.recovery_record.clone(), m2.recovery_record.clone()],
            &mut meter,
        )
        .unwrap();
    assert_eq!(replayed, 2);
    assert_eq!(base.document(), &live);
    assert!(
        meter.consumed() >= 30_000,
        "growth delta must be charged (consumed={})",
        meter.consumed()
    );
}

#[test]
fn duplicate_heavy_records_charge_against_budget() {
    let (doc, _page, rect_id) = s02_doc_at_revision(0);
    let mut session = EditorSession::from_document(doc.clone(), false);
    let m = pr3a_apply(
        &mut session,
        "rename",
        vec![EditorCommand::RenameNode {
            node_id: rect_id,
            name: "after".to_string(),
        }],
    )
    .unwrap();
    let duplicates: Vec<RecoveryRecord> = (0..100).map(|_| m.recovery_record.clone()).collect();
    let mut meter = vekta_core::RecoveryWorkMeter::with_limit(100);
    let err =
        vekta_core::validate_recovery_records(&duplicates, doc.id, 0, &mut meter).unwrap_err();
    assert!(
        matches!(err, CoreError::RecoveryBudgetExhausted { .. }),
        "100 duplicate records charge 200 units before dedup, got {err:?}"
    );
}

// ---------------------------------------------------------- PR4D bounded recovery lifecycle

#[test]
fn sustained_editing_snapshot_pruning_keeps_reader_invariant_and_saved_semantics() {
    // 500-node document: doc units = 499 edges + 500 nodes = 999;
    // per-entry reservation = 4*999 + 4 (command) + 1 (inverse) = 4001.
    // Persisted target is half the reader budget (8M units, reserving
    // the rest for journal replay): ~1,999 entries retained.
    let (doc, ids) = pr3a_flat_doc(499);
    let mut session = EditorSession::from_document(doc, false);
    let target = ids[0];
    for i in 0..2_500 {
        let mut t = Transaction::new(
            session.revision(),
            "rename",
            vec![EditorCommand::RenameNode {
                node_id: target,
                name: format!("n{i}"),
            }],
        );
        t.transaction_id = TransactionId::new();
        session.apply_transaction(t).unwrap();
    }
    session.mark_saved(None);
    assert!(!session.is_dirty());
    let doc_at_save = session.document().clone();

    for i in 2_500..3_000 {
        let mut t = Transaction::new(
            session.revision(),
            "rename",
            vec![EditorCommand::RenameNode {
                node_id: target,
                name: format!("n{i}"),
            }],
        );
        t.transaction_id = TransactionId::new();
        session.apply_transaction(t).unwrap();
    }
    assert_eq!(session.undo_depth(), 3_000, "live history is never pruned");

    let snapshot = session.to_recovery_snapshot(None, None);
    // total = 999 + 3000*4001 = 12,004,999 -> drop 1,001 oldest (target 8M).
    assert_eq!(snapshot.undo_stack.len(), 1_999);
    assert_eq!(
        snapshot.saved_undo_depth,
        Some(1_499),
        "saved checkpoint shifts by the dropped count"
    );
    snapshot
        .validate()
        .expect("pruned snapshot must be reader-valid");

    // Restored: undoing exactly to the saved depth reaches the saved state clean.
    let mut restored = EditorSession::from_recovery(snapshot.clone(), &[]).unwrap();
    assert!(restored.is_dirty());
    for _ in 0..500 {
        restored.undo().unwrap();
    }
    assert!(
        !restored.is_dirty(),
        "saved state remains reachable after pruning"
    );
    assert_eq!(restored.document().nodes, doc_at_save.nodes);

    // Phase 2: grow far beyond the retention window so the saved
    // checkpoint itself is pruned away -> saved marker becomes None
    // (dirty), never a manufactured clean state.
    for i in 3_000..5_000 {
        let mut t = Transaction::new(
            session.revision(),
            "rename",
            vec![EditorCommand::RenameNode {
                node_id: target,
                name: format!("n{i}"),
            }],
        );
        t.transaction_id = TransactionId::new();
        session.apply_transaction(t).unwrap();
    }
    let snapshot2 = session.to_recovery_snapshot(None, None);
    // total = 999 + 5000*4001 = 20,005,999 -> drop 3,001 oldest.
    assert_eq!(snapshot2.undo_stack.len(), 1_999);
    assert_eq!(
        snapshot2.saved_undo_depth, None,
        "saved position pruned away must not manufacture a clean checkpoint"
    );
    snapshot2
        .validate()
        .expect("phase-2 pruned snapshot validates");
    let restored2 = EditorSession::from_recovery(snapshot2, &[]).unwrap();
    assert_eq!(restored2.document(), session.document());
    assert!(restored2.is_dirty());
}

#[test]
fn journal_undo_replay_within_retained_history_ok_beyond_retained_fails() {
    // Build a pruned snapshot via sustained editing on a 500-node doc,
    // then replay Undo journal records against the retained boundary.
    let (doc, ids) = pr3a_flat_doc(499);
    let mut session = EditorSession::from_document(doc.clone(), false);
    let target = ids[0];
    for i in 0..3_000 {
        let mut t = Transaction::new(
            session.revision(),
            "rename",
            vec![EditorCommand::RenameNode {
                node_id: target,
                name: format!("n{i}"),
            }],
        );
        t.transaction_id = TransactionId::new();
        session.apply_transaction(t).unwrap();
    }
    let snapshot = session.to_recovery_snapshot(None, None);
    assert_eq!(snapshot.undo_stack.len(), 1_999);
    let base_revision = snapshot.document.revision;

    let undo_record = |seq: u64| RecoveryRecord {
        document_id: snapshot.document_id,
        transaction_id: TransactionId::new(),
        base_revision: base_revision + seq,
        resulting_revision: base_revision + seq + 1,
        action: RecoveryRecordKind::Undo,
    };

    // One Undo: within retained history -> replays, newest entry undone.
    let one = EditorSession::from_recovery(snapshot.clone(), &[undo_record(0)])
        .expect("undo within retained history replays");
    assert_eq!(one.revision(), base_revision + 1);
    assert_eq!(one.undo_depth(), 1_999 - 1);

    // retained+1 Undos: the last one needs an entry pruning discarded.
    // Charges stay under the cumulative budget (snapshot ~8.0M +
    // journal ~4.0M), so the failure is the boundary, not the meter.
    let many: Vec<RecoveryRecord> = (0..2_000).map(undo_record).collect();
    let err = EditorSession::from_recovery(snapshot, &many).unwrap_err();
    assert!(
        matches!(err, CoreError::NothingToUndo),
        "undo beyond retained boundary must fail replay, got {err:?}"
    );
}

#[test]
fn recovery_meter_charges_per_node_id_for_multi_node_commands() {
    // PR4B accounting review: a ReparentNodes record carrying 5,000 ids
    // previously charged only the 4-unit base; handler work (dedup,
    // locked/ancestor walks, world transforms per root) is per-id.
    let (doc, _page, _rect) = s02_doc_at_revision(0);
    let mut tx = Transaction::new(
        0,
        "reparent-many",
        vec![EditorCommand::ReparentNodes {
            node_ids: (0..5_000).map(|_| NodeId::new()).collect(),
            new_parent_id: doc.pages[0],
            index: None,
        }],
    );
    tx.transaction_id = TransactionId::new();
    let record = RecoveryRecord {
        document_id: doc.id,
        transaction_id: tx.transaction_id,
        base_revision: 0,
        resulting_revision: 1,
        action: RecoveryRecordKind::ApplyTransaction { transaction: tx },
    };
    let mut meter = vekta_core::RecoveryWorkMeter::with_limit(100_000);
    let err = vekta_core::validate_recovery_records(&[record], doc.id, 0, &mut meter).unwrap_err();
    assert!(
        matches!(err, CoreError::RecoveryBudgetExhausted { .. }),
        "5000 node ids must charge 160,000+ units and fail closed, got {err:?}"
    );
    assert_eq!(
        meter.consumed(),
        2,
        "record charge applied, command charge refused atomically"
    );
}

// ---------------------------------------------------------- 1.5e no-op semantics + 1.5j mark_saved

#[test]
fn noop_transactions_do_not_advance_revision_history_or_redo() {
    let (doc, _page, rect_id) = s02_doc_at_revision(0);
    let mut session = EditorSession::from_document(doc.clone(), false);
    let dirty_before = session.is_dirty();

    // Same-name rename: no-op.
    let m = session
        .apply_transaction(s02_rename(&session, rect_id, "before"))
        .unwrap();
    assert_eq!(m.summary.resulting_revision, m.summary.base_revision);
    assert_eq!(session.revision(), 0);
    assert_eq!(session.undo_depth(), 0);
    assert_eq!(session.document(), &doc);
    assert_eq!(session.is_dirty(), dirty_before);

    // Same fill: no-op.
    let mut t = Transaction::new(
        session.revision(),
        "same-fill",
        vec![EditorCommand::SetFill {
            node_ids: vec![rect_id],
            fill: RgbaColor::DEFAULT_RECT_FILL,
        }],
    );
    t.transaction_id = TransactionId::new();
    let m = session.apply_transaction(t).unwrap();
    assert_eq!(m.summary.resulting_revision, 0);
    assert_eq!(session.undo_depth(), 0);

    // Zero move: no-op.
    let mut t = Transaction::new(
        session.revision(),
        "zero-move",
        vec![EditorCommand::MoveNodes {
            node_ids: vec![rect_id],
            dx: 0.0,
            dy: 0.0,
        }],
    );
    t.transaction_id = TransactionId::new();
    let m = session.apply_transaction(t).unwrap();
    assert_eq!(m.summary.resulting_revision, 0);
    assert_eq!(session.document(), &doc);

    // Real edit still advances and becomes undoable; a subsequent no-op
    // does not clear the redo stack produced by undoing it.
    session
        .apply_transaction(s02_rename(&session, rect_id, "after"))
        .unwrap();
    assert_eq!(session.revision(), 1);
    session.undo().unwrap();
    assert!(session.view_state().can_redo);
    let m = session
        .apply_transaction(s02_rename(&session, rect_id, "before"))
        .unwrap();
    assert_eq!(
        m.summary.resulting_revision, m.summary.base_revision,
        "rename to current name after undo is a no-op"
    );
    assert!(session.view_state().can_redo, "no-op must not clear redo");
    session.redo().unwrap();
    assert_eq!(session.revision(), 3);
}

#[test]
fn mark_saved_with_stale_revision_does_not_mutate_title_or_checkpoint() {
    let (doc, _page, _rect) = s02_doc_at_revision(7);
    let mut session = EditorSession::from_document(doc, false);
    let title_before = session.document().title.clone();

    session.mark_saved_at_revision(999, Some("Stale Title".to_string()));
    assert_eq!(session.document().title, title_before);
    assert!(session.is_dirty());

    session.mark_saved_at_revision(7, Some("New Title".to_string()));
    assert_eq!(session.document().title, "New Title");
    assert!(!session.is_dirty());
}

// ---------------------------------------------------------- 1.5b proportional resize through frames

#[test]
fn proportional_detection_and_scaling_traverse_frames() {
    // page -> G(0,0,100x100) -> F(10,10,40x40) -> R(10,10,20x20)
    let build = |rect_rotation: f64| {
        let mut doc = Document::new_default("pr15b");
        let page_id = doc.pages[0];
        let (g, f, r) = (NodeId::new(), NodeId::new(), NodeId::new());
        doc.nodes.insert(
            g,
            Node::Group(vekta_core::GroupNode {
                id: g,
                name: "G".to_string(),
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
                rotation_deg: 0.0,
                visible: true,
                locked: false,
                children: vec![f],
            }),
        );
        let mut frame_node = pr3a_frame(f, vec![r]);
        if let Node::Frame(ff) = &mut frame_node {
            ff.x = 10.0;
            ff.y = 10.0;
            ff.width = 40.0;
            ff.height = 40.0;
        }
        doc.nodes.insert(f, frame_node);
        let mut rect = pr3a_rect(r, "R");
        if let Node::Rect(rr) = &mut rect {
            rr.x = 10.0;
            rr.y = 10.0;
            rr.width = 20.0;
            rr.height = 20.0;
            rr.rotation_deg = rect_rotation;
        }
        doc.nodes.insert(r, rect);
        if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
            page.children.push(g);
        }
        assert!(doc.validate().is_ok());
        (doc, g, f, r)
    };

    // Detection: rotated descendant inside a Frame inside the group must
    // be seen (previously missed -> shearing non-proportional handles).
    let (doc_rot, g, _f, _r) = build(25.0);
    assert!(
        doc_rot.selection_requires_proportional_resize(&[g]),
        "rotated rect inside frame inside group requires proportional resize"
    );
    let (doc_flat, g, f, r) = build(0.0);
    assert!(
        !doc_flat.selection_requires_proportional_resize(&[g]),
        "orthogonal-only descendants must not force proportional resize"
    );

    // Scaling: 2x1 resize of the group scales frame and its contents.
    let original_nodes = doc_flat.nodes.clone();
    let commands =
        vekta_core::ops::build_resize_node_commands(&doc_flat, g, (0.0, 0.0), (200.0, 100.0));
    let mut session = EditorSession::from_document(doc_flat, false);
    let mut tx = Transaction::new(session.revision(), "resize-group", commands);
    tx.transaction_id = TransactionId::new();
    session.apply_transaction(tx).unwrap();

    let frame_pose = session.document().node_pose(f).unwrap();
    // Tight-bounds refit may re-origin the group, so assert world space.
    let frame_world = session.document().world_transform(f).unwrap().as_coeffs();
    assert!(
        (frame_world[4] - 20.0).abs() < 1e-6 && (frame_world[5] - 10.0).abs() < 1e-6,
        "frame world origin must track group scaling, got ({}, {})",
        frame_world[4],
        frame_world[5]
    );
    assert!((frame_pose.width - 80.0).abs() < 1e-6 && (frame_pose.height - 40.0).abs() < 1e-6);
    let world = session.document().world_transform(r).unwrap().as_coeffs();
    assert!(
        (world[4] - 40.0).abs() < 1e-6 && (world[5] - 20.0).abs() < 1e-6,
        "rect world origin must track scaled frame, got ({}, {})",
        world[4],
        world[5]
    );
    let rect_pose = session.document().node_pose(r).unwrap();
    assert!((rect_pose.width - 40.0).abs() < 1e-6 && (rect_pose.height - 20.0).abs() < 1e-6);

    session.undo().unwrap();
    assert_eq!(session.document().nodes, original_nodes);
}

// ---------------------------------------------------------- 1.5c archive entry accounting

fn rebuild_zip_with_extra(
    valid: &[u8],
    extra: Option<(&str, &[u8])>,
    duplicate_scene: bool,
) -> Vec<u8> {
    use std::io::{Cursor, Read};
    let mut archive = zip::ZipArchive::new(Cursor::new(valid)).unwrap();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        let name = file.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        entries.push((name, bytes));
    }
    if duplicate_scene {
        let scene = entries
            .iter()
            .find(|(n, _)| n == "scene.json")
            .unwrap()
            .clone();
        entries.push(scene);
    }
    if let Some((name, bytes)) = extra {
        entries.push((name.to_string(), bytes.to_vec()));
    }
    let mut out = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, bytes) in &entries {
            zip.start_file(name.as_str(), opts).unwrap();
            std::io::Write::write_all(&mut zip, bytes).unwrap();
        }
        zip.finish().unwrap();
    }
    out.into_inner()
}

#[test]
fn archive_rejects_unmanifested_unexpected_and_duplicate_entries() {
    let asset_bytes = b"embedded-payload".to_vec();
    let digest = sha256_hex(&asset_bytes);
    let assets = BTreeMap::from([(digest.clone(), ("image/png".to_string(), asset_bytes))]);
    let (doc0, _page0, _rect0) = s02_doc_at_revision(0);
    let pkg = VektaPackage::from_document(doc0, "0.2.0-alpha.6", 1, 2, assets);
    let mut valid = Cursor::new(Vec::new());
    write_vekta_archive(&mut valid, &pkg).unwrap();
    let valid_bytes = valid.into_inner();

    // Control: rebuilt archive without extras still reads cleanly.
    let rebuilt = rebuild_zip_with_extra(&valid_bytes, None, false);
    read_vekta_archive(Cursor::new(&rebuilt)).expect("rebuilt valid archive must read");

    // Unmanifested asset payload: previously silently ignored/lost.
    let orphan = sha256_hex(b"orphan");
    let with_orphan = rebuild_zip_with_extra(
        &valid_bytes,
        Some((&format!("assets/{orphan}"), b"orphan-bytes")),
        false,
    );
    let err = read_vekta_archive(Cursor::new(&with_orphan)).unwrap_err();
    assert!(
        matches!(&err, CoreError::InvalidArchive(m) if m.contains("unexpected archive entry")),
        "expected unexpected-entry rejection, got {err:?}"
    );

    // Unexpected non-asset entry.
    let with_evil = rebuild_zip_with_extra(&valid_bytes, Some(("evil.txt", b"x")), false);
    let err = read_vekta_archive(Cursor::new(&with_evil)).unwrap_err();
    assert!(
        matches!(&err, CoreError::InvalidArchive(m) if m.contains("unexpected archive entry")),
        "got {err:?}"
    );

    // Duplicate entries cannot be produced through ZipWriter (it rejects
    // them itself); the reader-side duplicate check remains as defense
    // for hand-crafted archives and is source-verified, not fixture-tested.
}

#[test]
fn duplicate_page_fresh_ids_hierarchy_and_guides_undo_redo() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let frame_id = NodeId::new();
    let rect_id = NodeId::new();
    let guide_id = NodeId::new();

    let mut tx = Transaction::new(
        session.revision(),
        "Seed",
        vec![
            EditorCommand::CreateFrame {
                id: frame_id,
                parent_id: page_id,
                name: Some("Artboard".to_string()),
                x: 10.0,
                y: 20.0,
                width: 300.0,
                height: 200.0,
                rotation_deg: 15.0,
                fill: None,
                clip_content: false,
            },
            EditorCommand::CreateRectangle {
                id: rect_id,
                page_id: frame_id,
                name: Some("Inner".to_string()),
                x: 5.0,
                y: 6.0,
                width: 50.0,
                height: 40.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            },
            EditorCommand::CreateGuide {
                id: guide_id,
                page_id,
                axis: vekta_core::GuideAxis::Vertical,
                position: 320.0,
            },
        ],
    );
    tx.transaction_id = TransactionId::new();
    session.apply_transaction(tx).expect("seed");

    let new_page_id = NodeId::new();
    let new_frame_id = NodeId::new();
    let new_rect_id = NodeId::new();
    let new_guide_id = NodeId::new();
    let mut dup = Transaction::new(
        session.revision(),
        "Duplicate Page",
        vec![EditorCommand::DuplicatePage {
            source_page_id: page_id,
            node_replacements: vec![
                (page_id, new_page_id),
                (frame_id, new_frame_id),
                (rect_id, new_rect_id),
            ],
            guide_replacements: vec![(guide_id, new_guide_id)],
        }],
    );
    dup.transaction_id = TransactionId::new();
    session.apply_transaction(dup).expect("duplicate");

    let doc = session.document();
    assert_eq!(doc.pages, vec![page_id, new_page_id]);
    let Node::Page(new_page) = doc.nodes.get(&new_page_id).expect("new page") else {
        panic!("expected page");
    };
    assert_eq!(new_page.children, vec![new_frame_id]);
    assert_eq!(new_page.guides.len(), 1);
    assert_eq!(new_page.guides[0].id, new_guide_id);
    assert_eq!(new_page.guides[0].position, 320.0);
    let Node::Frame(new_frame) = doc.nodes.get(&new_frame_id).expect("new frame") else {
        panic!("expected frame");
    };
    assert_eq!(new_frame.name, "Artboard");
    assert_eq!(new_frame.rotation_deg, 15.0);
    assert_eq!(new_frame.children, vec![new_rect_id]);
    assert!(matches!(
        doc.nodes.get(&new_rect_id),
        Some(Node::Rect(r)) if r.name == "Inner"
    ));

    // Incomplete replacement map is rejected atomically.
    let rev_before = session.revision();
    let mut bad = Transaction::new(
        session.revision(),
        "Duplicate Page Bad",
        vec![EditorCommand::DuplicatePage {
            source_page_id: page_id,
            node_replacements: vec![(page_id, NodeId::new())],
            guide_replacements: vec![(guide_id, NodeId::new())],
        }],
    );
    bad.transaction_id = TransactionId::new();
    assert!(matches!(
        session.apply_transaction(bad),
        Err(CoreError::InvalidDocument(_))
    ));
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.document().pages.len(), 2);

    // Undo removes exactly the duplicated subtree (same fresh ids on redo).
    session.undo().expect("undo duplicate");
    assert_eq!(session.document().pages, vec![page_id]);
    assert!(!session.document().nodes.contains_key(&new_page_id));
    assert!(!session.document().nodes.contains_key(&new_rect_id));
    session.redo().expect("redo duplicate");
    assert_eq!(session.document().pages, vec![page_id, new_page_id]);
    assert!(session.document().nodes.contains_key(&new_rect_id));
}

#[test]
fn set_document_title_undo_redo_and_validation() {
    let mut session = EditorSession::new_untitled();
    assert_eq!(session.document().title, "Untitled");

    let mut tx = Transaction::new(
        session.revision(),
        "Rename Document",
        vec![EditorCommand::SetDocumentTitle {
            title: "  My Doc  ".to_string(),
        }],
    );
    tx.transaction_id = TransactionId::new();
    session.apply_transaction(tx).expect("set title");
    assert_eq!(session.document().title, "My Doc");

    session.undo().expect("undo title");
    assert_eq!(session.document().title, "Untitled");
    session.redo().expect("redo title");
    assert_eq!(session.document().title, "My Doc");

    for bad_title in ["   ".to_string(), "x".repeat(1025)] {
        let rev_before = session.revision();
        let mut bad = Transaction::new(
            session.revision(),
            "Rename Bad",
            vec![EditorCommand::SetDocumentTitle { title: bad_title }],
        );
        bad.transaction_id = TransactionId::new();
        assert!(matches!(
            session.apply_transaction(bad),
            Err(CoreError::InvalidDocument(_))
        ));
        assert_eq!(session.revision(), rev_before);
        assert_eq!(session.document().title, "My Doc");
    }
}

#[test]
fn schema_v3_surface_migration_defaults_and_journal_compat() {
    // v2 scene (no surface field, schema_version 2) migrates to v3 with
    // LegacyBounded surfaces and preserved dimensions.
    let mut doc = Document::new_default("Migration");
    let page_id = doc.pages[0];
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.width = 800.0;
        page.height = 600.0;
        page.background = RgbaColor::WHITE;
        page.surface = PageSurface::LegacyBounded;
    }
    let mut value = serde_json::to_value(&doc).unwrap();
    value["schema_version"] = serde_json::json!(2);
    let nodes = value["nodes"].as_object_mut().unwrap();
    for node in nodes.values_mut() {
        node.as_object_mut().unwrap().remove("surface");
    }
    let migrated = vekta_core::format::migrate_scene_value(2, value).expect("v2 -> v3 migration");
    assert_eq!(
        migrated.schema_version,
        vekta_core::CURRENT_DOCUMENT_SCHEMA_VERSION
    );
    match migrated.nodes.get(&page_id) {
        Some(Node::Page(p)) => {
            assert_eq!(p.surface, PageSurface::LegacyBounded);
            assert_eq!(p.width, 800.0);
            assert_eq!(p.height, 600.0);
        }
        other => panic!("expected migrated page, got {other:?}"),
    }

    // New documents default to one infinite page.
    let fresh = Document::new_default("Fresh");
    match fresh.nodes.get(&fresh.pages[0]) {
        Some(Node::Page(p)) => {
            assert_eq!(p.surface, PageSurface::Infinite);
            assert_eq!(p.width, 0.0);
            assert_eq!(p.height, 0.0);
        }
        other => panic!("expected fresh page, got {other:?}"),
    }
    fresh.validate().expect("infinite default page validates");

    // Historical CreatePage JSON without `surface` deserializes as
    // LegacyBounded (journal replay fidelity for v2-era records).
    let legacy_cmd: EditorCommand = serde_json::from_value(serde_json::json!({
        "type": "create_page",
        "id": NodeId::new().to_string(),
        "name": null,
        "width": 800.0,
        "height": 600.0,
        "background": {"r": 255, "g": 255, "b": 255, "a": 255}
    }))
    .expect("legacy create-page JSON parses");
    assert!(matches!(
        legacy_cmd,
        EditorCommand::CreatePage {
            surface: PageSurface::LegacyBounded,
            ..
        }
    ));

    // Infinite CreatePage requires zero dimensions.
    let mut session = EditorSession::new_untitled();
    let bad = Transaction::new(
        session.revision(),
        "Bad Infinite Page",
        vec![EditorCommand::CreatePage {
            id: NodeId::new(),
            name: None,
            width: 100.0,
            height: 100.0,
            background: RgbaColor::WHITE,
            surface: PageSurface::Infinite,
        }],
    );
    assert!(matches!(
        session.apply_transaction(bad),
        Err(CoreError::InvalidDocument(_))
    ));
}

#[test]
fn recovery_v2_snapshot_normalizes_replays_and_upgrades_lineage() {
    // Live legacy session: v3 code, but the page is a legacy bounded
    // 800x600 white board (as a migrated v2 document would be).
    let mut doc = Document::new_default("Legacy Live");
    let page_id = doc.pages[0];
    if let Some(Node::Page(p)) = doc.nodes.get_mut(&page_id) {
        p.width = 800.0;
        p.height = 600.0;
        p.background = RgbaColor::WHITE;
        p.surface = PageSurface::LegacyBounded;
    }
    let mut live = EditorSession::from_document(doc, true);
    let base_snapshot = live.to_recovery_snapshot(None, None);

    // Downgrade the snapshot to genuine v2 bytes: schema_version 2 and
    // no `surface` fields anywhere (serde fills LegacyBounded on read).
    let downgraded = |snap: &RecoverySnapshot| -> RecoverySnapshot {
        let mut value = serde_json::to_value(snap).unwrap();
        value["document"]["schema_version"] = serde_json::json!(2);
        let nodes = value["document"]["nodes"].as_object_mut().unwrap();
        for node in nodes.values_mut() {
            node.as_object_mut().unwrap().remove("surface");
        }
        serde_json::from_value(value).expect("v2 snapshot bytes parse")
    };
    let v2_snapshot = downgraded(&base_snapshot);
    assert_eq!(v2_snapshot.document.schema_version, 2);

    // Historical journal: create + move + undo on the live session.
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
    let records = vec![
        m1.recovery_record.clone(),
        m2.recovery_record.clone(),
        m3.recovery_record.clone(),
    ];

    // Recovery normalizes the validated v2 lineage to v3 (this failed
    // before the from_recovery normalization fix: schema stayed 2).
    let recovered =
        EditorSession::from_recovery(v2_snapshot.clone(), &records).expect("v2 recovery");
    assert_eq!(
        recovered.document().schema_version,
        vekta_core::CURRENT_DOCUMENT_SCHEMA_VERSION
    );
    assert_eq!(recovered.document().nodes, live.document().nodes);
    assert_eq!(recovered.document().revision, live.document().revision);
    match recovered.document().nodes.get(&page_id) {
        Some(Node::Page(p)) => {
            assert_eq!(p.surface, PageSurface::LegacyBounded);
            assert_eq!((p.width, p.height), (800.0, 600.0));
            assert_eq!(p.background, RgbaColor::WHITE);
        }
        other => panic!("expected legacy page, got {other:?}"),
    }

    // Interruption before any v3 checkpoint: re-recovering the same v2
    // inputs is idempotent and yields the same normalized document.
    let recovered_again =
        EditorSession::from_recovery(v2_snapshot.clone(), &records).expect("v2 re-recovery");
    assert_eq!(
        recovered_again.document().schema_version,
        vekta_core::CURRENT_DOCUMENT_SCHEMA_VERSION
    );
    assert_eq!(recovered_again.document().nodes, recovered.document().nodes);

    // The recovered lineage can author current-schema content; schema stays current.
    let mut recovered = recovered;
    let infinite_id = NodeId::new();
    recovered
        .apply_transaction(Transaction::new(
            recovered.revision(),
            "Add Infinite Page",
            vec![EditorCommand::CreatePage {
                id: infinite_id,
                name: Some("Canvas".to_string()),
                width: 0.0,
                height: 0.0,
                background: Document::DEFAULT_CANVAS_BACKGROUND,
                surface: PageSurface::Infinite,
            }],
        ))
        .expect("infinite page on recovered lineage");
    assert_eq!(
        recovered.document().schema_version,
        vekta_core::CURRENT_DOCUMENT_SCHEMA_VERSION
    );
    recovered.undo().expect("undo infinite page");
    assert!(!recovered.document().pages.contains(&infinite_id));
    recovered.redo().expect("redo infinite page");
    assert!(recovered.document().pages.contains(&infinite_id));

    // Checkpoint export is authored as current schema (old readers reject explicitly).
    let checkpoint = recovered.to_recovery_snapshot(None, None);
    assert_eq!(
        checkpoint.document.schema_version,
        vekta_core::CURRENT_DOCUMENT_SCHEMA_VERSION
    );
    let checkpoint_json = serde_json::to_string(&checkpoint).unwrap();
    assert!(checkpoint_json.contains(&format!(
        "\"schema_version\":{}",
        vekta_core::CURRENT_DOCUMENT_SCHEMA_VERSION
    )));

    // Save + reopen preserves legacy geometry and the infinite page.
    let pkg = VektaPackage::from_document(
        recovered.document().clone(),
        "0.2.0-alpha.6",
        1_700_000_000_000,
        1_700_000_002_000,
        BTreeMap::new(),
    );
    let mut buf = Cursor::new(Vec::new());
    write_vekta_archive(&mut buf, &pkg).unwrap();
    buf.set_position(0);
    let reopened = read_vekta_archive(buf).unwrap();
    assert_eq!(
        reopened.document.schema_version,
        vekta_core::CURRENT_DOCUMENT_SCHEMA_VERSION
    );
    assert_eq!(reopened.document.nodes, recovered.document().nodes);

    // Recovering again from the v3 checkpoint reproduces the document.
    let recovered2 = EditorSession::from_recovery(checkpoint, &[]).expect("v3 checkpoint recovery");
    assert_eq!(recovered2.document().nodes, recovered.document().nodes);
    assert_eq!(
        recovered2.document().revision,
        recovered.document().revision
    );

    // Future schema versions are rejected by validation BEFORE any
    // normalization could conceal them.
    let mut future = v2_snapshot.clone();
    future.document.schema_version = 99;
    assert!(matches!(
        EditorSession::from_recovery(future, &records),
        Err(CoreError::UnsupportedNewerFormat { found: 99, .. })
    ));
}

#[test]
fn infinite_page_dimensions_are_canonical_zero_everywhere() {
    // Document validation rejects non-zero infinite dimensions.
    let mut doc = Document::new_default("Bad Infinite");
    let page_id = doc.pages[0];
    if let Some(Node::Page(p)) = doc.nodes.get_mut(&page_id) {
        p.width = 100.0;
    }
    assert!(matches!(
        doc.validate(),
        Err(CoreError::InvalidGeometry { .. })
    ));

    // Archive loading rejects them too (migrate -> validate).
    let mut value = serde_json::to_value(&doc).unwrap();
    value["schema_version"] = serde_json::json!(3);
    assert!(matches!(
        vekta_core::format::migrate_scene_value(2, value),
        Err(CoreError::InvalidGeometry { .. })
    ));

    // Recovery loading rejects them (snapshot validation).
    let mut bad_doc = Document::new_default("Bad Snapshot");
    let snap_page = bad_doc.pages[0];
    if let Some(Node::Page(p)) = bad_doc.nodes.get_mut(&snap_page) {
        p.height = 42.0;
    }
    let bad_session = EditorSession::from_document(bad_doc, false);
    let bad_snapshot = bad_session.to_recovery_snapshot(None, None);
    assert!(matches!(
        EditorSession::from_recovery(bad_snapshot, &[]),
        Err(CoreError::InvalidGeometry { .. })
    ));

    // Duplicating an infinite page preserves zero dimensions/surface.
    let mut session = EditorSession::new_untitled();
    let src = session.active_page();
    let new_page = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Duplicate Infinite",
            vec![EditorCommand::DuplicatePage {
                source_page_id: src,
                node_replacements: vec![(src, new_page)],
                guide_replacements: Vec::new(),
            }],
        ))
        .expect("duplicate infinite page");
    match session.document().nodes.get(&new_page) {
        Some(Node::Page(p)) => {
            assert_eq!(p.surface, PageSurface::Infinite);
            assert_eq!((p.width, p.height), (0.0, 0.0));
        }
        other => panic!("expected duplicated infinite page, got {other:?}"),
    }
}

/// M02.9 appearance contract: the Rust core defaults are the single
/// authoritative source. The frontend mirror in `src/lib/appearance.ts`
/// is consistency-tested against these values by
/// `tests/ui/appearance-contract.spec.ts`.
#[test]
fn appearance_contract_defaults_are_the_single_source() {
    assert_eq!(
        RgbaColor::DEFAULT_RECT_FILL,
        RgbaColor::rgba(59, 130, 246, 255)
    );
    assert_eq!(RgbaColor::DEFAULT_RECT_FILL.a, DEFAULT_OPACITY_ALPHA);
    assert_eq!(DEFAULT_OPACITY_ALPHA, 255);
    assert_eq!(DEFAULT_STROKE, None);
    assert_eq!(DEFAULT_CORNER_RADIUS, 0.0);
}

// ---------------------------------------------------------- M03a PR1: schema v4 + shapes

fn m03a_doc_with_node(node: Node) -> (Document, NodeId) {
    let mut doc = Document::new_default("m03a-fixture");
    let page_id = doc.pages[0];
    let id = node.id();
    doc.nodes.insert(id, node);
    if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
        page.children.push(id);
    }
    (doc, id)
}

fn m03a_rect(id: NodeId) -> Node {
    Node::Rect(vekta_core::RectNode {
        id,
        name: "r".to_string(),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 80.0,
        rotation_deg: 0.0,
        fill: Some(RgbaColor::DEFAULT_RECT_FILL),
        stroke: None,
        opacity: 1.0,
        corner_radii: [0.0; 4],
        visible: true,
        locked: false,
    })
}

#[test]
fn m03a_v3_scene_migrates_to_v4_with_appearance_defaults() {
    let rect_id = NodeId::new();
    let (doc, _) = m03a_doc_with_node(m03a_rect(rect_id));
    let mut raw = serde_json::to_value(&doc).unwrap();
    raw["schema_version"] = serde_json::json!(3);
    let nodes = raw["nodes"].as_object_mut().unwrap();
    let rect = nodes.get_mut(&rect_id.to_string()).unwrap();
    for key in ["stroke", "opacity", "corner_radii"] {
        rect.as_object_mut().unwrap().remove(key);
    }
    let migrated = vekta_core::migrate_scene_value(2, raw).expect("v3 scene migrates");
    assert_eq!(migrated.schema_version, 4);
    match migrated.nodes.get(&rect_id) {
        Some(Node::Rect(r)) => {
            assert_eq!(r.fill, Some(RgbaColor::DEFAULT_RECT_FILL));
            assert_eq!(r.stroke, None);
            assert_eq!(r.opacity, 1.0);
            assert_eq!(r.corner_radii, [0.0; 4]);
        }
        other => panic!("expected rect, got {other:?}"),
    }
}

#[test]
fn m03a_v4_scene_missing_appearance_keys_is_rejected_not_repaired() {
    let rect_id = NodeId::new();
    let (doc, _) = m03a_doc_with_node(m03a_rect(rect_id));
    let mut raw = serde_json::to_value(&doc).unwrap();
    assert_eq!(raw["schema_version"], serde_json::json!(4));
    let nodes = raw["nodes"].as_object_mut().unwrap();
    nodes
        .get_mut(&rect_id.to_string())
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("stroke");
    let err = vekta_core::migrate_scene_value(2, raw).expect_err("malformed v4 must reject");
    assert!(
        format!("{err}").contains("missing required 'stroke'"),
        "unexpected error: {err}"
    );
}

#[test]
fn m03a_future_schema_version_is_rejected_by_validation() {
    let (mut doc, _) = m03a_doc_with_node(m03a_rect(NodeId::new()));
    doc.schema_version = 5;
    assert!(matches!(
        doc.validate(),
        Err(CoreError::UnsupportedNewerFormat { found: 5, .. })
    ));
}

#[test]
fn m03a_shape_parameter_validation_bounds() {
    use vekta_core::shape::{
        StrokeSpec, validate_opacity, validate_polygon_params, validate_star_params,
        validate_stroke_spec,
    };
    assert!(validate_polygon_params(3, 0.0).is_ok());
    assert!(validate_polygon_params(64, 10.0).is_ok());
    assert!(validate_polygon_params(2, 0.0).is_err());
    assert!(validate_polygon_params(65, 0.0).is_err());
    assert!(validate_polygon_params(6, -1.0).is_err());
    assert!(validate_star_params(2, 0.5, 0.0).is_ok());
    assert!(validate_star_params(64, 0.99, 0.0).is_ok());
    assert!(validate_star_params(1, 0.5, 0.0).is_err());
    assert!(validate_star_params(65, 0.5, 0.0).is_err());
    assert!(validate_star_params(5, 0.0, 0.0).is_err());
    assert!(validate_star_params(5, 1.0, 0.0).is_err());
    assert!(validate_star_params(5, f64::NAN, 0.0).is_err());
    assert!(validate_opacity(0.0).is_ok());
    assert!(validate_opacity(1.0).is_ok());
    assert!(validate_opacity(1.5).is_err());
    assert!(validate_opacity(-0.1).is_err());
    assert!(validate_opacity(f64::NAN).is_err());

    let spec = |width: f64, dashes: Vec<f64>| StrokeSpec {
        color: RgbaColor::BLACK,
        width,
        cap: Default::default(),
        join: Default::default(),
        dashes,
    };
    assert!(validate_stroke_spec(&spec(2.0, vec![])).is_ok());
    assert!(validate_stroke_spec(&spec(2.0, vec![4.0, 2.0])).is_ok());
    assert!(validate_stroke_spec(&spec(0.0, vec![])).is_err());
    assert!(validate_stroke_spec(&spec(-1.0, vec![])).is_err());
    assert!(validate_stroke_spec(&spec(f64::INFINITY, vec![])).is_err());
    assert!(validate_stroke_spec(&spec(2.0, vec![4.0])).is_err());
    assert!(validate_stroke_spec(&spec(2.0, vec![0.0, 2.0])).is_err());
    assert!(validate_stroke_spec(&spec(2.0, vec![4.0, -2.0])).is_err());
    assert!(validate_stroke_spec(&spec(2.0, vec![1.0; 65])).is_err());
}

#[test]
fn m03a_document_validation_rejects_invalid_shape_params() {
    let bad_star = Node::Star(vekta_core::StarNode {
        id: NodeId::new(),
        name: "s".to_string(),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        rotation_deg: 0.0,
        points: 5,
        inner_ratio: 1.5,
        corner_radius: 0.0,
        fill: Some(RgbaColor::BLACK),
        stroke: None,
        opacity: 1.0,
        visible: true,
        locked: false,
    });
    let (doc, _) = m03a_doc_with_node(bad_star);
    assert!(doc.validate().is_err());
}

#[test]
fn m03a_outline_and_hit_testing_semantics() {
    use kurbo::Point;
    use vekta_core::shape::{
        EllipseNode, PolygonNode, StarNode, StrokeSpec, effective_alpha, ellipse_outline,
        polygon_outline, rect_outline, shape_hit_test, star_outline,
    };
    assert_eq!(effective_alpha(255, 1.0), 255);
    assert_eq!(effective_alpha(128, 0.5), 64);
    assert_eq!(effective_alpha(255, 0.0), 0);

    let mut rect = match m03a_rect(NodeId::new()) {
        Node::Rect(r) => r,
        _ => unreachable!(),
    };
    rect.corner_radii = [20.0; 4];
    let outline = rect_outline(&rect);
    // Center hits; the cut-off corner misses; near-corner inside the arc hits.
    assert!(shape_hit_test(
        &outline,
        true,
        None,
        1.0,
        Point::new(50.0, 40.0)
    ));
    assert!(!shape_hit_test(
        &outline,
        true,
        None,
        1.0,
        Point::new(1.0, 1.0)
    ));
    assert!(shape_hit_test(
        &outline,
        true,
        None,
        1.0,
        Point::new(10.0, 10.0)
    ));
    // Zero opacity never hits.
    assert!(!shape_hit_test(
        &outline,
        true,
        None,
        0.0,
        Point::new(50.0, 40.0)
    ));

    let ellipse = EllipseNode {
        id: NodeId::new(),
        name: "e".to_string(),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        rotation_deg: 0.0,
        fill: Some(RgbaColor::BLACK),
        stroke: None,
        opacity: 1.0,
        visible: true,
        locked: false,
    };
    let eo = ellipse_outline(&ellipse);
    assert!(shape_hit_test(&eo, true, None, 1.0, Point::new(50.0, 50.0)));
    assert!(!shape_hit_test(&eo, true, None, 1.0, Point::new(2.0, 2.0)));

    let star = StarNode {
        id: NodeId::new(),
        name: "s".to_string(),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        rotation_deg: 0.0,
        points: 5,
        inner_ratio: 0.5,
        corner_radius: 0.0,
        fill: Some(RgbaColor::BLACK),
        stroke: None,
        opacity: 1.0,
        visible: true,
        locked: false,
    };
    let so = star_outline(&star);
    assert!(shape_hit_test(&so, true, None, 1.0, Point::new(50.0, 50.0)));
    // Top outer vertex hits; a point in the notch beside it misses.
    assert!(shape_hit_test(&so, true, None, 1.0, Point::new(50.0, 2.0)));
    assert!(!shape_hit_test(
        &so,
        true,
        None,
        1.0,
        Point::new(38.0, 14.0)
    ));

    let polygon = PolygonNode {
        id: NodeId::new(),
        name: "p".to_string(),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        rotation_deg: 0.0,
        sides: 6,
        corner_radius: 0.0,
        fill: Some(RgbaColor::BLACK),
        stroke: None,
        opacity: 1.0,
        visible: true,
        locked: false,
    };
    let po = polygon_outline(&polygon);
    assert!(shape_hit_test(&po, true, None, 1.0, Point::new(50.0, 50.0)));
    assert!(!shape_hit_test(&po, true, None, 1.0, Point::new(2.0, 2.0)));

    // Stroke-only: edge midpoint hits, center misses.
    let stroke = StrokeSpec {
        color: RgbaColor::BLACK,
        width: 4.0,
        cap: Default::default(),
        join: Default::default(),
        dashes: vec![],
    };
    let mut stroke_rect = match m03a_rect(NodeId::new()) {
        Node::Rect(r) => r,
        _ => unreachable!(),
    };
    stroke_rect.fill = None;
    stroke_rect.corner_radii = [0.0; 4];
    let ro = rect_outline(&stroke_rect);
    assert!(shape_hit_test(
        &ro,
        false,
        Some(&stroke),
        1.0,
        Point::new(50.0, 0.5)
    ));
    assert!(!shape_hit_test(
        &ro,
        false,
        Some(&stroke),
        1.0,
        Point::new(50.0, 40.0)
    ));
}

#[test]
fn m03a_v4_archive_round_trips_new_node_kinds() {
    let ellipse = Node::Ellipse(vekta_core::EllipseNode {
        id: NodeId::new(),
        name: "e".to_string(),
        x: 10.0,
        y: 20.0,
        width: 120.0,
        height: 120.0,
        rotation_deg: 15.0,
        fill: Some(RgbaColor::rgba(10, 20, 30, 200)),
        stroke: Some(vekta_core::StrokeSpec {
            color: RgbaColor::BLACK,
            width: 3.0,
            cap: Default::default(),
            join: Default::default(),
            dashes: vec![6.0, 3.0],
        }),
        opacity: 0.75,
        visible: true,
        locked: false,
    });
    let (doc, ellipse_id) = m03a_doc_with_node(ellipse);
    doc.validate().expect("v4 doc with ellipse validates");
    let pkg = VektaPackage::from_document(
        doc,
        "0.3.0-alpha.1",
        1_700_000_000_000,
        1_700_000_001_000,
        BTreeMap::new(),
    );
    let mut buf = Cursor::new(Vec::new());
    vekta_core::write_vekta_archive(&mut buf, &pkg).expect("write v4 archive");
    buf.set_position(0);
    let loaded = vekta_core::read_vekta_archive(buf).expect("read v4 archive");
    assert_eq!(loaded.document.schema_version, 4);
    match loaded.document.nodes.get(&ellipse_id) {
        Some(Node::Ellipse(e)) => {
            assert_eq!(e.width, 120.0);
            assert_eq!(e.opacity, 0.75);
            assert_eq!(e.stroke.as_ref().unwrap().dashes, vec![6.0, 3.0]);
            assert_eq!(e.rotation_deg, 15.0);
        }
        other => panic!("expected ellipse, got {other:?}"),
    }
}

// ---------------------------------------------------------- M03a PR2: shape commands

fn m03a_apply(
    session: &mut EditorSession,
    label: &str,
    commands: Vec<EditorCommand>,
) -> Result<vekta_core::CommittedMutation, CoreError> {
    session.apply_transaction(Transaction::new(session.revision(), label, commands))
}

fn m03a_stroke(width: f64) -> vekta_core::StrokeSpec {
    vekta_core::StrokeSpec {
        color: RgbaColor::BLACK,
        width,
        cap: Default::default(),
        join: Default::default(),
        dashes: vec![6.0, 3.0],
    }
}

fn m03a_create_ellipse(id: NodeId, page_id: NodeId) -> EditorCommand {
    EditorCommand::CreateEllipse {
        id,
        parent_id: page_id,
        name: None,
        x: 10.0,
        y: 20.0,
        width: 120.0,
        height: 90.0,
        fill: Some(RgbaColor::rgba(10, 20, 30, 200)),
        stroke: Some(m03a_stroke(3.0)),
        opacity: 0.75,
    }
}

#[test]
fn m03a_create_kinds_undo_redo_snapshot_and_journal_replay() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let base_snapshot = session.to_recovery_snapshot(None, None);
    let ellipse_id = NodeId::new();
    let polygon_id = NodeId::new();
    let star_id = NodeId::new();

    let m1 = m03a_apply(
        &mut session,
        "ellipse",
        vec![m03a_create_ellipse(ellipse_id, page_id)],
    )
    .expect("create ellipse");
    let m2 = m03a_apply(
        &mut session,
        "polygon",
        vec![EditorCommand::CreatePolygon {
            id: polygon_id,
            parent_id: page_id,
            name: None,
            x: 200.0,
            y: 20.0,
            width: 100.0,
            height: 100.0,
            sides: 6,
            corner_radius: 5.0,
            fill: Some(RgbaColor::BLACK),
            stroke: None,
            opacity: 1.0,
        }],
    )
    .expect("create polygon");
    let m3 = m03a_apply(
        &mut session,
        "star",
        vec![EditorCommand::CreateStar {
            id: star_id,
            parent_id: page_id,
            name: None,
            x: 320.0,
            y: 20.0,
            width: 100.0,
            height: 100.0,
            points: 5,
            inner_ratio: 0.5,
            corner_radius: 3.0,
            fill: None,
            stroke: Some(m03a_stroke(2.0)),
            opacity: 0.5,
        }],
    )
    .expect("create star");

    let live_nodes = session.document().nodes.clone();
    match session.document().nodes.get(&ellipse_id) {
        Some(Node::Ellipse(e)) => {
            assert_eq!(e.name, "Ellipse 1");
            assert_eq!(e.opacity, 0.75);
            assert_eq!(e.stroke.as_ref().unwrap().dashes, vec![6.0, 3.0]);
        }
        other => panic!("expected ellipse, got {other:?}"),
    }

    // Snapshot reconstruction from final state.
    let snap = session.to_recovery_snapshot(None, None);
    let restored = EditorSession::from_recovery(snap, &[]).expect("snapshot restore");
    assert_eq!(restored.document().nodes, live_nodes);

    // Journal replay from the pre-creation snapshot reproduces live state.
    let records = vec![
        m1.recovery_record.clone(),
        m2.recovery_record.clone(),
        m3.recovery_record.clone(),
    ];
    let replayed =
        EditorSession::from_recovery(base_snapshot.clone(), &records).expect("journal replay");
    assert_eq!(replayed.document().nodes, live_nodes);
    assert_eq!(replayed.revision(), session.revision());

    // Exact undo/redo walk.
    session.undo().expect("undo star");
    session.undo().expect("undo polygon");
    session.undo().expect("undo ellipse");
    assert!(!session.document().nodes.contains_key(&ellipse_id));
    assert!(!session.document().nodes.contains_key(&polygon_id));
    assert!(!session.document().nodes.contains_key(&star_id));
    session.redo().expect("redo ellipse");
    session.redo().expect("redo polygon");
    session.redo().expect("redo star");
    assert_eq!(session.document().nodes, live_nodes);
}

#[test]
fn m03a_create_invalid_params_reject_without_mutation() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let rev_before = session.revision();
    let depth_before = session.undo_depth();

    let bad_polygon = EditorCommand::CreatePolygon {
        id: NodeId::new(),
        parent_id: page_id,
        name: None,
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        sides: 2,
        corner_radius: 0.0,
        fill: None,
        stroke: None,
        opacity: 1.0,
    };
    assert!(m03a_apply(&mut session, "bad polygon", vec![bad_polygon]).is_err());

    let bad_star = EditorCommand::CreateStar {
        id: NodeId::new(),
        parent_id: page_id,
        name: None,
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        points: 5,
        inner_ratio: 1.0,
        corner_radius: 0.0,
        fill: None,
        stroke: None,
        opacity: 1.0,
    };
    assert!(m03a_apply(&mut session, "bad star", vec![bad_star]).is_err());

    let mut bad_ellipse = m03a_create_ellipse(NodeId::new(), page_id);
    if let EditorCommand::CreateEllipse { opacity, .. } = &mut bad_ellipse {
        *opacity = 1.5;
    }
    assert!(m03a_apply(&mut session, "bad ellipse", vec![bad_ellipse]).is_err());

    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), depth_before);
}

#[test]
fn m03a_set_stroke_set_remove_and_undo_restores_exactly() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let ellipse_id = NodeId::new();
    m03a_apply(
        &mut session,
        "ellipse",
        vec![EditorCommand::CreateEllipse {
            id: ellipse_id,
            parent_id: page_id,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
            fill: Some(RgbaColor::BLACK),
            stroke: None,
            opacity: 1.0,
        }],
    )
    .expect("create ellipse");

    let spec = m03a_stroke(4.0);
    m03a_apply(
        &mut session,
        "set stroke",
        vec![EditorCommand::SetStroke {
            node_ids: vec![ellipse_id],
            stroke: Some(spec.clone()),
        }],
    )
    .expect("set stroke");
    match session.document().nodes.get(&ellipse_id) {
        Some(Node::Ellipse(e)) => assert_eq!(e.stroke, Some(spec.clone())),
        other => panic!("expected ellipse, got {other:?}"),
    }

    // Removal, then exact restorations on undo x2 / redo x1.
    m03a_apply(
        &mut session,
        "remove stroke",
        vec![EditorCommand::SetStroke {
            node_ids: vec![ellipse_id],
            stroke: None,
        }],
    )
    .expect("remove stroke");
    assert!(matches!(
        session.document().nodes.get(&ellipse_id),
        Some(Node::Ellipse(e)) if e.stroke.is_none()
    ));
    session.undo().expect("undo removal");
    assert!(matches!(
        session.document().nodes.get(&ellipse_id),
        Some(Node::Ellipse(e)) if e.stroke.as_ref() == Some(&spec)
    ));
    session.undo().expect("undo set");
    assert!(matches!(
        session.document().nodes.get(&ellipse_id),
        Some(Node::Ellipse(e)) if e.stroke.is_none()
    ));
    session.redo().expect("redo set");
    assert!(matches!(
        session.document().nodes.get(&ellipse_id),
        Some(Node::Ellipse(e)) if e.stroke.as_ref() == Some(&spec)
    ));

    // Invalid stroke rejects without advancing revision/history.
    let rev = session.revision();
    let depth = session.undo_depth();
    let bad = m03a_apply(
        &mut session,
        "bad stroke",
        vec![EditorCommand::SetStroke {
            node_ids: vec![ellipse_id],
            stroke: Some(m03a_stroke(0.0)),
        }],
    );
    assert!(bad.is_err());
    assert_eq!(session.revision(), rev);
    assert_eq!(session.undo_depth(), depth);
}

#[test]
fn m03a_set_opacity_bounds_noop_and_incompatible_kind() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let ellipse_id = NodeId::new();
    m03a_apply(
        &mut session,
        "ellipse",
        vec![m03a_create_ellipse(ellipse_id, page_id)],
    )
    .expect("create ellipse");
    assert_eq!(
        session.document().nodes.get(&ellipse_id).unwrap().size(),
        (120.0, 90.0)
    );

    m03a_apply(
        &mut session,
        "opacity",
        vec![EditorCommand::SetOpacity {
            node_ids: vec![ellipse_id],
            opacity: 0.25,
        }],
    )
    .expect("set opacity");
    assert!(matches!(
        session.document().nodes.get(&ellipse_id),
        Some(Node::Ellipse(e)) if e.opacity == 0.25
    ));

    // Same-value set is a no-op: revision and history do not advance.
    let rev = session.revision();
    let depth = session.undo_depth();
    m03a_apply(
        &mut session,
        "opacity noop",
        vec![EditorCommand::SetOpacity {
            node_ids: vec![ellipse_id],
            opacity: 0.25,
        }],
    )
    .expect("noop opacity");
    assert_eq!(session.revision(), rev);
    assert_eq!(session.undo_depth(), depth);

    for bad in [-0.1, 1.5, f64::NAN] {
        let err = m03a_apply(
            &mut session,
            "bad opacity",
            vec![EditorCommand::SetOpacity {
                node_ids: vec![ellipse_id],
                opacity: bad,
            }],
        );
        assert!(err.is_err(), "opacity {bad} must reject");
        assert_eq!(session.revision(), rev);
    }

    // Page is not an opacity target.
    assert!(
        m03a_apply(
            &mut session,
            "opacity page",
            vec![EditorCommand::SetOpacity {
                node_ids: vec![page_id],
                opacity: 0.5,
            }],
        )
        .is_err()
    );
}

#[test]
fn m03a_corner_radii_clamp_and_shape_params() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let rect_id = NodeId::new();
    let polygon_id = NodeId::new();
    let star_id = NodeId::new();
    m03a_apply(
        &mut session,
        "rect",
        vec![EditorCommand::CreateRectangle {
            id: rect_id,
            page_id,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 80.0,
            fill: RgbaColor::BLACK,
        }],
    )
    .expect("create rect");
    m03a_apply(
        &mut session,
        "polygon",
        vec![EditorCommand::CreatePolygon {
            id: polygon_id,
            parent_id: page_id,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
            sides: 6,
            corner_radius: 0.0,
            fill: None,
            stroke: None,
            opacity: 1.0,
        }],
    )
    .expect("create polygon");
    m03a_apply(
        &mut session,
        "star",
        vec![EditorCommand::CreateStar {
            id: star_id,
            parent_id: page_id,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
            points: 5,
            inner_ratio: 0.5,
            corner_radius: 0.0,
            fill: None,
            stroke: None,
            opacity: 1.0,
        }],
    )
    .expect("create star");

    // Rect radii clamp to min(w,h)/2 = 40; polygon/star take component [0].
    m03a_apply(
        &mut session,
        "radii",
        vec![EditorCommand::SetCornerRadii {
            node_ids: vec![rect_id, polygon_id],
            corner_radii: [100.0, 10.0, 100.0, 5.0],
        }],
    )
    .expect("set radii");
    match session.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => assert_eq!(r.corner_radii, [40.0, 10.0, 40.0, 5.0]),
        other => panic!("expected rect, got {other:?}"),
    }
    match session.document().nodes.get(&polygon_id) {
        Some(Node::Polygon(p)) => assert_eq!(p.corner_radius, 50.0),
        other => panic!("expected polygon, got {other:?}"),
    }
    session.undo().expect("undo radii");
    match session.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => assert_eq!(r.corner_radii, [0.0; 4]),
        other => panic!("expected rect, got {other:?}"),
    }

    // Negative radius rejects atomically.
    let rev = session.revision();
    assert!(
        m03a_apply(
            &mut session,
            "bad radii",
            vec![EditorCommand::SetCornerRadii {
                node_ids: vec![rect_id],
                corner_radii: [-1.0, 0.0, 0.0, 0.0],
            }],
        )
        .is_err()
    );
    assert_eq!(session.revision(), rev);

    // Shape-parameter commands + kind incompatibility.
    m03a_apply(
        &mut session,
        "sides",
        vec![EditorCommand::SetPolygonSides {
            node_ids: vec![polygon_id],
            sides: 8,
        }],
    )
    .expect("set sides");
    assert!(matches!(
        session.document().nodes.get(&polygon_id),
        Some(Node::Polygon(p)) if p.sides == 8
    ));
    assert!(
        m03a_apply(
            &mut session,
            "sides on rect",
            vec![EditorCommand::SetPolygonSides {
                node_ids: vec![rect_id],
                sides: 8,
            }],
        )
        .is_err()
    );
    assert!(
        m03a_apply(
            &mut session,
            "sides 65",
            vec![EditorCommand::SetPolygonSides {
                node_ids: vec![polygon_id],
                sides: 65,
            }],
        )
        .is_err()
    );

    m03a_apply(
        &mut session,
        "star params",
        vec![
            EditorCommand::SetStarPoints {
                node_ids: vec![star_id],
                points: 7,
            },
            EditorCommand::SetStarInnerRatio {
                node_ids: vec![star_id],
                inner_ratio: 0.25,
            },
        ],
    )
    .expect("set star params");
    assert!(matches!(
        session.document().nodes.get(&star_id),
        Some(Node::Star(s)) if s.points == 7 && s.inner_ratio == 0.25
    ));
    session.undo().expect("undo star params");
    assert!(matches!(
        session.document().nodes.get(&star_id),
        Some(Node::Star(s)) if s.points == 5 && s.inner_ratio == 0.5
    ));
    assert!(
        m03a_apply(
            &mut session,
            "inner 1.0",
            vec![EditorCommand::SetStarInnerRatio {
                node_ids: vec![star_id],
                inner_ratio: 1.0,
            }],
        )
        .is_err()
    );
}

#[test]
fn m03a_clear_fill_generalized_and_multi_selection_atomicity() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let ellipse_id = NodeId::new();
    let rect_id = NodeId::new();
    m03a_apply(
        &mut session,
        "ellipse",
        vec![m03a_create_ellipse(ellipse_id, page_id)],
    )
    .expect("create ellipse");
    m03a_apply(
        &mut session,
        "rect",
        vec![EditorCommand::CreateRectangle {
            id: rect_id,
            page_id,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 50.0,
            height: 50.0,
            fill: RgbaColor::BLACK,
        }],
    )
    .expect("create rect");

    m03a_apply(
        &mut session,
        "clear fills",
        vec![EditorCommand::ClearFill {
            node_ids: vec![ellipse_id, rect_id],
        }],
    )
    .expect("clear fills");
    assert!(matches!(
        session.document().nodes.get(&ellipse_id),
        Some(Node::Ellipse(e)) if e.fill.is_none()
    ));
    assert!(matches!(
        session.document().nodes.get(&rect_id),
        Some(Node::Rect(r)) if r.fill.is_none()
    ));
    session.undo().expect("undo clear");
    assert!(matches!(
        session.document().nodes.get(&ellipse_id),
        Some(Node::Ellipse(e)) if e.fill.is_some()
    ));

    // Multi-selection atomicity: one incompatible target rejects the
    // whole transaction; the compatible node's stroke is unchanged.
    let rev = session.revision();
    let depth = session.undo_depth();
    let err = m03a_apply(
        &mut session,
        "stroke mixed kinds",
        vec![EditorCommand::SetStroke {
            node_ids: vec![ellipse_id, page_id],
            stroke: Some(m03a_stroke(2.0)),
        }],
    );
    assert!(err.is_err());
    assert_eq!(session.revision(), rev);
    assert_eq!(session.undo_depth(), depth);
    match session.document().nodes.get(&ellipse_id) {
        Some(Node::Ellipse(e)) => assert_eq!(e.stroke.as_ref().unwrap().width, 3.0),
        other => panic!("expected ellipse, got {other:?}"),
    }

    // Locked nodes are skipped, unlocked siblings still apply.
    m03a_apply(
        &mut session,
        "lock ellipse",
        vec![EditorCommand::SetLocked {
            node_id: ellipse_id,
            locked: true,
        }],
    )
    .expect("lock ellipse");
    m03a_apply(
        &mut session,
        "opacity locked+unlocked",
        vec![EditorCommand::SetOpacity {
            node_ids: vec![ellipse_id, rect_id],
            opacity: 0.5,
        }],
    )
    .expect("opacity with locked skip");
    match session.document().nodes.get(&ellipse_id) {
        Some(Node::Ellipse(e)) => assert_eq!(e.opacity, 0.75),
        other => panic!("expected ellipse, got {other:?}"),
    }
    match session.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => assert_eq!(r.opacity, 0.5),
        other => panic!("expected rect, got {other:?}"),
    }
}

#[test]
fn m03a_new_commands_are_metered_and_mixed_journal_replays() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let base_snapshot = session.to_recovery_snapshot(None, None);
    let doc_id = session.document().id;
    let ellipse_id = NodeId::new();
    let rect_id = NodeId::new();

    // Legacy command first, then new-kind commands: one mixed journal.
    let m0 = m03a_apply(
        &mut session,
        "legacy rect",
        vec![EditorCommand::CreateRectangle {
            id: rect_id,
            page_id,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 40.0,
            height: 40.0,
            fill: RgbaColor::BLACK,
        }],
    )
    .expect("legacy create");
    let m1 = m03a_apply(
        &mut session,
        "ellipse",
        vec![m03a_create_ellipse(ellipse_id, page_id)],
    )
    .expect("create ellipse");
    let m2 = m03a_apply(
        &mut session,
        "stroke+opacity",
        vec![
            EditorCommand::SetStroke {
                node_ids: vec![ellipse_id],
                stroke: Some(m03a_stroke(5.0)),
            },
            EditorCommand::SetOpacity {
                node_ids: vec![ellipse_id],
                opacity: 0.6,
            },
        ],
    )
    .expect("set stroke+opacity");

    let records = vec![
        m0.recovery_record.clone(),
        m1.recovery_record.clone(),
        m2.recovery_record.clone(),
    ];
    // Metering: a tiny budget rejects, the default budget accepts and charges.
    let mut tiny = vekta_core::RecoveryWorkMeter::with_limit(1);
    assert!(vekta_core::validate_recovery_records(&records, doc_id, 0, &mut tiny).is_err());
    let mut meter = vekta_core::RecoveryWorkMeter::new();
    vekta_core::validate_recovery_records(&records, doc_id, 0, &mut meter)
        .expect("mixed journal validates");
    assert!(meter.consumed() > 0);

    let replayed = EditorSession::from_recovery(base_snapshot, &records).expect("mixed replay");
    assert_eq!(replayed.document().nodes, session.document().nodes);
    assert_eq!(replayed.revision(), session.revision());
}
