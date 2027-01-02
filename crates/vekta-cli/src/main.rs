//! Headless CLI utility for inspecting, validating, and converting `.vekta` files.

use std::fs;
use std::path::{Path, PathBuf};

use vekta_core::{Document, Rect};
use vekta_io::{export_json, load_vekta_bytes, save_vekta_bytes_with_preview};
use vekta_render::{ExportFormat, render_preview_png, render_region_to_bytes};

fn format_from_path(path: &Path, quality: u8) -> Result<ExportFormat, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "png" => Ok(ExportFormat::Png),
        "jpg" | "jpeg" => Ok(ExportFormat::Jpg { quality }),
        "webp" => Ok(ExportFormat::WebP),
        other => Err(format!(
            "unsupported export format '.{other}' (expected .png, .jpg, or .webp)"
        )),
    }
}

fn page_export_region(doc: &Document) -> Rect {
    let mut union: Option<Rect> = None;
    for &id in doc.active_roots() {
        if let Some(n) = doc.nodes.get(id)
            && n.visible
        {
            union = Some(match union {
                None => n.bounds.normalized(),
                Some(acc) => acc.union(n.bounds.normalized()),
            });
        }
    }
    union.unwrap_or(Rect::new(0.0, 0.0, 800.0, 600.0))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("new-starter") => {
            let out = args
                .get(2)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("starter.vekta"));
            let doc = Document::starter();
            let preview = render_preview_png(&doc, 512).ok();
            let bytes = save_vekta_bytes_with_preview(&doc, preview.as_deref())
                .expect("encode starter .vekta");
            fs::write(&out, bytes).expect("write starter file");
            println!("Wrote {}", out.display());
        }
        Some("inspect") => {
            let path = PathBuf::from(args.get(2).expect("usage: vekta-cli inspect <file.vekta>"));
            let bytes = fs::read(&path).expect("read .vekta");
            let doc = load_vekta_bytes(&bytes).expect("decode .vekta");
            println!(
                "Title: {} | Profile: {:?} | Pages: {} | Nodes: {}",
                doc.title,
                doc.color_profile,
                doc.pages.len(),
                doc.nodes.len()
            );
        }
        Some("to-json") => {
            let path = PathBuf::from(args.get(2).expect("usage: vekta-cli to-json <file.vekta>"));
            let bytes = fs::read(&path).expect("read .vekta");
            let doc = load_vekta_bytes(&bytes).expect("decode .vekta");
            println!("{}", export_json(&doc).expect("export json"));
        }
        Some("export") => {
            let input = PathBuf::from(args.get(2).expect(
                "usage: vekta-cli export <file.vekta> <out.{png,jpg,webp}> [--scale N] [--quality Q]",
            ));
            let out = PathBuf::from(args.get(3).expect(
                "usage: vekta-cli export <file.vekta> <out.{png,jpg,webp}> [--scale N] [--quality Q]",
            ));
            let mut scale = 1.0_f32;
            let mut quality = 90_u8;
            let mut i = 4;
            while i < args.len() {
                match args[i].as_str() {
                    "--scale" => {
                        scale = args
                            .get(i + 1)
                            .expect("missing value for --scale")
                            .parse()
                            .expect("invalid --scale");
                        i += 2;
                    }
                    "--quality" => {
                        quality = args
                            .get(i + 1)
                            .expect("missing value for --quality")
                            .parse()
                            .expect("invalid --quality");
                        i += 2;
                    }
                    other => panic!("unknown flag: {other}"),
                }
            }
            let fmt = format_from_path(&out, quality).expect("format");
            let bytes = fs::read(&input).expect("read .vekta");
            let doc = load_vekta_bytes(&bytes).expect("decode .vekta");
            let region = page_export_region(&doc);
            let encoded =
                render_region_to_bytes(&doc, region, scale, fmt).expect("render export image");
            fs::write(&out, encoded).expect("write exported image");
            println!("Exported {}", out.display());
        }
        _ => {
            println!("vekta-cli — headless Vekta utility");
            println!("Usage:");
            println!("  vekta-cli new-starter [out.vekta]");
            println!("  vekta-cli inspect <file.vekta>");
            println!("  vekta-cli to-json <file.vekta>");
            println!(
                "  vekta-cli export <file.vekta> <out.{{png,jpg,webp}}> [--scale N] [--quality Q]"
            );
        }
    }
}
