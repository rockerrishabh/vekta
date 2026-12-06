use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;

use tempfile::TempDir;
use vekta_core::{
    CoreError, EditorCommand, EditorSession, Node, NodeId, RgbaColor, Transaction,
    VEKTA_FORMAT_VERSION, VektaPackage, parse_recovery_journal, write_vekta_archive,
};
use vekta_desktop_lib::storage::{RecoveryStore, StorageError, open_vekta_file, save_vekta_file};

#[test]
fn atomic_save_and_open_preserves_document_and_reopen_allows_continued_editing() {
    let dir = TempDir::new().unwrap();
    let file_path = dir.path().join("hero.vekta");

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
                name: Some("Card".into()),
                x: 120.0,
                y: 80.0,
                width: 300.0,
                height: 180.0,
                fill: RgbaColor::from_hex("#6366F1").unwrap(),
            }],
        ))
        .unwrap();

    let saved = save_vekta_file(&file_path, session.document().clone(), "0.1.0", None).unwrap();
    assert_eq!(saved.title, "hero");
    assert_eq!(saved.saved_revision, 1);

    let loaded = open_vekta_file(&file_path).unwrap();
    let mut reopened = EditorSession::from_document(loaded.document, true);
    assert!(!reopened.is_dirty());

    // Continue editing reopened object
    reopened
        .apply_transaction(Transaction::new(
            reopened.revision(),
            "Move Reopened",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 50.0,
                dy: 25.0,
            }],
        ))
        .unwrap();
    match reopened.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => {
            assert_eq!(r.x, 170.0);
            assert_eq!(r.y, 105.0);
        }
        other => panic!("expected rect, got {other:?}"),
    }
}

#[test]
fn forced_exit_recovery_restores_final_position_and_deduplicates_records() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();

    let mut session = EditorSession::new_untitled();
    let base_snapshot = session.to_recovery_snapshot(None, None);
    store.write_snapshot(&base_snapshot).unwrap();

    let page_id = session.document().active_page;
    let rect_id = NodeId::new();
    let m1 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Rect",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 40.0,
                y: 50.0,
                width: 100.0,
                height: 100.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            }],
        ))
        .unwrap();
    let m2 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Move Rect",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 220.0,
                dy: 130.0,
            }],
        ))
        .unwrap();

    // Simulate retry sending duplicate m1 along with m2
    let acked = store
        .append_records(
            session.document().id,
            &[
                m1.recovery_record.clone(),
                m1.recovery_record,
                m2.recovery_record,
            ],
        )
        .unwrap();
    assert_eq!(acked, 2);

    // Drop store without retiring (forced crash exit), then check recovery on restart
    drop(store);
    let restarted = RecoveryStore::new(dir.path().join("recovery")).unwrap();
    let pending = restarted
        .check_pending_recovery()
        .unwrap()
        .expect("pending recovery must exist");

    let records = parse_recovery_journal(&pending.journal_text).unwrap();
    let recovered = EditorSession::from_recovery(pending.snapshot, &records).unwrap();
    match recovered.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => {
            assert_eq!(r.x, 260.0);
            assert_eq!(r.y, 180.0);
        }
        other => panic!("expected rect, got {other:?}"),
    }
}

#[test]
fn save_checkpoint_trims_covered_journal_entries_and_retains_newer_edits() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();

    let mut session = EditorSession::new_untitled();
    store
        .write_snapshot(&session.to_recovery_snapshot(None, None))
        .unwrap();

    let page_id = session.document().active_page;
    let rect_id = NodeId::new();
    let m1 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 10.0,
                y: 10.0,
                width: 80.0,
                height: 80.0,
                fill: RgbaColor::BLACK,
            }],
        ))
        .unwrap();
    let m2 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Move",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 20.0,
                dy: 30.0,
            }],
        ))
        .unwrap();

    store
        .append_records(
            session.document().id,
            &[m1.recovery_record, m2.recovery_record],
        )
        .unwrap();

    // Save at revision 1 while revision 2 already landed in journal
    let mut snap_at_r1 = session.to_recovery_snapshot(Some("test.vekta".into()), Some(12345));
    snap_at_r1.document.revision = 1;
    store.checkpoint_after_save(1, &snap_at_r1).unwrap();

    let pending = store.check_pending_recovery().unwrap().unwrap();
    let retained = parse_recovery_journal(&pending.journal_text).unwrap();
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].resulting_revision, 2);
}

#[test]
fn newer_format_file_is_reported_without_overwriting_source() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("future.vekta");
    let doc = vekta_core::Document::new_default("Future");
    let mut pkg = VektaPackage::from_document(doc, "9.9.9", 0, 0, BTreeMap::new());
    pkg.manifest.format_version = VEKTA_FORMAT_VERSION + 10;

    let mut bytes = Cursor::new(Vec::new());
    write_vekta_archive(&mut bytes, &pkg).unwrap();
    let raw = bytes.into_inner();
    fs::write(&path, &raw).unwrap();

    let err = open_vekta_file(&path).expect_err("must reject newer format");
    assert!(matches!(
        err,
        StorageError::Core(CoreError::UnsupportedNewerFormat { .. })
    ));
    assert_eq!(fs::read(&path).unwrap(), raw);
}

#[test]
fn append_records_sanitizes_incomplete_trailing_line_before_writing() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();

    let mut session = EditorSession::new_untitled();
    store
        .write_snapshot(&session.to_recovery_snapshot(None, None))
        .unwrap();

    let page_id = session.document().active_page;
    let rect_id = NodeId::new();
    let m1 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create",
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
        ))
        .unwrap();

    store
        .append_records(
            session.document().id,
            std::slice::from_ref(&m1.recovery_record),
        )
        .unwrap();

    // Simulate crash leaving partial JSON line without trailing newline
    let jpath = dir
        .path()
        .join("recovery")
        .join(session.document().id.to_string())
        .join("journal.jsonl");
    let mut raw = fs::read_to_string(&jpath).unwrap();
    raw.push_str("{\"partial_crash_tail");
    fs::write(&jpath, raw).unwrap();

    let m2 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Move",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 25.0,
                dy: 10.0,
            }],
        ))
        .unwrap();

    let acked = store
        .append_records(session.document().id, &[m2.recovery_record])
        .unwrap();
    assert_eq!(acked, 2);

    // Journal must now parse cleanly with both m1 and m2 and no corrupt middle lines
    let full = fs::read_to_string(&jpath).unwrap();
    let parsed = parse_recovery_journal(&full).unwrap();
    assert_eq!(parsed.len(), 2);
}

#[test]
fn non_vekta_extension_is_rejected() {
    let dir = TempDir::new().unwrap();
    let bad = dir.path().join("notes.txt");
    let doc = vekta_core::Document::new_default("Notes");
    let err = save_vekta_file(&bad, doc, "0.1.0", None).expect_err("must require .vekta");
    assert!(matches!(err, StorageError::InvalidPath(_)));
}

#[test]
fn corrupt_recovery_directory_is_quarantined_without_blocking_healthy_recovery() {
    let dir = TempDir::new().unwrap();
    let rec_root = dir.path().join("recovery");
    let store = RecoveryStore::new(rec_root.clone()).unwrap();

    // Healthy document with unretired work
    let mut healthy = EditorSession::new_untitled();
    store
        .write_snapshot(&healthy.to_recovery_snapshot(None, None))
        .unwrap();
    let page_id = healthy.document().active_page;
    let m1 = healthy
        .apply_transaction(Transaction::new(
            healthy.revision(),
            "Create",
            vec![EditorCommand::CreateRectangle {
                id: NodeId::new(),
                page_id,
                name: None,
                x: 10.0,
                y: 20.0,
                width: 30.0,
                height: 40.0,
                fill: RgbaColor::BLACK,
            }],
        ))
        .unwrap();
    store
        .append_records(healthy.document().id, &[m1.recovery_record])
        .unwrap();

    // Corrupt document set as active
    let corrupt_doc = vekta_core::DocumentId::new();
    let corrupt_dir = rec_root.join(corrupt_doc.to_string());
    fs::create_dir_all(&corrupt_dir).unwrap();
    fs::write(corrupt_dir.join("snapshot.json"), "{not-valid-json").unwrap();
    fs::write(
        rec_root.join("active.json"),
        format!(
            "{{\"document_id\":\"{corrupt_doc}\",\"file_path\":null,\"updated_at_unix_ms\":0}}"
        ),
    )
    .unwrap();

    let bundle = store
        .check_pending_recovery()
        .expect("corrupt doc must be quarantined rather than failing scan")
        .expect("healthy doc must still be recovered");
    assert_eq!(bundle.document_id, healthy.document().id);

    // Corrupt snapshot must remain preserved under a corrupt- prefixed directory for inspection
    let quarantined = fs::read_dir(&rec_root).unwrap().flatten().any(|e| {
        e.file_name()
            .to_str()
            .is_some_and(|s| s.starts_with(&format!("corrupt-{corrupt_doc}-")))
    });
    assert!(
        quarantined,
        "corrupt directory should be quarantined, not deleted"
    );
}
