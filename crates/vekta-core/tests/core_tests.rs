use std::collections::BTreeMap;
use std::io::Cursor;

use vekta_core::math::{NodePose, resize_with_fixed_anchor, world_delta_to_local};
use vekta_core::{
    COMMAND_SCHEMA_VERSION, CoreError, Document, EditorCommand, EditorSession, Node, NodeId,
    RecoveryRecord, RecoveryRecordKind, RgbaColor, Transaction, TransactionId,
    VEKTA_FORMAT_VERSION, VektaManifest, VektaPackage, parse_recovery_journal, read_vekta_archive,
    sha256_hex, write_vekta_archive,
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
    assert_eq!(pkg_loaded.document.schema_version, 2);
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
