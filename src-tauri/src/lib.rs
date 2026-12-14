pub mod storage;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use vekta_core::{
    Document, DocumentId, MAX_RECOVERY_BUNDLE_BYTES, MAX_RECOVERY_JOURNAL_BYTES,
    MAX_RECOVERY_SNAPSHOT_BYTES, MAX_SCENE_BYTES, RecoveryRecord, RecoverySnapshot,
};

use crate::storage::{
    FencedSaveResult, LoadedVektaFile, PendingRecoveryBundle, RecoveryStore, SavedVektaFile,
    StorageError, ensure_vekta_extension, fingerprint_file, open_vekta_file,
    save_vekta_file_with_assets_fenced,
};

type DocAssets = BTreeMap<String, (String, Vec<u8>)>;

struct AppRuntimeState {
    recovery_lock: Mutex<()>,
    authorized_paths: Mutex<HashSet<PathBuf>>,
    doc_assets: Mutex<HashMap<DocumentId, DocAssets>>,
    close_guard_armed: AtomicBool,
    allow_close: AtomicBool,
}

impl Default for AppRuntimeState {
    fn default() -> Self {
        Self {
            recovery_lock: Mutex::new(()),
            authorized_paths: Mutex::new(HashSet::new()),
            doc_assets: Mutex::new(HashMap::new()),
            close_guard_armed: AtomicBool::new(false),
            allow_close: AtomicBool::new(false),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct OpenDocumentPayload {
    pub path: String,
    pub title: String,
    pub document_json: String,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
    pub file_fingerprint: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum SaveOutcome {
    Conflict {
        current_fingerprint: Option<String>,
    },
    Saved {
        saved: SavedVektaFile,
        fingerprint: String,
    },
    SavedWithRecoveryWarning {
        saved: SavedVektaFile,
        fingerprint: String,
        warning: String,
    },
}

fn require_active_generation(
    store: &RecoveryStore,
    document_id: DocumentId,
    generation: &str,
) -> Result<(), String> {
    if store
        .is_active_generation(document_id, generation)
        .map_err(|error| error.to_string())?
    {
        Ok(())
    } else {
        Err(format!(
            "stale session generation for document {document_id}; recovery operation was not applied"
        ))
    }
}

#[derive(Debug, Serialize)]
pub struct PendingRecoveryPayload {
    pub document_id: String,
    pub file_path: Option<String>,
    pub bundle_json: String,
    /// "full" for ordinary recovery, "degraded" for snapshot-only
    /// recovery under a fresh identity (PR 4C).
    pub kind: String,
    pub degraded_reason: Option<String>,
    pub original_document_id: Option<String>,
    pub original_revision: Option<u64>,
    pub original_snapshot_sha256: Option<String>,
}

fn recovery_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("failed to resolve app data dir: {e}"))?;
    Ok(base.join("recovery"))
}

/// `fs::canonicalize` on Windows yields verbatim paths (`\\?\C:\…`,
/// `\\?\UNC\server\share`). Strip the prefix so paths shown in dialogs and
/// stored in snapshots/recovery records are ordinary display paths. Both
/// authorization and verification normalize through here, so set
/// comparisons stay consistent.
fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

fn normalize_user_path(path: &Path) -> Result<PathBuf, String> {
    if path.exists() {
        return fs::canonicalize(path)
            .map(strip_verbatim_prefix)
            .map_err(|e| format!("invalid path: {e}"));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| format!("invalid path without parent directory: {}", path.display()))?;
    let name = path
        .file_name()
        .ok_or_else(|| format!("invalid file path without file name: {}", path.display()))?;
    let canonical_parent = if parent.exists() {
        strip_verbatim_prefix(
            fs::canonicalize(parent).map_err(|e| format!("invalid parent directory: {e}"))?,
        )
    } else {
        parent.to_path_buf()
    };
    Ok(canonical_parent.join(name))
}

fn authorize_path(state: &AppRuntimeState, path: &Path) -> Result<PathBuf, String> {
    ensure_vekta_extension(path).map_err(|e| e.to_string())?;
    let normalized = normalize_user_path(path)?;
    let mut set = state.authorized_paths.lock().map_err(|e| e.to_string())?;
    set.insert(normalized.clone());
    Ok(normalized)
}

fn verify_authorized_path(state: &AppRuntimeState, path: &Path) -> Result<PathBuf, String> {
    ensure_vekta_extension(path).map_err(|e| e.to_string())?;
    let normalized = normalize_user_path(path)?;
    let set = state.authorized_paths.lock().map_err(|e| e.to_string())?;
    if !set.contains(&normalized) {
        return Err(format!(
            "access denied: '{}' was not selected via a native file dialog",
            path.display()
        ));
    }
    Ok(normalized)
}

#[tauri::command]
fn arm_close_guard(state: State<'_, AppRuntimeState>, armed: bool) {
    state.close_guard_armed.store(armed, Ordering::SeqCst);
}

#[tauri::command]
fn confirm_close_window(app: tauri::AppHandle, state: State<'_, AppRuntimeState>) {
    state.allow_close.store(true, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.close();
    } else {
        app.exit(0);
    }
}

#[tauri::command]
async fn pick_open_vekta_path(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
) -> Result<Option<String>, String> {
    let app_for_dialog = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut builder = app_for_dialog
            .dialog()
            .file()
            .set_title("Open Vekta File")
            .add_filter("Vekta Document", &["vekta"]);
        if let Some(window) = app_for_dialog.get_webview_window("main") {
            builder = builder.set_parent(&window);
        }
        builder.blocking_pick_file()
    })
    .await
    .map_err(|e| format!("open dialog task failed: {e}"))?;

    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("selected open target is not a filesystem path: {e}"))?;
    let normalized = authorize_path(&state, &path)?;
    Ok(Some(normalized.to_string_lossy().into_owned()))
}

#[tauri::command]
async fn pick_save_vekta_path(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    default_name: String,
) -> Result<Option<String>, String> {
    let file_name = if default_name.ends_with(".vekta") {
        default_name
    } else {
        format!("{default_name}.vekta")
    };
    let app_for_dialog = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut builder = app_for_dialog
            .dialog()
            .file()
            .set_title("Save Vekta File")
            .set_file_name(file_name)
            .add_filter("Vekta Document", &["vekta"]);
        if let Some(window) = app_for_dialog.get_webview_window("main") {
            builder = builder.set_parent(&window);
        }
        builder.blocking_save_file()
    })
    .await
    .map_err(|e| format!("save dialog task failed: {e}"))?;

    let Some(file_path) = picked else {
        return Ok(None);
    };
    let mut path = file_path
        .into_path()
        .map_err(|e| format!("selected save target is not a filesystem path: {e}"))?;
    if path.extension().is_none() {
        path.set_extension("vekta");
    }
    let normalized = authorize_path(&state, &path)?;
    Ok(Some(normalized.to_string_lossy().into_owned()))
}

#[tauri::command]
// Flat argument list is the Tauri IPC boundary with the frontend bridge.
#[allow(clippy::too_many_arguments)]
fn save_vekta_document(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    path: String,
    document_json: String,
    snapshot_json: String,
    existing_created_at: Option<u64>,
    generation: String,
    expected_fingerprint: Option<String>,
    overwrite_confirmed: bool,
    overwrite_fingerprint: Option<String>,
) -> Result<SaveOutcome, String> {
    let authorized = verify_authorized_path(&state, Path::new(&path))?;

    if document_json.len() > MAX_SCENE_BYTES as usize {
        return Err(format!(
            "document JSON exceeds the maximum size of {MAX_SCENE_BYTES} bytes"
        ));
    }
    if snapshot_json.len() > MAX_RECOVERY_SNAPSHOT_BYTES {
        return Err(format!(
            "recovery snapshot exceeds the maximum size of {MAX_RECOVERY_SNAPSHOT_BYTES} bytes"
        ));
    }
    let document: Document =
        serde_json::from_str(&document_json).map_err(|e| format!("invalid document JSON: {e}"))?;
    document.validate().map_err(|e| e.to_string())?;
    let mut snapshot: RecoverySnapshot =
        serde_json::from_str(&snapshot_json).map_err(|e| format!("invalid snapshot JSON: {e}"))?;
    snapshot.validate().map_err(|e| e.to_string())?;
    if snapshot.document != document {
        return Err("recovery snapshot does not match the document being saved".to_string());
    }
    let doc_id = document.id;

    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    require_active_generation(&store, doc_id, &generation)?;
    let cached_assets = {
        let map = state.doc_assets.lock().map_err(|e| e.to_string())?;
        map.get(&doc_id).cloned()
    };
    let assets = match cached_assets {
        Some(cached) => cached,
        None => store
            .load_staged_assets(doc_id)
            .map_err(|e| format!("failed to load embedded assets for save: {e}"))?,
    };

    let result = save_vekta_file_with_assets_fenced(
        &authorized,
        document,
        env!("CARGO_PKG_VERSION"),
        existing_created_at,
        assets,
        expected_fingerprint.as_deref(),
        overwrite_confirmed.then_some(overwrite_fingerprint.as_deref()),
    )
    .map_err(|e| match e {
        // Stable ASCII token for the frontend save-retry taxonomy
        // (M02.9 P4): OS io messages are locale-dependent, so the
        // PermissionDenied kind is classified here at the IPC boundary.
        StorageError::Io(ref io_err) if io_err.kind() == std::io::ErrorKind::PermissionDenied => {
            format!("access denied: {io_err}")
        }
        other => other.to_string(),
    })?;
    let (saved, fingerprint) = match result {
        FencedSaveResult::Conflict {
            current_fingerprint,
        } => {
            return Ok(SaveOutcome::Conflict {
                current_fingerprint,
            });
        }
        FencedSaveResult::Saved { saved, fingerprint } => (saved, fingerprint),
    };

    // Re-authorize canonical path after creation on disk.
    let _ = authorize_path(&state, Path::new(&saved.path));

    snapshot.file_path = Some(saved.path.clone());
    snapshot.created_at_unix_ms = Some(saved.created_at_unix_ms);
    snapshot.document.title = saved.title.clone();
    snapshot.saved_undo_depth = Some(snapshot.undo_stack.len());

    let checkpoint_error = store
        .checkpoint_after_save(&generation, saved.saved_revision, &snapshot)
        .err()
        .map(|error| error.to_string());

    if let Some(warning) = checkpoint_error {
        Ok(SaveOutcome::SavedWithRecoveryWarning {
            saved,
            fingerprint,
            warning,
        })
    } else {
        Ok(SaveOutcome::Saved { saved, fingerprint })
    }
}

#[tauri::command]
fn open_vekta_document(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    path: String,
) -> Result<OpenDocumentPayload, String> {
    let authorized = verify_authorized_path(&state, Path::new(&path))?;
    let initial_fingerprint = fingerprint_file(&authorized)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "document disappeared before it could be opened".to_string())?;

    let LoadedVektaFile {
        path,
        title,
        document,
        created_at_unix_ms,
        updated_at_unix_ms,
        assets,
    } = open_vekta_file(&authorized).map_err(|e| e.to_string())?;
    let final_fingerprint = fingerprint_file(&authorized)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "document disappeared while it was being opened".to_string())?;
    if final_fingerprint != initial_fingerprint {
        return Err("document changed while it was being opened; retry Open".to_string());
    }

    {
        let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
        let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
        store
            .stage_assets(document.id, &assets)
            .map_err(|e| e.to_string())?;
        let mut map = state.doc_assets.lock().map_err(|e| e.to_string())?;
        map.insert(document.id, assets);
    }

    let document_json =
        serde_json::to_string(&document).map_err(|e| format!("serialize document: {e}"))?;
    Ok(OpenDocumentPayload {
        path,
        title,
        document_json,
        created_at_unix_ms,
        updated_at_unix_ms,
        file_fingerprint: final_fingerprint,
    })
}

#[tauri::command]
fn recovery_init_snapshot(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    generation: String,
    snapshot_json: String,
) -> Result<(), String> {
    if snapshot_json.len() > MAX_RECOVERY_SNAPSHOT_BYTES {
        return Err(format!(
            "recovery snapshot exceeds the maximum size of {MAX_RECOVERY_SNAPSHOT_BYTES} bytes"
        ));
    }
    let snapshot: RecoverySnapshot =
        serde_json::from_str(&snapshot_json).map_err(|e| format!("invalid snapshot JSON: {e}"))?;
    snapshot.validate().map_err(|e| e.to_string())?;
    let document_id = snapshot.document_id;
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    require_active_generation(&store, document_id, &generation)?;
    store
        .write_snapshot(&snapshot, &generation)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn recovery_activate_session(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    document_id: String,
    generation: String,
    file_path: Option<String>,
    reset_recovery: bool,
) -> Result<(), String> {
    let doc_id: DocumentId = serde_json::from_str(&format!("\"{document_id}\""))
        .map_err(|e| format!("invalid document_id: {e}"))?;
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    store
        .activate_session(doc_id, &generation, file_path, reset_recovery)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn recovery_append_records(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    document_id: String,
    generation: String,
    records_json: String,
) -> Result<u64, String> {
    if records_json.len() > MAX_RECOVERY_JOURNAL_BYTES {
        return Err(format!(
            "recovery records exceed the maximum size of {MAX_RECOVERY_JOURNAL_BYTES} bytes"
        ));
    }
    let doc_id: DocumentId = serde_json::from_str(&format!("\"{document_id}\""))
        .map_err(|e| format!("invalid document_id: {e}"))?;
    let records: Vec<RecoveryRecord> =
        serde_json::from_str(&records_json).map_err(|e| format!("invalid records JSON: {e}"))?;
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    require_active_generation(&store, doc_id, &generation)?;
    store
        .append_records(doc_id, &generation, &records)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn recovery_compact_checkpoint(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    generation: String,
    checkpoint_revision: u64,
    snapshot_json: String,
) -> Result<bool, String> {
    if snapshot_json.len() > MAX_RECOVERY_SNAPSHOT_BYTES {
        return Err(format!(
            "recovery snapshot exceeds the maximum size of {MAX_RECOVERY_SNAPSHOT_BYTES} bytes"
        ));
    }
    let snapshot: RecoverySnapshot =
        serde_json::from_str(&snapshot_json).map_err(|e| format!("invalid snapshot JSON: {e}"))?;
    snapshot.validate().map_err(|e| e.to_string())?;
    let document_id = snapshot.document_id;
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    require_active_generation(&store, document_id, &generation)?;
    store
        .compact_recovery(&generation, checkpoint_revision, &snapshot)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn recovery_retire_document(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    document_id: String,
    generation: String,
) -> Result<(), String> {
    let doc_id: DocumentId = serde_json::from_str(&format!("\"{document_id}\""))
        .map_err(|e| format!("invalid document_id: {e}"))?;
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    require_active_generation(&store, doc_id, &generation)?;
    if let Ok(mut map) = state.doc_assets.lock() {
        map.remove(&doc_id);
    }
    store
        .retire_document(doc_id, &generation)
        .map_err(|e| e.to_string())
}

/// Retires the previous document's recovery after a completed document
/// switch (M02.9 P6). Unlike `recovery_retire_document`, this does not
/// require the previous generation to still be the active one: the
/// successor session's activation overwrote the singleton active
/// metadata. When the active metadata still names this document, the
/// generation is verified first (see `RecoveryStore::retire_document_after_switch`).
#[tauri::command]
fn recovery_retire_previous_after_switch(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    document_id: String,
    generation: String,
) -> Result<(), String> {
    let doc_id: DocumentId = serde_json::from_str(&format!("\"{document_id}\""))
        .map_err(|e| format!("invalid document_id: {e}"))?;
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    store
        .retire_document_after_switch(doc_id, &generation)
        .map_err(|e| e.to_string())?;
    if let Ok(mut map) = state.doc_assets.lock() {
        map.remove(&doc_id);
    }
    Ok(())
}

#[tauri::command]
fn recovery_check_pending(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
) -> Result<Option<PendingRecoveryPayload>, String> {
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    let Some(PendingRecoveryBundle {
        document_id,
        file_path,
        snapshot,
        journal_text,
        degraded,
    }) = store.check_pending_recovery().map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };

    // S13: discovering/validating recovery data must not grant filesystem
    // access. The snapshot's historical path is untrusted metadata: it is
    // returned informationally (for display and snapshot rewriting) but is
    // never inserted into the authorized-path set. Saving a recovered
    // document requires a fresh native-dialog selection (pick_save flow),
    // which is the only frontend-reachable authorization grant besides the
    // open dialog and post-save re-authorization of an already-verified path.
    let staged = store
        .load_staged_assets(document_id)
        .map_err(|e| format!("failed to load staged recovery assets: {e}"))?;
    if !staged.is_empty()
        && let Ok(mut map) = state.doc_assets.lock()
    {
        map.insert(document_id, staged);
    }

    #[derive(Serialize)]
    struct BundleJson<'a> {
        snapshot: &'a RecoverySnapshot,
        journal_text: &'a str,
    }

    let bundle_json = serde_json::to_string(&BundleJson {
        snapshot: &snapshot,
        journal_text: &journal_text,
    })
    .map_err(|e| e.to_string())?;
    if bundle_json.len() > MAX_RECOVERY_BUNDLE_BYTES {
        return Err(format!(
            "recovery bundle exceeds the maximum size of {MAX_RECOVERY_BUNDLE_BYTES} bytes"
        ));
    }

    let (kind, degraded_reason, original_document_id, original_revision, original_snapshot_sha256) =
        match &degraded {
            Some(info) => (
                "degraded".to_string(),
                Some(
                    match info.reason {
                        vekta_core::DegradedRecoveryReason::BudgetExhausted => "budget_exhausted",
                        vekta_core::DegradedRecoveryReason::HistoryInvalid => "history_invalid",
                        vekta_core::DegradedRecoveryReason::JournalInvalid => "journal_invalid",
                    }
                    .to_string(),
                ),
                Some(info.original_document_id.to_string()),
                Some(info.original_revision),
                Some(info.original_snapshot_sha256.clone()),
            ),
            None => ("full".to_string(), None, None, None, None),
        };

    Ok(Some(PendingRecoveryPayload {
        document_id: document_id.to_string(),
        file_path,
        bundle_json,
        kind,
        degraded_reason,
        original_document_id,
        original_revision,
        original_snapshot_sha256,
    }))
}

/// Retires original recovery evidence after a degraded recovery, only
/// when the recovered document is independently durable and the original
/// snapshot is byte-identical to preparation time (enforced natively).
/// The frontend must have obtained explicit user confirmation first.
#[tauri::command]
fn recovery_retire_original(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    document_id: String,
    snapshot_sha256: String,
    new_document_id: String,
) -> Result<(), String> {
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    let parse_id = |raw: &str| -> Result<vekta_core::DocumentId, String> {
        serde_json::from_str::<vekta_core::DocumentId>(&format!("\"{raw}\""))
            .map_err(|e| format!("invalid document id '{raw}': {e}"))
    };
    store
        .retire_original_evidence(
            parse_id(&document_id)?,
            &snapshot_sha256,
            parse_id(&new_document_id)?,
        )
        .map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .manage(AppRuntimeState::default())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            arm_close_guard,
            confirm_close_window,
            pick_open_vekta_path,
            pick_save_vekta_path,
            save_vekta_document,
            open_vekta_document,
            recovery_init_snapshot,
            recovery_activate_session,
            recovery_append_records,
            recovery_compact_checkpoint,
            recovery_retire_document,
            recovery_retire_previous_after_switch,
            recovery_check_pending,
            recovery_retire_original,
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppRuntimeState>();
                if state.close_guard_armed.load(Ordering::SeqCst)
                    && !state.allow_close.load(Ordering::SeqCst)
                {
                    api.prevent_close();
                    let _ = window.emit("vekta://close-requested", ());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_authorized_path_verifies_but_metadata_only_path_does_not() {
        let dir = tempfile::TempDir::new().unwrap();
        let target = dir.path().join("doc.vekta");
        let state = AppRuntimeState::default();

        // A path that only appears in (untrusted) recovery metadata has
        // never been through a native dialog: verification must reject it.
        let metadata_only = verify_authorized_path(&state, &target);
        assert!(
            matches!(metadata_only, Err(ref e) if e.contains("access denied")),
            "unauthorized path must be rejected, got {metadata_only:?}"
        );

        // The native-dialog primitive grants authorization; verification
        // then succeeds and yields the normalized path.
        let normalized = authorize_path(&state, &target).expect("dialog authorization");
        let verified = verify_authorized_path(&state, &target).expect("verified after dialog");
        assert_eq!(verified, normalized);
    }

    #[test]
    fn extension_restriction_applies_to_authorize_and_verify() {
        let dir = tempfile::TempDir::new().unwrap();
        let txt = dir.path().join("doc.txt");
        let state = AppRuntimeState::default();
        assert!(authorize_path(&state, &txt).is_err());
        assert!(verify_authorized_path(&state, &txt).is_err());
    }

    #[test]
    fn strip_verbatim_prefix_handles_windows_forms() {
        #[cfg(windows)]
        {
            assert_eq!(
                strip_verbatim_prefix(PathBuf::from(r"\\?\C:\Users\me\doc.vekta")),
                PathBuf::from(r"C:\Users\me\doc.vekta")
            );
            assert_eq!(
                strip_verbatim_prefix(PathBuf::from(r"\\?\UNC\server\share\doc.vekta")),
                PathBuf::from(r"\\server\share\doc.vekta")
            );
            assert_eq!(
                strip_verbatim_prefix(PathBuf::from(r"C:\Users\me\doc.vekta")),
                PathBuf::from(r"C:\Users\me\doc.vekta")
            );
        }
        #[cfg(not(windows))]
        {
            assert_eq!(
                strip_verbatim_prefix(PathBuf::from("/tmp/doc.vekta")),
                PathBuf::from("/tmp/doc.vekta")
            );
        }
    }
}
