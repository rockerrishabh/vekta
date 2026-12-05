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
use crate::model::{CURRENT_DOCUMENT_SCHEMA_VERSION, Document, DocumentId, TransactionId};

/// Current `.vekta` container format version.
pub const VEKTA_FORMAT_VERSION: u32 = 1;
pub const MIN_SUPPORTED_VEKTA_FORMAT_VERSION: u32 = 1;

pub const MANIFEST_ENTRY_PATH: &str = "manifest.json";
pub const SCENE_ENTRY_PATH: &str = "scene.json";
pub const ASSETS_ENTRY_PREFIX: &str = "assets/";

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

/// Writes a `.vekta` ZIP archive containing `manifest.json`, `scene.json`, and `assets/<sha256>`.
pub fn write_vekta_archive<W: Write + Seek>(
    writer: W,
    pkg: &VektaPackage,
) -> Result<(), CoreError> {
    let mut zip = ZipWriter::new(writer);
    let json_opts =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let asset_opts =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);

    let manifest_bytes = serde_json::to_vec_pretty(&pkg.manifest)?;
    zip.start_file(MANIFEST_ENTRY_PATH, json_opts)?;
    zip.write_all(&manifest_bytes)?;

    let scene_bytes = serde_json::to_vec_pretty(&pkg.document)?;
    zip.start_file(SCENE_ENTRY_PATH, json_opts)?;
    zip.write_all(&scene_bytes)?;

    for (digest, bytes) in &pkg.assets {
        let actual = sha256_hex(bytes);
        if actual != *digest {
            return Err(CoreError::AssetIntegrityMismatch {
                sha256: digest.clone(),
            });
        }
        let entry_path = format!("{ASSETS_ENTRY_PREFIX}{digest}");
        zip.start_file(entry_path, asset_opts)?;
        zip.write_all(bytes)?;
    }

    zip.finish()?;
    Ok(())
}

/// Reads and validates a `.vekta` ZIP archive, enforcing manifest version checks and migrations.
pub fn read_vekta_archive<R: Read + Seek>(reader: R) -> Result<VektaPackage, CoreError> {
    let mut archive = ZipArchive::new(reader)?;

    let manifest: VektaManifest = {
        let mut file = archive
            .by_name(MANIFEST_ENTRY_PATH)
            .map_err(|_| CoreError::InvalidArchive("missing manifest.json".to_string()))?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)?;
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
        let mut file = archive
            .by_name(SCENE_ENTRY_PATH)
            .map_err(|_| CoreError::InvalidArchive("missing scene.json".to_string()))?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)?;
        serde_json::from_slice(&buf)?
    };

    let document = migrate_scene_value(manifest.format_version, raw_scene)?;

    let mut assets = BTreeMap::new();
    for digest in manifest.assets.keys() {
        let entry_path = format!("{ASSETS_ENTRY_PREFIX}{digest}");
        let mut file = archive.by_name(&entry_path).map_err(|_| {
            CoreError::InvalidArchive(format!("missing embedded asset {entry_path}"))
        })?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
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
            let doc: Document = serde_json::from_value(raw_scene)?;
            if doc.schema_version > CURRENT_DOCUMENT_SCHEMA_VERSION {
                return Err(CoreError::UnsupportedNewerFormat {
                    found: doc.schema_version,
                    max_supported: CURRENT_DOCUMENT_SCHEMA_VERSION,
                });
            }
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

/// Parses JSONL recovery journal lines, tolerating only an incomplete final record
/// (e.g. a partial line written right before an unexpected termination).
pub fn parse_recovery_journal(content: &str) -> Result<Vec<RecoveryRecord>, CoreError> {
    let raw_lines: Vec<&str> = content.lines().collect();
    let mut records = Vec::with_capacity(raw_lines.len());
    for (idx, line) in raw_lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<RecoveryRecord>(trimmed) {
            Ok(rec) => records.push(rec),
            Err(err) => {
                let is_last_non_empty = raw_lines[idx + 1..]
                    .iter()
                    .all(|rest| rest.trim().is_empty());
                if is_last_non_empty {
                    // Ignore an incomplete final record left by an interrupted write.
                    break;
                }
                return Err(CoreError::RecoveryError(format!(
                    "corrupt recovery record at line {}: {err}",
                    idx + 1
                )));
            }
        }
    }
    Ok(records)
}
