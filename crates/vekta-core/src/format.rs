use std::collections::BTreeMap;
use std::io::{Read, Seek, Write};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::ZipArchive;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::command::{InverseAction, Transaction};
use crate::error::CoreError;
use crate::model::{CURRENT_DOCUMENT_SCHEMA_VERSION, Document, DocumentId, NodeId, TransactionId};

/// Current `.vekta` container format version.
pub const VEKTA_FORMAT_VERSION: u32 = 2;
pub const MIN_SUPPORTED_VEKTA_FORMAT_VERSION: u32 = 1;

pub const MANIFEST_ENTRY_PATH: &str = "manifest.json";
pub const SCENE_ENTRY_PATH: &str = "scene.json";
pub const ASSETS_ENTRY_PREFIX: &str = "assets/";

/// Hard decompression limits to guard against crafted/zip-bomb `.vekta` archives.
pub const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
pub const MAX_SCENE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_ASSET_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_TOTAL_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

/// Metadata stored in `manifest.json` inside a `.vekta` archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VektaManifest {
    pub format_version: u32,
    pub app_version: String,
    pub document_id: DocumentId,
    pub title: String,
    pub saved_revision: u64,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
    #[serde(default)]
    pub assets: BTreeMap<String, AssetManifestEntry>,
}

/// Content-addressed asset metadata in `manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetManifestEntry {
    pub sha256: String,
    pub mime_type: String,
    pub byte_len: u64,
}

/// In-memory representation of a `.vekta` archive package.
#[derive(Debug, Clone, PartialEq)]
pub struct VektaPackage {
    pub manifest: VektaManifest,
    pub document: Document,
    /// Embedded asset payloads keyed by lowercase SHA-256 hex digest.
    pub assets: BTreeMap<String, Vec<u8>>,
}

impl VektaPackage {
    /// Creates a package from a document and optional embedded assets.
    #[must_use]
    pub fn from_document(
        document: Document,
        app_version: impl Into<String>,
        created_at_unix_ms: u64,
        updated_at_unix_ms: u64,
        assets: BTreeMap<String, (String, Vec<u8>)>,
    ) -> Self {
        let mut manifest_assets = BTreeMap::new();
        let mut raw_assets = BTreeMap::new();
        for (_key, (mime_type, bytes)) in assets {
            let digest = sha256_hex(&bytes);
            manifest_assets.insert(
                digest.clone(),
                AssetManifestEntry {
                    sha256: digest.clone(),
                    mime_type,
                    byte_len: bytes.len() as u64,
                },
            );
            raw_assets.insert(digest, bytes);
        }
        let manifest = VektaManifest {
            format_version: VEKTA_FORMAT_VERSION,
            app_version: app_version.into(),
            document_id: document.id,
            title: document.title.clone(),
            saved_revision: document.revision,
            created_at_unix_ms,
            updated_at_unix_ms,
            assets: manifest_assets,
        };
        Self {
            manifest,
            document,
            assets: raw_assets,
        }
    }
}

/// Computes lowercase hex SHA-256 digest for asset content addressing.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Writes a `.vekta` ZIP archive from raw JSON `manifest`/`scene` values and asset payloads.
/// Useful for constructing legacy `v1` fixture archives in compatibility tests.
pub fn write_vekta_archive_json<W: Write + Seek>(
    writer: W,
    manifest: &serde_json::Value,
    scene: &serde_json::Value,
    assets: &BTreeMap<String, Vec<u8>>,
) -> Result<(), CoreError> {
    let mut zip = ZipWriter::new(writer);
    let json_opts =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let asset_opts =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);

    zip.start_file(MANIFEST_ENTRY_PATH, json_opts)?;
    zip.write_all(&serde_json::to_vec_pretty(manifest)?)?;

    zip.start_file(SCENE_ENTRY_PATH, json_opts)?;
    zip.write_all(&serde_json::to_vec_pretty(scene)?)?;

    for (digest, bytes) in assets {
        zip.start_file(format!("{ASSETS_ENTRY_PREFIX}{digest}"), asset_opts)?;
        zip.write_all(bytes)?;
    }

    zip.finish()?;
    Ok(())
}

/// Writes a `.vekta` ZIP archive containing `manifest.json`, `scene.json`, and `assets/<sha256>`.
pub fn write_vekta_archive<W: Write + Seek>(
    writer: W,
    pkg: &VektaPackage,
) -> Result<(), CoreError> {
    pkg.document.validate()?;
    let mut zip = ZipWriter::new(writer);
    let json_opts =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let asset_opts =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);

    let manifest_bytes = serde_json::to_vec_pretty(&pkg.manifest)?;
    if manifest_bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(CoreError::InvalidArchive(format!(
            "{MANIFEST_ENTRY_PATH} exceeds maximum allowed size ({MAX_MANIFEST_BYTES} bytes)"
        )));
    }
    let mut total_bytes = manifest_bytes.len() as u64;
    if total_bytes > MAX_TOTAL_ARCHIVE_BYTES {
        return Err(CoreError::InvalidArchive(format!(
            "archive payload exceeds maximum allowed size ({MAX_TOTAL_ARCHIVE_BYTES} bytes)"
        )));
    }
    zip.start_file(MANIFEST_ENTRY_PATH, json_opts)?;
    zip.write_all(&manifest_bytes)?;

    let scene_bytes = serde_json::to_vec_pretty(&pkg.document)?;
    if scene_bytes.len() as u64 > MAX_SCENE_BYTES {
        return Err(CoreError::InvalidArchive(format!(
            "{SCENE_ENTRY_PATH} exceeds maximum allowed size ({MAX_SCENE_BYTES} bytes)"
        )));
    }
    total_bytes = total_bytes
        .checked_add(scene_bytes.len() as u64)
        .filter(|&sum| sum <= MAX_TOTAL_ARCHIVE_BYTES)
        .ok_or_else(|| {
            CoreError::InvalidArchive(format!(
                "archive payload exceeds maximum allowed size ({MAX_TOTAL_ARCHIVE_BYTES} bytes)"
            ))
        })?;
    zip.start_file(SCENE_ENTRY_PATH, json_opts)?;
    zip.write_all(&scene_bytes)?;

    for (digest, bytes) in &pkg.assets {
        let actual = sha256_hex(bytes);
        if actual != *digest {
            return Err(CoreError::AssetIntegrityMismatch {
                sha256: digest.clone(),
            });
        }
        if bytes.len() as u64 > MAX_ASSET_BYTES {
            return Err(CoreError::InvalidArchive(format!(
                "asset '{digest}' exceeds maximum allowed size ({MAX_ASSET_BYTES} bytes)"
            )));
        }
        let entry_path = format!("{ASSETS_ENTRY_PREFIX}{digest}");
        total_bytes = total_bytes
            .checked_add(bytes.len() as u64)
            .filter(|&sum| sum <= MAX_TOTAL_ARCHIVE_BYTES)
            .ok_or_else(|| {
                CoreError::InvalidArchive(format!(
                    "archive payload exceeds maximum allowed size ({MAX_TOTAL_ARCHIVE_BYTES} bytes)"
                ))
            })?;
        zip.start_file(entry_path, asset_opts)?;
        zip.write_all(bytes)?;
    }

    zip.finish()?;
    Ok(())
}

fn read_zip_entry_bounded<R: Read>(
    entry: zip::read::ZipFile<'_, R>,
    max_entry_bytes: u64,
    total_remaining: &mut u64,
    entry_label: &str,
) -> Result<Vec<u8>, CoreError> {
    let effective_limit = max_entry_bytes.min(*total_remaining);
    if entry.size() > effective_limit {
        return Err(CoreError::InvalidArchive(format!(
            "{entry_label} exceeds maximum allowed uncompressed size ({effective_limit} bytes)"
        )));
    }
    let mut buf = Vec::new();
    let mut limited = entry.take(effective_limit.saturating_add(1));
    limited.read_to_end(&mut buf)?;
    if buf.len() as u64 > effective_limit {
        return Err(CoreError::InvalidArchive(format!(
            "{entry_label} exceeded maximum allowed uncompressed size ({effective_limit} bytes)"
        )));
    }
    *total_remaining = total_remaining.saturating_sub(buf.len() as u64);
    Ok(buf)
}

/// Reads and validates a `.vekta` ZIP archive, enforcing manifest version checks, decompression
/// size limits, and migrations.
pub fn read_vekta_archive<R: Read + Seek>(reader: R) -> Result<VektaPackage, CoreError> {
    let mut archive = ZipArchive::new(reader)?;
    let mut total_remaining = MAX_TOTAL_ARCHIVE_BYTES;

    let manifest: VektaManifest = {
        let file = archive
            .by_name(MANIFEST_ENTRY_PATH)
            .map_err(|_| CoreError::InvalidArchive("missing manifest.json".to_string()))?;
        let buf = read_zip_entry_bounded(
            file,
            MAX_MANIFEST_BYTES,
            &mut total_remaining,
            "manifest.json",
        )?;
        serde_json::from_slice(&buf)?
    };

    if manifest.format_version > VEKTA_FORMAT_VERSION {
        return Err(CoreError::UnsupportedNewerFormat {
            found: manifest.format_version,
            max_supported: VEKTA_FORMAT_VERSION,
        });
    }
    if manifest.format_version < MIN_SUPPORTED_VEKTA_FORMAT_VERSION {
        return Err(CoreError::UnsupportedOlderFormat {
            found: manifest.format_version,
            min_supported: MIN_SUPPORTED_VEKTA_FORMAT_VERSION,
        });
    }

    let raw_scene: serde_json::Value = {
        let file = archive
            .by_name(SCENE_ENTRY_PATH)
            .map_err(|_| CoreError::InvalidArchive("missing scene.json".to_string()))?;
        let buf =
            read_zip_entry_bounded(file, MAX_SCENE_BYTES, &mut total_remaining, "scene.json")?;
        serde_json::from_slice(&buf)?
    };

    let document = migrate_scene_value(manifest.format_version, raw_scene)?;

    if document.id != manifest.document_id || document.revision != manifest.saved_revision {
        return Err(CoreError::InvalidArchive(
            "manifest and scene identity or revision differ".into(),
        ));
    }
    let mut assets = BTreeMap::new();
    for digest in manifest.assets.keys() {
        let entry_path = format!("{ASSETS_ENTRY_PREFIX}{digest}");
        let file = archive.by_name(&entry_path).map_err(|_| {
            CoreError::InvalidArchive(format!("missing embedded asset {entry_path}"))
        })?;
        let bytes =
            read_zip_entry_bounded(file, MAX_ASSET_BYTES, &mut total_remaining, &entry_path)?;
        let actual = sha256_hex(&bytes);
        if actual != *digest {
            return Err(CoreError::AssetIntegrityMismatch {
                sha256: digest.clone(),
            });
        }
        assets.insert(digest.clone(), bytes);
    }

    Ok(VektaPackage {
        manifest,
        document,
        assets,
    })
}

/// Applies explicit format migrations before deserializing into the current `Document`.
pub fn migrate_scene_value(
    format_version: u32,
    raw_scene: serde_json::Value,
) -> Result<Document, CoreError> {
    match format_version {
        1 => {
            let mut doc: Document = serde_json::from_value(raw_scene)?;
            if doc.schema_version > CURRENT_DOCUMENT_SCHEMA_VERSION {
                return Err(CoreError::UnsupportedNewerFormat {
                    found: doc.schema_version,
                    max_supported: CURRENT_DOCUMENT_SCHEMA_VERSION,
                });
            }
            if doc.pages.is_empty() {
                return Err(CoreError::InvalidArchive(
                    "v1 scene contains no pages".to_string(),
                ));
            }
            doc.schema_version = CURRENT_DOCUMENT_SCHEMA_VERSION;
            doc.validate()?;
            Ok(doc)
        }
        2 => {
            let doc: Document = serde_json::from_value(raw_scene)?;
            if doc.schema_version > CURRENT_DOCUMENT_SCHEMA_VERSION {
                return Err(CoreError::UnsupportedNewerFormat {
                    found: doc.schema_version,
                    max_supported: CURRENT_DOCUMENT_SCHEMA_VERSION,
                });
            }
            if doc.pages.is_empty() {
                return Err(CoreError::InvalidArchive(
                    "v2 scene contains no pages".to_string(),
                ));
            }
            doc.validate()?;
            Ok(doc)
        }
        v if v > VEKTA_FORMAT_VERSION => Err(CoreError::UnsupportedNewerFormat {
            found: v,
            max_supported: VEKTA_FORMAT_VERSION,
        }),
        v => Err(CoreError::UnsupportedOlderFormat {
            found: v,
            min_supported: MIN_SUPPORTED_VEKTA_FORMAT_VERSION,
        }),
    }
}

/// History entry serialized in recovery snapshots so undo/redo survives crash recovery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub label: String,
    pub forward: Transaction,
    pub(crate) inverse: Vec<InverseAction>,
}

/// Base recovery snapshot stored for untitled or modified sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecoverySnapshot {
    pub document_id: DocumentId,
    pub file_path: Option<String>,
    #[serde(default)]
    pub created_at_unix_ms: Option<u64>,
    #[serde(default)]
    pub active_page: Option<NodeId>,
    pub document: Document,
    pub undo_stack: Vec<HistoryEntry>,
    pub redo_stack: Vec<HistoryEntry>,
    pub saved_undo_depth: Option<usize>,
}

/// Action kind recorded in a JSONL recovery journal record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecoveryRecordKind {
    ApplyTransaction { transaction: Transaction },
    Undo,
    Redo,
}

/// One append-only JSONL record written when a transaction, undo, or redo commits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecoveryRecord {
    pub document_id: DocumentId,
    pub transaction_id: TransactionId,
    pub base_revision: u64,
    pub resulting_revision: u64,
    pub action: RecoveryRecordKind,
}

/// Result of parsing a JSONL recovery journal, indicating whether an incomplete final record
/// was discarded.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedRecoveryJournal {
    pub records: Vec<RecoveryRecord>,
    pub truncated_tail: bool,
}

/// Parses JSONL recovery journal bytes, tolerating only an incomplete final record
/// (including a partial UTF-8 sequence cut mid-character before an unexpected termination).
pub fn parse_recovery_journal_bytes_checked(
    bytes: &[u8],
) -> Result<ParsedRecoveryJournal, CoreError> {
    let raw_lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
    let mut records = Vec::with_capacity(raw_lines.len());
    let mut truncated_tail = false;

    for (idx, line) in raw_lines.iter().enumerate() {
        let trimmed = line.trim_ascii();
        if trimmed.is_empty() {
            continue;
        }
        let parsed = std::str::from_utf8(trimmed)
            .map_err(|e| format!("invalid UTF-8: {e}"))
            .and_then(|s| serde_json::from_str::<RecoveryRecord>(s).map_err(|e| e.to_string()));
        match parsed {
            Ok(rec) => records.push(rec),
            Err(err) => {
                let is_unterminated_last_line = idx + 1 == raw_lines.len();
                if is_unterminated_last_line {
                    // Ignore an incomplete final record (including partial UTF-8) left by an
                    // interrupted write without a trailing newline.
                    truncated_tail = true;
                    break;
                }
                return Err(CoreError::RecoveryError(format!(
                    "corrupt recovery record at line {}: {err}",
                    idx + 1
                )));
            }
        }
    }

    if !bytes.is_empty() && !bytes.ends_with(b"\n") && !truncated_tail {
        // Complete JSON line without trailing newline: treat as needing newline normalization before append.
        truncated_tail = true;
    }

    Ok(ParsedRecoveryJournal {
        records,
        truncated_tail,
    })
}

/// Parses JSONL recovery journal lines, tolerating only an incomplete final record
/// (e.g. a partial line written right before an unexpected termination).
pub fn parse_recovery_journal_checked(content: &str) -> Result<ParsedRecoveryJournal, CoreError> {
    parse_recovery_journal_bytes_checked(content.as_bytes())
}

/// Parses JSONL recovery journal lines, tolerating only an incomplete final record.
pub fn parse_recovery_journal(content: &str) -> Result<Vec<RecoveryRecord>, CoreError> {
    Ok(parse_recovery_journal_checked(content)?.records)
}
