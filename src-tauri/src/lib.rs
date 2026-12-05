pub mod storage;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{Emitter, Manager, State, WindowEvent};
use vekta_core::{Document, DocumentId, RecoveryRecord, RecoverySnapshot};

use crate::storage::{
    LoadedVektaFile, PendingRecoveryBundle, RecoveryStore, SavedVektaFile, open_vekta_file,
    save_vekta_file,
};

struct AppRuntimeState {
    recovery_lock: Mutex<()>,
    close_guard_armed: AtomicBool,
    allow_close: AtomicBool,
}

impl Default for AppRuntimeState {
    fn default() -> Self {
        Self {
            recovery_lock: Mutex::new(()),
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
}

#[derive(Debug, Serialize)]
pub struct PendingRecoveryPayload {
    pub document_id: String,
    pub file_path: Option<String>,
    pub bundle_json: String,
}

fn recovery_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("failed to resolve app data dir: {e}"))?;
    Ok(base.join("recovery"))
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
fn save_vekta_document(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    path: String,
    document_json: String,
    snapshot_json: String,
    existing_created_at: Option<u64>,
) -> Result<SavedVektaFile, String> {
    let document: Document =
        serde_json::from_str(&document_json).map_err(|e| format!("invalid document JSON: {e}"))?;
    let mut snapshot: RecoverySnapshot =
        serde_json::from_str(&snapshot_json).map_err(|e| format!("invalid snapshot JSON: {e}"))?;

    let saved = save_vekta_file(
        Path::new(&path),
        document,
        env!("CARGO_PKG_VERSION"),
        existing_created_at,
    )
    .map_err(|e| e.to_string())?;

    snapshot.file_path = Some(saved.path.clone());
    snapshot.document.title = saved.title.clone();
    snapshot.saved_undo_depth = Some(snapshot.undo_stack.len());

    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    store
        .checkpoint_after_save(saved.saved_revision, &snapshot)
        .map_err(|e| e.to_string())?;

    Ok(saved)
}

#[tauri::command]
fn open_vekta_document(path: String) -> Result<OpenDocumentPayload, String> {
    let LoadedVektaFile {
        path,
        title,
        document,
        created_at_unix_ms,
        updated_at_unix_ms,
    } = open_vekta_file(Path::new(&path)).map_err(|e| e.to_string())?;

    let document_json =
        serde_json::to_string(&document).map_err(|e| format!("serialize document: {e}"))?;
    Ok(OpenDocumentPayload {
        path,
        title,
        document_json,
        created_at_unix_ms,
        updated_at_unix_ms,
    })
}

#[tauri::command]
fn recovery_init_snapshot(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    snapshot_json: String,
) -> Result<(), String> {
    let snapshot: RecoverySnapshot =
        serde_json::from_str(&snapshot_json).map_err(|e| format!("invalid snapshot JSON: {e}"))?;
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    store.write_snapshot(&snapshot).map_err(|e| e.to_string())
}

#[tauri::command]
fn recovery_append_records(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    document_id: String,
    records_json: String,
) -> Result<u64, String> {
    let doc_id: DocumentId = serde_json::from_str(&format!("\"{document_id}\""))
        .map_err(|e| format!("invalid document_id: {e}"))?;
    let records: Vec<RecoveryRecord> =
        serde_json::from_str(&records_json).map_err(|e| format!("invalid records JSON: {e}"))?;
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    store
        .append_records(doc_id, &records)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn recovery_retire_document(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    document_id: String,
) -> Result<(), String> {
    let doc_id: DocumentId = serde_json::from_str(&format!("\"{document_id}\""))
        .map_err(|e| format!("invalid document_id: {e}"))?;
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    store.retire_document(doc_id).map_err(|e| e.to_string())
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
    }) = store.check_pending_recovery().map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };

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

    Ok(Some(PendingRecoveryPayload {
        document_id: document_id.to_string(),
        file_path,
        bundle_json,
    }))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppRuntimeState::default())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            arm_close_guard,
            confirm_close_window,
            save_vekta_document,
            open_vekta_document,
            recovery_init_snapshot,
            recovery_append_records,
            recovery_retire_document,
            recovery_check_pending,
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
