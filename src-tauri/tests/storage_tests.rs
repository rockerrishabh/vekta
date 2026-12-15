use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Cursor;

use tempfile::TempDir;
use vekta_core::{
    CoreError, EditorCommand, EditorSession, Node, NodeId, RgbaColor, Transaction,
    VEKTA_FORMAT_VERSION, VektaPackage, parse_recovery_journal, read_vekta_archive, sha256_hex,
    write_vekta_archive,
};
use vekta_desktop_lib::storage::{
    FencedSaveResult, RecoveryStore, StorageError, fingerprint_file, open_vekta_file,
    save_vekta_file, save_vekta_file_with_assets, save_vekta_file_with_assets_fenced,
    with_forced_persist_failure, with_forced_post_persist_replacement,
};

const TEST_GENERATION: &str = "test-generation";

fn activate(store: &RecoveryStore, document_id: vekta_core::DocumentId) {
    store
        .activate_session(document_id, TEST_GENERATION, None, false)
        .unwrap();
}

#[test]
fn atomic_save_and_open_preserves_document_and_reopen_allows_continued_editing() {
    let dir = TempDir::new().unwrap();
    let file_path = dir.path().join("hero.vekta");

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
fn fenced_save_requires_approval_bound_to_the_current_file_fingerprint() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("fenced.vekta");
    let original = vekta_core::Document::new_default("Original");
    save_vekta_file(&path, original.clone(), "test", None).unwrap();
    let original_fingerprint = fingerprint_file(&path).unwrap().unwrap();

    fs::write(&path, b"external replacement").unwrap();
    let external_bytes = fs::read(&path).unwrap();
    let external_fingerprint = fingerprint_file(&path).unwrap().unwrap();
    let conflict = save_vekta_file_with_assets_fenced(
        &path,
        original.clone(),
        "test",
        None,
        BTreeMap::new(),
        Some(&original_fingerprint),
        None,
    )
    .unwrap();
    assert_eq!(
        conflict,
        FencedSaveResult::Conflict {
            current_fingerprint: Some(external_fingerprint.clone())
        }
    );
    assert_eq!(fs::read(&path).unwrap(), external_bytes);

    let saved = save_vekta_file_with_assets_fenced(
        &path,
        original.clone(),
        "test",
        None,
        BTreeMap::new(),
        Some(&original_fingerprint),
        Some(Some(&external_fingerprint)),
    )
    .unwrap();
    let FencedSaveResult::Saved { fingerprint, .. } = saved else {
        panic!("approval matching the observed version should permit save");
    };
    assert_eq!(
        fingerprint_file(&path).unwrap().as_deref(),
        Some(fingerprint.as_str())
    );

    fs::write(&path, b"new external replacement").unwrap();
    let changed_again = save_vekta_file_with_assets_fenced(
        &path,
        original,
        "test",
        None,
        BTreeMap::new(),
        Some(fingerprint.as_str()),
        Some(Some(external_fingerprint.as_str())),
    )
    .unwrap();
    assert!(matches!(changed_again, FencedSaveResult::Conflict { .. }));
    assert_eq!(fs::read(&path).unwrap(), b"new external replacement");
}

#[test]
fn injected_persist_failure_preserves_saved_file_and_pending_recovery() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();
    let file_path = dir.path().join("durable.vekta");
    let file_path_str = file_path.to_string_lossy().into_owned();

    let mut session = EditorSession::new_untitled();
    activate(&store, session.document().id);
    let base_snapshot = session.to_recovery_snapshot(Some(file_path_str.clone()), Some(1_000));
    store
        .write_snapshot(&base_snapshot, TEST_GENERATION)
        .unwrap();

    let page_id = session.active_page();
    let rect_id = NodeId::new();
    let m1 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Rect",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 10.0,
                y: 20.0,
                width: 80.0,
                height: 60.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            }],
        ))
        .unwrap();
    store
        .append_records(
            session.document().id,
            TEST_GENERATION,
            &[m1.recovery_record],
        )
        .unwrap();

    // Durable save at r1 reaches a clean checkpoint: no pending recovery.
    let saved =
        save_vekta_file(&file_path, session.document().clone(), "test", Some(1_000)).unwrap();
    session.mark_saved_at_revision(saved.saved_revision, Some(saved.title.clone()));
    let snap_1 =
        session.to_recovery_snapshot(Some(saved.path.clone()), Some(saved.created_at_unix_ms));
    assert!(
        store
            .checkpoint_after_save(TEST_GENERATION, 1, &snap_1)
            .unwrap()
    );
    assert!(store.check_pending_recovery().unwrap().is_none());
    let bytes_before = fs::read(&file_path).unwrap();
    let fingerprint_before = fingerprint_file(&file_path).unwrap().unwrap();

    // Edit to r2 and journal it; this work exists only in recovery until saved.
    let m2 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Move Rect",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 5.0,
                dy: 7.0,
            }],
        ))
        .unwrap();
    store
        .append_records(
            session.document().id,
            TEST_GENERATION,
            &[m2.recovery_record],
        )
        .unwrap();

    // Force the durable persist to fail after the temp archive is synced.
    let failed = with_forced_persist_failure(|| {
        save_vekta_file_with_assets_fenced(
            &file_path,
            session.document().clone(),
            "test",
            Some(1_000),
            BTreeMap::new(),
            Some(&fingerprint_before),
            None,
        )
    });
    match failed {
        Err(StorageError::Io(error)) => {
            assert_eq!(error.to_string(), "injected persist failure");
        }
        other => panic!("expected injected persist failure, got {other:?}"),
    }

    // The previously saved file is byte-identical and no temp file is left behind.
    assert_eq!(fs::read(&file_path).unwrap(), bytes_before);
    assert_eq!(
        fingerprint_file(&file_path).unwrap().as_deref(),
        Some(fingerprint_before.as_str())
    );
    let leftovers: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        leftovers.len(),
        2,
        "unexpected files after failed save: {leftovers:?}"
    );
    assert!(leftovers.iter().any(|name| name == "durable.vekta"));
    assert!(leftovers.iter().any(|name| name == "recovery"));

    // Recovery still offers the r2 edit on top of the clean r1 save point.
    let bundle = store
        .check_pending_recovery()
        .unwrap()
        .expect("pending recovery preserved");
    assert_eq!(bundle.snapshot.document.revision, 1);
    let journal = parse_recovery_journal(&bundle.journal_text).unwrap();
    let restored = EditorSession::from_recovery(bundle.snapshot, &journal).unwrap();
    assert_eq!(restored.revision(), 2);
    assert!(restored.is_dirty());

    // Without injection the same save succeeds and durably stores the r2 edit.
    let retried = save_vekta_file_with_assets_fenced(
        &file_path,
        session.document().clone(),
        "test",
        Some(1_000),
        BTreeMap::new(),
        Some(&fingerprint_before),
        None,
    )
    .unwrap();
    let FencedSaveResult::Saved { fingerprint, .. } = retried else {
        panic!("retry without injection should save");
    };
    assert_ne!(fingerprint, fingerprint_before);
    let loaded = open_vekta_file(&file_path).unwrap();
    match loaded.document.nodes.get(&rect_id) {
        Some(Node::Rect(rect)) => {
            assert_eq!((rect.x, rect.y), (15.0, 27.0));
        }
        other => panic!("expected rect, got {other:?}"),
    }
}

#[test]
fn forced_exit_recovery_restores_final_position_and_deduplicates_records() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();

    let mut session = EditorSession::new_untitled();
    activate(&store, session.document().id);
    let base_snapshot = session.to_recovery_snapshot(None, None);
    store
        .write_snapshot(&base_snapshot, TEST_GENERATION)
        .unwrap();

    let page_id = session.active_page();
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
            TEST_GENERATION,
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
    activate(&store, session.document().id);
    store
        .write_snapshot(&session.to_recovery_snapshot(None, None), TEST_GENERATION)
        .unwrap();

    let page_id = session.active_page();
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
            TEST_GENERATION,
            &[m1.recovery_record, m2.recovery_record],
        )
        .unwrap();

    // Save at revision 1 while revision 2 already landed in journal
    let mut snap_at_r1 = session.to_recovery_snapshot(Some("test.vekta".into()), Some(12345));
    snap_at_r1.document.revision = 1;
    store
        .checkpoint_after_save(TEST_GENERATION, 1, &snap_at_r1)
        .unwrap();

    let pending = store.check_pending_recovery().unwrap().unwrap();
    let retained = parse_recovery_journal(&pending.journal_text).unwrap();
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].resulting_revision, 2);
}

/// M02.9 recovery-queue correctness: an append retry after a lost IPC
/// response must be safe even when a checkpoint has since covered and
/// trimmed the original records. The records are durable (covered by
/// the snapshot), so reconciliation returns the snapshot revision
/// instead of failing — otherwise the frontend's bounded retry would
/// strand ackable records behind a permanent-looking error.
#[test]
fn append_retry_after_checkpoint_trim_reconciles_covered_records() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();

    let mut session = EditorSession::new_untitled();
    activate(&store, session.document().id);
    store
        .write_snapshot(&session.to_recovery_snapshot(None, None), TEST_GENERATION)
        .unwrap();

    let page_id = session.active_page();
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

    // First append lands durably (response then "lost" in the retry scenario).
    let acked_first = store
        .append_records(
            session.document().id,
            TEST_GENERATION,
            &[m1.recovery_record.clone(), m2.recovery_record.clone()],
        )
        .unwrap();
    assert_eq!(acked_first, 2);

    // A checkpoint now covers both revisions and trims the journal.
    let snap_at_r2 = session.to_recovery_snapshot(None, None);
    assert_eq!(snap_at_r2.document.revision, 2);
    store
        .checkpoint_after_save(TEST_GENERATION, 2, &snap_at_r2)
        .unwrap();
    let pending = store.check_pending_recovery().unwrap().unwrap();
    assert_eq!(
        parse_recovery_journal(&pending.journal_text).unwrap().len(),
        0
    );

    // Retry of the same (now covered) records reconciles to the snapshot
    // revision instead of erroring, and writes no duplicates.
    let acked_retry = store
        .append_records(
            session.document().id,
            TEST_GENERATION,
            &[m1.recovery_record, m2.recovery_record],
        )
        .unwrap();
    assert_eq!(acked_retry, 2);
    let pending = store.check_pending_recovery().unwrap().unwrap();
    assert_eq!(
        parse_recovery_journal(&pending.journal_text).unwrap().len(),
        0
    );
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
    activate(&store, session.document().id);
    store
        .write_snapshot(&session.to_recovery_snapshot(None, None), TEST_GENERATION)
        .unwrap();

    let page_id = session.active_page();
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
            TEST_GENERATION,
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
        .append_records(
            session.document().id,
            TEST_GENERATION,
            &[m2.recovery_record],
        )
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
    activate(&store, healthy.document().id);
    store
        .write_snapshot(&healthy.to_recovery_snapshot(None, None), TEST_GENERATION)
        .unwrap();
    let page_id = healthy.active_page();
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
        .append_records(
            healthy.document().id,
            TEST_GENERATION,
            &[m1.recovery_record],
        )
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

#[test]
fn invalid_recovery_history_yields_degraded_bundle_and_preserves_original() {
    let dir = TempDir::new().unwrap();
    let rec_root = dir.path().join("recovery");
    let store = RecoveryStore::new(rec_root.clone()).unwrap();

    let mut session = EditorSession::new_untitled();
    activate(&store, session.document().id);
    let page_id = session.active_page();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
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
    let snapshot = session.to_recovery_snapshot(None, None);
    store.write_snapshot(&snapshot, TEST_GENERATION).unwrap();

    let mut invalid_snapshot = serde_json::to_value(snapshot).unwrap();
    invalid_snapshot["undo_stack"][0]["inverse"] = serde_json::json!([]);
    let invalid_bytes = serde_json::to_vec(&invalid_snapshot).unwrap();
    fs::write(
        rec_root
            .join(session.document().id.to_string())
            .join("snapshot.json"),
        &invalid_bytes,
    )
    .unwrap();

    // PR 4C: a scene-valid snapshot with corrupt history surfaces as a
    // degraded (snapshot-only) bundle, never silently as "no recovery",
    // and the original evidence stays byte-identical in place.
    let bundle = store
        .check_pending_recovery()
        .unwrap()
        .expect("degraded bundle expected for invalid history");
    let info = bundle.degraded.expect("degraded info");
    assert_eq!(
        info.reason,
        vekta_core::DegradedRecoveryReason::HistoryInvalid
    );
    assert_eq!(info.original_document_id, session.document().id);
    assert_ne!(bundle.document_id, session.document().id);
    assert_eq!(bundle.snapshot.document.nodes, session.document().nodes);
    assert_eq!(bundle.snapshot.document.pages, session.document().pages);
    assert!(bundle.snapshot.undo_stack.is_empty());

    let original_snapshot = rec_root
        .join(session.document().id.to_string())
        .join("snapshot.json");
    assert_eq!(fs::read(original_snapshot).unwrap(), invalid_bytes);
}

#[test]
fn recovery_activation_generation_fences_reopening_the_same_document_id() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();
    let document = vekta_core::Document::new_default("Reopened");
    let document_id = document.id;
    let session = EditorSession::from_document(document, false);
    let snapshot = session.to_recovery_snapshot(None, None);
    let assets = BTreeMap::from([(
        sha256_hex(&[1, 2, 3]),
        ("image/png".to_string(), vec![1, 2, 3]),
    )]);

    store
        .activate_session(document_id, "activation-one", None, false)
        .unwrap();
    assert!(
        store
            .is_active_generation(document_id, "activation-one")
            .unwrap()
    );
    store.write_snapshot(&snapshot, "activation-one").unwrap();
    assert!(
        store
            .is_active_generation(document_id, "activation-one")
            .unwrap()
    );

    store
        .activate_session(document_id, "activation-two", None, false)
        .unwrap();
    assert!(
        !store
            .is_active_generation(document_id, "activation-one")
            .unwrap()
    );
    assert!(
        store
            .is_active_generation(document_id, "activation-two")
            .unwrap()
    );
    store
        .activate_session(document_id, "activation-three", None, true)
        .unwrap();
    assert!(store.check_pending_recovery().unwrap().is_none());
    store.stage_assets(document_id, &assets).unwrap();
    store
        .activate_session(document_id, "activation-four", None, true)
        .unwrap();
    assert_eq!(store.load_staged_assets(document_id).unwrap(), assets);
}

#[test]
fn torn_multibyte_utf8_tail_preserves_prior_move_and_allows_subsequent_edits() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();

    let mut session = EditorSession::new_untitled();
    activate(&store, session.document().id);
    let page_id = session.active_page();
    let rect_id = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Rect",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 10.0,
                y: 20.0,
                width: 80.0,
                height: 60.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            }],
        ))
        .unwrap();

    // Baseline snapshot with created rectangle
    store
        .write_snapshot(&session.to_recovery_snapshot(None, None), TEST_GENERATION)
        .unwrap();

    // Complete move record written cleanly to journal
    let move_mut = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Move Rect",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 45.0,
                dy: -15.0,
            }],
        ))
        .unwrap();
    let acked = store
        .append_records(
            session.document().id,
            TEST_GENERATION,
            std::slice::from_ref(&move_mut.recovery_record),
        )
        .unwrap();
    assert_eq!(acked, move_mut.recovery_record.resulting_revision);

    // Construct a rename record with a 4-byte emoji and cut midway through the UTF-8 sequence
    let mut crashed_session = session.clone();
    let rename_mut = crashed_session
        .apply_transaction(Transaction::new(
            crashed_session.revision(),
            "Rename Layer",
            vec![EditorCommand::RenameNode {
                node_id: rect_id,
                name: "Layer 🎨".to_string(),
            }],
        ))
        .unwrap();
    let rename_json = serde_json::to_string(&rename_mut.recovery_record).unwrap();
    let emoji_byte_idx = rename_json
        .find('🎨')
        .expect("serialized record contains emoji");
    // Cut 2 bytes into the 4-byte emoji so trailing bytes are invalid UTF-8
    let torn_tail_bytes = &rename_json.as_bytes()[..emoji_byte_idx + 2];

    let jpath = dir
        .path()
        .join("recovery")
        .join(session.document().id.to_string())
        .join("journal.jsonl");
    let mut raw_journal = fs::read(&jpath).unwrap();
    raw_journal.extend_from_slice(torn_tail_bytes);
    fs::write(&jpath, &raw_journal).unwrap();

    // Recovery must succeed despite torn trailing UTF-8, preserving the completed move
    let bundle = store
        .check_pending_recovery()
        .expect("recovery must tolerate torn UTF-8 final line")
        .expect("move record must be recoverable");
    let parsed_records = parse_recovery_journal(&bundle.journal_text).unwrap();
    let mut recovered = EditorSession::from_recovery(bundle.snapshot, &parsed_records).unwrap();
    let Node::Rect(rect) = recovered.document().nodes.get(&rect_id).unwrap() else {
        panic!("expected rectangle");
    };
    assert_eq!((rect.x, rect.y), (55.0, 5.0));
    assert_ne!(rect.name, "Layer 🎨");

    // Subsequent edit after recovery must still sanitize & journal cleanly
    let next_mut = recovered
        .apply_transaction(Transaction::new(
            recovered.revision(),
            "Move After Recovery",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 10.0,
                dy: 20.0,
            }],
        ))
        .unwrap();
    let acked2 = store
        .append_records(
            recovered.document().id,
            TEST_GENERATION,
            &[next_mut.recovery_record],
        )
        .unwrap();
    assert_eq!(acked2, recovered.revision());

    let bundle2 = store.check_pending_recovery().unwrap().unwrap();
    let parsed2 = parse_recovery_journal(&bundle2.journal_text).unwrap();
    let recovered2 = EditorSession::from_recovery(bundle2.snapshot, &parsed2).unwrap();
    let Node::Rect(rect2) = recovered2.document().nodes.get(&rect_id).unwrap() else {
        panic!("expected rectangle");
    };
    assert_eq!((rect2.x, rect2.y), (65.0, 25.0));
}

#[test]
fn open_and_save_preserves_embedded_assets() {
    let dir = TempDir::new().unwrap();
    let src_path = dir.path().join("with-asset.vekta");
    let rec_store = RecoveryStore::new(dir.path().join("recovery")).unwrap();

    let session = EditorSession::new_untitled();
    let asset_bytes = b"\x89PNG\r\n\x1a\nFAKE_EMBEDDED_IMAGE_PAYLOAD".to_vec();
    let digest = sha256_hex(&asset_bytes);
    let mut initial_assets = BTreeMap::new();
    initial_assets.insert(
        digest.clone(),
        ("image/png".to_string(), asset_bytes.clone()),
    );

    let pkg = VektaPackage::from_document(
        session.document().clone(),
        "0.1.0",
        1_700_000_000_000,
        1_700_000_000_000,
        initial_assets,
    );
    let file = File::create(&src_path).unwrap();
    write_vekta_archive(file, &pkg).unwrap();

    let loaded = open_vekta_file(&src_path).unwrap();
    assert_eq!(loaded.assets.len(), 1);
    rec_store
        .stage_assets(loaded.document.id, &loaded.assets)
        .unwrap();
    let staged = rec_store.load_staged_assets(loaded.document.id).unwrap();

    save_vekta_file_with_assets(
        &src_path,
        loaded.document,
        "0.1.0",
        Some(loaded.created_at_unix_ms),
        staged,
    )
    .unwrap();

    let reopened_pkg = read_vekta_archive(File::open(&src_path).unwrap()).unwrap();
    assert_eq!(reopened_pkg.assets.get(&digest), Some(&asset_bytes));
    assert_eq!(
        reopened_pkg
            .manifest
            .assets
            .get(&digest)
            .map(|a| a.mime_type.as_str()),
        Some("image/png")
    );
}

#[test]
fn staged_assets_missing_index_errors_instead_of_returning_empty() {
    let dir = TempDir::new().unwrap();
    let rec_root = dir.path().join("recovery");
    let store = RecoveryStore::new(rec_root.clone()).unwrap();
    let doc_id = vekta_core::DocumentId::new();
    let assets_dir = rec_root.join(doc_id.to_string()).join("assets");
    fs::create_dir_all(&assets_dir).unwrap();
    let err = store
        .load_staged_assets(doc_id)
        .expect_err("existing assets dir without index.json must error");
    assert!(matches!(err, StorageError::Io(_)));
}

#[test]
fn newline_terminated_invalid_utf8_record_errors() {
    let bytes = b"{\"bad\":\xff}\n";
    let err = vekta_core::parse_recovery_journal_bytes_checked(bytes)
        .expect_err("newline-terminated invalid UTF-8 record must error");
    assert!(matches!(err, CoreError::RecoveryError(_)));
}

#[test]
fn v1_file_open_leaves_source_untouched_and_save_upgrades_to_v2_preserving_assets() {
    let dir = TempDir::new().unwrap();
    let src_v1_path = dir.path().join("legacy-m01.vekta");
    let upgraded_path = dir.path().join("upgraded-m02.vekta");

    let doc_id = vekta_core::DocumentId::new();
    let page_id = NodeId::new();
    let rect_id = NodeId::new();
    let png_payload = b"\x89PNG\r\n\x1a\nLEGACY_ASSET".to_vec();
    let digest = sha256_hex(&png_payload);

    let manifest = serde_json::json!({
        "format_version": 1,
        "app_version": "0.1.0-alpha.3",
        "document_id": doc_id,
        "title": "legacy-m01",
        "saved_revision": 1,
        "created_at_unix_ms": 1_700_000_000_000u64,
        "updated_at_unix_ms": 1_700_000_000_500u64,
        "assets": {
            digest.clone(): {
                "sha256": digest.clone(),
                "mime_type": "image/png",
                "byte_len": png_payload.len() as u64
            }
        }
    });
    let scene = serde_json::json!({
        "schema_version": 1,
        "id": doc_id,
        "title": "legacy-m01",
        "revision": 1,
        "active_page": page_id,
        "pages": [page_id],
        "nodes": {
            page_id.to_string(): {
                "kind": "page",
                "id": page_id,
                "name": "Page 1",
                "width": 1440.0,
                "height": 900.0,
                "background": { "r": 255, "g": 255, "b": 255, "a": 255 },
                "children": [rect_id]
            },
            rect_id.to_string(): {
                "kind": "rect",
                "id": rect_id,
                "name": "Rectangle 1",
                "x": 100.0,
                "y": 100.0,
                "width": 200.0,
                "height": 120.0,
                "fill": { "r": 16, "g": 185, "b": 129, "a": 255 }
            }
        }
    });

    let mut raw_assets = BTreeMap::new();
    raw_assets.insert(digest.clone(), png_payload.clone());
    vekta_core::write_vekta_archive_json(
        File::create(&src_v1_path).unwrap(),
        &manifest,
        &scene,
        &raw_assets,
    )
    .unwrap();
    let orig_sha = sha256_hex(&fs::read(&src_v1_path).unwrap());

    let loaded = open_vekta_file(&src_v1_path).unwrap();
    // Opening a v1 file must leave the source file completely untouched on disk
    assert_eq!(sha256_hex(&fs::read(&src_v1_path).unwrap()), orig_sha);
    assert_eq!(loaded.assets.get(&digest).map(|v| &v.1), Some(&png_payload));

    save_vekta_file_with_assets(
        &upgraded_path,
        loaded.document,
        "0.2.0-alpha.1",
        Some(loaded.created_at_unix_ms),
        loaded.assets,
    )
    .unwrap();

    let reopened = read_vekta_archive(File::open(&upgraded_path).unwrap()).unwrap();
    assert_eq!(reopened.manifest.format_version, 2);
    assert_eq!(
        reopened.document.schema_version,
        vekta_core::CURRENT_DOCUMENT_SCHEMA_VERSION
    );
    assert_eq!(reopened.assets.get(&digest), Some(&png_payload));
    // Source v1 file STILL untouched on disk
    assert_eq!(sha256_hex(&fs::read(&src_v1_path).unwrap()), orig_sha);
}

#[test]
fn delayed_r25_compaction_after_r26_file_save_never_overwrites_or_loses_clean_save() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();
    let file_path = dir.path().join("race-doc.vekta");
    let file_path_str = file_path.to_string_lossy().into_owned();

    let mut session = EditorSession::new_untitled();
    activate(&store, session.document().id);
    let base_snapshot = session.to_recovery_snapshot(Some(file_path_str.clone()), Some(1_000));
    store
        .write_snapshot(&base_snapshot, TEST_GENERATION)
        .unwrap();

    let page_id = session.active_page();
    let rect_id = NodeId::new();
    let m1 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Rect",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 10.0,
                y: 20.0,
                width: 80.0,
                height: 60.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            }],
        ))
        .unwrap();
    store
        .append_records(
            session.document().id,
            TEST_GENERATION,
            &[m1.recovery_record],
        )
        .unwrap();

    for step in 2..=25 {
        let m = session
            .apply_transaction(Transaction::new(
                session.revision(),
                format!("Move {step}"),
                vec![EditorCommand::MoveNodes {
                    node_ids: vec![rect_id],
                    dx: 1.0,
                    dy: 0.0,
                }],
            ))
            .unwrap();
        store
            .append_records(session.document().id, TEST_GENERATION, &[m.recovery_record])
            .unwrap();
    }
    assert_eq!(session.revision(), 25);

    // Capture a delayed compaction snapshot prepared at revision 25 before tx 26 & save complete.
    let delayed_snap_25 = session.to_recovery_snapshot(Some(file_path_str.clone()), Some(1_000));

    // Commit revision 26 and perform a durable .vekta file save + save checkpoint at r26.
    let m26 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Move 26",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 5.0,
                dy: 0.0,
            }],
        ))
        .unwrap();
    store
        .append_records(
            session.document().id,
            TEST_GENERATION,
            &[m26.recovery_record],
        )
        .unwrap();

    let saved = save_vekta_file_with_assets(
        &file_path,
        session.document().clone(),
        "0.2.0-alpha.1",
        Some(1_000),
        BTreeMap::new(),
    )
    .unwrap();
    session.mark_saved_at_revision(saved.saved_revision, Some(saved.title.clone()));
    let snap_26 =
        session.to_recovery_snapshot(Some(saved.path.clone()), Some(saved.created_at_unix_ms));
    assert_eq!(snap_26.saved_undo_depth, Some(26));
    assert!(
        store
            .checkpoint_after_save(TEST_GENERATION, 26, &snap_26)
            .unwrap()
    );

    // Now execute the stale delayed compaction at r25 -> MUST no-op inside the lock.
    let cloned_store = store.clone();
    assert!(
        !cloned_store
            .compact_recovery(TEST_GENERATION, 25, &delayed_snap_25)
            .unwrap()
    );

    // Clean save point at r26 means startup sees no pending crash recovery and snapshot.json stays at r26.
    assert!(
        store.check_pending_recovery().unwrap().is_none(),
        "clean save point at r26 must not be turned dirty by delayed r25 compaction"
    );
    let snap_bytes = fs::read(
        dir.path()
            .join("recovery")
            .join(session.document().id.to_string())
            .join("snapshot.json"),
    )
    .unwrap();
    let on_disk_snap: vekta_core::RecoverySnapshot = serde_json::from_slice(&snap_bytes).unwrap();
    assert_eq!(on_disk_snap.document.revision, 26);
    assert_eq!(on_disk_snap.saved_undo_depth, Some(26));

    // Also verify if an edit r27 arrives and stale r25 compaction fires again, r26 clean point + r27 survive.
    let m27 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Move 27",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 3.0,
                dy: 0.0,
            }],
        ))
        .unwrap();
    store
        .append_records(
            session.document().id,
            TEST_GENERATION,
            &[m27.recovery_record],
        )
        .unwrap();
    assert!(
        !cloned_store
            .compact_recovery(TEST_GENERATION, 25, &delayed_snap_25)
            .unwrap()
    );

    let bundle = store.check_pending_recovery().unwrap().unwrap();
    assert_eq!(bundle.snapshot.document.revision, 26);
    assert_eq!(bundle.snapshot.saved_undo_depth, Some(26));
    let journal = parse_recovery_journal(&bundle.journal_text).unwrap();
    let mut restored = EditorSession::from_recovery(bundle.snapshot, &journal).unwrap();
    assert_eq!(restored.revision(), 27);
    assert!(restored.is_dirty());
    restored.undo().unwrap();
    assert!(
        !restored.is_dirty(),
        "clean save point at r26 must remain intact"
    );
}

#[test]
fn compaction_at_25_tx_persists_snapshot_trims_journal_and_preserves_metadata_and_assets() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();
    let file_path = dir.path().join("compaction-meta.vekta");
    let file_path_str = file_path.to_string_lossy().into_owned();

    let mut session = EditorSession::new_untitled();
    activate(&store, session.document().id);
    let doc_id = session.document().id;
    let page_id = session.active_page();
    let rect_id = NodeId::new();

    // Commit r1 and save so saved_undo_depth = 1, file_path = Some(...), created_at = 5_000.
    let m1 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Rect",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 20.0,
                y: 20.0,
                width: 100.0,
                height: 80.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            }],
        ))
        .unwrap();
    let mut assets = BTreeMap::new();
    let asset_bytes = b"STAGED_IMAGE_BYTES".to_vec();
    let asset_sha = sha256_hex(&asset_bytes);
    assets.insert(
        asset_sha.clone(),
        ("image/png".to_string(), asset_bytes.clone()),
    );
    store.stage_assets(doc_id, &assets).unwrap();

    save_vekta_file_with_assets(
        &file_path,
        session.document().clone(),
        "0.2.0-alpha.1",
        Some(5_000),
        assets.clone(),
    )
    .unwrap();
    session.mark_saved_at_revision(1, Some("compaction-meta".into()));
    let snap_1 = session.to_recovery_snapshot(Some(file_path_str.clone()), Some(5_000));
    store
        .checkpoint_after_save(TEST_GENERATION, 1, &snap_1)
        .unwrap();
    let _ = m1;

    // Perform 25 more committed transactions (r2..=r26)
    for step in 2..=26 {
        let m = session
            .apply_transaction(Transaction::new(
                session.revision(),
                format!("Step {step}"),
                vec![EditorCommand::MoveNodes {
                    node_ids: vec![rect_id],
                    dx: 2.0,
                    dy: 1.0,
                }],
            ))
            .unwrap();
        store
            .append_records(doc_id, TEST_GENERATION, &[m.recovery_record])
            .unwrap();
    }
    assert_eq!(session.revision(), 26);
    assert!(session.is_dirty());

    let snap_26 = session.to_recovery_snapshot(Some(file_path_str.clone()), Some(5_000));
    assert!(
        store
            .compact_recovery(TEST_GENERATION, 26, &snap_26)
            .unwrap()
    );

    let bundle = store.check_pending_recovery().unwrap().unwrap();
    assert!(
        bundle.journal_text.is_empty(),
        "journal entries <= 26 must be trimmed"
    );
    assert_eq!(bundle.snapshot.document.revision, 26);
    assert_eq!(
        bundle.snapshot.file_path.as_deref(),
        Some(file_path_str.as_str())
    );
    assert_eq!(bundle.snapshot.created_at_unix_ms, Some(5_000));
    assert_eq!(bundle.snapshot.saved_undo_depth, Some(1));

    let restored = EditorSession::from_recovery(bundle.snapshot, &[]).unwrap();
    assert!(
        restored.is_dirty(),
        "compaction must never clear dirty flag"
    );
    assert_eq!(
        restored.to_recovery_snapshot(None, None).undo_stack.len(),
        26
    );

    let loaded_assets = store.load_staged_assets(doc_id).unwrap();
    assert_eq!(
        loaded_assets.get(&asset_sha).map(|v| &v.1),
        Some(&asset_bytes)
    );
}

#[test]
fn discard_drops_unsaved_edits_since_last_vekta_write_while_forced_exit_restores_latest() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();
    let doc_path = dir.path().join("autosave-discard.vekta");
    let doc_path_str = doc_path.to_string_lossy().into_owned();

    // Case A (Autosave OFF): Save r1 -> edit r2 -> forced exit restores r2; Discard drops r2 back to r1.
    let mut session = EditorSession::new_untitled();
    activate(&store, session.document().id);
    let page_id = session.active_page();
    let rect_id = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 10.0,
                y: 10.0,
                width: 50.0,
                height: 50.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            }],
        ))
        .unwrap();
    let saved_r1 = save_vekta_file(
        &doc_path,
        session.document().clone(),
        "0.2.0-alpha.1",
        Some(100),
    )
    .unwrap();
    session.mark_saved_at_revision(saved_r1.saved_revision, Some(saved_r1.title.clone()));
    store
        .checkpoint_after_save(
            TEST_GENERATION,
            saved_r1.saved_revision,
            &session.to_recovery_snapshot(Some(doc_path_str.clone()), Some(100)),
        )
        .unwrap();

    let m2 = session
        .apply_transaction(Transaction::new(
            session.revision(),
            "MoveUnsaved",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 40.0,
                dy: 0.0,
            }],
        ))
        .unwrap();
    store
        .append_records(
            session.document().id,
            TEST_GENERATION,
            &[m2.recovery_record],
        )
        .unwrap();

    // Forced exit restores r2 (x = 50.0)
    let forced_bundle = store.check_pending_recovery().unwrap().unwrap();
    let forced_records = parse_recovery_journal(&forced_bundle.journal_text).unwrap();
    let forced_session =
        EditorSession::from_recovery(forced_bundle.snapshot, &forced_records).unwrap();
    match forced_session.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => assert_eq!(r.x, 50.0),
        other => panic!("expected rect, got {other:?}"),
    }

    // Normal close with Discard retires recovery -> reopening .vekta drops r2 back to r1 (x = 10.0)
    store
        .retire_document(session.document().id, TEST_GENERATION)
        .unwrap();
    assert!(store.check_pending_recovery().unwrap().is_none());
    let loaded_after_discard = open_vekta_file(&doc_path).unwrap();
    match loaded_after_discard.document.nodes.get(&rect_id) {
        Some(Node::Rect(r)) => assert_eq!(r.x, 10.0),
        other => panic!("expected rect, got {other:?}"),
    }

    // Case B (5s File Autosave ON): autosave writes r2 durably, then edit r3 arrives;
    // forced exit restores r3 while Discard drops only r3 back to durable r2.
    let mut autosaved_session = EditorSession::from_document(loaded_after_discard.document, true);
    // Reopening the same document ID is a fresh editor activation: it gets a new
    // generation and resets recovery state, so the retired generation stays fenced out.
    const REOPENED_GENERATION: &str = "test-generation-reopened";
    store
        .activate_session(
            autosaved_session.document().id,
            REOPENED_GENERATION,
            Some(doc_path_str.clone()),
            true,
        )
        .unwrap();
    autosaved_session
        .apply_transaction(Transaction::new(
            autosaved_session.revision(),
            "MoveAutosaved",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 90.0,
                dy: 0.0,
            }],
        ))
        .unwrap();
    let saved_r2 = save_vekta_file(
        &doc_path,
        autosaved_session.document().clone(),
        "0.2.0-alpha.1",
        Some(loaded_after_discard.created_at_unix_ms),
    )
    .unwrap();
    autosaved_session.mark_saved_at_revision(saved_r2.saved_revision, Some(saved_r2.title.clone()));
    store
        .checkpoint_after_save(
            REOPENED_GENERATION,
            saved_r2.saved_revision,
            &autosaved_session
                .to_recovery_snapshot(Some(doc_path_str), Some(saved_r2.created_at_unix_ms)),
        )
        .unwrap();

    let m3 = autosaved_session
        .apply_transaction(Transaction::new(
            autosaved_session.revision(),
            "PostAutosaveEdit",
            vec![EditorCommand::MoveNodes {
                node_ids: vec![rect_id],
                dx: 15.0,
                dy: 0.0,
            }],
        ))
        .unwrap();
    store
        .append_records(
            autosaved_session.document().id,
            REOPENED_GENERATION,
            &[m3.recovery_record],
        )
        .unwrap();

    // Forced exit restores r3 (10 + 90 + 15 = 115)
    let forced_b2 = store.check_pending_recovery().unwrap().unwrap();
    let forced_rec2 = parse_recovery_journal(&forced_b2.journal_text).unwrap();
    let restored_b2 = EditorSession::from_recovery(forced_b2.snapshot, &forced_rec2).unwrap();
    match restored_b2.document().nodes.get(&rect_id) {
        Some(Node::Rect(r)) => assert_eq!(r.x, 115.0),
        other => panic!("expected rect, got {other:?}"),
    }

    // Discard drops r3 back to autosaved r2 (x = 100.0)
    store
        .retire_document(autosaved_session.document().id, REOPENED_GENERATION)
        .unwrap();
    let reopened_b2 = open_vekta_file(&doc_path).unwrap();
    match reopened_b2.document.nodes.get(&rect_id) {
        Some(Node::Rect(r)) => assert_eq!(r.x, 100.0),
        other => panic!("expected rect, got {other:?}"),
    }
}

#[test]
fn over_budget_recovery_yields_degraded_bundle_and_preserves_evidence() {
    // Plant a snapshot whose history reservation exceeds the default
    // recovery work budget (2000-node doc, 3000 cloned rename entries).
    // Files are planted directly because write_snapshot validates on
    // write; this simulates recovery data already on disk.
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();

    let mut doc = vekta_core::Document::new_default("planted-over-budget");
    let page_id = doc.pages[0];
    for _ in 0..1_999 {
        let id = NodeId::new();
        doc.nodes.insert(
            id,
            Node::Rect(vekta_core::RectNode {
                id,
                name: "r".to_string(),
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
            }),
        );
        if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
            page.children.push(id);
        }
    }
    doc.revision = 3_000;

    let mut temp = EditorSession::new_untitled();
    let temp_page = temp.active_page();
    let temp_rect = NodeId::new();
    temp.apply_transaction(Transaction::new(
        temp.revision(),
        "create",
        vec![EditorCommand::CreateRectangle {
            id: temp_rect,
            page_id: temp_page,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            fill: RgbaColor::DEFAULT_RECT_FILL,
        }],
    ))
    .unwrap();
    let mut rename = Transaction::new(
        temp.revision(),
        "rename",
        vec![EditorCommand::RenameNode {
            node_id: temp_rect,
            name: "after".to_string(),
        }],
    );
    rename.transaction_id = vekta_core::TransactionId::new();
    temp.apply_transaction(rename).unwrap();
    let entry = temp
        .to_recovery_snapshot(None, None)
        .undo_stack
        .into_iter()
        .last()
        .unwrap();

    let mut snapshot = temp.to_recovery_snapshot(None, None);
    snapshot.document_id = doc.id;
    snapshot.document = doc;
    snapshot.undo_stack = (0..3_000)
        .map(|_| {
            let mut e = entry.clone();
            e.forward.transaction_id = vekta_core::TransactionId::new();
            e
        })
        .collect();
    snapshot.redo_stack = Vec::new();
    snapshot.saved_undo_depth = None;
    snapshot.active_page = Some(page_id);

    store
        .activate_session(snapshot.document_id, "planted-gen", None, false)
        .unwrap();
    let doc_dir = root.join(snapshot.document_id.to_string());
    fs::create_dir_all(&doc_dir).unwrap();
    let planted_snapshot = serde_json::to_vec(&snapshot).unwrap();
    let planted_journal: Vec<u8> = Vec::new();
    fs::write(doc_dir.join("snapshot.json"), &planted_snapshot).unwrap();
    fs::write(doc_dir.join("journal.jsonl"), &planted_journal).unwrap();

    // PR 4C: over-budget history now surfaces as a degraded
    // (snapshot-only) bundle instead of a hard error, and the original
    // evidence stays byte-identical in place (not quarantined away).
    let bundle = store
        .check_pending_recovery()
        .unwrap()
        .expect("degraded bundle expected");
    let info = bundle.degraded.expect("degraded info");
    assert_eq!(
        info.reason,
        vekta_core::DegradedRecoveryReason::BudgetExhausted
    );
    assert_eq!(info.original_snapshot_sha256, sha256_hex(&planted_snapshot));
    assert_eq!(
        fs::read(doc_dir.join("snapshot.json")).unwrap(),
        planted_snapshot
    );
    assert_eq!(
        fs::read(doc_dir.join("journal.jsonl")).unwrap(),
        planted_journal
    );
}

// ---------------------------------------------------------- S14 asset crash consistency

fn s14_assets() -> BTreeMap<String, (String, Vec<u8>)> {
    BTreeMap::from([
        (
            sha256_hex(&[1, 2, 3]),
            ("image/png".to_string(), vec![1, 2, 3]),
        ),
        (
            sha256_hex(&[9, 9, 9, 9]),
            ("image/png".to_string(), vec![9, 9, 9, 9]),
        ),
    ])
}

fn s14_store() -> (
    TempDir,
    RecoveryStore,
    std::path::PathBuf,
    vekta_core::DocumentId,
) {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();
    let doc_id = vekta_core::DocumentId::new();
    store
        .activate_session(doc_id, "s14-gen", None, false)
        .unwrap();
    (dir, store, root, doc_id)
}

fn s14_write_generation(dir: &std::path::Path, assets: &BTreeMap<String, (String, Vec<u8>)>) {
    fs::create_dir_all(dir).unwrap();
    let mut index = BTreeMap::new();
    for (digest, (mime, bytes)) in assets {
        fs::write(dir.join(digest), bytes).unwrap();
        index.insert(
            digest.clone(),
            vekta_core::AssetManifestEntry {
                sha256: digest.clone(),
                mime_type: mime.clone(),
                byte_len: bytes.len() as u64,
            },
        );
    }
    fs::write(dir.join("index.json"), serde_json::to_vec(&index).unwrap()).unwrap();
}

fn s14_read_index(dir: &std::path::Path) -> BTreeMap<String, vekta_core::AssetManifestEntry> {
    serde_json::from_slice(&fs::read(dir.join("index.json")).unwrap()).unwrap()
}

fn s14_write_index(
    dir: &std::path::Path,
    index: &BTreeMap<String, vekta_core::AssetManifestEntry>,
) {
    fs::write(dir.join("index.json"), serde_json::to_vec(index).unwrap()).unwrap();
}

#[test]
fn s14_missing_current_valid_backup_recovers_previous_assets() {
    // Primary crash window: current renamed aside, crash before the
    // staging rename lands. Previously this silently loaded empty.
    let (_dir, store, root, doc_id) = s14_store();
    let assets = s14_assets();
    store.stage_assets(doc_id, &assets).unwrap();
    let doc_dir = root.join(doc_id.to_string());
    fs::rename(doc_dir.join("assets"), doc_dir.join("assets.backup-123")).unwrap();

    let loaded = store.load_staged_assets(doc_id).unwrap();
    assert_eq!(loaded, assets);
}

#[test]
fn s14_invalid_current_valid_backup_recovers_previous_assets() {
    let (_dir, store, root, doc_id) = s14_store();
    let assets = s14_assets();
    store.stage_assets(doc_id, &assets).unwrap();
    let doc_dir = root.join(doc_id.to_string());
    fs::rename(doc_dir.join("assets"), doc_dir.join("assets.backup-123")).unwrap();
    fs::create_dir_all(doc_dir.join("assets")).unwrap();
    fs::write(doc_dir.join("assets/junk.txt"), b"junk").unwrap();

    let loaded = store.load_staged_assets(doc_id).unwrap();
    assert_eq!(loaded, assets);
}

#[test]
fn s14_corrupt_backup_valid_staging_is_adopted() {
    let (_dir, store, root, doc_id) = s14_store();
    let old_assets = s14_assets();
    store.stage_assets(doc_id, &old_assets).unwrap();
    let doc_dir = root.join(doc_id.to_string());

    let new_assets: BTreeMap<String, (String, Vec<u8>)> = BTreeMap::from([(
        sha256_hex(b"new-payload"),
        ("image/png".to_string(), b"new-payload".to_vec()),
    )]);
    let staging = doc_dir.join("assets.staging-999");
    s14_write_generation(&staging, &new_assets);

    // Crash sequence: current moved aside (now the backup), then the
    // backup is damaged; the completed staging set is the only valid one.
    fs::rename(doc_dir.join("assets"), doc_dir.join("assets.backup-999")).unwrap();
    let victim = old_assets.keys().next().unwrap().clone();
    fs::remove_file(doc_dir.join("assets.backup-999").join(victim)).unwrap();

    let loaded = store.load_staged_assets(doc_id).unwrap();
    assert_eq!(loaded, new_assets);
    assert!(
        doc_dir.join("assets/index.json").exists(),
        "adopted staging must be activated as current"
    );
}

#[test]
fn s14_corrupt_backup_and_missing_current_is_explicit_error_not_empty() {
    let (_dir, store, root, doc_id) = s14_store();
    let assets = s14_assets();
    store.stage_assets(doc_id, &assets).unwrap();
    let doc_dir = root.join(doc_id.to_string());
    fs::rename(doc_dir.join("assets"), doc_dir.join("assets.backup-123")).unwrap();
    let victim = assets.keys().next().unwrap().clone();
    fs::remove_file(doc_dir.join("assets.backup-123").join(victim)).unwrap();

    let loaded = store.load_staged_assets(doc_id);
    assert!(
        loaded.is_err(),
        "expected explicit failure when expected assets are unrecoverable, got {loaded:?}"
    );
}

#[test]
fn s14_traversal_and_noncanonical_digests_rejected_before_payload_read() {
    let (_dir, store, root, doc_id) = s14_store();
    let assets = s14_assets();
    store.stage_assets(doc_id, &assets).unwrap();
    let assets_dir = root.join(doc_id.to_string()).join("assets");

    // Traversal key with the outside file ABSENT: a payload read would
    // fail with Io NotFound instead; the digest error proves rejection
    // happened before any filesystem access for the payload.
    let mut index = s14_read_index(&assets_dir);
    index.insert(
        "../../outside.bin".to_string(),
        vekta_core::AssetManifestEntry {
            sha256: "../../outside.bin".to_string(),
            mime_type: "application/octet-stream".to_string(),
            byte_len: 15,
        },
    );
    s14_write_index(&assets_dir, &index);
    let err = store.load_staged_assets(doc_id).unwrap_err();
    assert!(
        matches!(&err, StorageError::Core(CoreError::RecoveryError(m)) if m.contains("invalid recovery asset digest")),
        "expected digest-key rejection, got {err:?}"
    );

    // Uppercase (non-canonical) digest is likewise rejected up front.
    let mut index = s14_read_index(&assets_dir);
    index.remove("../../outside.bin");
    let upper = index.keys().next().unwrap().clone().to_uppercase();
    let entry = index.values().next().unwrap().clone();
    index.clear();
    index.insert(
        upper.clone(),
        vekta_core::AssetManifestEntry {
            sha256: upper,
            ..entry
        },
    );
    s14_write_index(&assets_dir, &index);
    let err = store.load_staged_assets(doc_id).unwrap_err();
    assert!(
        matches!(&err, StorageError::Core(CoreError::RecoveryError(m)) if m.contains("invalid recovery asset digest")),
        "expected non-canonical digest rejection, got {err:?}"
    );
}

#[test]
fn s14_oversized_index_and_aggregate_rejected_before_payload_read() {
    let (_dir, store, root, doc_id) = s14_store();
    let assets = s14_assets();
    store.stage_assets(doc_id, &assets).unwrap();
    let assets_dir = root.join(doc_id.to_string()).join("assets");

    // Oversized index (>16 MiB): bounded read rejects before parsing.
    let mut huge = fs::read_to_string(assets_dir.join("index.json")).unwrap();
    huge.push_str(&" ".repeat(16 * 1024 * 1024));
    fs::write(assets_dir.join("index.json"), &huge).unwrap();
    let err = store.load_staged_assets(doc_id).unwrap_err();
    assert!(
        matches!(&err, StorageError::Core(CoreError::RecoveryError(m)) if m.contains("recovery asset index")),
        "expected index size rejection, got {err:?}"
    );

    // Aggregate over budget with payloads absent: rejection must come
    // from the aggregate check, not a payload-read failure.
    let (d1, d2) = (sha256_hex(b"a"), sha256_hex(b"b"));
    let index: BTreeMap<String, vekta_core::AssetManifestEntry> = BTreeMap::from([
        (
            d1.clone(),
            vekta_core::AssetManifestEntry {
                sha256: d1,
                mime_type: "application/octet-stream".to_string(),
                byte_len: 100_000_000,
            },
        ),
        (
            d2.clone(),
            vekta_core::AssetManifestEntry {
                sha256: d2,
                mime_type: "application/octet-stream".to_string(),
                byte_len: 100_000_000,
            },
        ),
    ]);
    s14_write_index(&assets_dir, &index);
    let err = store.load_staged_assets(doc_id).unwrap_err();
    assert!(
        matches!(&err, StorageError::Core(CoreError::RecoveryError(m)) if m.contains("aggregate")),
        "expected aggregate rejection before payload reads, got {err:?}"
    );
}

#[test]
fn s14_missing_required_asset_and_incomplete_staging() {
    let (_dir, store, root, doc_id) = s14_store();
    let assets = s14_assets();
    store.stage_assets(doc_id, &assets).unwrap();
    let doc_dir = root.join(doc_id.to_string());

    // Incomplete staging (payloads only, no index) never shadows a
    // valid current directory.
    let staging = doc_dir.join("assets.staging-555");
    s14_write_generation(&staging, &assets);
    fs::remove_file(staging.join("index.json")).unwrap();
    assert_eq!(store.load_staged_assets(doc_id).unwrap(), assets);

    // Missing required payload in the current set: explicit error.
    let victim = assets.keys().next().unwrap().clone();
    fs::remove_file(doc_dir.join("assets").join(&victim)).unwrap();
    assert!(store.load_staged_assets(doc_id).is_err());
}

#[test]
fn s14_symlink_asset_entry_rejected() {
    let (_dir, store, root, doc_id) = s14_store();
    let assets = s14_assets();
    store.stage_assets(doc_id, &assets).unwrap();
    let assets_dir = root.join(doc_id.to_string()).join("assets");
    let victim_digest = assets.keys().next().unwrap().clone();
    let victim_bytes = assets[&victim_digest].1.clone();
    let outside = root.join(doc_id.to_string()).join("outside-payload.bin");
    fs::write(&outside, &victim_bytes).unwrap();
    fs::remove_file(assets_dir.join(&victim_digest)).unwrap();

    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&outside, assets_dir.join(&victim_digest));
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&outside, assets_dir.join(&victim_digest));
    #[cfg(not(any(unix, windows)))]
    let linked = Ok::<(), std::io::Error>(());
    if linked.is_err() {
        // Symlink creation unavailable in this environment; recorded as
        // NOT RUN rather than passing vacuously on the assertion below.
        eprintln!("s14 symlink creation unavailable; symlink rejection NOT RUN");
        return;
    }

    let err = store.load_staged_assets(doc_id).unwrap_err();
    assert!(
        matches!(&err, StorageError::Core(CoreError::RecoveryError(m)) if m.contains("not a regular file")),
        "expected symlink rejection, got {err:?}"
    );
}

#[test]
fn s14_retired_document_assets_load_legitimately_empty() {
    let (_dir, store, _root, doc_id) = s14_store();
    store.stage_assets(doc_id, &s14_assets()).unwrap();
    store.retire_document(doc_id, "s14-gen").unwrap();
    let loaded = store.load_staged_assets(doc_id).unwrap();
    assert!(
        loaded.is_empty(),
        "retired generations have no expected assets"
    );
}

/// M02.9 P6 (Finding 9): after a document switch completes, retiring the
/// previous document must succeed even though the singleton active
/// metadata now names the successor, must leave the successor's active
/// recovery intact, and must still fence a stale generation against the
/// document that is still active.
#[test]
fn retire_after_switch_preserves_successor_and_fences_stale_generation() {
    let dir = TempDir::new().unwrap();
    let store = RecoveryStore::new(dir.path().join("recovery")).unwrap();

    let session_a = EditorSession::new_untitled();
    let doc_a = session_a.document().id;
    store.activate_session(doc_a, "gen-a", None, false).unwrap();
    store
        .write_snapshot(&session_a.to_recovery_snapshot(None, None), "gen-a")
        .unwrap();

    let session_b = EditorSession::new_untitled();
    let doc_b = session_b.document().id;
    assert_ne!(doc_a, doc_b);
    store.activate_session(doc_b, "gen-b", None, false).unwrap();
    store
        .write_snapshot(&session_b.to_recovery_snapshot(None, None), "gen-b")
        .unwrap();

    // Empty generation is rejected before anything is deleted.
    assert!(store.retire_document_after_switch(doc_a, "").is_err());

    // Switch completed (B active): retire A with its captured generation.
    store.retire_document_after_switch(doc_a, "gen-a").unwrap();

    // Successor recovery and active metadata are untouched.
    let pending_b = store.check_pending_recovery().unwrap().unwrap();
    assert_eq!(pending_b.document_id, doc_b);

    // Stale generation against the still-active document stays fenced.
    assert!(store.retire_document_after_switch(doc_b, "gen-a").is_err());
    let pending_b = store.check_pending_recovery().unwrap().unwrap();
    assert_eq!(pending_b.document_id, doc_b);

    // Correct generation retires the active document; nothing remains.
    store.retire_document_after_switch(doc_b, "gen-b").unwrap();
    assert!(store.check_pending_recovery().unwrap().is_none());
}

/// P6 authorization binding: after-switch retirement must be bound to the
/// generation recorded for that document at its own activation — a wrong
/// or superseded generation (including across A→B→A reactivations, which
/// rewrite the marker) fails closed and preserves evidence, and a missing
/// marker cannot be bypassed with the correct generation string.
#[test]
fn retire_after_switch_binds_recorded_generation_across_reactivation() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();

    let activate_with_snapshot = |session: &EditorSession, generation: &str| {
        store
            .activate_session(session.document().id, generation, None, false)
            .unwrap();
        store
            .write_snapshot(&session.to_recovery_snapshot(None, None), generation)
            .unwrap();
    };

    let session_a = EditorSession::new_untitled();
    let doc_a = session_a.document().id;
    let session_b = EditorSession::new_untitled();
    let doc_b = session_b.document().id;

    activate_with_snapshot(&session_a, "gen-a1");
    activate_with_snapshot(&session_b, "gen-b");

    // Wrong generation after switch: fails closed, A evidence preserved
    // (proven by retiring B normally and discovering A again).
    assert!(
        store
            .retire_document_after_switch(doc_a, "gen-WRONG")
            .is_err()
    );
    store.retire_document(doc_b, "gen-b").unwrap();
    let pending_a = store.check_pending_recovery().unwrap().unwrap();
    assert_eq!(pending_a.document_id, doc_a);

    // Reopen A (new generation rewrites the marker), then switch to B again.
    activate_with_snapshot(&session_a, "gen-a2");
    activate_with_snapshot(&session_b, "gen-b2");

    // Superseded gen-a1 can no longer retire A after the switch…
    assert!(store.retire_document_after_switch(doc_a, "gen-a1").is_err());
    // …but the recorded gen-a2 can, leaving B's active recovery intact.
    store.retire_document_after_switch(doc_a, "gen-a2").unwrap();
    let pending_b = store.check_pending_recovery().unwrap().unwrap();
    assert_eq!(pending_b.document_id, doc_b);

    // Missing marker fails closed even with the correct generation:
    // remove B's marker, switch away to A, then attempt B retirement.
    fs::remove_file(root.join(doc_b.to_string()).join("session-generation")).unwrap();
    activate_with_snapshot(&session_a, "gen-a3");
    assert!(store.retire_document_after_switch(doc_b, "gen-b2").is_err());
    // B evidence preserved (discoverable once A is retired normally).
    store.retire_document(doc_a, "gen-a3").unwrap();
    let pending_b = store.check_pending_recovery().unwrap().unwrap();
    assert_eq!(pending_b.document_id, doc_b);
}

// ---------------------------------------------------------- PR4C degraded preparation

/// (original_id, planted_snapshot_bytes, assets, first_rect_id)
type S14PlantedOverBudget = (
    vekta_core::DocumentId,
    Vec<u8>,
    BTreeMap<String, (String, Vec<u8>)>,
    NodeId,
);

fn s14_plant_over_budget(store: &RecoveryStore, root: &std::path::Path) -> S14PlantedOverBudget {
    let mut doc = vekta_core::Document::new_default("planted-over-budget");
    let page_id = doc.pages[0];
    let mut first_rect = None;
    for _ in 0..1_999 {
        let id = NodeId::new();
        if first_rect.is_none() {
            first_rect = Some(id);
        }
        doc.nodes.insert(
            id,
            Node::Rect(vekta_core::RectNode {
                id,
                name: "r".to_string(),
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
            }),
        );
        if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
            page.children.push(id);
        }
    }
    doc.revision = 3_000;

    let mut temp = EditorSession::new_untitled();
    let temp_page = temp.active_page();
    let temp_rect = NodeId::new();
    temp.apply_transaction(Transaction::new(
        temp.revision(),
        "create",
        vec![EditorCommand::CreateRectangle {
            id: temp_rect,
            page_id: temp_page,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            fill: RgbaColor::DEFAULT_RECT_FILL,
        }],
    ))
    .unwrap();
    let mut rename = Transaction::new(
        temp.revision(),
        "rename",
        vec![EditorCommand::RenameNode {
            node_id: temp_rect,
            name: "after".to_string(),
        }],
    );
    rename.transaction_id = vekta_core::TransactionId::new();
    temp.apply_transaction(rename).unwrap();
    let entry = temp
        .to_recovery_snapshot(None, None)
        .undo_stack
        .into_iter()
        .last()
        .unwrap();

    let mut snapshot = temp.to_recovery_snapshot(None, None);
    snapshot.document_id = doc.id;
    snapshot.document = doc;
    snapshot.undo_stack = (0..3_000)
        .map(|_| {
            let mut e = entry.clone();
            e.forward.transaction_id = vekta_core::TransactionId::new();
            e
        })
        .collect();
    snapshot.redo_stack = Vec::new();
    snapshot.saved_undo_depth = None;
    snapshot.active_page = Some(page_id);

    let assets = s14_assets();
    store
        .activate_session(snapshot.document_id, "planted-gen", None, false)
        .unwrap();
    store.stage_assets(snapshot.document_id, &assets).unwrap();
    let doc_dir = root.join(snapshot.document_id.to_string());
    fs::create_dir_all(&doc_dir).unwrap();
    let planted = serde_json::to_vec(&snapshot).unwrap();
    fs::write(doc_dir.join("snapshot.json"), &planted).unwrap();
    fs::write(doc_dir.join("journal.jsonl"), b"").unwrap();
    (snapshot.document_id, planted, assets, first_rect.unwrap())
}

#[test]
fn degraded_prep_from_over_budget_snapshot_preserves_original_and_transfers_assets() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();
    let (original_id, planted_bytes, assets, _first) = s14_plant_over_budget(&store, &root);

    let bundle = store
        .check_pending_recovery()
        .unwrap()
        .expect("degraded bundle expected");
    let info = bundle.degraded.expect("degraded info");
    assert_eq!(
        info.reason,
        vekta_core::DegradedRecoveryReason::BudgetExhausted
    );
    assert_eq!(info.original_document_id, original_id);
    assert_eq!(info.original_revision, 3_000);
    assert_eq!(info.original_snapshot_sha256, sha256_hex(&planted_bytes));

    // Fresh identity: new id, revision 0, empty history, no destination.
    assert_ne!(bundle.document_id, original_id);
    assert_eq!(bundle.snapshot.document.id, bundle.document_id);
    assert_eq!(bundle.snapshot.document.revision, 0);
    assert!(bundle.snapshot.undo_stack.is_empty());
    assert!(bundle.snapshot.file_path.is_none());
    bundle
        .snapshot
        .validate()
        .expect("degraded snapshot validates");

    // Assets transferred and verifiable under the new identity.
    assert_eq!(
        store.load_staged_assets(bundle.document_id).unwrap(),
        assets
    );

    // Original evidence byte-identical.
    let original_dir = root.join(original_id.to_string());
    assert_eq!(
        fs::read(original_dir.join("snapshot.json")).unwrap(),
        planted_bytes
    );
    assert_eq!(fs::read(original_dir.join("journal.jsonl")).unwrap(), b"");
}

#[test]
fn degraded_prep_repeated_checks_clean_up_orphan_preps() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();
    let (_original_id, _planted, _assets, _first) = s14_plant_over_budget(&store, &root);

    let first = store.check_pending_recovery().unwrap().unwrap();
    let first_new_id = first.document_id;
    assert!(root.join(first_new_id.to_string()).exists());

    // Declining (no activation) then checking again re-prepares and
    // cleans the previous orphan prep directory.
    let second = store.check_pending_recovery().unwrap().unwrap();
    assert_ne!(second.document_id, first_new_id);
    assert!(
        !root.join(first_new_id.to_string()).exists(),
        "previous orphan prep must be cleaned"
    );
    assert!(second.degraded.is_some());
}

#[test]
fn scene_invalid_snapshot_is_not_degraded_eligible_and_is_quarantined() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();
    let (original_id, planted, _assets, first_rect) = s14_plant_over_budget(&store, &root);

    // Break scene validity: remove a node the page still references.
    let mut value: serde_json::Value = serde_json::from_slice(&planted).unwrap();
    value["document"]["nodes"]
        .as_object_mut()
        .unwrap()
        .remove(&first_rect.to_string());
    let broken = serde_json::to_vec(&value).unwrap();
    let doc_dir = root.join(original_id.to_string());
    fs::write(doc_dir.join("snapshot.json"), &broken).unwrap();

    let err = store.check_pending_recovery().unwrap_err();
    assert!(
        matches!(err, StorageError::Core(_)),
        "scene-invalid must surface as an error, got {err:?}"
    );
    // Quarantined (relocated), not deleted: evidence preserved.
    let quarantined: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("corrupt-"))
        })
        .collect();
    assert_eq!(quarantined.len(), 1, "expected one quarantined entry");
    assert_eq!(
        fs::read(quarantined[0].join("snapshot.json")).unwrap(),
        broken
    );
}

#[test]
fn degraded_retirement_requires_durability_and_matching_evidence() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();
    let (original_id, _planted, _assets, _first) = s14_plant_over_budget(&store, &root);
    let bundle = store.check_pending_recovery().unwrap().unwrap();
    let info = bundle.degraded.expect("degraded bundle");
    let new_id = bundle.document_id;
    let original_dir = root.join(original_id.to_string());

    // Wrong hash: refuse, evidence intact.
    let wrong = store.retire_original_evidence(original_id, &"0".repeat(64), new_id);
    assert!(wrong.is_err());
    assert!(original_dir.exists());

    // Correct hash but recovered identity has no durable checkpoint.
    let phantom = vekta_core::DocumentId::new();
    let no_durability =
        store.retire_original_evidence(original_id, &info.original_snapshot_sha256, phantom);
    assert!(no_durability.is_err());
    assert!(original_dir.exists());

    // Same-id retirement is meaningless and refused.
    let same =
        store.retire_original_evidence(original_id, &info.original_snapshot_sha256, original_id);
    assert!(same.is_err());

    // Correct hash + durable new checkpoint: retirement succeeds and
    // the recovered state remains loadable afterwards.
    store
        .retire_original_evidence(original_id, &info.original_snapshot_sha256, new_id)
        .unwrap();
    assert!(!original_dir.exists());
    assert!(store.load_staged_assets(new_id).is_ok());
    assert!(root.join(new_id.to_string()).exists());
}

// ---------------------------------------------------------- 4.2 compaction revision binding

#[test]
fn checkpoint_revision_binding_rejects_mismatches_without_mutating_evidence() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();
    let generation = "binding-gen";

    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "create",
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
        ))
        .unwrap();
    let doc_id = session.document().id;
    store
        .activate_session(doc_id, generation, None, false)
        .unwrap();
    let snapshot = session.to_recovery_snapshot(None, None);
    assert_eq!(snapshot.document.revision, 1);
    assert!(
        store
            .checkpoint_after_save(generation, 1, &snapshot)
            .unwrap()
    );

    let doc_dir = root.join(doc_id.to_string());
    let snapshot_path = doc_dir.join("snapshot.json");
    let journal_path = doc_dir.join("journal.jsonl");
    let good_snapshot_bytes = fs::read(&snapshot_path).unwrap();
    let good_journal_bytes = fs::read(&journal_path).unwrap_or_default();

    // Checkpoint revision GREATER than snapshot revision: would trim
    // journal records the snapshot does not cover. Reject, no mutation.
    let err = store
        .checkpoint_after_save(generation, 5, &snapshot)
        .unwrap_err();
    assert!(
        matches!(&err, StorageError::Core(CoreError::RecoveryError(m)) if m.contains("checkpoint revision mismatch")),
        "got {err:?}"
    );
    assert_eq!(fs::read(&snapshot_path).unwrap(), good_snapshot_bytes);
    assert_eq!(
        fs::read(&journal_path).unwrap_or_default(),
        good_journal_bytes
    );

    // Checkpoint revision LOWER than snapshot revision: metadata would
    // misdescribe the written snapshot. Reject, no mutation.
    let err = store
        .checkpoint_after_save(generation, 0, &snapshot)
        .unwrap_err();
    assert!(
        matches!(&err, StorageError::Core(CoreError::RecoveryError(m)) if m.contains("checkpoint revision mismatch")),
        "got {err:?}"
    );
    assert_eq!(fs::read(&snapshot_path).unwrap(), good_snapshot_bytes);

    // compact_recovery binds the same way.
    let err = store
        .compact_recovery(generation, 9, &snapshot)
        .unwrap_err();
    assert!(
        matches!(&err, StorageError::Core(CoreError::RecoveryError(m)) if m.contains("checkpoint revision mismatch")),
        "got {err:?}"
    );
    assert_eq!(fs::read(&snapshot_path).unwrap(), good_snapshot_bytes);

    // Forged document identity inside the snapshot: rejected by snapshot
    // validation on the write path, evidence unchanged.
    let forged_id = vekta_core::DocumentId::new();
    store
        .activate_session(forged_id, generation, None, false)
        .unwrap();
    let mut forged = snapshot.clone();
    forged.document_id = forged_id;
    assert!(store.checkpoint_after_save(generation, 1, &forged).is_err());
    assert_eq!(fs::read(&snapshot_path).unwrap(), good_snapshot_bytes);
}

#[test]
fn degraded_orphan_of_active_session_is_never_cleaned() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();
    let (_orig_a, _planted_a, _assets_a, _first_a) = s14_plant_over_budget(&store, &root);

    // First check prepares an orphan prep directory for A.
    let first = store.check_pending_recovery().unwrap().unwrap();
    let orphan_id = first.document_id;
    assert!(root.join(orphan_id.to_string()).exists());

    // Simulate the user confirming: orphan becomes the active session.
    store
        .activate_session(orphan_id, "confirmed-gen", None, false)
        .unwrap();

    // Next check resolves the active (confirmed) session as a full
    // bundle and must not delete it as an orphan.
    let confirmed = store.check_pending_recovery().unwrap().unwrap();
    assert_eq!(confirmed.document_id, orphan_id);
    assert!(confirmed.degraded.is_none());
    assert!(root.join(orphan_id.to_string()).exists());

    // A different over-budget document's prep may now clean the orphan
    // (no longer active), while its own original evidence stays intact.
    let (orig_b, planted_b, _assets_b, _first_b) = s14_plant_over_budget(&store, &root);
    let second = store.check_pending_recovery().unwrap().unwrap();
    assert_eq!(
        second.degraded.expect("degraded B").original_document_id,
        orig_b
    );
    assert!(
        !root.join(orphan_id.to_string()).exists(),
        "inactive orphan prep must be cleaned by the next prep"
    );
    assert_eq!(
        fs::read(root.join(orig_b.to_string()).join("snapshot.json")).unwrap(),
        planted_b
    );
}

#[test]
fn degraded_prep_assets_are_scoped_to_snapshot_document_and_fail_closed_on_corruption() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();
    let (original_id, planted, assets, _first) = s14_plant_over_budget(&store, &root);
    let original_dir = root.join(original_id.to_string());

    // Remove A's staged assets entirely: degraded prep must transfer
    // nothing (doc-id scoping) rather than borrowing another doc's set.
    fs::remove_dir_all(original_dir.join("assets")).unwrap();
    let other_id = vekta_core::DocumentId::new();
    store.stage_assets(other_id, &assets).unwrap();

    let bundle = store.check_pending_recovery().unwrap().unwrap();
    assert!(bundle.degraded.is_some());
    assert!(
        store
            .load_staged_assets(bundle.document_id)
            .unwrap()
            .is_empty(),
        "prep must not adopt another document's assets"
    );
    assert_eq!(store.load_staged_assets(other_id).unwrap(), assets);
    assert_eq!(
        fs::read(original_dir.join("snapshot.json")).unwrap(),
        planted
    );

    // Corrupt a required payload: prep aborts (no degraded bundle) and
    // the original evidence is preserved (quarantined, byte-identical).
    let corrupt_id = {
        let (id, planted2, assets2, _f) = s14_plant_over_budget(&store, &root);
        let victim = assets2.keys().next().unwrap().clone();
        let payload = root.join(id.to_string()).join("assets").join(&victim);
        let mut bytes = fs::read(&payload).unwrap();
        bytes[0] ^= 0xff;
        fs::write(&payload, &bytes).unwrap();
        let _ = planted2;
        id
    };
    // Active meta points at the second plant from the builder; check
    // resolves it and must fail asset verification, not degrade.
    // Isolate it first: remove every other recovery dir (first plant and
    // its prep orphan) so the directory-scan fallback cannot find them.
    for entry in fs::read_dir(&root).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() && entry.file_name().to_str() != Some(&corrupt_id.to_string()) {
            fs::remove_dir_all(&path).unwrap();
        }
    }
    let result = store.check_pending_recovery();
    assert!(
        result.is_err(),
        "corrupt required assets must abort degraded preparation"
    );
    let _ = corrupt_id;
}

// ---------------------------------------------------------- PR4D.1 checkpoint-before-crossing protocol

#[test]
fn pr4d1_checkpoint_before_crossing_append_recovers_latest_state() {
    // Product protocol simulated at the storage boundary: a pruned
    // checkpoint is established BEFORE journal records that cross the
    // retained-history boundary are admitted. Every durable intermediate
    // state must recover to the acknowledged revision.
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();
    let generation = "pr4d1-gen";

    // 500-node document; 3,000 sustained renames. Persisted snapshot
    // retains 1,999 entries (8M-unit target, doc units 999, entry 4001).
    let mut doc = vekta_core::Document::new_default("pr4d1");
    let page_id = doc.pages[0];
    let mut first_rect = None;
    for _ in 0..499 {
        let id = NodeId::new();
        if first_rect.is_none() {
            first_rect = Some(id);
        }
        doc.nodes.insert(
            id,
            Node::Rect(vekta_core::RectNode {
                id,
                name: "r".to_string(),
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
            }),
        );
        if let Some(Node::Page(page)) = doc.nodes.get_mut(&page_id) {
            page.children.push(id);
        }
    }
    let doc_id = doc.id;
    let target = first_rect.unwrap();
    let mut session = EditorSession::from_document(doc, false);
    store
        .activate_session(doc_id, generation, None, false)
        .unwrap();
    for i in 0..3_000 {
        let mut t = Transaction::new(
            session.revision(),
            "rename",
            vec![EditorCommand::RenameNode {
                node_id: target,
                name: format!("n{i}"),
            }],
        );
        t.transaction_id = vekta_core::TransactionId::new();
        session.apply_transaction(t).unwrap();
    }

    // Checkpoint first (pruned snapshot), as the frontend boundary flow does.
    let checkpoint = session.to_recovery_snapshot(None, None);
    assert_eq!(checkpoint.undo_stack.len(), 1_999);
    assert!(
        store
            .checkpoint_after_save(generation, 3_000, &checkpoint)
            .unwrap()
    );

    // Post-checkpoint: undo 10 (within retained), redo 5, rename 3.
    let mut records = Vec::new();
    for _ in 0..10 {
        records.push(session.undo().unwrap().recovery_record);
    }
    for _ in 0..5 {
        records.push(session.redo().unwrap().recovery_record);
    }
    for i in 0..3 {
        let mut t = Transaction::new(
            session.revision(),
            "rename",
            vec![EditorCommand::RenameNode {
                node_id: target,
                name: format!("post{i}"),
            }],
        );
        t.transaction_id = vekta_core::TransactionId::new();
        records.push(session.apply_transaction(t).unwrap().recovery_record);
    }
    store.append_records(doc_id, generation, &records).unwrap();

    // Crash/restart: full recovery reproduces the live document exactly.
    let bundle = store
        .check_pending_recovery()
        .unwrap()
        .expect("pending bundle");
    assert!(
        bundle.degraded.is_none(),
        "checkpoint-first flow must recover fully"
    );
    let parsed = parse_recovery_journal(&bundle.journal_text).unwrap();
    let restored = EditorSession::from_recovery(bundle.snapshot, &parsed).unwrap();
    assert_eq!(restored.document(), session.document());

    // Crossing WITHOUT a fresh checkpoint: undo far past the retained
    // boundary and append — replay can no longer reconstruct, so the
    // reader must degrade (PR4C) rather than silently lose the tail.
    // (Product flow prevents this state by checkpointing first, above.)
    let mut crossing_records = Vec::new();
    for _ in 0..2_500 {
        crossing_records.push(session.undo().unwrap().recovery_record);
    }
    store
        .append_records(doc_id, generation, &crossing_records)
        .unwrap();
    let degraded = store
        .check_pending_recovery()
        .unwrap()
        .expect("degraded bundle");
    let info = degraded.degraded.expect("degraded info");
    assert_eq!(
        info.reason,
        vekta_core::DegradedRecoveryReason::JournalInvalid
    );
}

#[test]
fn pr4d1_failed_checkpoint_preserves_previous_snapshot_and_journal() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("recovery");
    let store = RecoveryStore::new(root.clone()).unwrap();
    let generation = "pr4d1-fail-gen";

    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let rect_id = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "create",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            }],
        ))
        .unwrap();
    let doc_id = session.document().id;
    store
        .activate_session(doc_id, generation, None, false)
        .unwrap();
    let good = session.to_recovery_snapshot(None, None);
    assert!(store.checkpoint_after_save(generation, 1, &good).unwrap());
    let doc_dir = root.join(doc_id.to_string());
    let good_bytes = fs::read(doc_dir.join("snapshot.json")).unwrap();
    let journal_before = fs::read(doc_dir.join("journal.jsonl")).unwrap_or_default();

    // Tampered checkpoint (scene-invalid) must fail without replacing
    // the last known-good snapshot or touching the journal.
    let mut tampered = good.clone();
    tampered.document.nodes.remove(&rect_id);
    assert!(
        store
            .checkpoint_after_save(generation, 1, &tampered)
            .is_err()
    );
    assert_eq!(fs::read(doc_dir.join("snapshot.json")).unwrap(), good_bytes);
    assert_eq!(
        fs::read(doc_dir.join("journal.jsonl")).unwrap_or_default(),
        journal_before
    );
}

// ---------------------------------------------------------- 4.5 save fingerprint identity

#[test]
fn fenced_save_fingerprint_identifies_exact_archive_and_rejects_external_replacement() {
    let dir = TempDir::new().unwrap();
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "create",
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
        ))
        .unwrap();
    let document = session.document().clone();

    // Happy path: returned fingerprint is the destination's actual hash.
    let dest = dir.path().join("saved.vekta");
    let result = save_vekta_file_with_assets_fenced(
        &dest,
        document.clone(),
        "0.1.0",
        None,
        BTreeMap::new(),
        None,
        None,
    )
    .unwrap();
    let FencedSaveResult::Saved {
        fingerprint,
        saved: _,
    } = result
    else {
        panic!("expected Saved");
    };
    assert_eq!(Some(fingerprint.clone()), fingerprint_file(&dest).unwrap());
    assert_eq!(fingerprint, sha256_hex(&fs::read(&dest).unwrap()));

    // Fault state: external replacement lands between persist and
    // post-save verification. The save must fail loudly — never Saved
    // with the external file's fingerprint.
    let dest2 = dir.path().join("replaced.vekta");
    let err = with_forced_post_persist_replacement(|| {
        save_vekta_file_with_assets_fenced(
            &dest2,
            document.clone(),
            "0.1.0",
            None,
            BTreeMap::new(),
            None,
            None,
        )
    })
    .unwrap_err();
    assert!(
        err.to_string().contains("changed during save"),
        "expected fingerprint-mismatch error, got {err:?}"
    );
    assert_eq!(fs::read(&dest2).unwrap(), b"external replacement");
}
