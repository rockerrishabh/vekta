//! Native `.vekta` single-file ZIP archive I/O (`ADR-0005`).
//!
//! Archive layout:
//! - `manifest.json` (`format_version`, `title`, `color_profile`)
//! - `document.cbor` (binary RFC 8949 CBOR via `ciborium`)
//! - `assets/<sha256>.*` (content-addressed deduplicated assets)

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

/// Encode a [`Document`] into a native `.vekta` single-file ZIP archive.
pub fn save_vekta_bytes(doc: &Document) -> Result<Vec<u8>, IoError> {
    let manifest = ArchiveManifest {
        format_version: FORMAT_VERSION,
        title: doc.title.clone(),
        color_profile: doc.color_profile,
    };
    let manifest_json = serde_json::to_vec_pretty(&manifest)?;
    let mut cbor = Vec::new();
    ciborium::into_writer(doc, &mut cbor).map_err(|e| IoError::Cbor(e.to_string()))?;

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file("manifest.json", opts)?;
        zip.write_all(&manifest_json)?;
        zip.start_file("document.cbor", opts)?;
        zip.write_all(&cbor)?;
        zip.finish()?;
    }
    Ok(cursor.into_inner())
}

/// Decode a native `.vekta` single-file ZIP archive into a [`Document`].
pub fn load_vekta_bytes(bytes: &[u8]) -> Result<Document, IoError> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor)?;

    let mut manifest_bytes = Vec::new();
    archive
        .by_name("manifest.json")?
        .read_to_end(&mut manifest_bytes)?;
    let manifest: ArchiveManifest = serde_json::from_slice(&manifest_bytes)?;
    if manifest.format_version > FORMAT_VERSION {
        return Err(IoError::UnsupportedVersion(manifest.format_version));
    }

    let mut cbor_bytes = Vec::new();
    archive
        .by_name("document.cbor")?
        .read_to_end(&mut cbor_bytes)?;
    let mut doc: Document = ciborium::from_reader(Cursor::new(&cbor_bytes))
        .map_err(|e| IoError::Cbor(e.to_string()))?;
    doc.normalize_hierarchy();
    Ok(doc)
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
