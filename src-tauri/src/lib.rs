pub mod storage;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use vekta_core::{Document, DocumentId, RecoveryRecord, RecoverySnapshot};

use crate::storage::{
    LoadedVektaFile, PendingRecoveryBundle, RecoveryStore, SavedVektaFile, ensure_vekta_extension,
    open_vekta_file, save_vekta_file_with_assets,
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

fn normalize_user_path(path: &Path) -> Result<PathBuf, String> {
    if path.exists() {
        return fs::canonicalize(path).map_err(|e| format!("invalid path: {e}"));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| format!("invalid path without parent directory: {}", path.display()))?;
    let name = path
        .file_name()
        .ok_or_else(|| format!("invalid file path without file name: {}", path.display()))?;
    let canonical_parent = if parent.exists() {
        fs::canonicalize(parent).map_err(|e| format!("invalid parent directory: {e}"))?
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
fn save_vekta_document(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    path: String,
    document_json: String,
    snapshot_json: String,
    existing_created_at: Option<u64>,
) -> Result<SavedVektaFile, String> {
    let authorized = verify_authorized_path(&state, Path::new(&path))?;

    let document: Document =
        serde_json::from_str(&document_json).map_err(|e| format!("invalid document JSON: {e}"))?;
    let mut snapshot: RecoverySnapshot =
        serde_json::from_str(&snapshot_json).map_err(|e| format!("invalid snapshot JSON: {e}"))?;
    let doc_id = document.id;

    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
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

    let saved = save_vekta_file_with_assets(
        &authorized,
        document,
        env!("CARGO_PKG_VERSION"),
        existing_created_at,
        assets,
    )
    .map_err(|e| e.to_string())?;

    // Re-authorize canonical path after creation on disk.
    let _ = authorize_path(&state, Path::new(&saved.path));

    snapshot.file_path = Some(saved.path.clone());
    snapshot.created_at_unix_ms = Some(saved.created_at_unix_ms);
    snapshot.document.title = saved.title.clone();
    snapshot.saved_undo_depth = Some(snapshot.undo_stack.len());

    let _ = store
        .checkpoint_after_save(saved.saved_revision, &snapshot)
        .map_err(|e| e.to_string())?;

    Ok(saved)
}

#[tauri::command]
fn open_vekta_document(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    path: String,
) -> Result<OpenDocumentPayload, String> {
    let authorized = verify_authorized_path(&state, Path::new(&path))?;

    let LoadedVektaFile {
        path,
        title,
        document,
        created_at_unix_ms,
        updated_at_unix_ms,
        assets,
    } = open_vekta_file(&authorized).map_err(|e| e.to_string())?;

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
    })
}

#[tauri::command]
fn recovery_init_snapshot(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    snapshot_json: String,
) -> Result<(), String> {
    let mut snapshot: RecoverySnapshot =
        serde_json::from_str(&snapshot_json).map_err(|e| format!("invalid snapshot JSON: {e}"))?;
    if let Some(ref fp) = snapshot.file_path {
        let verified = verify_authorized_path(&state, Path::new(fp))?;
        snapshot.file_path = Some(verified.to_string_lossy().into_owned());
    }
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
fn recovery_compact_checkpoint(
    app: tauri::AppHandle,
    state: State<'_, AppRuntimeState>,
    checkpoint_revision: u64,
    snapshot_json: String,
) -> Result<bool, String> {
    let mut snapshot: RecoverySnapshot =
        serde_json::from_str(&snapshot_json).map_err(|e| format!("invalid snapshot JSON: {e}"))?;
    if let Some(ref fp) = snapshot.file_path {
        let verified = verify_authorized_path(&state, Path::new(fp))?;
        snapshot.file_path = Some(verified.to_string_lossy().into_owned());
    }
    let _guard = state.recovery_lock.lock().map_err(|e| e.to_string())?;
    let store = RecoveryStore::new(recovery_root(&app)?).map_err(|e| e.to_string())?;
    store
        .compact_recovery(checkpoint_revision, &snapshot)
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
    if let Ok(mut map) = state.doc_assets.lock() {
        map.remove(&doc_id);
    }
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

    if let Some(ref fp) = file_path {
        let _ = authorize_path(&state, Path::new(fp));
    }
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

    Ok(Some(PendingRecoveryPayload {
        document_id: document_id.to_string(),
        file_path,
        bundle_json,
    }))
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
            recovery_append_records,
            recovery_compact_checkpoint,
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
