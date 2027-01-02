//! Native `.vekta` single-file ZIP archive I/O (`ADR-0005`).
//!
//! Archive layout:
//! - `manifest.json` (`format_version`, `title`, `color_profile`, asset/font index, preview flag)
//! - `document.cbor` (binary RFC 8949 CBOR via `ciborium`)
//! - `preview.png` (optional quick-look thumbnail)
//! - `assets/<sha256>.<ext>` (content-addressed deduplicated raster/media assets)
//! - `fonts/<sha256>.<ext>` (optional embedded user font files)

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use vekta_color::ColorProfile;
use vekta_core::Document;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Current `.vekta` archive format schema version.
pub const FORMAT_VERSION: u32 = 1;

/// `.vekta` I/O errors.
#[derive(Debug, Error)]
pub enum IoError {
    /// ZIP container error.
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// Standard I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// JSON manifest or `.vekta.json` error.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    /// CBOR encode/decode error.
    #[error("cbor error: {0}")]
    Cbor(String),
    /// Unsupported archive format version.
    #[error("unsupported .vekta format version {0} (max {FORMAT_VERSION})")]
    UnsupportedVersion(u32),
    /// Unsafe or malformed archive entry name.
    #[error("unsafe archive entry path: {0}")]
    UnsafeEntry(String),
}

/// JSON metadata header stored inside every `.vekta` archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveManifest {
    /// Format schema version.
    pub format_version: u32,
    /// Document title.
    pub title: String,
    /// Document color profile.
    pub color_profile: ColorProfile,
    /// True when `preview.png` is present inside the archive.
    #[serde(default)]
    pub has_preview: bool,
    /// Content-addressed filenames stored under `assets/`.
    #[serde(default)]
    pub assets: Vec<String>,
    /// Content-addressed filenames stored under `fonts/`.
    #[serde(default)]
    pub fonts: Vec<String>,
}

/// Complete decoded `.vekta` archive including optional thumbnail and deduplicated payloads.
#[derive(Debug, Clone)]
pub struct VektaArchive {
    /// Scene graph document.
    pub doc: Document,
    /// Optional quick-look `preview.png` bytes.
    pub preview_png: Option<Vec<u8>>,
    /// Deduplicated asset bytes keyed by `<sha256>.<ext>`.
    pub assets: BTreeMap<String, Vec<u8>>,
    /// Deduplicated embedded font bytes keyed by `<sha256>.<ext>`.
    pub fonts: BTreeMap<String, Vec<u8>>,
}

impl VektaArchive {
    /// Wrap a [`Document`] with no thumbnail or embedded assets.
    pub fn new(doc: Document) -> Self {
        Self {
            doc,
            preview_png: None,
            assets: BTreeMap::new(),
            fonts: BTreeMap::new(),
        }
    }

    /// Insert an asset deduplicated by SHA-256 and return its archive key (`<sha256>.<ext>`).
    pub fn insert_asset(&mut self, ext: &str, bytes: &[u8]) -> String {
        let key = content_key(ext, bytes);
        self.assets
            .entry(key.clone())
            .or_insert_with(|| bytes.to_vec());
        key
    }

    /// Insert an embedded font deduplicated by SHA-256 and return its archive key.
    pub fn insert_font(&mut self, ext: &str, bytes: &[u8]) -> String {
        let key = content_key(ext, bytes);
        self.fonts
            .entry(key.clone())
            .or_insert_with(|| bytes.to_vec());
        key
    }
}

fn content_key(ext: &str, bytes: &[u8]) -> String {
    let hash = sha256_hex(bytes);
    let clean_ext: String = ext
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .take(12)
        .collect();
    if clean_ext.is_empty() {
        hash
    } else {
        format!("{hash}.{clean_ext}")
    }
}

fn validate_entry_key(key: &str) -> Result<(), IoError> {
    if key.is_empty()
        || key.contains('/')
        || key.contains('\\')
        || key.contains("..")
        || key.starts_with('.')
    {
        return Err(IoError::UnsafeEntry(key.to_owned()));
    }
    Ok(())
}

/// Compute lowercase hex SHA-256 hash for content-addressed asset deduplication.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Encode a [`VektaArchive`] into a native `.vekta` single-file ZIP archive.
pub fn save_vekta_archive(archive: &VektaArchive) -> Result<Vec<u8>, IoError> {
    for key in archive.assets.keys() {
        validate_entry_key(key)?;
    }
    for key in archive.fonts.keys() {
        validate_entry_key(key)?;
    }

    let manifest = ArchiveManifest {
        format_version: FORMAT_VERSION,
        title: archive.doc.title.clone(),
        color_profile: archive.doc.color_profile,
        has_preview: archive.preview_png.is_some(),
        assets: archive.assets.keys().cloned().collect(),
        fonts: archive.fonts.keys().cloned().collect(),
    };
    let manifest_json = serde_json::to_vec_pretty(&manifest)?;
    let mut cbor = Vec::new();
    ciborium::into_writer(&archive.doc, &mut cbor).map_err(|e| IoError::Cbor(e.to_string()))?;

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

        zip.start_file("manifest.json", opts)?;
        zip.write_all(&manifest_json)?;

        zip.start_file("document.cbor", opts)?;
        zip.write_all(&cbor)?;

        if let Some(preview) = &archive.preview_png {
            zip.start_file("preview.png", stored)?;
            zip.write_all(preview)?;
        }
        for (key, data) in &archive.assets {
            zip.start_file(format!("assets/{key}"), stored)?;
            zip.write_all(data)?;
        }
        for (key, data) in &archive.fonts {
            zip.start_file(format!("fonts/{key}"), opts)?;
            zip.write_all(data)?;
        }
        zip.finish()?;
    }
    Ok(cursor.into_inner())
}

/// Encode a [`Document`] with an optional `preview.png` thumbnail into `.vekta` bytes.
pub fn save_vekta_bytes_with_preview(
    doc: &Document,
    preview_png: Option<&[u8]>,
) -> Result<Vec<u8>, IoError> {
    let mut archive = VektaArchive::new(doc.clone());
    archive.preview_png = preview_png.map(|b| b.to_vec());
    save_vekta_archive(&archive)
}

/// Encode a [`Document`] into a native `.vekta` single-file ZIP archive.
pub fn save_vekta_bytes(doc: &Document) -> Result<Vec<u8>, IoError> {
    save_vekta_bytes_with_preview(doc, None)
}

/// Decode a complete [`VektaArchive`] including thumbnail, assets, and embedded fonts.
pub fn load_vekta_archive(bytes: &[u8]) -> Result<VektaArchive, IoError> {
    let cursor = Cursor::new(bytes);
    let mut zip = ZipArchive::new(cursor)?;

    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")?
        .read_to_end(&mut manifest_bytes)?;
    let manifest: ArchiveManifest = serde_json::from_slice(&manifest_bytes)?;
    if manifest.format_version > FORMAT_VERSION {
        return Err(IoError::UnsupportedVersion(manifest.format_version));
    }

    let mut cbor_bytes = Vec::new();
    zip.by_name("document.cbor")?.read_to_end(&mut cbor_bytes)?;
    let mut doc: Document = ciborium::from_reader(Cursor::new(&cbor_bytes))
        .map_err(|e| IoError::Cbor(e.to_string()))?;
    doc.normalize_hierarchy();

    let preview_png = if manifest.has_preview {
        let mut buf = Vec::new();
        match zip.by_name("preview.png") {
            Ok(mut entry) => {
                entry.read_to_end(&mut buf)?;
                Some(buf)
            }
            Err(zip::result::ZipError::FileNotFound) => None,
            Err(e) => return Err(e.into()),
        }
    } else {
        None
    };

    let mut assets = BTreeMap::new();
    let mut fonts = BTreeMap::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.name()?.into_owned();
        if let Some(key) = name.strip_prefix("assets/") {
            if key.is_empty() {
                continue;
            }
            validate_entry_key(key)?;
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            assets.insert(key.to_owned(), buf);
        } else if let Some(key) = name.strip_prefix("fonts/") {
            if key.is_empty() {
                continue;
            }
            validate_entry_key(key)?;
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            fonts.insert(key.to_owned(), buf);
        }
    }

    Ok(VektaArchive {
        doc,
        preview_png,
        assets,
        fonts,
    })
}

/// Decode a native `.vekta` single-file ZIP archive into a [`Document`].
pub fn load_vekta_bytes(bytes: &[u8]) -> Result<Document, IoError> {
    Ok(load_vekta_archive(bytes)?.doc)
}

/// Export a human-readable `.vekta.json` string for inspection or Git diffs.
pub fn export_json(doc: &Document) -> Result<String, IoError> {
    Ok(serde_json::to_string_pretty(doc)?)
}

/// Import a human-readable `.vekta.json` string.
pub fn import_json(json: &str) -> Result<Document, IoError> {
    let mut doc: Document = serde_json::from_str(json)?;
    doc.normalize_hierarchy();
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vekta_zip_cbor_roundtrip() {
        let doc = Document::starter();
        let bytes = save_vekta_bytes(&doc).expect("save .vekta");
        let loaded = load_vekta_bytes(&bytes).expect("load .vekta");
        assert_eq!(loaded.title, doc.title);
        assert_eq!(loaded.nodes.len(), doc.nodes.len());
        assert_eq!(loaded.active_roots().len(), doc.active_roots().len());
    }

    #[test]
    fn vekta_archive_deduplicates_assets_fonts_and_preserves_preview() {
        let mut archive = VektaArchive::new(Document::starter());
        archive.preview_png = Some(b"\x89PNG\r\n\x1a\nfake".to_vec());
        let k1 = archive.insert_asset("PNG", b"img-bytes");
        let k2 = archive.insert_asset(".png", b"img-bytes");
        assert_eq!(k1, k2);
        assert_eq!(archive.assets.len(), 1);
        let fk = archive.insert_font("ttf", b"font-bytes");

        let encoded = save_vekta_archive(&archive).expect("encode archive");
        let decoded = load_vekta_archive(&encoded).expect("decode archive");
        assert_eq!(decoded.preview_png, archive.preview_png);
        assert_eq!(
            decoded.assets.get(&k1).map(Vec::as_slice),
            Some(b"img-bytes".as_slice())
        );
        assert_eq!(
            decoded.fonts.get(&fk).map(Vec::as_slice),
            Some(b"font-bytes".as_slice())
        );
    }

    #[test]
    fn archive_rejects_path_traversal_keys() {
        let mut archive = VektaArchive::new(Document::new("Bad"));
        archive
            .assets
            .insert("../evil.png".to_owned(), b"nope".to_vec());
        assert!(save_vekta_archive(&archive).is_err());
    }

    #[test]
    fn legacy_manifest_without_asset_fields_loads_cleanly() {
        let json = r#"{"format_version":1,"title":"Old","color_profile":"Srgb"}"#;
        let m: ArchiveManifest = serde_json::from_str(json).expect("legacy manifest");
        assert!(!m.has_preview);
        assert!(m.assets.is_empty());
        assert!(m.fonts.is_empty());
    }

    #[test]
    fn vekta_json_roundtrip() {
        let doc = Document::starter();
        let json = export_json(&doc).expect("export json");
        let loaded = import_json(&json).expect("import json");
        assert_eq!(loaded.title, doc.title);
        assert_eq!(loaded.nodes.len(), doc.nodes.len());
    }

    #[test]
    fn sha256_is_64_hex_chars() {
        assert_eq!(sha256_hex(b"vekta").len(), 64);
    }

    #[test]
    fn legacy_ellipse_deserializes_in_json_and_cbor() {
        use vekta_core::{Node, NodeKind};

        let legacy_json = r#"{
            "name": "Old Orb",
            "kind": "Ellipse",
            "bounds": { "x": 10.0, "y": 20.0, "w": 80.0, "h": 80.0 },
            "fill": null,
            "stroke": null,
            "opacity": 1.0,
            "visible": true,
            "locked": false,
            "parent": null,
            "children": []
        }"#;
        let from_json: Node = serde_json::from_str(legacy_json).expect("legacy JSON ellipse");
        assert_eq!(
            from_json.kind,
            NodeKind::Ellipse {
                start_angle: 0.0,
                sweep_angle: 360.0,
                inner_ratio: 0.0,
            }
        );

        let legacy_val: serde_json::Value =
            serde_json::from_str(legacy_json).expect("parse legacy value");
        let mut cbor_bytes = Vec::new();
        ciborium::into_writer(&legacy_val, &mut cbor_bytes).expect("encode legacy CBOR");
        let from_cbor: Node =
            ciborium::from_reader(cbor_bytes.as_slice()).expect("legacy CBOR ellipse");
        assert_eq!(from_cbor.kind, from_json.kind);
    }

    #[test]
    fn legacy_flat_parented_roots_migrate_into_children() {
        use vekta_color::Color;
        use vekta_core::{Node, NodeKind, Rect};

        let mut doc = Document::new("Legacy Hierarchy");
        let page = doc.active_page.expect("page");
        let frame_id = doc.insert_root_node(
            page,
            Node {
                name: "Frame".into(),
                kind: NodeKind::Frame { clip_content: true },
                bounds: Rect::new(0.0, 0.0, 400.0, 300.0),
                fill: Some(Color::BLACK),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: None,
                children: Vec::new(),
            },
        );
        // Simulate pre-PR-B document where child sits in page.roots with parent=Some(frame_id)
        let child_id = doc.insert_root_node(
            page,
            Node {
                name: "Old Child".into(),
                kind: NodeKind::Rect {
                    corner_radius: 4.0,
                    corner_smoothing: 0.0,
                },
                bounds: Rect::new(10.0, 10.0, 80.0, 60.0),
                fill: Some(Color::WHITE),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: Some(frame_id),
                children: Vec::new(),
            },
        );
        doc.nodes[child_id].parent = Some(frame_id);
        let json = export_json(&doc).expect("export");
        let loaded = import_json(&json).expect("import + migrate");
        assert_eq!(loaded.active_roots().len(), 1);
        assert_eq!(loaded.nodes[loaded.active_roots()[0]].children.len(), 1);
        assert_eq!(loaded.nodes[frame_id].children, vec![child_id]);
    }
}
