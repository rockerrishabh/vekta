//! Headless CLI utility for inspecting, validating, and converting `.vekta` files.

use std::fs;
use std::path::PathBuf;

use vekta_core::Document;
use vekta_io::{export_json, load_vekta_bytes, save_vekta_bytes};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("new-starter") => {
            let out = args
                .get(2)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("starter.vekta"));
            let bytes = save_vekta_bytes(&Document::starter()).expect("encode starter .vekta");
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
        _ => {
            println!("vekta-cli — headless Vekta utility");
            println!("Usage:");
            println!("  vekta-cli new-starter [out.vekta]");
            println!("  vekta-cli inspect <file.vekta>");
            println!("  vekta-cli to-json <file.vekta>");
        }
    }
}
