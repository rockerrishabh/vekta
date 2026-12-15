use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
#[cfg(any(test, feature = "fault-injection"))]
use std::cell::Cell;
use tempfile::NamedTempFile;
use thiserror::Error;
use vekta_core::{
    AssetManifestEntry, CoreError, Document, DocumentId, EditorSession, MAX_ASSET_BYTES,
    MAX_RECOVERY_BUNDLE_BYTES, MAX_RECOVERY_JOURNAL_BYTES, MAX_RECOVERY_SNAPSHOT_BYTES,
    MAX_TOTAL_ARCHIVE_BYTES, RecoveryRecord, RecoverySnapshot, RecoveryWorkMeter, TransactionId,
    VektaPackage, parse_recovery_journal_bytes_checked, parse_recovery_snapshot_bytes,
    read_vekta_archive, sha256_hex, validate_recovery_records, write_vekta_archive,
};

/// Bound for the staged-asset index file itself. At ~150 bytes per entry
/// this admits far more assets than any realistic document embeds while
/// keeping index parsing memory-bounded independently of payload sizes.
const MAX_RECOVERY_ASSET_INDEX_BYTES: usize = 16 * 1024 * 1024;
/// Bound for `active.json` reads (4.4): the meta file is a few hundred
/// bytes of JSON; anything larger is corrupt or hostile.
const MAX_RECOVERY_ACTIVE_META_BYTES: usize = 64 * 1024;
/// Bound for the per-document session-generation marker (P6 after-switch
/// retirement binding): a UUID string plus slack.
const MAX_RECOVERY_GENERATION_BYTES: usize = 256;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid destination path: {0}")]
    InvalidPath(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadedVektaFile {
    pub path: String,
    pub title: String,
    pub document: Document,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
    #[serde(skip)]
    pub assets: BTreeMap<String, (String, Vec<u8>)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedVektaFile {
    pub path: String,
    pub title: String,
    pub saved_revision: u64,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FencedSaveResult {
    Conflict {
        current_fingerprint: Option<String>,
    },
    Saved {
        saved: SavedVektaFile,
        fingerprint: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ActiveRecoveryMeta {
    document_id: DocumentId,
    #[serde(default)]
    generation: String,
    file_path: Option<String>,
    updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingRecoveryBundle {
    pub document_id: DocumentId,
    pub file_path: Option<String>,
    pub snapshot: RecoverySnapshot,
    pub journal_text: String,
    /// Present iff this bundle is a degraded (snapshot-only) recovery
    /// prepared under a fresh document identity (PR 4C).
    pub degraded: Option<DegradedRecoveryInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DegradedRecoveryInfo {
    pub reason: vekta_core::DegradedRecoveryReason,
    pub original_document_id: DocumentId,
    pub original_revision: u64,
    /// SHA-256 of the original snapshot file bytes at preparation time;
    /// re-verified immediately before any retirement of the original.
    pub original_snapshot_sha256: String,
}

#[must_use]
pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn sync_parent_dir(parent: &Path) -> Result<(), StorageError> {
    #[cfg(unix)]
    {
        File::open(parent)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = parent;
    }
    Ok(())
}

fn read_bounded(path: &Path, max_bytes: usize, label: &str) -> Result<Vec<u8>, StorageError> {
    let file = File::open(path)?;
    if file.metadata()?.len() > max_bytes as u64 {
        return Err(StorageError::Core(CoreError::RecoveryError(format!(
            "{label} exceeds the maximum size of {max_bytes} bytes"
        ))));
    }
    let mut bytes = Vec::new();
    file.take(max_bytes as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(StorageError::Core(CoreError::RecoveryError(format!(
            "{label} exceeds the maximum size of {max_bytes} bytes"
        ))));
    }
    Ok(bytes)
}

fn asset_aggregate_error() -> StorageError {
    StorageError::Core(CoreError::RecoveryError(format!(
        "recovery assets exceed the maximum aggregate size of {MAX_RECOVERY_BUNDLE_BYTES} bytes"
    )))
}

/// Accepts only the canonical digest representation the writer produces:
/// exactly 64 lowercase hex characters (a SHA-256 hex digest). Keys are
/// validated before any filesystem path is constructed from them.
fn validate_asset_digest_key(digest: &str) -> Result<(), StorageError> {
    let canonical = digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !canonical {
        return Err(StorageError::Core(CoreError::RecoveryError(format!(
            "invalid recovery asset digest key: {digest:?}"
        ))));
    }
    Ok(())
}

/// Lists generation directories (`assets.staging-<ts>` / `assets.backup-<ts>`)
/// newest first. Unparseable suffixes sort last (by name).
fn list_asset_generation_dirs(doc_dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut generations: Vec<(u64, String, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(doc_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if let Some(suffix) = name.strip_prefix(prefix) {
                let ts = suffix.parse::<u64>().unwrap_or(0);
                generations.push((ts, name, path));
            }
        }
    }
    generations.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    generations.into_iter().map(|(_, _, path)| path).collect()
}

/// Loads and fully validates one asset generation directory: bounded
/// index read, digest-key validation before any payload path is built,
/// per-asset and aggregate byte bounds, regular-file requirement
/// (symlinks/junctions rejected), manifest size/digest verification.
fn load_assets_from_dir(dir: &Path) -> Result<BTreeMap<String, (String, Vec<u8>)>, StorageError> {
    let index_bytes = read_bounded(
        &dir.join("index.json"),
        MAX_RECOVERY_ASSET_INDEX_BYTES,
        "recovery asset index",
    )?;
    let index: BTreeMap<String, AssetManifestEntry> = serde_json::from_slice(&index_bytes)?;

    let mut total_bytes: u64 = 0;
    for (digest, entry) in &index {
        validate_asset_digest_key(digest)?;
        if entry.sha256 != *digest {
            return Err(StorageError::Core(CoreError::RecoveryError(format!(
                "recovery asset index entry {digest} declares mismatched sha256"
            ))));
        }
        if entry.byte_len > MAX_ASSET_BYTES {
            return Err(aggregate_or_oversized(digest));
        }
        total_bytes = total_bytes
            .checked_add(entry.byte_len)
            .ok_or_else(asset_aggregate_error)?;
        if total_bytes > MAX_RECOVERY_BUNDLE_BYTES as u64 {
            return Err(asset_aggregate_error());
        }
    }

    let mut out = BTreeMap::new();
    for (digest, entry) in &index {
        let path = dir.join(digest);
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(StorageError::Core(CoreError::RecoveryError(format!(
                "recovery asset {digest} is not a regular file"
            ))));
        }
        let bytes = read_bounded(&path, MAX_ASSET_BYTES as usize, "recovery asset payload")?;
        if bytes.len() as u64 != entry.byte_len {
            return Err(StorageError::Core(CoreError::RecoveryError(format!(
                "recovery asset {digest} size does not match index manifest"
            ))));
        }
        if sha256_hex(&bytes) != *digest {
            return Err(StorageError::Core(CoreError::AssetIntegrityMismatch {
                sha256: digest.clone(),
            }));
        }
        out.insert(digest.clone(), (entry.mime_type.clone(), bytes));
    }
    Ok(out)
}

fn aggregate_or_oversized(digest: &str) -> StorageError {
    StorageError::Core(CoreError::RecoveryError(format!(
        "recovery asset {digest} exceeds the maximum asset size of {MAX_ASSET_BYTES} bytes"
    )))
}

/// Validates that a user document path uses the `.vekta` extension.
pub fn ensure_vekta_extension(path: &Path) -> Result<(), StorageError> {
    let is_vekta = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vekta"));
    if !is_vekta {
        return Err(StorageError::InvalidPath(format!(
            "file path must have a .vekta extension: {}",
            path.display()
        )));
    }
    Ok(())
}

/// Atomically writes a buffer to `dest` via a sibling `NamedTempFile` + `sync_all` + `persist`.
pub fn atomic_write_bytes(dest: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| StorageError::InvalidPath(dest.display().to_string()))?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(dest).map_err(|e| StorageError::Io(e.error))?;
    sync_parent_dir(parent)?;
    Ok(())
}

/// Saves a `.vekta` archive to `dest` using atomic temp-file replacement.
pub fn save_vekta_file(
    dest: &Path,
    document: Document,
    app_version: &str,
    existing_created_at: Option<u64>,
) -> Result<SavedVektaFile, StorageError> {
    save_vekta_file_with_assets(
        dest,
        document,
        app_version,
        existing_created_at,
        BTreeMap::new(),
    )
}

/// Saves a `.vekta` archive with embedded assets to `dest` using atomic temp-file replacement.
pub fn save_vekta_file_with_assets(
    dest: &Path,
    document: Document,
    app_version: &str,
    existing_created_at: Option<u64>,
    assets: BTreeMap<String, (String, Vec<u8>)>,
) -> Result<SavedVektaFile, StorageError> {
    let (temp, saved) =
        prepare_vekta_archive(dest, document, app_version, existing_created_at, assets)?;
    persist_vekta_archive(dest, temp, saved)
}

/// Saves only if the destination still matches the expected version or an explicit approval.
pub fn save_vekta_file_with_assets_fenced(
    dest: &Path,
    document: Document,
    app_version: &str,
    existing_created_at: Option<u64>,
    assets: BTreeMap<String, (String, Vec<u8>)>,
    expected_fingerprint: Option<&str>,
    overwrite_approval: Option<Option<&str>>,
) -> Result<FencedSaveResult, StorageError> {
    ensure_vekta_extension(dest)?;
    let observed = fingerprint_file(dest)?;
    let expected_matches = observed.as_deref() == expected_fingerprint;
    let approved_matches =
        overwrite_approval.is_some_and(|approved| approved == observed.as_deref());
    if !expected_matches && !approved_matches {
        return Ok(FencedSaveResult::Conflict {
            current_fingerprint: observed,
        });
    }

    let (temp, saved) =
        prepare_vekta_archive(dest, document, app_version, existing_created_at, assets)?;
    // 4.5: identity of the exact archive we are about to persist. The
    // post-persist fingerprint must match THIS, never merely whatever a
    // later external writer left at the destination.
    let expected_fingerprint = fingerprint_file(temp.path())?.ok_or_else(|| {
        StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "prepared archive disappeared before persistence",
        ))
    })?;
    let current = fingerprint_file(dest)?;
    if current != observed {
        return Ok(FencedSaveResult::Conflict {
            current_fingerprint: current,
        });
    }
    let saved = persist_vekta_archive(dest, temp, saved)?;
    #[cfg(any(test, feature = "fault-injection"))]
    if FORCE_POST_PERSIST_REPLACEMENT.with(Cell::get) {
        fs::write(dest, b"external replacement")?;
    }
    let fingerprint = fingerprint_file(dest)?.ok_or_else(|| {
        StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "saved document disappeared before fingerprinting",
        ))
    })?;
    if fingerprint != expected_fingerprint {
        return Err(StorageError::Io(std::io::Error::other(format!(
            "saved document changed during save: expected fingerprint {expected_fingerprint}, \
             found {fingerprint}; the save is not confirmed and the document remains unsaved"
        ))));
    }
    Ok(FencedSaveResult::Saved { saved, fingerprint })
}

pub fn fingerprint_file(path: &Path) -> Result<Option<String>, StorageError> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(StorageError::Io(error)),
    };
    let max_bytes = usize::try_from(MAX_TOTAL_ARCHIVE_BYTES).unwrap_or(usize::MAX);
    if file.metadata()?.len() > MAX_TOTAL_ARCHIVE_BYTES {
        return Err(StorageError::Core(CoreError::RecoveryError(format!(
            "document exceeds the maximum archive size of {MAX_TOTAL_ARCHIVE_BYTES} bytes"
        ))));
    }
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_TOTAL_ARCHIVE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(StorageError::Core(CoreError::RecoveryError(format!(
            "document exceeds the maximum archive size of {MAX_TOTAL_ARCHIVE_BYTES} bytes"
        ))));
    }
    Ok(Some(sha256_hex(&bytes)))
}

fn prepare_vekta_archive(
    dest: &Path,
    mut document: Document,
    app_version: &str,
    existing_created_at: Option<u64>,
    assets: BTreeMap<String, (String, Vec<u8>)>,
) -> Result<(NamedTempFile, SavedVektaFile), StorageError> {
    ensure_vekta_extension(dest)?;
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| StorageError::InvalidPath(dest.display().to_string()))?;
    fs::create_dir_all(parent)?;

    let stem_title = dest
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled")
        .to_string();
    document.title = stem_title.clone();

    let now = now_unix_ms();
    let created_at = existing_created_at.unwrap_or(now);
    let pkg = VektaPackage::from_document(document, app_version, created_at, now, assets);
    let saved_revision = pkg.document.revision;

    let mut temp = NamedTempFile::new_in(parent)?;
    write_vekta_archive(&mut temp, &pkg)?;
    temp.as_file().sync_all()?;
    Ok((
        temp,
        SavedVektaFile {
            path: dest.to_string_lossy().into_owned(),
            title: stem_title,
            saved_revision,
            created_at_unix_ms: created_at,
            updated_at_unix_ms: now,
        },
    ))
}

#[cfg(any(test, feature = "fault-injection"))]
thread_local! {
    static FORCE_PERSIST_FAILURE: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with durable archive persist forced to fail, then restores the previous flag.
#[cfg(any(test, feature = "fault-injection"))]
pub fn with_forced_persist_failure<F, T>(f: F) -> T
where
    F: FnOnce() -> T,
{
    FORCE_PERSIST_FAILURE.with(|flag| {
        let previous = flag.replace(true);
        let result = f();
        flag.set(previous);
        result
    })
}

#[cfg(any(test, feature = "fault-injection"))]
thread_local! {
    static FORCE_POST_PERSIST_REPLACEMENT: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with an external replacement of the destination injected
/// immediately after persist (4.5 fault state), then restores the flag.
#[cfg(any(test, feature = "fault-injection"))]
pub fn with_forced_post_persist_replacement<F, T>(f: F) -> T
where
    F: FnOnce() -> T,
{
    FORCE_POST_PERSIST_REPLACEMENT.with(|flag| {
        let previous = flag.replace(true);
        let result = f();
        flag.set(previous);
        result
    })
}

fn persist_vekta_archive(
    dest: &Path,
    temp: NamedTempFile,
    saved: SavedVektaFile,
) -> Result<SavedVektaFile, StorageError> {
    #[cfg(any(test, feature = "fault-injection"))]
    if FORCE_PERSIST_FAILURE.with(Cell::get) {
        drop(temp);
        return Err(StorageError::Io(std::io::Error::other(
            "injected persist failure",
        )));
    }
    temp.persist(dest).map_err(|e| StorageError::Io(e.error))?;
    if let Some(parent) = dest.parent() {
        sync_parent_dir(parent)?;
    }
    Ok(saved)
}

/// Reads and validates a `.vekta` archive without modifying the source file.
pub fn open_vekta_file(path: &Path) -> Result<LoadedVektaFile, StorageError> {
    ensure_vekta_extension(path)?;
    let file = File::open(path)?;
    let pkg = read_vekta_archive(file)?;
    let mut assets = BTreeMap::new();
    for (digest, bytes) in pkg.assets {
        let mime_type = pkg
            .manifest
            .assets
            .get(&digest)
            .map(|entry| entry.mime_type.clone())
            .unwrap_or_else(|| "application/octet-stream".to_string());
        assets.insert(digest, (mime_type, bytes));
    }
    Ok(LoadedVektaFile {
        path: path.to_string_lossy().into_owned(),
        title: pkg.document.title.clone(),
        document: pkg.document,
        created_at_unix_ms: pkg.manifest.created_at_unix_ms,
        updated_at_unix_ms: pkg.manifest.updated_at_unix_ms,
        assets,
    })
}

/// Native recovery store managing snapshots, append-only JSONL transaction journals,
/// and staged asset bytes inside `<app_data_dir>/recovery/`.
#[derive(Debug, Clone)]
pub struct RecoveryStore {
    root: PathBuf,
    doc_locks: Arc<Mutex<HashMap<DocumentId, Arc<Mutex<()>>>>>,
}

impl RecoveryStore {
    pub fn new(root: PathBuf) -> Result<Self, StorageError> {
        fs::create_dir_all(&root)?;
        Ok(Self {
            root,
            doc_locks: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    fn lock_for_doc(&self, doc_id: DocumentId) -> Arc<Mutex<()>> {
        let mut map = self
            .doc_locks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.entry(doc_id)
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    fn doc_dir(&self, doc_id: DocumentId) -> PathBuf {
        self.root.join(doc_id.to_string())
    }

    fn snapshot_path(&self, doc_id: DocumentId) -> PathBuf {
        self.doc_dir(doc_id).join("snapshot.json")
    }

    fn disk_snapshot(&self, doc_id: DocumentId) -> Result<Option<RecoverySnapshot>, StorageError> {
        let path = self.snapshot_path(doc_id);
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_bounded(&path, MAX_RECOVERY_SNAPSHOT_BYTES, "recovery snapshot")?;
        let snapshot: RecoverySnapshot = parse_recovery_snapshot_bytes(&bytes)?;
        snapshot.validate()?;
        Ok(Some(snapshot))
    }

    fn journal_path(&self, doc_id: DocumentId) -> PathBuf {
        self.doc_dir(doc_id).join("journal.jsonl")
    }

    fn active_meta_path(&self) -> PathBuf {
        self.root.join("active.json")
    }

    fn read_active_meta(&self) -> Result<Option<ActiveRecoveryMeta>, StorageError> {
        let path = self.active_meta_path();
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_bounded(
            &path,
            MAX_RECOVERY_ACTIVE_META_BYTES,
            "active recovery metadata",
        )?;
        Ok(Some(serde_json::from_slice(&bytes)?))
    }

    /// Marks a fresh editor activation as the only session allowed to mutate recovery state.
    pub fn activate_session(
        &self,
        document_id: DocumentId,
        generation: &str,
        file_path: Option<String>,
        reset_recovery: bool,
    ) -> Result<(), StorageError> {
        if generation.trim().is_empty() {
            return Err(StorageError::Core(CoreError::RecoveryError(
                "session generation must not be empty".to_string(),
            )));
        }
        fs::create_dir_all(&self.root)?;
        let doc_lock = self.lock_for_doc(document_id);
        let _guard = doc_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if reset_recovery {
            for path in [
                self.snapshot_path(document_id),
                self.journal_path(document_id),
            ] {
                if path.exists() {
                    fs::remove_file(path)?;
                }
            }
        }
        let meta = ActiveRecoveryMeta {
            document_id,
            generation: generation.to_string(),
            file_path,
            updated_at_unix_ms: now_unix_ms(),
        };
        atomic_write_bytes(&self.active_meta_path(), &serde_json::to_vec_pretty(&meta)?)?;
        // P6: record this document's generation inside its own recovery
        // directory. The singleton active metadata is overwritten when a
        // successor document activates, so after-switch retirement later
        // verifies the caller's captured generation against this marker
        // instead of trusting it. A marker-only directory is inert for
        // pending-recovery scans (no snapshot => no bundle).
        fs::create_dir_all(self.doc_dir(document_id))?;
        atomic_write_bytes(
            &self.generation_marker_path(document_id),
            generation.as_bytes(),
        )?;
        Ok(())
    }

    fn generation_marker_path(&self, doc_id: DocumentId) -> std::path::PathBuf {
        self.doc_dir(doc_id).join("session-generation")
    }

    fn read_recorded_generation(&self, doc_id: DocumentId) -> Result<Option<String>, StorageError> {
        let path = self.generation_marker_path(doc_id);
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_bounded(
            &path,
            MAX_RECOVERY_GENERATION_BYTES,
            "session generation marker",
        )?;
        Ok(Some(String::from_utf8(bytes).map_err(|e| {
            StorageError::Core(CoreError::RecoveryError(format!(
                "session generation marker is not valid UTF-8: {e}"
            )))
        })?))
    }

    /// Checks the active document and generation while the caller holds the native recovery lock.
    pub fn is_active_generation(
        &self,
        document_id: DocumentId,
        generation: &str,
    ) -> Result<bool, StorageError> {
        Ok(self
            .read_active_meta()?
            .is_some_and(|meta| meta.document_id == document_id && meta.generation == generation))
    }

    fn require_generation(
        &self,
        document_id: DocumentId,
        generation: &str,
    ) -> Result<(), StorageError> {
        if self.is_active_generation(document_id, generation)? {
            Ok(())
        } else {
            Err(StorageError::Core(CoreError::RecoveryError(format!(
                "stale session generation for document {document_id}; recovery operation was not applied"
            ))))
        }
    }

    fn write_snapshot_unlocked(&self, snapshot: &RecoverySnapshot) -> Result<(), StorageError> {
        snapshot.validate()?;
        let dir = self.doc_dir(snapshot.document_id);
        fs::create_dir_all(&dir)?;
        let snap_bytes = serde_json::to_vec_pretty(snapshot)?;
        if snap_bytes.len() > MAX_RECOVERY_SNAPSHOT_BYTES {
            return Err(StorageError::Core(CoreError::RecoveryError(format!(
                "recovery snapshot exceeds the maximum size of {MAX_RECOVERY_SNAPSHOT_BYTES} bytes"
            ))));
        }
        atomic_write_bytes(&self.snapshot_path(snapshot.document_id), &snap_bytes)?;

        let generation = self
            .read_active_meta()?
            .filter(|meta| meta.document_id == snapshot.document_id)
            .map_or_else(|| "legacy".to_string(), |meta| meta.generation);
        let meta = ActiveRecoveryMeta {
            document_id: snapshot.document_id,
            generation,
            file_path: snapshot.file_path.clone(),
            updated_at_unix_ms: now_unix_ms(),
        };
        let meta_bytes = serde_json::to_vec_pretty(&meta)?;
        atomic_write_bytes(&self.active_meta_path(), &meta_bytes)?;
        Ok(())
    }

    /// Writes or updates the base recovery snapshot for `snapshot.document_id` and records it active.
    pub fn write_snapshot(
        &self,
        snapshot: &RecoverySnapshot,
        generation: &str,
    ) -> Result<(), StorageError> {
        let doc_lock = self.lock_for_doc(snapshot.document_id);
        let _guard = doc_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.require_generation(snapshot.document_id, generation)?;
        self.write_snapshot_unlocked(snapshot)
    }

    /// Appends committed `RecoveryRecord` entries to `journal.jsonl`, deduplicating by `transaction_id`,
    /// flushing to disk, and returning the highest contiguous revision durably recorded.
    pub fn append_records(
        &self,
        doc_id: DocumentId,
        generation: &str,
        records: &[RecoveryRecord],
    ) -> Result<u64, StorageError> {
        let doc_lock = self.lock_for_doc(doc_id);
        let _guard = doc_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.require_generation(doc_id, generation)?;

        let dir = self.doc_dir(doc_id);
        fs::create_dir_all(&dir)?;

        let base_rev = self
            .disk_snapshot(doc_id)?
            .map(|snapshot| snapshot.document.revision)
            .unwrap_or(0);

        let journal_path = self.journal_path(doc_id);
        let parsed = if journal_path.exists() {
            let existing_bytes = read_bounded(
                &journal_path,
                MAX_RECOVERY_JOURNAL_BYTES,
                "recovery journal",
            )?;
            parse_recovery_journal_bytes_checked(&existing_bytes)?
        } else {
            vekta_core::ParsedRecoveryJournal {
                records: Vec::new(),
                truncated_tail: false,
            }
        };
        let existing = validate_recovery_records(
            &parsed.records,
            doc_id,
            base_rev,
            &mut RecoveryWorkMeter::new(),
        )?;

        // If a prior crash left an incomplete trailing line or missing newline, sanitize the journal
        // atomically before appending so future writes never turn it into a corrupt middle line.
        if parsed.truncated_tail {
            let mut clean_buf = String::new();
            for rec in &parsed.records {
                clean_buf.push_str(&serde_json::to_string(rec)?);
                clean_buf.push('\n');
            }
            atomic_write_bytes(&journal_path, clean_buf.as_bytes())?;
        }

        let mut records_by_id: HashMap<TransactionId, RecoveryRecord> = existing
            .iter()
            .cloned()
            .map(|record| (record.transaction_id, record))
            .collect();
        for rec in records {
            if let Some(previous) = records_by_id.get(&rec.transaction_id) {
                if previous != rec {
                    return Err(StorageError::Core(CoreError::RecoveryError(format!(
                        "conflicting recovery records share transaction id {}",
                        rec.transaction_id
                    ))));
                }
            } else if rec.resulting_revision <= base_rev {
                // Already covered by the disk snapshot (a checkpoint has
                // since trimmed the journal). This is the retry-after-lost-
                // response / save-checkpoint interleaving: the record is
                // durable via the snapshot, so reconcile by skipping it
                // rather than failing. Identical-id conflicts above still
                // error, and the contiguous-revision return covers it.
                continue;
            } else {
                records_by_id.insert(rec.transaction_id, rec.clone());
            }
        }
        let all_records: Vec<RecoveryRecord> = records_by_id.into_values().collect();
        let validated = validate_recovery_records(
            &all_records,
            doc_id,
            base_rev,
            &mut RecoveryWorkMeter::new(),
        )?;
        let existing_ids: HashSet<TransactionId> = existing
            .iter()
            .map(|record| record.transaction_id)
            .collect();
        let to_append: Vec<&RecoveryRecord> = validated
            .iter()
            .filter(|record| !existing_ids.contains(&record.transaction_id))
            .collect();

        if !to_append.is_empty() {
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&journal_path)?;
            for rec in &to_append {
                let line = serde_json::to_string(rec)?;
                writeln!(file, "{line}")?;
            }
            file.sync_all()?;
        }

        let revisions: Vec<(u64, u64)> = validated
            .iter()
            .map(|record| (record.base_revision, record.resulting_revision))
            .collect();
        Ok(compute_contiguous_revision(base_rev, &revisions))
    }

    /// Binding guard (4.2): the revision a checkpoint claims to cover must
    /// equal the snapshot document's actual revision, checked before any
    /// snapshot replacement or journal trimming. A mismatch would either
    /// trim records the written snapshot does not cover (data loss) or
    /// write a snapshot inconsistent with its journal metadata.
    fn require_checkpoint_binding(
        snapshot: &RecoverySnapshot,
        checkpoint_revision: u64,
    ) -> Result<(), StorageError> {
        if snapshot.document.revision != checkpoint_revision {
            return Err(StorageError::Core(CoreError::RecoveryError(format!(
                "checkpoint revision mismatch: metadata {checkpoint_revision} != snapshot revision {}",
                snapshot.document.revision
            ))));
        }
        Ok(())
    }

    fn trim_journal_up_to(&self, doc_id: DocumentId, revision: u64) -> Result<(), StorageError> {
        let journal_path = self.journal_path(doc_id);
        if !journal_path.exists() {
            return Ok(());
        }
        let bytes = read_bounded(
            &journal_path,
            MAX_RECOVERY_JOURNAL_BYTES,
            "recovery journal",
        )?;
        let records = parse_recovery_journal_bytes_checked(&bytes)?.records;
        if let Some(snapshot) = self.disk_snapshot(doc_id)? {
            validate_recovery_records(
                &records,
                doc_id,
                snapshot.document.revision,
                &mut RecoveryWorkMeter::new(),
            )?;
        }
        let mut retained_lines = String::new();
        for rec in records {
            if rec.resulting_revision > revision {
                retained_lines.push_str(&serde_json::to_string(&rec)?);
                retained_lines.push('\n');
            }
        }
        if retained_lines.is_empty() {
            let _ = fs::remove_file(&journal_path);
        } else {
            atomic_write_bytes(&journal_path, retained_lines.as_bytes())?;
        }
        Ok(())
    }

    /// Updates the recovery state after a durable save at `saved_revision`: writes the updated
    /// snapshot before trimming covered journal entries (`resulting_revision <= saved_revision`).
    /// No-ops if an even newer snapshot is already on disk (`disk_rev > saved_revision`).
    pub fn checkpoint_after_save(
        &self,
        generation: &str,
        saved_revision: u64,
        new_snapshot: &RecoverySnapshot,
    ) -> Result<bool, StorageError> {
        let doc_id = new_snapshot.document_id;
        let doc_lock = self.lock_for_doc(doc_id);
        let _guard = doc_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.require_generation(doc_id, generation)?;
        Self::require_checkpoint_binding(new_snapshot, saved_revision)?;

        if let Some(disk_snap) = self.disk_snapshot(doc_id)?
            && disk_snap.document.revision > saved_revision
        {
            return Ok(false);
        }

        self.write_snapshot_unlocked(new_snapshot)?;
        self.trim_journal_up_to(doc_id, saved_revision)?;
        Ok(true)
    }

    /// Performs recovery-only compaction at `checkpoint_revision`: persists the durable snapshot at
    /// `checkpoint_revision` BEFORE trimming covered journal entries `<= checkpoint_revision`.
    /// Inside the per-document lock, rechecks the on-disk `snapshot.json` revision and no-ops
    /// whenever `disk_rev >= checkpoint_revision` so a delayed compaction never overwrites a newer
    /// file-save checkpoint or trims newer journal entries.
    pub fn compact_recovery(
        &self,
        generation: &str,
        checkpoint_revision: u64,
        new_snapshot: &RecoverySnapshot,
    ) -> Result<bool, StorageError> {
        let doc_id = new_snapshot.document_id;
        let doc_lock = self.lock_for_doc(doc_id);
        let _guard = doc_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.require_generation(doc_id, generation)?;
        Self::require_checkpoint_binding(new_snapshot, checkpoint_revision)?;

        if let Some(disk_snap) = self.disk_snapshot(doc_id)?
            && disk_snap.document.revision >= checkpoint_revision
        {
            return Ok(false);
        }

        self.write_snapshot_unlocked(new_snapshot)?;
        self.trim_journal_up_to(doc_id, checkpoint_revision)?;
        Ok(true)
    }

    /// Deletes a document's recovery directory and, when the active
    /// metadata still names that document, the active metadata itself.
    /// Caller must hold the per-document lock and have already applied
    /// whatever generation policy its path requires.
    fn delete_document_recovery(&self, doc_id: DocumentId) -> Result<(), StorageError> {
        let dir = self.doc_dir(doc_id);
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        let active_path = self.active_meta_path();
        if active_path.exists()
            && let Ok(bytes) = read_bounded(
                &active_path,
                MAX_RECOVERY_ACTIVE_META_BYTES,
                "active recovery metadata",
            )
            && let Ok(meta) = serde_json::from_slice::<ActiveRecoveryMeta>(&bytes)
            && meta.document_id == doc_id
        {
            let _ = fs::remove_file(&active_path);
        }
        Ok(())
    }

    /// Retires recovery storage for a document after a clean save/close/discard switch.
    pub fn retire_document(
        &self,
        doc_id: DocumentId,
        generation: &str,
    ) -> Result<(), StorageError> {
        let doc_lock = self.lock_for_doc(doc_id);
        let _guard = doc_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.require_generation(doc_id, generation)?;
        self.delete_document_recovery(doc_id)
    }

    /// Retires the *previous* document's recovery after a document switch
    /// has completed (new document loaded and its session activated).
    ///
    /// Active-recovery metadata is a singleton: activation of the new
    /// document overwrites the previous document's generation there.
    /// When the active metadata still names `doc_id`, the generation is
    /// verified exactly as in [`Self::retire_document`]. When it names a
    /// successor document (or is absent), the caller's captured
    /// generation must match the marker recorded in `doc_id`'s own
    /// recovery directory at activation (`session-generation`, written
    /// by [`Self::activate_session`]); missing/mismatched markers fail
    /// closed. On success the previous document's files are removed and
    /// the successor's active metadata is left intact. This ordering
    /// (load + activate first, retire second) ensures a failed load or
    /// activation never destroys the previous recovery evidence, and
    /// the marker prevents a stale caller from retiring a document
    /// under a superseded generation (including after A→B→A switches,
    /// where re-activation rewrites the marker).
    pub fn retire_document_after_switch(
        &self,
        doc_id: DocumentId,
        generation: &str,
    ) -> Result<(), StorageError> {
        if generation.trim().is_empty() {
            return Err(StorageError::Core(CoreError::RecoveryError(
                "session generation must not be empty".to_string(),
            )));
        }
        let doc_lock = self.lock_for_doc(doc_id);
        let _guard = doc_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(meta) = self.read_active_meta()?
            && meta.document_id == doc_id
        {
            // Still the active document: the singleton metadata is
            // authoritative and the generation must match it exactly.
            self.require_generation(doc_id, generation)?;
        } else {
            // Switched away (or no active metadata): the singleton meta
            // no longer records this document's generation, so verify the
            // caller's captured generation against the marker recorded in
            // this document's own recovery directory at activation.
            // Missing/mismatched marker fails closed: evidence preserved.
            match self.read_recorded_generation(doc_id)? {
                Some(recorded) if recorded == generation => {}
                _ => {
                    return Err(StorageError::Core(CoreError::RecoveryError(format!(
                        "stale or unverifiable session generation for document {doc_id}; \
                         after-switch retirement was not applied"
                    ))));
                }
            }
        }
        self.delete_document_recovery(doc_id)
    }

    fn assets_dir(&self, doc_id: DocumentId) -> PathBuf {
        self.doc_dir(doc_id).join("assets")
    }

    /// Persists embedded archive assets alongside the document's recovery directory so saves and
    /// crash recoveries never strip untouched binary payloads. Stages into a temporary directory
    /// and swaps into place so an interrupted open never leaves the prior staged set erased.
    pub fn stage_assets(
        &self,
        doc_id: DocumentId,
        assets: &BTreeMap<String, (String, Vec<u8>)>,
    ) -> Result<(), StorageError> {
        let dir = self.assets_dir(doc_id);
        if assets.is_empty() {
            // Swap-aside-then-delete (same state machine as the non-empty
            // path): an interruption leaves either the previous valid set
            // (backup) or the completed empty set — never a torn directory.
            if dir.exists() {
                let backup_dir = self
                    .doc_dir(doc_id)
                    .join(format!("assets.backup-{}", now_unix_ms()));
                if backup_dir.exists() {
                    fs::remove_dir_all(&backup_dir)?;
                }
                fs::rename(&dir, &backup_dir)?;
                fs::remove_dir_all(&backup_dir)?;
            }
            self.cleanup_stale_asset_dirs(doc_id);
            return Ok(());
        }

        let doc_dir = self.doc_dir(doc_id);
        fs::create_dir_all(&doc_dir)?;
        let ts = now_unix_ms();
        let staging_dir = doc_dir.join(format!("assets.staging-{ts}"));
        if staging_dir.exists() {
            fs::remove_dir_all(&staging_dir)?;
        }
        fs::create_dir_all(&staging_dir)?;

        let write_result: Result<(), StorageError> = (|| {
            let mut index = BTreeMap::new();
            for (mime_type, bytes) in assets.values() {
                let digest = sha256_hex(bytes);
                atomic_write_bytes(&staging_dir.join(&digest), bytes)?;
                index.insert(
                    digest.clone(),
                    AssetManifestEntry {
                        sha256: digest,
                        mime_type: mime_type.clone(),
                        byte_len: bytes.len() as u64,
                    },
                );
            }
            let index_bytes = serde_json::to_vec_pretty(&index)?;
            atomic_write_bytes(&staging_dir.join("index.json"), &index_bytes)?;
            Ok(())
        })();
        if let Err(err) = write_result {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(err);
        }

        let backup_dir = doc_dir.join(format!("assets.backup-{ts}"));
        if backup_dir.exists() {
            let _ = fs::remove_dir_all(&backup_dir);
        }
        let had_existing = dir.exists();
        if had_existing {
            fs::rename(&dir, &backup_dir)?;
        }
        if let Err(err) = fs::rename(&staging_dir, &dir) {
            if had_existing && backup_dir.exists() {
                let _ = fs::rename(&backup_dir, &dir);
            }
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(StorageError::Io(err));
        }
        if backup_dir.exists() {
            let _ = fs::remove_dir_all(&backup_dir);
        }
        self.cleanup_stale_asset_dirs(doc_id);
        Ok(())
    }

    /// Removes superseded staging/backup generations after a new asset set
    /// has been activated. Best-effort: failures are logged, never fatal,
    /// and never touch the activated `assets/` directory.
    fn cleanup_stale_asset_dirs(&self, doc_id: DocumentId) {
        let doc_dir = self.doc_dir(doc_id);
        for prefix in ["assets.staging-", "assets.backup-"] {
            for stale in list_asset_generation_dirs(&doc_dir, prefix) {
                if let Err(err) = fs::remove_dir_all(&stale) {
                    eprintln!(
                        "vekta recovery: failed to clean stale asset generation '{}': {err}",
                        stale.display()
                    );
                }
            }
        }
    }

    /// Loads staged embedded assets, resolving crash-interrupted staging
    /// states deterministically:
    /// 1. `assets/` itself, fully validated;
    /// 2. otherwise the newest valid `assets.backup-*` (previous activated set);
    /// 3. otherwise the newest valid `assets.staging-*`, adopted by rename
    ///    (a fully written but never-activated set);
    /// 4. otherwise an explicit error if any generation exists (assets were
    ///    expected but none is recoverable — never a silent empty result);
    /// 5. otherwise (nothing was ever staged) an empty map.
    ///
    /// Directory renames are atomic on the same Windows volume; they do
    /// not by themselves guarantee power-loss durability of file contents.
    pub fn load_staged_assets(
        &self,
        doc_id: DocumentId,
    ) -> Result<BTreeMap<String, (String, Vec<u8>)>, StorageError> {
        let doc_dir = self.doc_dir(doc_id);
        let dir = self.assets_dir(doc_id);
        let backups = list_asset_generation_dirs(&doc_dir, "assets.backup-");
        let stagings = list_asset_generation_dirs(&doc_dir, "assets.staging-");

        match load_assets_from_dir(&dir) {
            Ok(map) => Ok(map),
            Err(current_err) => {
                for candidate in &backups {
                    if let Ok(map) = load_assets_from_dir(candidate) {
                        eprintln!(
                            "vekta recovery: recovered staged assets from backup {}",
                            candidate.display()
                        );
                        return Ok(map);
                    }
                }
                for candidate in &stagings {
                    if let Ok(map) = load_assets_from_dir(candidate) {
                        self.adopt_staged_assets(candidate, &dir, &doc_dir);
                        eprintln!(
                            "vekta recovery: adopted completed staged assets from {}",
                            candidate.display()
                        );
                        return Ok(map);
                    }
                }
                if dir.exists() || !backups.is_empty() || !stagings.is_empty() {
                    return Err(current_err);
                }
                Ok(BTreeMap::new())
            }
        }
    }

    fn adopt_staged_assets(&self, staging: &Path, dir: &Path, doc_dir: &Path) {
        let adopt = |dir: &Path| -> Result<(), StorageError> {
            if dir.exists() {
                let backup = doc_dir.join(format!("assets.backup-{}", now_unix_ms()));
                fs::rename(dir, &backup)?;
            }
            fs::rename(staging, dir)?;
            Ok(())
        };
        if let Err(err) = adopt(dir) {
            eprintln!(
                "vekta recovery: failed to adopt staged assets '{}': {err}",
                staging.display()
            );
        }
    }

    fn load_bundle_for_doc(
        &self,
        doc_id: DocumentId,
    ) -> Result<Option<PendingRecoveryBundle>, StorageError> {
        let snap_path = self.snapshot_path(doc_id);
        if !snap_path.exists() {
            return Ok(None);
        }
        let snapshot_bytes =
            read_bounded(&snap_path, MAX_RECOVERY_SNAPSHOT_BYTES, "recovery snapshot")?;
        let snapshot: RecoverySnapshot = parse_recovery_snapshot_bytes(&snapshot_bytes)?;
        if snapshot.document_id != doc_id {
            return Err(StorageError::Core(CoreError::RecoveryError(
                "recovery snapshot document_id does not match its directory".to_string(),
            )));
        }
        // PR 4C: scene validity is the degraded-eligibility floor. An
        // invalid scene is never eligible and keeps the existing corrupt
        // handling (upstream quarantine) unchanged.
        snapshot.validate_scene().map_err(StorageError::Core)?;
        let eligibility = snapshot
            .degraded_eligibility()
            .map_err(StorageError::Core)?;

        let journal_path = self.journal_path(doc_id);
        let parsed = if journal_path.exists() {
            let journal_bytes = read_bounded(
                &journal_path,
                MAX_RECOVERY_JOURNAL_BYTES,
                "recovery journal",
            )?;
            match parse_recovery_journal_bytes_checked(&journal_bytes) {
                Ok(parsed) => parsed.records,
                Err(parse_err) => {
                    let reason = if matches!(parse_err, CoreError::RecoveryBudgetExhausted { .. }) {
                        vekta_core::DegradedRecoveryReason::BudgetExhausted
                    } else {
                        vekta_core::DegradedRecoveryReason::JournalInvalid
                    };
                    return self.prepare_degraded_bundle(&snapshot, reason, &snapshot_bytes);
                }
            }
        } else {
            Vec::new()
        };

        match EditorSession::from_recovery(snapshot.clone(), &parsed) {
            Ok(_) => {}
            Err(full_err) => {
                let reason = match eligibility {
                    vekta_core::DegradedEligibility::Degraded(reason) => reason,
                    vekta_core::DegradedEligibility::FullRecoveryIntact => {
                        if matches!(full_err, CoreError::RecoveryBudgetExhausted { .. }) {
                            vekta_core::DegradedRecoveryReason::BudgetExhausted
                        } else {
                            vekta_core::DegradedRecoveryReason::JournalInvalid
                        }
                    }
                };
                return self.prepare_degraded_bundle(&snapshot, reason, &snapshot_bytes);
            }
        }

        let mut clean_journal_text = String::new();
        for rec in &parsed {
            clean_journal_text.push_str(&serde_json::to_string(rec)?);
            clean_journal_text.push('\n');
        }

        let has_newer_records = parsed
            .iter()
            .any(|r| r.resulting_revision > snapshot.document.revision);
        let snapshot_is_dirty = snapshot.saved_undo_depth != Some(snapshot.undo_stack.len());

        if !has_newer_records && !snapshot_is_dirty {
            return Ok(None);
        }

        Ok(Some(PendingRecoveryBundle {
            document_id: doc_id,
            file_path: snapshot.file_path.clone(),
            snapshot,
            journal_text: clean_journal_text,
            degraded: None,
        }))
    }

    /// Prepares a degraded (snapshot-only) recovery bundle under a fresh
    /// document identity (PR 4C design §3): verifies and transfers the
    /// required assets first, then writes the rewritten snapshot under
    /// the new id. The original snapshot/journal/assets are never
    /// modified. Activation is deliberately left to the frontend's
    /// consent path, so a declined prompt leaves only an inert,
    /// scan-invisible orphan directory (cleaned on the next prep).
    fn prepare_degraded_bundle(
        &self,
        snapshot: &RecoverySnapshot,
        reason: vekta_core::DegradedRecoveryReason,
        snapshot_bytes: &[u8],
    ) -> Result<Option<PendingRecoveryBundle>, StorageError> {
        let original_id = snapshot.document_id;
        self.cleanup_orphaned_degraded_preps(original_id);

        // Assets are part of the document's current state: if they cannot
        // be located and verified, degradation aborts and the original
        // error path (upstream) preserves evidence as corrupt-class.
        let assets = self.load_staged_assets(original_id)?;

        let new_id = DocumentId::new();
        self.stage_assets(new_id, &assets)?;

        let degraded_snapshot = snapshot.degraded_snapshot(new_id);
        degraded_snapshot.validate()?;
        let degraded_bytes = serde_json::to_vec(&degraded_snapshot)?;
        if degraded_bytes.len() > MAX_RECOVERY_SNAPSHOT_BYTES {
            return Err(StorageError::Core(CoreError::RecoveryError(format!(
                "recovery snapshot exceeds the maximum size of {MAX_RECOVERY_SNAPSHOT_BYTES} bytes"
            ))));
        }
        let new_dir = self.doc_dir(new_id);
        fs::create_dir_all(&new_dir)?;
        atomic_write_bytes(&self.snapshot_path(new_id), &degraded_bytes)?;
        // Marker distinguishes prep orphans (declined prompts) from real
        // recovery directories for cleanup; removed with the directory.
        atomic_write_bytes(
            &new_dir.join("degraded-prep.json"),
            original_id.to_string().as_bytes(),
        )?;

        eprintln!(
            "vekta recovery: prepared degraded snapshot-only recovery for {original_id} -> {new_id} ({reason:?})"
        );
        Ok(Some(PendingRecoveryBundle {
            document_id: new_id,
            file_path: snapshot.file_path.clone(),
            snapshot: degraded_snapshot,
            journal_text: String::new(),
            degraded: Some(DegradedRecoveryInfo {
                reason,
                original_document_id: original_id,
                original_revision: snapshot.document.revision,
                original_snapshot_sha256: sha256_hex(snapshot_bytes),
            }),
        }))
    }

    /// Removes orphaned degraded-preparation directories from earlier
    /// declined prompts: directories carrying the prep marker that are
    /// neither the keep id nor the active-meta id. Best-effort.
    fn cleanup_orphaned_degraded_preps(&self, keep_id: DocumentId) {
        let active_id = self
            .read_active_meta()
            .ok()
            .flatten()
            .map(|meta| meta.document_id);
        let Ok(entries) = fs::read_dir(&self.root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Ok(id) = serde_json::from_str::<DocumentId>(&format!("\"{name}\"")) else {
                continue;
            };
            if id == keep_id || active_id == Some(id) {
                continue;
            }
            if !path.join("degraded-prep.json").exists() {
                continue;
            }
            if let Err(err) = fs::remove_dir_all(&path) {
                eprintln!(
                    "vekta recovery: failed to clean orphaned degraded prep '{}': {err}",
                    path.display()
                );
            }
        }
    }

    /// Retires original recovery evidence after degraded recovery, only
    /// when the recovered document is independently durable (its new
    /// recovery snapshot exists and fully validates) and the original
    /// snapshot file is byte-identical to preparation time. Refuses —
    /// preserving evidence — on any mismatch or missing durability.
    /// Caller (frontend) must additionally have obtained explicit user
    /// confirmation before invoking this.
    pub fn retire_original_evidence(
        &self,
        original_id: DocumentId,
        expected_snapshot_sha256: &str,
        new_id: DocumentId,
    ) -> Result<(), StorageError> {
        if original_id == new_id {
            return Err(StorageError::Core(CoreError::RecoveryError(
                "original and recovered document ids must differ".to_string(),
            )));
        }
        // Independent durability: the recovered identity has a complete,
        // fully-valid recovery checkpoint on disk (disk_snapshot
        // validates scene + history).
        self.disk_snapshot(new_id)?.ok_or_else(|| {
            StorageError::Core(CoreError::RecoveryError(
                "recovered document has no durable recovery checkpoint".to_string(),
            ))
        })?;

        let original_bytes = read_bounded(
            &self.snapshot_path(original_id),
            MAX_RECOVERY_SNAPSHOT_BYTES,
            "recovery snapshot",
        )?;
        if sha256_hex(&original_bytes) != expected_snapshot_sha256 {
            return Err(StorageError::Core(CoreError::RecoveryError(
                "original recovery evidence changed since degraded preparation; \
                 refusing retirement"
                    .to_string(),
            )));
        }
        let dir = self.doc_dir(original_id);
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        Ok(())
    }

    fn quarantine_corrupt_path(&self, path: &Path) {
        if !path.exists() {
            return;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return;
        };
        let ts = now_unix_ms();
        let mut candidate = path.with_file_name(format!("corrupt-{name}-{ts}"));
        let mut counter = 1u32;
        while candidate.exists() {
            candidate = path.with_file_name(format!("corrupt-{name}-{ts}-{counter}"));
            counter = counter.saturating_add(1);
        }
        if let Err(err) = fs::rename(path, &candidate) {
            eprintln!(
                "vekta recovery: failed to quarantine '{}': {err}",
                path.display()
            );
        } else {
            eprintln!(
                "vekta recovery: quarantined corrupt entry '{}' to '{}'",
                path.display(),
                candidate.display()
            );
        }
    }

    /// Checks whether an unretired crash recovery session exists on startup, preferring
    /// `active.json` and falling back to scanning `recovery/<doc_id>/snapshot.json` so a
    /// concurrent session cannot hide another recoverable document. Corrupt entries are
    /// quarantined in place and reported if no healthy recovery is available.
    pub fn check_pending_recovery(&self) -> Result<Option<PendingRecoveryBundle>, StorageError> {
        let mut first_corrupt_error = None;
        let active_path = self.active_meta_path();
        if active_path.exists() {
            match read_bounded(
                &active_path,
                MAX_RECOVERY_ACTIVE_META_BYTES,
                "active recovery metadata",
            )
            .and_then(|bytes| {
                serde_json::from_slice::<ActiveRecoveryMeta>(&bytes).map_err(StorageError::from)
            }) {
                Ok(meta) => match self.load_bundle_for_doc(meta.document_id) {
                    Ok(Some(bundle)) => return Ok(Some(bundle)),
                    Ok(None) => {}
                    Err(error) => {
                        // Budget exhaustion is not corruption: preserve the
                        // evidence in place (deterministically re-reported on
                        // every attempt) instead of quarantining it away.
                        let over_budget = matches!(
                            error,
                            StorageError::Core(CoreError::RecoveryBudgetExhausted { .. })
                        );
                        first_corrupt_error = Some(error);
                        if !over_budget {
                            self.quarantine_corrupt_path(&self.doc_dir(meta.document_id));
                            self.quarantine_corrupt_path(&active_path);
                        }
                    }
                },
                Err(error) => {
                    first_corrupt_error = Some(error);
                    self.quarantine_corrupt_path(&active_path);
                }
            }
        }

        if let Ok(entries) = fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                if !entry.path().is_dir() {
                    continue;
                }
                if let Some(name) = entry.file_name().to_str()
                    && let Ok(doc_id) = serde_json::from_str::<DocumentId>(&format!("\"{name}\""))
                {
                    match self.load_bundle_for_doc(doc_id) {
                        Ok(Some(bundle)) => return Ok(Some(bundle)),
                        Ok(None) => {}
                        Err(error) => {
                            let over_budget = matches!(
                                error,
                                StorageError::Core(CoreError::RecoveryBudgetExhausted { .. })
                            );
                            if first_corrupt_error.is_none() {
                                first_corrupt_error = Some(error);
                            }
                            if !over_budget {
                                self.quarantine_corrupt_path(&entry.path());
                            }
                        }
                    }
                }
            }
        }

        if let Some(error) = first_corrupt_error {
            Err(error)
        } else {
            Ok(None)
        }
    }
}

fn compute_contiguous_revision(base_rev: u64, pairs: &[(u64, u64)]) -> u64 {
    let mut sorted = pairs.to_vec();
    sorted.sort_unstable();
    let mut current = base_rev;
    for (b, r) in sorted {
        if r <= current {
            continue;
        }
        if b == current {
            current = r;
        } else if b > current {
            break;
        }
    }
    current
}
