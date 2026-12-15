use std::error::Error;
use std::fs::{self, File};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use vekta_core::{
    Document, FrameNode, Node, NodeId, RectNode, RgbaColor, VektaPackage, write_vekta_archive,
};

#[derive(Clone, Copy)]
struct Bounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Bounds {
    const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

fn add_frame(
    document: &mut Document,
    parent_id: NodeId,
    name: &str,
    bounds: Bounds,
    fill: RgbaColor,
) -> NodeId {
    let id = NodeId::new();
    document.nodes.insert(
        id,
        Node::Frame(FrameNode {
            id,
            name: name.to_string(),
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            rotation_deg: 0.0,
            fill: Some(fill),
            clip_content: true,
            visible: true,
            locked: false,
            children: Vec::new(),
        }),
    );
    document
        .nodes
        .get_mut(&parent_id)
        .and_then(Node::children_mut)
        .expect("sample parent is a container")
        .push(id);
    id
}

fn add_rect(
    document: &mut Document,
    parent_id: NodeId,
    name: &str,
    bounds: Bounds,
    fill: RgbaColor,
) -> NodeId {
    let id = NodeId::new();
    document.nodes.insert(
        id,
        Node::Rect(RectNode {
            id,
            name: name.to_string(),
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            rotation_deg: 0.0,
            fill: Some(fill),
            stroke: None,
            opacity: 1.0,
            corner_radii: [0.0; 4],
            visible: true,
            locked: false,
        }),
    );
    document
        .nodes
        .get_mut(&parent_id)
        .and_then(Node::children_mut)
        .expect("sample parent is a container")
        .push(id);
    id
}

fn build_sample() -> Document {
    let mut document = Document::new_default("First Steps - Dashboard");
    let page_id = document.pages[0];
    let dashboard = add_frame(
        &mut document,
        page_id,
        "Dashboard",
        Bounds::new(80.0, 70.0, 1280.0, 760.0),
        RgbaColor::rgb(244, 247, 251),
    );
    let header = add_frame(
        &mut document,
        dashboard,
        "Header",
        Bounds::new(28.0, 28.0, 1224.0, 120.0),
        RgbaColor::WHITE,
    );
    add_rect(
        &mut document,
        header,
        "Brand accent",
        Bounds::new(28.0, 34.0, 12.0, 52.0),
        RgbaColor::rgb(59, 130, 246),
    );
    add_rect(
        &mut document,
        header,
        "Title block",
        Bounds::new(58.0, 38.0, 250.0, 16.0),
        RgbaColor::rgb(30, 41, 59),
    );
    add_rect(
        &mut document,
        header,
        "Subtitle block",
        Bounds::new(58.0, 68.0, 180.0, 8.0),
        RgbaColor::rgb(148, 163, 184),
    );
    add_rect(
        &mut document,
        header,
        "Header action",
        Bounds::new(1080.0, 43.0, 112.0, 34.0),
        RgbaColor::rgb(37, 99, 235),
    );

    for (index, (name, value_color)) in [
        ("Revenue card", RgbaColor::rgb(59, 130, 246)),
        ("Visitors card", RgbaColor::rgb(16, 185, 129)),
        ("Conversion card", RgbaColor::rgb(245, 158, 11)),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 28.0 + index as f64 * 410.0;
        let card = add_frame(
            &mut document,
            dashboard,
            name,
            Bounds::new(x, 176.0, 390.0, 148.0),
            RgbaColor::WHITE,
        );
        add_rect(
            &mut document,
            card,
            "Metric accent",
            Bounds::new(24.0, 24.0, 40.0, 40.0),
            value_color,
        );
        add_rect(
            &mut document,
            card,
            "Metric value",
            Bounds::new(82.0, 29.0, 150.0, 18.0),
            RgbaColor::rgb(30, 41, 59),
        );
        add_rect(
            &mut document,
            card,
            "Metric caption",
            Bounds::new(82.0, 61.0, 110.0, 8.0),
            RgbaColor::rgb(148, 163, 184),
        );
        add_rect(
            &mut document,
            card,
            "Metric trend",
            Bounds::new(24.0, 102.0, 90.0, 8.0),
            value_color,
        );
    }

    let chart = add_frame(
        &mut document,
        dashboard,
        "Activity chart",
        Bounds::new(28.0, 344.0, 770.0, 380.0),
        RgbaColor::WHITE,
    );
    for (index, height) in [84.0, 142.0, 110.0, 196.0, 154.0, 238.0, 188.0, 276.0]
        .into_iter()
        .enumerate()
    {
        add_rect(
            &mut document,
            chart,
            &format!("Chart bar {}", index + 1),
            Bounds::new(38.0 + index as f64 * 84.0, 330.0 - height, 42.0, height),
            if index % 2 == 0 {
                RgbaColor::rgb(96, 165, 250)
            } else {
                RgbaColor::rgb(37, 99, 235)
            },
        );
    }

    let summary = add_frame(
        &mut document,
        dashboard,
        "Traffic sources",
        Bounds::new(818.0, 344.0, 406.0, 380.0),
        RgbaColor::WHITE,
    );
    for (index, width, color) in [
        (0, 282.0, RgbaColor::rgb(37, 99, 235)),
        (1, 214.0, RgbaColor::rgb(16, 185, 129)),
        (2, 166.0, RgbaColor::rgb(245, 158, 11)),
        (3, 118.0, RgbaColor::rgb(168, 85, 247)),
    ] {
        let y = 64.0 + index as f64 * 64.0;
        add_rect(
            &mut document,
            summary,
            &format!("Source label {}", index + 1),
            Bounds::new(28.0, y, 120.0, 10.0),
            RgbaColor::rgb(100, 116, 139),
        );
        add_rect(
            &mut document,
            summary,
            &format!("Source bar {}", index + 1),
            Bounds::new(28.0, y + 20.0, width, 14.0),
            color,
        );
    }

    document
}

fn main() -> Result<(), Box<dyn Error>> {
    let output_path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("samples").join("getting-started.vekta"));
    if let Some(parent) = output_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let now = u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
    let package = VektaPackage::from_document(
        build_sample(),
        "0.2.0-alpha.5",
        now,
        now,
        Default::default(),
    );
    write_vekta_archive(File::create(&output_path)?, &package)?;
    println!("Wrote {}", output_path.display());
    Ok(())
}
