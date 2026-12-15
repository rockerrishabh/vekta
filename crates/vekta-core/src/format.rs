use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, Write};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::ZipArchive;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::command::{COMMAND_SCHEMA_VERSION, EditorCommand, InverseAction, Transaction};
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
pub const MAX_RECOVERY_SNAPSHOT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_RECOVERY_JOURNAL_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_RECOVERY_BUNDLE_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_RECOVERY_RECORDS: usize = 100_000;
pub const MAX_RECOVERY_HISTORY_ENTRIES: usize = 100_000;
pub const MAX_RECOVERY_COMMANDS_PER_TRANSACTION: usize = 100_000;
pub const MAX_RECOVERY_COMMANDS_TOTAL: usize = 1_000_000;
pub const MAX_RECOVERY_INVERSE_ACTIONS: usize = 100_000;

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
    validate_manifest_document(&pkg.manifest, &pkg.document)?;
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
    validate_manifest_document(&manifest, &document)?;

    // 1.5c: reject archive entries the manifest does not account for.
    // Payloads present without manifest entries were previously ignored
    // and silently lost on round-trip; unexpected entries likewise.
    {
        let mut seen = std::collections::HashSet::new();
        for index in 0..archive.len() {
            let name = {
                let file = archive
                    .by_index(index)
                    .map_err(|_| CoreError::InvalidArchive("corrupt archive entry".to_string()))?;
                file.name()
                    .map_err(|_| {
                        CoreError::InvalidArchive("corrupt archive entry name".to_string())
                    })?
                    .into_owned()
            };
            if !seen.insert(name.clone()) {
                return Err(CoreError::InvalidArchive(format!(
                    "duplicate archive entry '{name}'"
                )));
            }
            let allowed = name == MANIFEST_ENTRY_PATH
                || name == SCENE_ENTRY_PATH
                || name
                    .strip_prefix(ASSETS_ENTRY_PREFIX)
                    .is_some_and(|digest| manifest.assets.contains_key(digest));
            if !allowed {
                return Err(CoreError::InvalidArchive(format!(
                    "unexpected archive entry '{name}'"
                )));
            }
        }
    }

    let mut assets = BTreeMap::new();
    for (digest, entry) in &manifest.assets {
        if digest != &entry.sha256 || !is_lowercase_sha256(digest) {
            return Err(CoreError::InvalidArchive(format!(
                "asset manifest key '{digest}' does not match a lowercase SHA-256 digest"
            )));
        }
        if entry.mime_type.trim().is_empty() {
            return Err(CoreError::InvalidArchive(format!(
                "asset '{digest}' has an empty MIME type"
            )));
        }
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
        if bytes.len() as u64 != entry.byte_len {
            return Err(CoreError::InvalidArchive(format!(
                "asset '{digest}' length does not match its manifest entry"
            )));
        }
        assets.insert(digest.clone(), bytes);
    }

    Ok(VektaPackage {
        manifest,
        document,
        assets,
    })
}

/// Rejects v4 shape nodes missing required appearance/parameter keys.
/// Older scenes (schema ≤ 3) legitimately omit them and gain defaults
/// via serde; a payload claiming v4 must carry them explicitly —
/// malformed v4 data is never silently repaired with defaults.
pub fn validate_v4_appearance_keys(raw_scene: &serde_json::Value) -> Result<(), CoreError> {
    let schema = raw_scene
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    if schema < u64::from(CURRENT_DOCUMENT_SCHEMA_VERSION) {
        return Ok(());
    }
    let Some(nodes) = raw_scene.get("nodes").and_then(|n| n.as_object()) else {
        return Ok(());
    };
    for (id, node) in nodes {
        let kind = node.get("kind").and_then(|k| k.as_str()).unwrap_or("");
        let required: &[&str] = match kind {
            "rect" => &["stroke", "opacity", "corner_radii"],
            "ellipse" => &["stroke", "opacity"],
            "polygon" => &["stroke", "opacity", "corner_radius", "sides"],
            "star" => &[
                "stroke",
                "opacity",
                "corner_radius",
                "points",
                "inner_ratio",
            ],
            _ => continue,
        };
        for key in required {
            let present = node.as_object().is_some_and(|o| o.contains_key(*key));
            if !present {
                return Err(CoreError::InvalidArchive(format!(
                    "v4 {kind} node {id} is missing required '{key}' field"
                )));
            }
        }
    }
    Ok(())
}

/// Parses recovery-snapshot bytes, rejecting malformed v4 scenes
/// (missing required appearance/parameter keys) before deserialization
/// can silently default them (M03a schema v4 rule).
pub fn parse_recovery_snapshot_bytes(bytes: &[u8]) -> Result<RecoverySnapshot, CoreError> {
    let raw: serde_json::Value = serde_json::from_slice(bytes)?;
    if let Some(document) = raw.get("document") {
        validate_v4_appearance_keys(document)?;
    }
    Ok(serde_json::from_slice(bytes)?)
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
            validate_v4_appearance_keys(&raw_scene)?;
            let mut doc: Document = serde_json::from_value(raw_scene)?;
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
            // v2 -> v3 -> v4 is additive only: pages gain the serde-defaulted
            // LegacyBounded surface (v3), shape nodes gain defaulted
            // stroke/opacity/corner fields (v4); geometry and identity unchanged.
            doc.schema_version = CURRENT_DOCUMENT_SCHEMA_VERSION;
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

fn validate_manifest_document(
    manifest: &VektaManifest,
    document: &Document,
) -> Result<(), CoreError> {
    if manifest.document_id != document.id {
        return Err(CoreError::InvalidArchive(
            "manifest document_id does not match scene document id".to_string(),
        ));
    }
    if manifest.title != document.title {
        return Err(CoreError::InvalidArchive(
            "manifest title does not match scene title".to_string(),
        ));
    }
    if manifest.saved_revision != document.revision {
        return Err(CoreError::InvalidArchive(
            "manifest saved_revision does not match scene revision".to_string(),
        ));
    }
    if manifest.created_at_unix_ms > manifest.updated_at_unix_ms {
        return Err(CoreError::InvalidArchive(
            "manifest created_at is later than updated_at".to_string(),
        ));
    }
    Ok(())
}

fn is_lowercase_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Deterministic cumulative budget for recovery work, in abstract work
/// units (roughly: node-visits/clones). Acceptance is hardware
/// independent — identical recovery data is accepted or rejected
/// identically on every machine; wall-clock time is never the criterion.
/// Calibrated so the measured reference workloads (1k×1000, 10k×100,
/// 100k×10 snapshot histories ≈8M units each) pass with ≈2× headroom,
/// while the previously admitted 1k×10,000-entry shape (≈80M units,
/// 6.4 s measured under the old formula) is now rejected predictably.
pub const MAX_RECOVERY_WORK_UNITS: u64 = 16_000_000;

const RECOVERY_WORK_PER_RECORD: u64 = 2;
const RECOVERY_WORK_PER_COMMAND: u64 = 4;
const RECOVERY_WORK_PER_SUBTREE_NODE: u64 = 2;
/// Per node-id charge for multi-node command handlers (SetFill,
/// ClearFill, MoveNodes, DeleteNodes, ReparentNodes): each id drives
/// dedup, locked/ancestor walks and world-transform lookups in the
/// applier, which the per-command base charge alone would understate
/// by orders of magnitude for selection-sized commands (PR4B review).
const RECOVERY_WORK_PER_NODE_ID: u64 = 32;
/// Journal bytes are charged at 1 unit per this many bytes: serde
/// parsing throughput is far higher per byte than a node clone/validate
/// step, and the 64 MiB journal cap then bounds parse charging to
/// ≈4M units, leaving the budget headroom for replay itself.
const RECOVERY_WORK_BYTES_DIVISOR: u64 = 16;

/// Fail-closed deterministic work counter for one recovery operation.
/// A failed charge consumes nothing and returns
/// `CoreError::RecoveryBudgetExhausted`; arithmetic overflow is an
/// exhaustion error, never a wrap into acceptance.
#[derive(Debug, Clone)]
pub struct RecoveryWorkMeter {
    limit: u64,
    consumed: u64,
}

impl Default for RecoveryWorkMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl RecoveryWorkMeter {
    #[must_use]
    pub fn new() -> Self {
        Self::with_limit(MAX_RECOVERY_WORK_UNITS)
    }

    #[must_use]
    pub fn with_limit(limit: u64) -> Self {
        Self { limit, consumed: 0 }
    }

    #[must_use]
    pub fn consumed(&self) -> u64 {
        self.consumed
    }

    #[must_use]
    pub fn limit(&self) -> u64 {
        self.limit
    }

    pub fn charge(&mut self, units: u64) -> Result<(), CoreError> {
        match self.consumed.checked_add(units) {
            Some(total) if total <= self.limit => {
                self.consumed = total;
                Ok(())
            }
            _ => Err(CoreError::RecoveryBudgetExhausted {
                consumed: self.consumed,
                limit: self.limit,
            }),
        }
    }
}

/// Work units for one full document traversal/clone pass: every node,
/// every child edge, every guide. Saturating: a crafted document with
/// absurd edge counts saturates to u64::MAX and fails closed at charge
/// time instead of wrapping.
pub(crate) fn doc_work_units(doc: &Document) -> u64 {
    let mut units = doc.nodes.len() as u64;
    for node in doc.nodes.values() {
        if let Some(children) = node.children() {
            units = units.saturating_add(children.len() as u64);
        }
        if let crate::model::Node::Page(page) = node {
            units = units.saturating_add(page.guides.len() as u64);
        }
    }
    units
}

/// Work units for processing one transaction's commands during replay:
/// a base charge per command plus per-node charges for embedded
/// InsertSubtree payloads (the dominant payload-processing cost).
pub(crate) fn transaction_work_units(tx: &Transaction) -> u64 {
    let mut units = 0u64;
    for command in &tx.commands {
        units = units.saturating_add(RECOVERY_WORK_PER_COMMAND);
        match command {
            EditorCommand::InsertSubtree { nodes, .. } => {
                units = units.saturating_add(
                    (nodes.len() as u64).saturating_mul(RECOVERY_WORK_PER_SUBTREE_NODE),
                );
            }
            EditorCommand::DuplicatePage {
                node_replacements,
                guide_replacements,
                ..
            } => {
                // Cloning the whole subtree dominates: charge per
                // replaced node/guide like an embedded subtree payload.
                units = units.saturating_add(
                    (node_replacements.len() as u64)
                        .saturating_add(guide_replacements.len() as u64)
                        .saturating_mul(RECOVERY_WORK_PER_SUBTREE_NODE),
                );
            }
            EditorCommand::SetDocumentTitle { title } => {
                units = units.saturating_add(title.len() as u64);
            }
            EditorCommand::SetFill { node_ids, .. }
            | EditorCommand::ClearFill { node_ids }
            | EditorCommand::SetStroke { node_ids, .. }
            | EditorCommand::SetOpacity { node_ids, .. }
            | EditorCommand::SetCornerRadii { node_ids, .. }
            | EditorCommand::SetPolygonSides { node_ids, .. }
            | EditorCommand::SetStarPoints { node_ids, .. }
            | EditorCommand::SetStarInnerRatio { node_ids, .. }
            | EditorCommand::MoveNodes { node_ids, .. }
            | EditorCommand::DeleteNodes { node_ids }
            | EditorCommand::ReparentNodes { node_ids, .. } => {
                units = units.saturating_add(
                    (node_ids.len() as u64).saturating_mul(RECOVERY_WORK_PER_NODE_ID),
                );
            }
            _ => {}
        }
    }
    units
}

/// Top-up charge when a replay candidate has grown beyond the baseline
/// document size the reservation was computed from: candidate clone +
/// validation above the reserved baseline (factor 2).
pub(crate) fn work_delta_units(candidate: &Document, baseline_units: u64) -> u64 {
    doc_work_units(candidate)
        .saturating_sub(baseline_units)
        .saturating_mul(2)
}

/// Validates recovery record metadata, duplicate identities, and revision chains.
/// Exact duplicate records are idempotent; conflicting duplicates are rejected.
pub fn validate_recovery_records(
    records: &[RecoveryRecord],
    document_id: DocumentId,
    snapshot_revision: u64,
    meter: &mut RecoveryWorkMeter,
) -> Result<Vec<RecoveryRecord>, CoreError> {
    meter.charge((records.len() as u64).saturating_mul(RECOVERY_WORK_PER_RECORD))?;
    if records.len() > MAX_RECOVERY_RECORDS {
        return Err(CoreError::RecoveryError(format!(
            "recovery journal exceeds the maximum of {MAX_RECOVERY_RECORDS} records"
        )));
    }

    let mut by_id = HashMap::with_capacity(records.len());
    let mut total_commands = 0usize;
    for record in records {
        if record.document_id.0.is_nil() {
            return Err(CoreError::RecoveryError(
                "recovery record document id must not be nil".to_string(),
            ));
        }
        if record.document_id != document_id {
            return Err(CoreError::RecoveryError(format!(
                "recovery record belongs to document {}, expected {document_id}",
                record.document_id
            )));
        }
        if record.transaction_id.0.is_nil() {
            return Err(CoreError::RecoveryError(
                "recovery record transaction id must not be nil".to_string(),
            ));
        }
        if record.base_revision.checked_add(1) != Some(record.resulting_revision) {
            return Err(CoreError::RecoveryError(format!(
                "invalid recovery revision transition {}→{}",
                record.base_revision, record.resulting_revision
            )));
        }
        if let RecoveryRecordKind::ApplyTransaction { transaction } = &record.action {
            if transaction.transaction_id != record.transaction_id {
                return Err(CoreError::RecoveryError(
                    "recovery transaction id does not match its record".to_string(),
                ));
            }
            if transaction.base_revision != record.base_revision {
                return Err(CoreError::RecoveryError(
                    "recovery transaction base revision does not match its record".to_string(),
                ));
            }
            if transaction.schema_version != COMMAND_SCHEMA_VERSION {
                return Err(CoreError::UnsupportedCommandSchema {
                    found: transaction.schema_version,
                    supported: COMMAND_SCHEMA_VERSION,
                });
            }
            if transaction.commands.is_empty()
                || transaction.commands.len() > MAX_RECOVERY_COMMANDS_PER_TRANSACTION
            {
                return Err(CoreError::RecoveryError(format!(
                    "recovery transaction command count must be between 1 and {MAX_RECOVERY_COMMANDS_PER_TRANSACTION}"
                )));
            }
            total_commands = total_commands.saturating_add(transaction.commands.len());
            if total_commands > MAX_RECOVERY_COMMANDS_TOTAL {
                return Err(CoreError::RecoveryError(format!(
                    "recovery journal exceeds the maximum of {MAX_RECOVERY_COMMANDS_TOTAL} commands"
                )));
            }
            meter.charge(transaction_work_units(transaction))?;
        }
        if let Some(previous) = by_id.insert(record.transaction_id, record.clone())
            && previous != *record
        {
            return Err(CoreError::RecoveryError(format!(
                "conflicting recovery records share transaction id {}",
                record.transaction_id
            )));
        }
    }

    let mut normalized: Vec<RecoveryRecord> = by_id.into_values().collect();
    normalized.sort_by_key(|record| (record.base_revision, record.resulting_revision));
    let covered: Vec<&RecoveryRecord> = normalized
        .iter()
        .filter(|record| record.resulting_revision <= snapshot_revision)
        .collect();
    let pending: Vec<&RecoveryRecord> = normalized
        .iter()
        .filter(|record| record.resulting_revision > snapshot_revision)
        .collect();
    for window in covered.windows(2) {
        if window[0].resulting_revision != window[1].base_revision {
            return Err(CoreError::RecoveryError(
                "recovery journal has a gap or overlap in records covered by the snapshot"
                    .to_string(),
            ));
        }
    }
    if let Some(first) = pending.first()
        && first.base_revision != snapshot_revision
    {
        return Err(CoreError::RecoveryError(format!(
            "recovery journal does not continue from snapshot revision {snapshot_revision}"
        )));
    }
    if let (Some(last_covered), Some(_)) = (covered.last(), pending.first())
        && last_covered.resulting_revision != snapshot_revision
    {
        return Err(CoreError::RecoveryError(format!(
            "recovery journal has a gap before snapshot revision {snapshot_revision}"
        )));
    }
    for window in pending.windows(2) {
        if window[0].resulting_revision != window[1].base_revision {
            return Err(CoreError::RecoveryError(
                "recovery journal has a gap or overlap after the snapshot".to_string(),
            ));
        }
    }
    Ok(normalized)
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
    if bytes.len() > MAX_RECOVERY_JOURNAL_BYTES {
        return Err(CoreError::RecoveryError(format!(
            "recovery journal exceeds the maximum size of {MAX_RECOVERY_JOURNAL_BYTES} bytes"
        )));
    }

    let mut meter = RecoveryWorkMeter::new();
    meter.charge(bytes.len() as u64 / RECOVERY_WORK_BYTES_DIVISOR)?;

    let mut raw_lines = bytes.split(|&b| b == b'\n').peekable();
    let mut records = Vec::new();
    let mut truncated_tail = false;
    let mut line_number = 0usize;

    while let Some(line) = raw_lines.next() {
        line_number += 1;
        let is_last_line = raw_lines.peek().is_none();
        let trimmed = line.trim_ascii();
        if trimmed.is_empty() {
            continue;
        }
        let parsed = std::str::from_utf8(trimmed)
            .map_err(|e| format!("invalid UTF-8: {e}"))
            .and_then(|s| serde_json::from_str::<RecoveryRecord>(s).map_err(|e| e.to_string()));
        match parsed {
            Ok(rec) => {
                validate_recovery_records(
                    std::slice::from_ref(&rec),
                    rec.document_id,
                    rec.base_revision,
                    &mut meter,
                )?;
                records.push(rec);
                if records.len() > MAX_RECOVERY_RECORDS {
                    return Err(CoreError::RecoveryError(format!(
                        "recovery journal exceeds the maximum of {MAX_RECOVERY_RECORDS} records"
                    )));
                }
            }
            Err(err) => {
                if is_last_line {
                    // Ignore an incomplete final record (including partial UTF-8) left by an
                    // interrupted write without a trailing newline.
                    truncated_tail = true;
                    break;
                }
                return Err(CoreError::RecoveryError(format!(
                    "corrupt recovery record at line {}: {err}",
                    line_number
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
