#![no_main]

use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use vekta_core::{
    EditorSession, RecoverySnapshot, VektaPackage, parse_recovery_journal_bytes_checked,
    read_vekta_archive, write_vekta_archive,
};

fuzz_target!(|data: &[u8]| {
    let _ = read_vekta_archive(Cursor::new(data));
    let _ = parse_recovery_journal_bytes_checked(data);

    if let Ok(snapshot) = serde_json::from_slice::<RecoverySnapshot>(data) {
        let _ = EditorSession::from_recovery(snapshot, &[]);
    }

    static SNAPSHOT_SEED: OnceLock<Vec<u8>> = OnceLock::new();
    let snapshot_seed = SNAPSHOT_SEED.get_or_init(|| {
        let session = EditorSession::new_untitled();
        serde_json::to_vec(&session.to_recovery_snapshot(None, Some(0)))
            .expect("generated recovery snapshot should serialize")
    });
    if let Ok(snapshot) = serde_json::from_slice::<RecoverySnapshot>(snapshot_seed) {
        let _ = EditorSession::from_recovery(snapshot, &[]);
    }

    static TEMPLATE: OnceLock<vekta_core::Document> = OnceLock::new();
    let mut document = TEMPLATE
        .get_or_init(|| EditorSession::new_untitled().document().clone())
        .clone();
    document.title = String::from_utf8_lossy(&data[..data.len().min(256)]).into_owned();

    let mut assets = BTreeMap::new();
    if !data.is_empty() {
        assets.insert(
            "fuzz-input".to_string(),
            ("application/octet-stream".to_string(), data.to_vec()),
        );
    }
    let package = VektaPackage::from_document(document, "fuzz", 0, 0, assets);
    let mut archive = Cursor::new(Vec::new());
    if write_vekta_archive(&mut archive, &package).is_ok() {
        let _ = read_vekta_archive(Cursor::new(archive.into_inner()));
    }
});
