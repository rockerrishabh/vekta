//! Core document model, generational `SlotMap` scene graph, and transactional
//! **Command Bus + Inverse-Delta Patch Stack** (`ADR-0004`).
//!
//! Zero `egui` or platform types live in this crate.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use slotmap::{SlotMap, new_key_type};
use thiserror::Error;
use vekta_color::{Color, ColorProfile};
use vekta_vector::VectorNetwork;

new_key_type! {
    /// Strongly typed generational ID for a scene node.
    pub struct NodeId;
    /// Strongly typed generational ID for a page.
    pub struct PageId;
}

/// Core document/command errors.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Referenced node does not exist.
    #[error("node not found")]
    NodeNotFound,
    /// Referenced page does not exist.
    #[error("page not found")]
    PageNotFound,
    /// Nothing left to undo.
    #[error("undo stack is empty")]
    NothingToUndo,
    /// Nothing left to redo.
    #[error("redo stack is empty")]
    NothingToRedo,
    /// Cannot delete the final remaining page in a document.
    #[error("cannot delete the last page")]
    CannotDeleteLastPage,
    /// Target parent cannot contain child nodes.
    #[error("target node cannot have children")]
    InvalidParent,
    /// Reparenting would introduce a cycle.
    #[error("cannot move a node inside its own descendant")]
    CycleDetected,
}

/// Axis-aligned rectangle in canvas coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// Left X.
    pub x: f32,
    /// Top Y.
    pub y: f32,
    /// Width (`>= 0`).
    pub w: f32,
    /// Height (`>= 0`).
    pub h: f32,
}

impl Rect {
    /// Construct a rectangle.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Return a rectangle with non-negative width and height.
    pub fn normalized(self) -> Self {
        let x = if self.w < 0.0 {
            self.x + self.w
        } else {
            self.x
        };
        let y = if self.h < 0.0 {
            self.y + self.h
        } else {
            self.y
        };
        Self {
            x,
            y,
            w: self.w.abs(),
            h: self.h.abs(),
        }
    }

    /// Test whether point `(px, py)` lies inside the rectangle.
    pub fn contains(self, px: f32, py: f32) -> bool {
        let r = self.normalized();
        px >= r.x && px <= r.x + r.w && py >= r.y && py <= r.y + r.h
    }

    /// Test whether two rectangles overlap (inclusive of touching edges).
    pub fn intersects(self, other: Self) -> bool {
        let a = self.normalized();
        let b = other.normalized();
        a.x <= b.x + b.w && a.x + a.w >= b.x && a.y <= b.y + b.h && a.y + a.h >= b.y
    }

    /// Return the overlapping intersection rectangle of `self` and `other`, if any.
    pub fn intersect(self, other: Self) -> Option<Self> {
        let a = self.normalized();
        let b = other.normalized();
        let x0 = a.x.max(b.x);
        let y0 = a.y.max(b.y);
        let x1 = (a.x + a.w).min(b.x + b.w);
        let y1 = (a.y + a.h).min(b.y + b.h);
        (x1 >= x0 && y1 >= y0).then_some(Self::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// Compute the smallest rectangle enclosing both `self` and `other`.
    pub fn union(self, other: Self) -> Self {
        let a = self.normalized();
        let b = other.normalized();
        let min_x = a.x.min(b.x);
        let min_y = a.y.min(b.y);
        let max_x = (a.x + a.w).max(b.x + b.w);
        let max_y = (a.y + a.h).max(b.y + b.h);
        Self::new(min_x, min_y, max_x - min_x, max_y - min_y)
    }
}

fn default_full_sweep() -> f32 {
    360.0
}

fn default_font_family() -> String {
    "Inter".to_string()
}

fn default_font_size() -> f32 {
    16.0
}

fn default_font_weight() -> f32 {
    400.0
}

/// Horizontal text paragraph alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TextAlign {
    /// Align text to the left edge.
    #[default]
    Left,
    /// Center-align text within its bounds.
    Center,
    /// Align text to the right edge.
    Right,
    /// Justify wrapped lines across bounds width.
    Justified,
}

/// Text box auto-resizing behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TextResizeMode {
    /// Grow width and height to fit content (single line unless explicit newlines).
    #[default]
    AutoWidth,
    /// Wrap at node width and grow height to fit content.
    AutoHeight,
    /// Fixed width and height box.
    Fixed,
}

/// Typography style properties used by [`Command::SetTextStyle`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    /// Requested font family name (falls back to bundled `"Inter"` if missing).
    #[serde(default = "default_font_family")]
    pub font_family: String,
    /// Font size in logical pixels (`> 0.0`).
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    /// Font weight (`100.0..=900.0`).
    #[serde(default = "default_font_weight")]
    pub font_weight: f32,
    /// Italic style (or synthesized oblique when no italic face is present).
    #[serde(default)]
    pub italic: bool,
    /// Explicit line height in logical pixels (`None` = auto font metrics).
    #[serde(default)]
    pub line_height: Option<f32>,
    /// Extra tracking between characters in logical pixels.
    #[serde(default)]
    pub letter_spacing: f32,
    /// Horizontal paragraph alignment.
    #[serde(default)]
    pub align: TextAlign,
    /// Auto-sizing mode.
    #[serde(default)]
    pub resize_mode: TextResizeMode,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_family: default_font_family(),
            font_size: default_font_size(),
            font_weight: default_font_weight(),
            italic: false,
            line_height: None,
            letter_spacing: 0.0,
            align: TextAlign::Left,
            resize_mode: TextResizeMode::AutoWidth,
        }
    }
}

/// Node geometry/kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum NodeKind {
    /// Frame container (artboard).
    Frame {
        /// Whether children clip to the frame bounds.
        clip_content: bool,
    },
    /// Logical group container (moves/scales children together and auto-refits bounds).
    Group,
    /// Rounded rectangle primitive.
    Rect {
        /// Corner radius in px.
        corner_radius: f32,
        /// Corner smoothing (`0.0` circular .. `0.6` squircle .. `1.0` max).
        corner_smoothing: f32,
    },
    /// Ellipse / pie-arc / donut primitive.
    Ellipse {
        /// Arc start angle in degrees.
        #[serde(default)]
        start_angle: f32,
        /// Arc sweep angle in degrees (`360.0` = full ellipse).
        #[serde(default = "default_full_sweep")]
        sweep_angle: f32,
        /// Inner cutout ratio (`0.0` solid .. `0.99` thin ring).
        #[serde(default)]
        inner_ratio: f32,
    },
    /// Regular N-sided polygon primitive.
    Polygon {
        /// Side count (`3..=60`).
        sides: u32,
        /// Corner radius in px.
        #[serde(default)]
        corner_radius: f32,
    },
    /// N-pointed star primitive.
    Star {
        /// Point count (`3..=60`).
        points: u32,
        /// Inner vertex radius ratio (`0.05..=0.95`).
        inner_ratio: f32,
        /// Corner radius in px.
        #[serde(default)]
        corner_radius: f32,
    },
    /// Straight line segment spanning node bounds diagonal.
    Line {
        /// If true, starts at the right edge instead of left.
        #[serde(default)]
        flip_x: bool,
        /// If true, starts at the bottom edge instead of top.
        #[serde(default)]
        flip_y: bool,
    },
    /// Directional arrow segment with terminal arrowhead.
    Arrow {
        /// If true, starts at the right edge instead of left.
        #[serde(default)]
        flip_x: bool,
        /// If true, starts at the bottom edge instead of top.
        #[serde(default)]
        flip_y: bool,
    },
    /// Multi-segment vector network.
    Vector {
        /// Graph geometry.
        network: VectorNetwork,
    },
    /// Editable typography layer shaped with `parley` (`ADR-0003`, `ADR-0009`).
    Text {
        /// UTF-8 paragraph text content.
        #[serde(default)]
        content: String,
        /// Requested font family name (falls back to bundled `"Inter"` if missing).
        #[serde(default = "default_font_family")]
        font_family: String,
        /// Font size in logical pixels (`> 0.0`).
        #[serde(default = "default_font_size")]
        font_size: f32,
        /// Font weight (`100.0..=900.0`).
        #[serde(default = "default_font_weight")]
        font_weight: f32,
        /// Italic style (or synthesized oblique when no italic face is present).
        #[serde(default)]
        italic: bool,
        /// Explicit line height in logical pixels (`None` = auto font metrics).
        #[serde(default)]
        line_height: Option<f32>,
        /// Extra tracking between characters in logical pixels.
        #[serde(default)]
        letter_spacing: f32,
        /// Horizontal paragraph alignment.
        #[serde(default)]
        align: TextAlign,
        /// Auto-sizing mode.
        #[serde(default)]
        resize_mode: TextResizeMode,
    },
}

impl<'de> Deserialize<'de> for NodeKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        enum NodeKindTagged {
            Frame {
                clip_content: bool,
            },
            Group,
            Rect {
                corner_radius: f32,
                corner_smoothing: f32,
            },
            Ellipse {
                #[serde(default)]
                start_angle: f32,
                #[serde(default = "default_full_sweep")]
                sweep_angle: f32,
                #[serde(default)]
                inner_ratio: f32,
            },
            Polygon {
                sides: u32,
                #[serde(default)]
                corner_radius: f32,
            },
            Star {
                points: u32,
                inner_ratio: f32,
                #[serde(default)]
                corner_radius: f32,
            },
            Line {
                #[serde(default)]
                flip_x: bool,
                #[serde(default)]
                flip_y: bool,
            },
            Arrow {
                #[serde(default)]
                flip_x: bool,
                #[serde(default)]
                flip_y: bool,
            },
            Vector {
                network: VectorNetwork,
            },
            Text {
                #[serde(default)]
                content: String,
                #[serde(default = "default_font_family")]
                font_family: String,
                #[serde(default = "default_font_size")]
                font_size: f32,
                #[serde(default = "default_font_weight")]
                font_weight: f32,
                #[serde(default)]
                italic: bool,
                #[serde(default)]
                line_height: Option<f32>,
                #[serde(default)]
                letter_spacing: f32,
                #[serde(default)]
                align: TextAlign,
                #[serde(default)]
                resize_mode: TextResizeMode,
            },
        }

        struct NodeKindVisitor;

        impl<'de> serde::de::Visitor<'de> for NodeKindVisitor {
            type Value = NodeKind;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a NodeKind map or unit variant (\"Group\" or legacy \"Ellipse\")")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                match v {
                    "Group" => Ok(NodeKind::Group),
                    "Ellipse" => Ok(NodeKind::Ellipse {
                        start_angle: 0.0,
                        sweep_angle: 360.0,
                        inner_ratio: 0.0,
                    }),
                    _ => Err(E::unknown_variant(
                        v,
                        &[
                            "Frame", "Group", "Rect", "Ellipse", "Polygon", "Star", "Line",
                            "Arrow", "Vector", "Text",
                        ],
                    )),
                }
            }

            fn visit_map<M>(self, map: M) -> Result<Self::Value, M::Error>
            where
                M: serde::de::MapAccess<'de>,
            {
                let tagged =
                    NodeKindTagged::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(match tagged {
                    NodeKindTagged::Frame { clip_content } => NodeKind::Frame { clip_content },
                    NodeKindTagged::Group => NodeKind::Group,
                    NodeKindTagged::Rect {
                        corner_radius,
                        corner_smoothing,
                    } => NodeKind::Rect {
                        corner_radius,
                        corner_smoothing,
                    },
                    NodeKindTagged::Ellipse {
                        start_angle,
                        sweep_angle,
                        inner_ratio,
                    } => NodeKind::Ellipse {
                        start_angle,
                        sweep_angle,
                        inner_ratio,
                    },
                    NodeKindTagged::Polygon {
                        sides,
                        corner_radius,
                    } => NodeKind::Polygon {
                        sides,
                        corner_radius,
                    },
                    NodeKindTagged::Star {
                        points,
                        inner_ratio,
                        corner_radius,
                    } => NodeKind::Star {
                        points,
                        inner_ratio,
                        corner_radius,
                    },
                    NodeKindTagged::Line { flip_x, flip_y } => NodeKind::Line { flip_x, flip_y },
                    NodeKindTagged::Arrow { flip_x, flip_y } => NodeKind::Arrow { flip_x, flip_y },
                    NodeKindTagged::Vector { network } => NodeKind::Vector { network },
                    NodeKindTagged::Text {
                        content,
                        font_family,
                        font_size,
                        font_weight,
                        italic,
                        line_height,
                        letter_spacing,
                        align,
                        resize_mode,
                    } => NodeKind::Text {
                        content,
                        font_family,
                        font_size,
                        font_weight,
                        italic,
                        line_height,
                        letter_spacing,
                        align,
                        resize_mode,
                    },
                })
            }
        }

        deserializer.deserialize_any(NodeKindVisitor)
    }
}

/// Single drawable node in the arena scene graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Human-readable layer name.
    pub name: String,
    /// Shape/container kind.
    pub kind: NodeKind,
    /// Bounds in canvas coordinates.
    pub bounds: Rect,
    /// Optional solid fill.
    pub fill: Option<Color>,
    /// Optional stroke color and width.
    pub stroke: Option<(Color, f32)>,
    /// Layer opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Visibility toggle.
    pub visible: bool,
    /// Edit-lock toggle.
    pub locked: bool,
    /// Optional parent node (e.g. a `Frame`).
    pub parent: Option<NodeId>,
    /// Ordered child IDs (back-to-front).
    pub children: Vec<NodeId>,
}

/// Document page containing ordered top-level node IDs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    /// Page display name.
    pub name: String,
    /// Canvas background color.
    pub background: Color,
    /// Ordered root node IDs (back-to-front).
    pub roots: Vec<NodeId>,
}

/// Complete offline Vekta document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    /// Document title.
    pub title: String,
    /// Color profile (`sRGB` or `DisplayP3`).
    pub color_profile: ColorProfile,
    /// Arena storage of all pages.
    pub pages: SlotMap<PageId, Page>,
    /// Ordered page IDs.
    pub page_order: Vec<PageId>,
    /// Active page ID.
    pub active_page: Option<PageId>,
    /// Arena storage of all nodes.
    pub nodes: SlotMap<NodeId, Node>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new("Untitled")
    }
}

impl Document {
    /// Create a blank document with a single `Page 1`.
    pub fn new(title: impl Into<String>) -> Self {
        let mut pages = SlotMap::with_key();
        let page_id = pages.insert(Page {
            name: "Page 1".to_string(),
            background: Color::from_srgb_u8(28, 29, 34, 255),
            roots: Vec::new(),
        });
        Self {
            title: title.into(),
            color_profile: ColorProfile::Srgb,
            pages,
            page_order: vec![page_id],
            active_page: Some(page_id),
            nodes: SlotMap::with_key(),
        }
    }

    /// Create a starter document showcasing a frame and sample shapes.
    pub fn starter() -> Self {
        let mut doc = Self::new("Vekta Starter");
        let page = doc.active_page.expect("starter page");

        let frame_id = doc.insert_root_node(
            page,
            Node {
                name: "Hero Frame".to_string(),
                kind: NodeKind::Frame { clip_content: true },
                bounds: Rect::new(140.0, 90.0, 720.0, 440.0),
                fill: Some(Color::from_srgb_u8(36, 39, 48, 255)),
                stroke: Some((Color::from_srgb_u8(255, 255, 255, 36), 1.0)),
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: None,
                children: Vec::new(),
            },
        );
        doc.insert_child_node(
            frame_id,
            Node {
                name: "Accent Card".to_string(),
                kind: NodeKind::Rect {
                    corner_radius: 20.0,
                    corner_smoothing: 0.6,
                },
                bounds: Rect::new(190.0, 145.0, 260.0, 180.0),
                fill: Some(Color::from_srgb_u8(99, 102, 241, 255)),
                stroke: Some((Color::from_srgb_u8(255, 255, 255, 90), 1.5)),
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: Some(frame_id),
                children: Vec::new(),
            },
        );
        doc.insert_child_node(
            frame_id,
            Node {
                name: "Glow Orb".to_string(),
                kind: NodeKind::Ellipse {
                    start_angle: 0.0,
                    sweep_angle: 360.0,
                    inner_ratio: 0.0,
                },
                bounds: Rect::new(500.0, 175.0, 240.0, 240.0),
                fill: Some(Color::from_srgb_u8(236, 72, 153, 225)),
                stroke: None,
                opacity: 0.92,
                visible: true,
                locked: false,
                parent: Some(frame_id),
                children: Vec::new(),
            },
        );
        doc.insert_child_node(
            frame_id,
            Node {
                name: "Pill Button".to_string(),
                kind: NodeKind::Rect {
                    corner_radius: 24.0,
                    corner_smoothing: 0.4,
                },
                bounds: Rect::new(190.0, 365.0, 210.0, 48.0),
                fill: Some(Color::from_srgb_u8(16, 185, 129, 255)),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: Some(frame_id),
                children: Vec::new(),
            },
        );
        doc.insert_child_node(
            frame_id,
            Node {
                name: "Title".to_string(),
                kind: NodeKind::Text {
                    content: "Vekta Design".to_string(),
                    font_family: default_font_family(),
                    font_size: 26.0,
                    font_weight: 700.0,
                    italic: false,
                    line_height: None,
                    letter_spacing: -0.4,
                    align: TextAlign::Left,
                    resize_mode: TextResizeMode::AutoWidth,
                },
                bounds: Rect::new(190.0, 106.0, 260.0, 34.0),
                fill: Some(Color::from_srgb_u8(243, 244, 246, 255)),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: Some(frame_id),
                children: Vec::new(),
            },
        );
        doc
    }

    /// Insert a node onto a page's root draw list directly (used during initialization).
    pub fn insert_root_node(&mut self, page_id: PageId, node: Node) -> NodeId {
        let mut node = node;
        node.parent = None;
        let id = self.nodes.insert(node);
        if let Some(page) = self.pages.get_mut(page_id) {
            page.roots.push(id);
        }
        id
    }

    /// Insert a child node under `parent_id` (used during initialization).
    pub fn insert_child_node(&mut self, parent_id: NodeId, node: Node) -> NodeId {
        let mut node = node;
        node.parent = Some(parent_id);
        let id = self.nodes.insert(node);
        if let Some(parent) = self.nodes.get_mut(parent_id) {
            parent.children.push(id);
        }
        id
    }

    /// Migrate legacy flat documents (where parented nodes sat in `page.roots`)
    /// into true recursive `parent.children` trees, validate container kinds and
    /// same-page ownership, and break any multi-node cycles in `children`.
    pub fn normalize_hierarchy(&mut self) {
        let all_ids: Vec<NodeId> = self.nodes.keys().collect();
        for id in &all_ids {
            if let Some(n) = self.nodes.get_mut(*id) {
                n.children.retain(|c| *c != *id);
                let mut seen = HashSet::new();
                n.children.retain(|c| seen.insert(*c));
            }
        }
        let mut page_of: std::collections::HashMap<NodeId, PageId> =
            std::collections::HashMap::new();
        for page_id in self.page_order.clone() {
            let roots = self
                .pages
                .get(page_id)
                .map(|p| p.roots.clone())
                .unwrap_or_default();
            for r in roots {
                let mut stack = vec![r];
                while let Some(cur) = stack.pop() {
                    if page_of.contains_key(&cur) {
                        continue;
                    }
                    page_of.insert(cur, page_id);
                    if let Some(n) = self.nodes.get(cur) {
                        stack.extend(n.children.iter().copied());
                    }
                }
            }
        }
        for page_id in self.page_order.clone() {
            let roots = self
                .pages
                .get(page_id)
                .map(|p| p.roots.clone())
                .unwrap_or_default();
            let mut keep_roots = Vec::new();
            for id in roots {
                let Some(parent_opt) = self.nodes.get(id).map(|n| n.parent) else {
                    continue;
                };
                if let Some(parent_id) = parent_opt {
                    let valid_container = self.nodes.get(parent_id).is_some_and(|p| {
                        matches!(p.kind, NodeKind::Frame { .. } | NodeKind::Group)
                    });
                    let same_page = page_of.get(&parent_id) == Some(&page_id);
                    if valid_container
                        && same_page
                        && parent_id != id
                        && !self.is_ancestor(id, parent_id)
                    {
                        if let Some(parent) = self.nodes.get_mut(parent_id)
                            && !parent.children.contains(&id)
                        {
                            parent.children.push(id);
                        }
                    } else if let Some(n) = self.nodes.get_mut(id) {
                        n.parent = None;
                        keep_roots.push(id);
                    }
                } else {
                    keep_roots.push(id);
                }
            }
            if let Some(page) = self.pages.get_mut(page_id) {
                page.roots = keep_roots;
            }
        }
        // Walk every page's tree and break any remaining multi-node cycles or shared edges.
        let valid: HashSet<NodeId> = self.nodes.keys().collect();
        let mut visited: HashSet<NodeId> = HashSet::new();
        for page_id in self.page_order.clone() {
            let roots = self
                .pages
                .get(page_id)
                .map(|p| p.roots.clone())
                .unwrap_or_default();
            let mut clean_roots = Vec::new();
            for root in roots {
                if valid.contains(&root) && visited.insert(root) {
                    if let Some(n) = self.nodes.get_mut(root) {
                        n.parent = None;
                    }
                    clean_roots.push(root);
                    self.prune_tree_cycles(root, &valid, &mut visited);
                }
            }
            if let Some(page) = self.pages.get_mut(page_id) {
                page.roots = clean_roots;
            }
        }
        for id in all_ids {
            if !visited.contains(&id)
                && let Some(n) = self.nodes.get_mut(id)
            {
                n.children.clear();
                n.parent = None;
            }
        }
    }

    fn prune_tree_cycles(
        &mut self,
        parent_id: NodeId,
        valid: &HashSet<NodeId>,
        visited: &mut HashSet<NodeId>,
    ) {
        let children = self
            .nodes
            .get(parent_id)
            .map(|n| n.children.clone())
            .unwrap_or_default();
        let mut clean = Vec::new();
        for child in children {
            if valid.contains(&child) && visited.insert(child) {
                if let Some(cnode) = self.nodes.get_mut(child) {
                    cnode.parent = Some(parent_id);
                }
                clean.push(child);
                self.prune_tree_cycles(child, valid, visited);
            }
        }
        if let Some(pnode) = self.nodes.get_mut(parent_id) {
            pnode.children = clean;
        }
    }

    /// True if `id` is attached (as root or descendant) on `page_id` (cycle-safe).
    pub fn is_on_page(&self, page_id: PageId, mut id: NodeId) -> bool {
        let Some(page) = self.pages.get(page_id) else {
            return false;
        };
        let mut visited = HashSet::new();
        while let Some(node) = self.nodes.get(id) {
            if !visited.insert(id) {
                return false;
            }
            if let Some(parent) = node.parent {
                id = parent;
            } else {
                return page.roots.contains(&id);
            }
        }
        false
    }

    /// True if `ancestor` lies on `node`'s parent chain.
    pub fn is_ancestor(&self, ancestor: NodeId, mut node: NodeId) -> bool {
        let mut visited = HashSet::new();
        while let Some(parent) = self.nodes.get(node).and_then(|n| n.parent) {
            if !visited.insert(node) {
                break;
            }
            if parent == ancestor {
                return true;
            }
            node = parent;
        }
        false
    }

    /// Collect all descendant node IDs under `id` in pre-order (cycle-safe).
    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        self.collect_descendants(id, &mut out, &mut visited);
        out
    }

    fn collect_descendants(
        &self,
        id: NodeId,
        out: &mut Vec<NodeId>,
        visited: &mut HashSet<NodeId>,
    ) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        for &child in &node.children {
            if visited.insert(child) {
                out.push(child);
                self.collect_descendants(child, out, visited);
            }
        }
    }

    /// Compute the union bounds across all existing direct children of `id`.
    pub fn group_bounds(&self, id: NodeId) -> Option<Rect> {
        let node = self.nodes.get(id)?;
        self.selection_bounds(&node.children)
    }

    /// Ordered visible nodes on the active page (back-to-front).
    pub fn active_roots(&self) -> &[NodeId] {
        self.active_page
            .and_then(|p| self.pages.get(p))
            .map(|p| p.roots.as_slice())
            .unwrap_or(&[])
    }

    /// Total number of nodes attached on `page` (roots + descendants).
    pub fn page_layer_rows(
        &self,
        page_id: PageId,
        collapsed: &HashSet<NodeId>,
    ) -> Vec<(NodeId, usize, bool)> {
        let mut rows = Vec::new();
        let Some(page) = self.pages.get(page_id) else {
            return rows;
        };
        let mut visited = HashSet::new();
        for &id in page.roots.iter().rev() {
            self.push_layer_rows(id, 0, collapsed, &mut visited, &mut rows);
        }
        rows
    }

    fn push_layer_rows(
        &self,
        id: NodeId,
        depth: usize,
        collapsed: &HashSet<NodeId>,
        visited: &mut HashSet<NodeId>,
        rows: &mut Vec<(NodeId, usize, bool)>,
    ) {
        if !visited.insert(id) {
            return;
        }
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let has_children = !node.children.is_empty();
        rows.push((id, depth, has_children));
        if has_children && !collapsed.contains(&id) {
            for &child in node.children.iter().rev() {
                self.push_layer_rows(child, depth + 1, collapsed, visited, rows);
            }
        }
    }

    /// Top-most unlocked, visible node hit at canvas coordinate `(x, y)` using
    /// Figma defaults (click inside `Frame` hits child directly; click inside
    /// `Group` hits the `Group` as a unit; `deep = true` selects innermost leaf).
    pub fn hit_test_mode(&self, x: f32, y: f32, deep: bool) -> Option<NodeId> {
        let mut visited = HashSet::new();
        for &id in self.active_roots().iter().rev() {
            if let Some(hit) = self.hit_test_node(id, x, y, deep, &mut visited) {
                return Some(hit);
            }
        }
        None
    }

    fn hit_test_node(
        &self,
        id: NodeId,
        x: f32,
        y: f32,
        deep: bool,
        visited: &mut HashSet<NodeId>,
    ) -> Option<NodeId> {
        if !visited.insert(id) {
            return None;
        }
        let node = self.nodes.get(id)?;
        if !node.visible || node.locked {
            return None;
        }
        let b = node.bounds.normalized();
        let clipped_out =
            matches!(node.kind, NodeKind::Frame { clip_content: true }) && !b.contains(x, y);
        if !clipped_out {
            for &child in node.children.iter().rev() {
                if let Some(hit) = self.hit_test_node(child, x, y, deep, visited) {
                    if !deep && matches!(node.kind, NodeKind::Group) {
                        return Some(id);
                    }
                    return Some(hit);
                }
            }
        }
        if matches!(node.kind, NodeKind::Group) {
            return None;
        }
        let hit = match node.kind {
            NodeKind::Line { flip_x, flip_y } | NodeKind::Arrow { flip_x, flip_y } => {
                let sx = if flip_x { b.x + b.w } else { b.x };
                let sy = if flip_y { b.y + b.h } else { b.y };
                let ex = if flip_x { b.x } else { b.x + b.w };
                let ey = if flip_y { b.y } else { b.y + b.h };
                let sw = node.stroke.map(|(_, w)| w).unwrap_or(2.0);
                point_to_segment_dist(x, y, (sx, sy), (ex, ey)) <= 6.0 + sw * 0.5
            }
            _ => b.contains(x, y),
        };
        hit.then_some(id)
    }

    /// Top-most unlocked, visible node hit at canvas coordinate `(x, y)`.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_mode(x, y, false)
    }

    /// All visible, unlocked nodes intersecting a marquee rectangle (respecting
    /// `Frame` clip bounds and treating `Group`s as single selectable units).
    pub fn hit_test_rect(&self, marquee: Rect) -> Vec<NodeId> {
        let target = marquee.normalized();
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        for &id in self.active_roots() {
            self.hit_test_rect_node(id, target, &mut visited, &mut out);
        }
        out
    }

    fn hit_test_rect_node(
        &self,
        id: NodeId,
        target: Rect,
        visited: &mut HashSet<NodeId>,
        out: &mut Vec<NodeId>,
    ) {
        if !visited.insert(id) {
            return;
        }
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        if !node.visible || node.locked {
            return;
        }
        let b = node.bounds.normalized();
        if matches!(node.kind, NodeKind::Group) {
            let mut child_hits = Vec::new();
            for &child in &node.children {
                self.hit_test_rect_node(child, target, visited, &mut child_hits);
            }
            if !child_hits.is_empty() {
                out.push(id);
            }
            return;
        }
        if b.intersects(target) {
            out.push(id);
        }
        let child_target = if matches!(node.kind, NodeKind::Frame { clip_content: true }) {
            target.intersect(b)
        } else {
            Some(target)
        };
        if let Some(ct) = child_target {
            for &child in &node.children {
                self.hit_test_rect_node(child, ct, visited, out);
            }
        }
    }

    /// Union bounding rectangle enclosing all existing nodes in `selected`.
    pub fn selection_bounds(&self, selected: &[NodeId]) -> Option<Rect> {
        let mut iter = selected.iter().filter_map(|id| self.nodes.get(*id));
        let mut acc = iter.next()?.bounds.normalized();
        for node in iter {
            acc = acc.union(node.bounds);
        }
        Some(acc)
    }
}

/// High-level mutation commands routed through [`CommandBus`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Add a new node to the active page.
    CreateNode {
        /// Node data.
        node: Node,
    },
    /// Remove an existing node from the active page.
    DeleteNode {
        /// Target node ID.
        id: NodeId,
    },
    /// Update node position and dimensions.
    SetBounds {
        /// Target node ID.
        id: NodeId,
        /// New bounding rect.
        bounds: Rect,
    },
    /// Update node solid fill color.
    SetFill {
        /// Target node ID.
        id: NodeId,
        /// New optional fill.
        fill: Option<Color>,
    },
    /// Update corner radius on a rectangle, polygon, or star node.
    SetCornerRadius {
        /// Target node ID.
        id: NodeId,
        /// New corner radius.
        radius: f32,
    },
    /// Update corner smoothing (`0.0..=1.0`) on a rectangle node.
    SetCornerSmoothing {
        /// Target node ID.
        id: NodeId,
        /// New smoothing factor.
        smoothing: f32,
    },
    /// Update arc start/sweep angle and inner ratio on an ellipse node.
    SetEllipseParams {
        /// Target node ID.
        id: NodeId,
        /// Start angle in degrees.
        start_angle: f32,
        /// Sweep angle in degrees.
        sweep_angle: f32,
        /// Inner cutout ratio (`0.0..=0.99`).
        inner_ratio: f32,
    },
    /// Update side count and corner radius on a polygon node.
    SetPolygonParams {
        /// Target node ID.
        id: NodeId,
        /// Number of sides (`3..=60`).
        sides: u32,
        /// Corner radius in px.
        corner_radius: f32,
    },
    /// Update point count, inner ratio, and corner radius on a star node.
    SetStarParams {
        /// Target node ID.
        id: NodeId,
        /// Number of points (`3..=60`).
        points: u32,
        /// Inner radius ratio (`0.05..=0.95`).
        inner_ratio: f32,
        /// Corner radius in px.
        corner_radius: f32,
    },
    /// Update UTF-8 text content on a `Text` node.
    SetTextContent {
        /// Target text node ID.
        id: NodeId,
        /// New paragraph text.
        content: String,
    },
    /// Update typography properties on a `Text` node.
    SetTextStyle {
        /// Target text node ID.
        id: NodeId,
        /// New typography style.
        style: TextStyle,
    },
    /// Rename a node.
    SetName {
        /// Target node ID.
        id: NodeId,
        /// New display name.
        name: String,
    },
    /// Toggle visibility.
    SetVisible {
        /// Target node ID.
        id: NodeId,
        /// New visibility flag.
        visible: bool,
    },
    /// Toggle edit lock.
    SetLocked {
        /// Target node ID.
        id: NodeId,
        /// New lock flag.
        locked: bool,
    },
    /// Update stroke color (preserving width or defaulting to `2.0`).
    SetStrokeColor {
        /// Target node ID.
        id: NodeId,
        /// New stroke color.
        color: Color,
    },
    /// Update stroke width (preserving stroke color or defaulting to translucent white).
    SetStrokeWidth {
        /// Target node ID.
        id: NodeId,
        /// New width (`<= 0` removes stroke).
        width: f32,
    },
    /// Toggle `clip_content` on a `Frame` node.
    SetClipContent {
        /// Target frame node ID.
        id: NodeId,
        /// Whether children clip to the frame bounds.
        clip_content: bool,
    },
    /// Group the specified nodes into a new `NodeKind::Group` container.
    GroupNodes {
        /// Nodes to group (same page).
        ids: Vec<NodeId>,
    },
    /// Ungroup any `Group` or `Frame` containers in `ids`, promoting their children.
    UngroupNodes {
        /// Container IDs to ungroup.
        ids: Vec<NodeId>,
    },
    /// Move `id` to a new parent (`None` = active page root) and child index.
    ReparentNode {
        /// Node being moved.
        id: NodeId,
        /// Destination container (`None` = root).
        new_parent: Option<NodeId>,
        /// Destination index in back-to-front order.
        index: usize,
    },
    /// Create a new blank page and switch to it.
    CreatePage {
        /// Display name.
        name: String,
    },
    /// Rename an existing page.
    RenamePage {
        /// Target page ID.
        id: PageId,
        /// New display name.
        name: String,
    },
    /// Delete a page (fails if it is the last remaining page).
    DeletePage {
        /// Target page ID.
        id: PageId,
    },
    /// Switch the active page.
    SwitchPage {
        /// Target page ID.
        id: PageId,
    },
    /// Set a page's canvas background color.
    SetPageBackground {
        /// Target page ID.
        id: PageId,
        /// New background color.
        color: Color,
    },
}

/// ID replacement recorded when a SlotMap node or page is re-inserted during undo/redo.
#[derive(Debug, Clone, Copy)]
enum IdRemap {
    Node(NodeId, NodeId),
    Page(PageId, PageId),
}

/// Atomic state delta reversible in O(1) per patch.
#[derive(Debug, Clone, PartialEq)]
enum Patch {
    InsertRoot {
        page: PageId,
        index: usize,
        id: NodeId,
        node: Node,
    },
    RemoveRoot {
        page: PageId,
        index: usize,
        id: NodeId,
        node: Node,
    },
    InsertChild {
        parent: NodeId,
        index: usize,
        id: NodeId,
        node: Node,
    },
    RemoveChild {
        parent: NodeId,
        index: usize,
        id: NodeId,
        node: Node,
    },
    LinkNode {
        page: PageId,
        parent: Option<NodeId>,
        index: usize,
        id: NodeId,
    },
    UnlinkNode {
        page: PageId,
        parent: Option<NodeId>,
        index: usize,
        id: NodeId,
    },
    SetClipContent {
        id: NodeId,
        old: bool,
        new: bool,
    },
    InsertPage {
        page: PageId,
        index: usize,
        data: Page,
    },
    RemovePage {
        page: PageId,
        index: usize,
        data: Page,
    },
    RenamePage {
        page: PageId,
        old: String,
        new: String,
    },
    SetPageBackground {
        page: PageId,
        old: Color,
        new: Color,
    },
    SetActivePage {
        old: Option<PageId>,
        new: Option<PageId>,
    },
    SetBounds {
        id: NodeId,
        old: Rect,
        new: Rect,
    },
    SetFill {
        id: NodeId,
        old: Option<Color>,
        new: Option<Color>,
    },
    SetCornerRadius {
        id: NodeId,
        old: f32,
        new: f32,
    },
    SetCornerSmoothing {
        id: NodeId,
        old: f32,
        new: f32,
    },
    SetEllipseParams {
        id: NodeId,
        old: (f32, f32, f32),
        new: (f32, f32, f32),
    },
    SetPolygonParams {
        id: NodeId,
        old: (u32, f32),
        new: (u32, f32),
    },
    SetStarParams {
        id: NodeId,
        old: (u32, f32, f32),
        new: (u32, f32, f32),
    },
    SetTextContent {
        id: NodeId,
        old: String,
        new: String,
    },
    SetTextStyle {
        id: NodeId,
        old: TextStyle,
        new: TextStyle,
    },
    SetName {
        id: NodeId,
        old: String,
        new: String,
    },
    SetVisible {
        id: NodeId,
        old: bool,
        new: bool,
    },
    SetLocked {
        id: NodeId,
        old: bool,
        new: bool,
    },
    SetStroke {
        id: NodeId,
        old: Option<(Color, f32)>,
        new: Option<(Color, f32)>,
    },
}

impl Patch {
    fn apply_remap(&mut self, remap: IdRemap) {
        match remap {
            IdRemap::Node(old, new) => self.rewrite_node_id(old, new),
            IdRemap::Page(old, new) => self.rewrite_page_id(old, new),
        }
    }

    fn rewrite_node_id(&mut self, old: NodeId, new: NodeId) {
        let fix = |slot: &mut NodeId| {
            if *slot == old {
                *slot = new;
            }
        };
        match self {
            Self::InsertRoot { id, node, .. } | Self::RemoveRoot { id, node, .. } => {
                fix(id);
                rewrite_embedded_node(node, old, new);
            }
            Self::InsertChild {
                parent, id, node, ..
            }
            | Self::RemoveChild {
                parent, id, node, ..
            } => {
                fix(parent);
                fix(id);
                rewrite_embedded_node(node, old, new);
            }
            Self::LinkNode { parent, id, .. } | Self::UnlinkNode { parent, id, .. } => {
                if let Some(p) = parent {
                    fix(p);
                }
                fix(id);
            }
            Self::InsertPage { data, .. } | Self::RemovePage { data, .. } => {
                for r in &mut data.roots {
                    fix(r);
                }
            }
            Self::SetBounds { id, .. }
            | Self::SetFill { id, .. }
            | Self::SetCornerRadius { id, .. }
            | Self::SetCornerSmoothing { id, .. }
            | Self::SetEllipseParams { id, .. }
            | Self::SetPolygonParams { id, .. }
            | Self::SetStarParams { id, .. }
            | Self::SetTextContent { id, .. }
            | Self::SetTextStyle { id, .. }
            | Self::SetName { id, .. }
            | Self::SetVisible { id, .. }
            | Self::SetLocked { id, .. }
            | Self::SetStroke { id, .. }
            | Self::SetClipContent { id, .. } => fix(id),
            Self::RenamePage { .. }
            | Self::SetPageBackground { .. }
            | Self::SetActivePage { .. } => {}
        }
    }

    fn rewrite_page_id(&mut self, old: PageId, new: PageId) {
        let fix = |slot: &mut PageId| {
            if *slot == old {
                *slot = new;
            }
        };
        match self {
            Self::InsertRoot { page, .. }
            | Self::RemoveRoot { page, .. }
            | Self::LinkNode { page, .. }
            | Self::UnlinkNode { page, .. }
            | Self::InsertPage { page, .. }
            | Self::RemovePage { page, .. }
            | Self::RenamePage { page, .. }
            | Self::SetPageBackground { page, .. } => fix(page),
            Self::SetActivePage { old: o, new: n } => {
                if *o == Some(old) {
                    *o = Some(new);
                }
                if *n == Some(old) {
                    *n = Some(new);
                }
            }
            _ => {}
        }
    }
}

fn rewrite_embedded_node(node: &mut Node, old: NodeId, new: NodeId) {
    if node.parent == Some(old) {
        node.parent = Some(new);
    }
    for c in &mut node.children {
        if *c == old {
            *c = new;
        }
    }
}

fn rewrite_tx_stacks(
    undo_stack: &mut [Transaction],
    redo_stack: &mut [Transaction],
    remap: IdRemap,
) {
    for tx in undo_stack.iter_mut().chain(redo_stack.iter_mut()) {
        for patch in &mut tx.patches {
            patch.apply_remap(remap);
        }
    }
}

/// Atomic undoable group of patches (used by UI tools, plugins, AI, and MCP).
#[derive(Debug, Clone)]
pub struct Transaction {
    /// Label displayed in Undo/Redo history.
    pub label: String,
    patches: Vec<Patch>,
}

/// Dirty flags tracking which regions and subsystems need incremental updates
/// after document mutations (`ADR-0004`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirtyState {
    /// True when any visible scene attribute or page state changed.
    pub scene_dirty: bool,
    /// True when node geometry, visibility, hierarchy, or active page changed.
    pub spatial_dirty: bool,
    /// True when nodes were added, removed, re-parented, toggled visibility, or page switched.
    pub structural_dirty: bool,
    /// Specific node IDs modified since the last [`CommandBus::take_dirty`] call.
    pub dirty_nodes: HashSet<NodeId>,
}

impl DirtyState {
    /// True if anything changed since the last drain.
    pub fn is_dirty(&self) -> bool {
        self.scene_dirty
            || self.spatial_dirty
            || self.structural_dirty
            || !self.dirty_nodes.is_empty()
    }

    /// Record a mutation affecting `id` (`spatial` = bounds changed; `structural` = tree/vis changed).
    pub fn mark_node(&mut self, id: NodeId, spatial: bool, structural: bool) {
        self.scene_dirty = true;
        self.spatial_dirty |= spatial || structural;
        self.structural_dirty |= structural;
        self.dirty_nodes.insert(id);
    }

    /// Record a full-scene spatial change (e.g., page insert/remove/switch).
    pub fn mark_spatial_all(&mut self) {
        self.scene_dirty = true;
        self.spatial_dirty = true;
        self.structural_dirty = true;
    }

    /// Reset all dirty flags after the renderer/index has synced.
    pub fn clear(&mut self) {
        self.scene_dirty = false;
        self.spatial_dirty = false;
        self.structural_dirty = false;
        self.dirty_nodes.clear();
    }
}

/// Exact `[min_x, min_y, max_x, max_y]` bounding box avoiding `origin + size` rounding drift.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Aabb {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

impl Aabb {
    fn from_rect(r: Rect) -> Self {
        let n = r.normalized();
        Self {
            min_x: n.x,
            min_y: n.y,
            max_x: n.x + n.w,
            max_y: n.y + n.h,
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }

    fn intersects(self, other: Self) -> bool {
        self.min_x <= other.max_x
            && self.max_x >= other.min_x
            && self.min_y <= other.max_y
            && self.max_y >= other.min_y
    }
}

#[derive(Debug, Clone)]
enum BvhKind {
    Leaf(NodeId),
    Internal(usize, usize),
}

#[derive(Debug, Clone)]
struct BvhNode {
    bounds: Aabb,
    parent: Option<usize>,
    kind: BvhKind,
}

/// Pure zero-dependency flat Bounding Volume Hierarchy (BVH) accelerating
/// point and marquee spatial queries with O(log N) incremental leaf refits (`ADR-0004`).
#[derive(Debug, Clone, Default)]
pub struct SpatialIndex {
    nodes: Vec<BvhNode>,
    leaf_map: std::collections::HashMap<NodeId, usize>,
    root: Option<usize>,
    indexed_page: Option<PageId>,
    leaf_count: usize,
}

impl SpatialIndex {
    /// Build a BVH over all visible nodes attached to `page_id` (cycle-safe & iterative).
    pub fn build(doc: &Document, page_id: PageId) -> Self {
        let mut items: Vec<(NodeId, Aabb)> = Vec::new();
        if let Some(page) = doc.pages.get(page_id) {
            let mut visited = HashSet::new();
            let mut stack: Vec<NodeId> = page.roots.iter().rev().copied().collect();
            while let Some(id) = stack.pop() {
                if !visited.insert(id) {
                    continue;
                }
                let Some(node) = doc.nodes.get(id) else {
                    continue;
                };
                if !node.visible {
                    continue;
                }
                items.push((id, Aabb::from_rect(node.bounds)));
                stack.extend(node.children.iter().rev().copied());
            }
        }
        let leaf_count = items.len();
        let mut nodes = Vec::with_capacity(leaf_count.saturating_mul(2));
        let mut leaf_map = std::collections::HashMap::with_capacity(leaf_count);
        let root = if items.is_empty() {
            None
        } else {
            Some(Self::build_slice(
                &mut nodes,
                &mut leaf_map,
                &mut items,
                None,
            ))
        };
        Self {
            nodes,
            leaf_map,
            root,
            indexed_page: doc.pages.contains_key(page_id).then_some(page_id),
            leaf_count,
        }
    }

    /// Incrementally refit modified leaves in O(log N) when only bounds changed,
    /// or rebuild cleanly when the page changes or hierarchy/visibility changed.
    pub fn sync(&mut self, doc: &Document, page_id: PageId, dirty: &DirtyState) {
        if self.indexed_page != Some(page_id) || dirty.structural_dirty {
            *self = Self::build(doc, page_id);
            return;
        }
        if !dirty.spatial_dirty {
            return;
        }
        let can_refit = dirty
            .dirty_nodes
            .iter()
            .all(|id| self.leaf_map.contains_key(id));
        if !can_refit {
            *self = Self::build(doc, page_id);
            return;
        }
        for id in &dirty.dirty_nodes {
            let Some(&leaf_idx) = self.leaf_map.get(id) else {
                continue;
            };
            let Some(node) = doc.nodes.get(*id) else {
                *self = Self::build(doc, page_id);
                return;
            };
            self.nodes[leaf_idx].bounds = Aabb::from_rect(node.bounds);
            let mut cur = self.nodes[leaf_idx].parent;
            while let Some(pidx) = cur {
                if let BvhKind::Internal(l, r) = self.nodes[pidx].kind {
                    let merged = self.nodes[l].bounds.union(self.nodes[r].bounds);
                    if self.nodes[pidx].bounds == merged {
                        break;
                    }
                    self.nodes[pidx].bounds = merged;
                }
                cur = self.nodes[pidx].parent;
            }
        }
    }

    /// Number of indexed visible nodes.
    pub fn len(&self) -> usize {
        self.leaf_count
    }

    /// True if no visible nodes are indexed.
    pub fn is_empty(&self) -> bool {
        self.leaf_count == 0
    }

    /// Return all indexed nodes whose bounds intersect `query`.
    pub fn query_rect(&self, query: Rect) -> Vec<NodeId> {
        let q = Aabb::from_rect(query);
        let mut out = Vec::new();
        if let Some(root) = self.root {
            let mut stack = vec![root];
            while let Some(idx) = stack.pop() {
                let n = &self.nodes[idx];
                if !n.bounds.intersects(q) {
                    continue;
                }
                match n.kind {
                    BvhKind::Leaf(id) => out.push(id),
                    BvhKind::Internal(l, r) => {
                        stack.push(l);
                        stack.push(r);
                    }
                }
            }
        }
        out
    }

    /// Return all indexed nodes whose bounds contain `(x, y)`.
    pub fn query_point(&self, x: f32, y: f32) -> Vec<NodeId> {
        self.query_rect(Rect::new(x, y, 0.0, 0.0))
    }

    fn build_slice(
        nodes: &mut Vec<BvhNode>,
        leaf_map: &mut std::collections::HashMap<NodeId, usize>,
        items: &mut [(NodeId, Aabb)],
        parent: Option<usize>,
    ) -> usize {
        if items.len() == 1 {
            let (id, bounds) = items[0];
            let idx = nodes.len();
            nodes.push(BvhNode {
                bounds,
                parent,
                kind: BvhKind::Leaf(id),
            });
            leaf_map.insert(id, idx);
            return idx;
        }
        let mut total = items[0].1;
        for (_, r) in &items[1..] {
            total = total.union(*r);
        }
        let split_x = (total.max_x - total.min_x) >= (total.max_y - total.min_y);
        items.sort_by(|a, b| {
            let ca = if split_x {
                (a.1.min_x + a.1.max_x) * 0.5
            } else {
                (a.1.min_y + a.1.max_y) * 0.5
            };
            let cb = if split_x {
                (b.1.min_x + b.1.max_x) * 0.5
            } else {
                (b.1.min_y + b.1.max_y) * 0.5
            };
            ca.total_cmp(&cb)
        });
        let idx = nodes.len();
        nodes.push(BvhNode {
            bounds: total,
            parent,
            kind: BvhKind::Internal(0, 0),
        });
        let mid = items.len() / 2;
        let left = Self::build_slice(nodes, leaf_map, &mut items[..mid], Some(idx));
        let right = Self::build_slice(nodes, leaf_map, &mut items[mid..], Some(idx));
        nodes[idx].kind = BvhKind::Internal(left, right);
        idx
    }
}

fn record_dirty_for_patches(dirty: &mut DirtyState, patches: &[Patch]) {
    for patch in patches {
        match patch {
            Patch::InsertRoot { id, .. } | Patch::RemoveRoot { id, .. } => {
                dirty.mark_node(*id, true, true);
            }
            Patch::InsertChild { parent, id, .. } | Patch::RemoveChild { parent, id, .. } => {
                dirty.mark_node(*parent, true, true);
                dirty.mark_node(*id, true, true);
            }
            Patch::LinkNode { parent, id, .. } | Patch::UnlinkNode { parent, id, .. } => {
                if let Some(p) = parent {
                    dirty.mark_node(*p, true, true);
                }
                dirty.mark_node(*id, true, true);
            }
            Patch::SetVisible { id, .. } => {
                dirty.mark_node(*id, true, true);
            }
            Patch::SetBounds { id, .. }
            | Patch::SetTextContent { id, .. }
            | Patch::SetTextStyle { id, .. } => {
                dirty.mark_node(*id, true, false);
            }
            Patch::SetClipContent { id, .. }
            | Patch::SetFill { id, .. }
            | Patch::SetCornerRadius { id, .. }
            | Patch::SetCornerSmoothing { id, .. }
            | Patch::SetEllipseParams { id, .. }
            | Patch::SetPolygonParams { id, .. }
            | Patch::SetStarParams { id, .. }
            | Patch::SetName { id, .. }
            | Patch::SetLocked { id, .. }
            | Patch::SetStroke { id, .. } => {
                dirty.mark_node(*id, false, false);
            }
            Patch::InsertPage { .. } | Patch::RemovePage { .. } | Patch::SetActivePage { .. } => {
                dirty.mark_spatial_all();
            }
            Patch::RenamePage { .. } | Patch::SetPageBackground { .. } => {
                dirty.scene_dirty = true;
            }
        }
    }
}

/// Executes commands and maintains the inverse-delta undo/redo stacks.
#[derive(Debug, Default)]
pub struct CommandBus {
    undo_stack: Vec<Transaction>,
    redo_stack: Vec<Transaction>,
    dirty: DirtyState,
}

impl CommandBus {
    /// Create a new empty command bus.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inspect accumulated dirty flags since the last [`Self::take_dirty`] call.
    pub fn dirty(&self) -> &DirtyState {
        &self.dirty
    }

    /// Take and reset accumulated dirty flags after syncing renderer/spatial caches.
    pub fn take_dirty(&mut self) -> DirtyState {
        std::mem::take(&mut self.dirty)
    }

    /// Execute a single command inside its own labeled transaction.
    pub fn execute(
        &mut self,
        doc: &mut Document,
        label: impl Into<String>,
        cmd: Command,
    ) -> Result<Option<NodeId>, CoreError> {
        let mut patches = Vec::new();
        let created = apply_command(doc, cmd, &mut patches)?;
        if !patches.is_empty() {
            record_dirty_for_patches(&mut self.dirty, &patches);
            self.undo_stack.push(Transaction {
                label: label.into(),
                patches,
            });
            self.redo_stack.clear();
        }
        Ok(created)
    }

    /// Execute multiple commands atomically inside a single undoable transaction.
    pub fn execute_batch(
        &mut self,
        doc: &mut Document,
        label: impl Into<String>,
        commands: Vec<Command>,
    ) -> Result<Vec<NodeId>, CoreError> {
        let mut patches = Vec::new();
        let mut created = Vec::new();
        for cmd in commands {
            match apply_command(doc, cmd, &mut patches) {
                Ok(Some(id)) => created.push(id),
                Ok(None) => {}
                Err(err) => {
                    let len = patches.len();
                    for i in (0..len).rev() {
                        if let Some(remap) = apply_inverse_patch(doc, &mut patches[i]) {
                            for (j, p) in patches.iter_mut().enumerate() {
                                if j != i {
                                    p.apply_remap(remap);
                                }
                            }
                            if matches!(remap, IdRemap::Page(..)) {
                                self.dirty.mark_spatial_all();
                            }
                        }
                    }
                    if !patches.is_empty() {
                        record_dirty_for_patches(&mut self.dirty, &patches);
                    }
                    return Err(err);
                }
            }
        }
        if !patches.is_empty() {
            record_dirty_for_patches(&mut self.dirty, &patches);
            self.undo_stack.push(Transaction {
                label: label.into(),
                patches,
            });
            self.redo_stack.clear();
        }
        Ok(created)
    }

    /// Number of available undo steps.
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// Number of available redo steps.
    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    /// Revert the most recent transaction using exact inverse deltas.
    pub fn undo(&mut self, doc: &mut Document) -> Result<String, CoreError> {
        let mut tx = self.undo_stack.pop().ok_or(CoreError::NothingToUndo)?;
        let len = tx.patches.len();
        for i in (0..len).rev() {
            if let Some(remap) = apply_inverse_patch(doc, &mut tx.patches[i]) {
                for (j, p) in tx.patches.iter_mut().enumerate() {
                    if j != i {
                        p.apply_remap(remap);
                    }
                }
                rewrite_tx_stacks(&mut self.undo_stack, &mut self.redo_stack, remap);
                if let IdRemap::Page(old, new) = remap
                    && doc.active_page == Some(old)
                {
                    doc.active_page = Some(new);
                }
            }
        }
        record_dirty_for_patches(&mut self.dirty, &tx.patches);
        let label = tx.label.clone();
        self.redo_stack.push(tx);
        Ok(label)
    }

    /// Re-apply the most recently undone transaction.
    pub fn redo(&mut self, doc: &mut Document) -> Result<String, CoreError> {
        let mut tx = self.redo_stack.pop().ok_or(CoreError::NothingToRedo)?;
        let len = tx.patches.len();
        for i in 0..len {
            if let Some(remap) = apply_forward_patch(doc, &mut tx.patches[i]) {
                for (j, p) in tx.patches.iter_mut().enumerate() {
                    if j != i {
                        p.apply_remap(remap);
                    }
                }
                rewrite_tx_stacks(&mut self.undo_stack, &mut self.redo_stack, remap);
                if let IdRemap::Page(old, new) = remap
                    && doc.active_page == Some(old)
                {
                    doc.active_page = Some(new);
                }
            }
        }
        record_dirty_for_patches(&mut self.dirty, &tx.patches);
        let label = tx.label.clone();
        self.undo_stack.push(tx);
        Ok(label)
    }
}

fn apply_command(
    doc: &mut Document,
    cmd: Command,
    patches: &mut Vec<Patch>,
) -> Result<Option<NodeId>, CoreError> {
    match cmd {
        Command::CreateNode { node } => {
            let page_id = doc.active_page.ok_or(CoreError::PageNotFound)?;
            let id = doc.nodes.insert(node.clone());
            let page = doc.pages.get_mut(page_id).ok_or(CoreError::PageNotFound)?;
            let index = page.roots.len();
            page.roots.push(id);
            patches.push(Patch::InsertRoot {
                page: page_id,
                index,
                id,
                node,
            });
            Ok(Some(id))
        }
        Command::DeleteNode { id } => {
            let page_id = doc.active_page.ok_or(CoreError::PageNotFound)?;
            if !doc.is_on_page(page_id, id) {
                return Err(CoreError::NodeNotFound);
            }
            let parent_opt = doc.nodes[id].parent;
            let attach_index = match parent_opt {
                None => doc
                    .pages
                    .get(page_id)
                    .ok_or(CoreError::PageNotFound)?
                    .roots
                    .iter()
                    .position(|&r| r == id)
                    .ok_or(CoreError::NodeNotFound)?,
                Some(parent_id) => doc
                    .nodes
                    .get(parent_id)
                    .ok_or(CoreError::NodeNotFound)?
                    .children
                    .iter()
                    .position(|&c| c == id)
                    .ok_or(CoreError::NodeNotFound)?,
            };
            delete_subtree(doc, page_id, id, parent_opt, attach_index, patches);
            cleanup_or_refit_ancestor_groups(doc, page_id, parent_opt, patches);
            Ok(None)
        }
        Command::SetBounds { id, bounds } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            let old = node.bounds;
            if old != bounds {
                node.bounds = bounds;
                patches.push(Patch::SetBounds {
                    id,
                    old,
                    new: bounds,
                });
            }
            Ok(None)
        }
        Command::SetFill { id, fill } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            let old = node.fill;
            if old != fill {
                node.fill = fill;
                patches.push(Patch::SetFill { id, old, new: fill });
            }
            Ok(None)
        }
        Command::SetCornerRadius { id, radius } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            let clamped = radius.max(0.0);
            let old = match &mut node.kind {
                NodeKind::Rect { corner_radius, .. }
                | NodeKind::Polygon { corner_radius, .. }
                | NodeKind::Star { corner_radius, .. } => {
                    let prev = *corner_radius;
                    if (prev - clamped).abs() > f32::EPSILON {
                        *corner_radius = clamped;
                        Some(prev)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(old) = old {
                patches.push(Patch::SetCornerRadius {
                    id,
                    old,
                    new: clamped,
                });
            }
            Ok(None)
        }
        Command::SetCornerSmoothing { id, smoothing } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            if let NodeKind::Rect {
                corner_smoothing, ..
            } = &mut node.kind
            {
                let old = *corner_smoothing;
                let clamped = smoothing.clamp(0.0, 1.0);
                if (old - clamped).abs() > f32::EPSILON {
                    *corner_smoothing = clamped;
                    patches.push(Patch::SetCornerSmoothing {
                        id,
                        old,
                        new: clamped,
                    });
                }
            }
            Ok(None)
        }
        Command::SetEllipseParams {
            id,
            start_angle,
            sweep_angle,
            inner_ratio,
        } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            if let NodeKind::Ellipse {
                start_angle: sa,
                sweep_angle: sw,
                inner_ratio: ir,
            } = &mut node.kind
            {
                let old = (*sa, *sw, *ir);
                let new = (
                    start_angle,
                    sweep_angle.clamp(-360.0, 360.0),
                    inner_ratio.clamp(0.0, 0.99),
                );
                if old != new {
                    *sa = new.0;
                    *sw = new.1;
                    *ir = new.2;
                    patches.push(Patch::SetEllipseParams { id, old, new });
                }
            }
            Ok(None)
        }
        Command::SetPolygonParams {
            id,
            sides,
            corner_radius,
        } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            if let NodeKind::Polygon {
                sides: s,
                corner_radius: r,
            } = &mut node.kind
            {
                let old = (*s, *r);
                let new = (sides.clamp(3, 60), corner_radius.max(0.0));
                if old != new {
                    *s = new.0;
                    *r = new.1;
                    patches.push(Patch::SetPolygonParams { id, old, new });
                }
            }
            Ok(None)
        }
        Command::SetStarParams {
            id,
            points,
            inner_ratio,
            corner_radius,
        } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            if let NodeKind::Star {
                points: p,
                inner_ratio: ir,
                corner_radius: r,
            } = &mut node.kind
            {
                let old = (*p, *ir, *r);
                let new = (
                    points.clamp(3, 60),
                    inner_ratio.clamp(0.05, 0.95),
                    corner_radius.max(0.0),
                );
                if old != new {
                    *p = new.0;
                    *ir = new.1;
                    *r = new.2;
                    patches.push(Patch::SetStarParams { id, old, new });
                }
            }
            Ok(None)
        }
        Command::SetTextContent { id, content } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            if let NodeKind::Text { content: c, .. } = &mut node.kind
                && *c != content
            {
                let old = std::mem::replace(c, content.clone());
                patches.push(Patch::SetTextContent {
                    id,
                    old,
                    new: content,
                });
            }
            Ok(None)
        }
        Command::SetTextStyle { id, style } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            if let NodeKind::Text {
                font_family,
                font_size,
                font_weight,
                italic,
                line_height,
                letter_spacing,
                align,
                resize_mode,
                ..
            } = &mut node.kind
            {
                let old = TextStyle {
                    font_family: font_family.clone(),
                    font_size: *font_size,
                    font_weight: *font_weight,
                    italic: *italic,
                    line_height: *line_height,
                    letter_spacing: *letter_spacing,
                    align: *align,
                    resize_mode: *resize_mode,
                };
                let sanitized = TextStyle {
                    font_family: style.font_family,
                    font_size: if style.font_size.is_finite() && style.font_size > 0.0 {
                        style.font_size.clamp(1.0, 1024.0)
                    } else {
                        old.font_size
                    },
                    font_weight: if style.font_weight.is_finite() {
                        style.font_weight.clamp(100.0, 900.0)
                    } else {
                        old.font_weight
                    },
                    italic: style.italic,
                    line_height: style
                        .line_height
                        .filter(|v| v.is_finite() && *v > 0.0)
                        .map(|v| v.clamp(1.0, 4096.0)),
                    letter_spacing: if style.letter_spacing.is_finite() {
                        style.letter_spacing.clamp(-200.0, 200.0)
                    } else {
                        0.0
                    },
                    align: style.align,
                    resize_mode: style.resize_mode,
                };
                if old != sanitized {
                    *font_family = sanitized.font_family.clone();
                    *font_size = sanitized.font_size;
                    *font_weight = sanitized.font_weight;
                    *italic = sanitized.italic;
                    *line_height = sanitized.line_height;
                    *letter_spacing = sanitized.letter_spacing;
                    *align = sanitized.align;
                    *resize_mode = sanitized.resize_mode;
                    patches.push(Patch::SetTextStyle {
                        id,
                        old,
                        new: sanitized,
                    });
                }
            }
            Ok(None)
        }
        Command::SetName { id, name } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            if node.name != name {
                let old = std::mem::replace(&mut node.name, name.clone());
                patches.push(Patch::SetName { id, old, new: name });
            }
            Ok(None)
        }
        Command::SetVisible { id, visible } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            let old = node.visible;
            if old != visible {
                node.visible = visible;
                patches.push(Patch::SetVisible {
                    id,
                    old,
                    new: visible,
                });
            }
            Ok(None)
        }
        Command::SetLocked { id, locked } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            let old = node.locked;
            if old != locked {
                node.locked = locked;
                patches.push(Patch::SetLocked {
                    id,
                    old,
                    new: locked,
                });
            }
            Ok(None)
        }
        Command::SetStrokeColor { id, color } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            let old = node.stroke;
            let width = old.map(|(_, w)| w).unwrap_or(2.0);
            let new = Some((color, width));
            if old != new {
                node.stroke = new;
                patches.push(Patch::SetStroke { id, old, new });
            }
            Ok(None)
        }
        Command::SetStrokeWidth { id, width } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            let old = node.stroke;
            let new = if width <= 0.0 {
                None
            } else {
                let color = old
                    .map(|(c, _)| c)
                    .unwrap_or_else(|| Color::from_srgb_u8(255, 255, 255, 160));
                Some((color, width))
            };
            if old != new {
                node.stroke = new;
                patches.push(Patch::SetStroke { id, old, new });
            }
            Ok(None)
        }
        Command::SetClipContent { id, clip_content } => {
            let node = doc.nodes.get_mut(id).ok_or(CoreError::NodeNotFound)?;
            if let NodeKind::Frame { clip_content: cc } = &mut node.kind {
                let old = *cc;
                if old != clip_content {
                    *cc = clip_content;
                    patches.push(Patch::SetClipContent {
                        id,
                        old,
                        new: clip_content,
                    });
                }
            }
            Ok(None)
        }
        Command::GroupNodes { ids } => {
            let page_id = doc.active_page.ok_or(CoreError::PageNotFound)?;
            let mut valid: Vec<NodeId> = Vec::new();
            for id in ids {
                if doc.is_on_page(page_id, id) && !valid.contains(&id) {
                    valid.push(id);
                }
            }
            // Drop any node that is a descendant of another selected node.
            let mut top_selected: Vec<NodeId> = valid
                .iter()
                .copied()
                .filter(|&id| {
                    !valid
                        .iter()
                        .any(|&other| other != id && doc.is_ancestor(other, id))
                })
                .collect();
            if top_selected.is_empty() {
                return Ok(None);
            }
            let group_bounds = doc
                .selection_bounds(&top_selected)
                .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
            let first_parent = doc.nodes[top_selected[0]].parent;
            let insert_parent = if top_selected
                .iter()
                .all(|&id| doc.nodes[id].parent == first_parent)
            {
                first_parent
            } else {
                None
            };
            // Preserve existing back-to-front sibling stacking order.
            let sibs_snapshot = match insert_parent {
                None => doc.pages[page_id].roots.clone(),
                Some(p) => doc.nodes[p].children.clone(),
            };
            top_selected.sort_by_key(|id| {
                sibs_snapshot
                    .iter()
                    .position(|s| s == id)
                    .unwrap_or(sibs_snapshot.len())
            });
            let insert_at = top_selected
                .iter()
                .filter_map(|id| sibs_snapshot.iter().position(|s| s == id))
                .max()
                .map(|p| p + 1)
                .unwrap_or(sibs_snapshot.len());
            let group_node = Node {
                name: format!("Group {}", doc.nodes.len() + 1),
                kind: NodeKind::Group,
                bounds: group_bounds,
                fill: None,
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: insert_parent,
                children: Vec::new(),
            };
            let group_id = doc.nodes.insert(group_node.clone());
            match insert_parent {
                None => {
                    let pos = insert_at.min(doc.pages[page_id].roots.len());
                    doc.pages[page_id].roots.insert(pos, group_id);
                    patches.push(Patch::InsertRoot {
                        page: page_id,
                        index: pos,
                        id: group_id,
                        node: group_node,
                    });
                }
                Some(parent_id) => {
                    let pos = insert_at.min(doc.nodes[parent_id].children.len());
                    doc.nodes[parent_id].children.insert(pos, group_id);
                    patches.push(Patch::InsertChild {
                        parent: parent_id,
                        index: pos,
                        id: group_id,
                        node: group_node,
                    });
                }
            }
            let mut old_parents = Vec::new();
            for (child_idx, &id) in top_selected.iter().enumerate() {
                let old_parent = doc.nodes[id].parent;
                if let Some(op) = old_parent {
                    old_parents.push(op);
                }
                let old_index = match old_parent {
                    None => doc.pages[page_id]
                        .roots
                        .iter()
                        .position(|&r| r == id)
                        .ok_or(CoreError::NodeNotFound)?,
                    Some(op) => doc.nodes[op]
                        .children
                        .iter()
                        .position(|&c| c == id)
                        .ok_or(CoreError::NodeNotFound)?,
                };
                unlink_node(doc, page_id, old_parent, old_index, id);
                patches.push(Patch::UnlinkNode {
                    page: page_id,
                    parent: old_parent,
                    index: old_index,
                    id,
                });
                link_node(doc, page_id, Some(group_id), child_idx, id);
                patches.push(Patch::LinkNode {
                    page: page_id,
                    parent: Some(group_id),
                    index: child_idx,
                    id,
                });
            }
            for op in old_parents {
                if doc.nodes.contains_key(op) {
                    cleanup_or_refit_ancestor_groups(doc, page_id, Some(op), patches);
                }
            }
            Ok(Some(group_id))
        }
        Command::UngroupNodes { ids } => {
            let page_id = doc.active_page.ok_or(CoreError::PageNotFound)?;
            for id in ids {
                if !doc.is_on_page(page_id, id) {
                    continue;
                }
                let Some(node) = doc.nodes.get(id) else {
                    continue;
                };
                if !matches!(node.kind, NodeKind::Group | NodeKind::Frame { .. }) {
                    continue;
                }
                let parent_opt = node.parent;
                let children = node.children.clone();
                let insert_base = match parent_opt {
                    None => {
                        let Some(pos) = doc.pages[page_id].roots.iter().position(|&r| r == id)
                        else {
                            continue;
                        };
                        pos
                    }
                    Some(p) => {
                        let Some(pos) = doc.nodes[p].children.iter().position(|&c| c == id) else {
                            continue;
                        };
                        pos
                    }
                };
                for (offset, child_id) in children.iter().copied().enumerate() {
                    if let Some(pos) = doc.nodes[id].children.iter().position(|&c| c == child_id) {
                        unlink_node(doc, page_id, Some(id), pos, child_id);
                        patches.push(Patch::UnlinkNode {
                            page: page_id,
                            parent: Some(id),
                            index: pos,
                            id: child_id,
                        });
                        link_node(doc, page_id, parent_opt, insert_base + offset, child_id);
                        patches.push(Patch::LinkNode {
                            page: page_id,
                            parent: parent_opt,
                            index: insert_base + offset,
                            id: child_id,
                        });
                    }
                }
                // Remove the now-empty container.
                let removed_idx = match parent_opt {
                    None => doc.pages[page_id]
                        .roots
                        .iter()
                        .position(|&r| r == id)
                        .expect("container root exists"),
                    Some(p) => doc.nodes[p]
                        .children
                        .iter()
                        .position(|&c| c == id)
                        .expect("container child exists"),
                };
                remove_leaf_node(doc, page_id, parent_opt, removed_idx, id, patches);
                cleanup_or_refit_ancestor_groups(doc, page_id, parent_opt, patches);
            }
            Ok(None)
        }
        Command::ReparentNode {
            id,
            new_parent,
            index,
        } => {
            let page_id = doc.active_page.ok_or(CoreError::PageNotFound)?;
            if !doc.is_on_page(page_id, id) {
                return Err(CoreError::NodeNotFound);
            }
            if let Some(np) = new_parent {
                if !doc.is_on_page(page_id, np) {
                    return Err(CoreError::NodeNotFound);
                }
                if np == id || doc.is_ancestor(id, np) {
                    return Err(CoreError::CycleDetected);
                }
                let target = doc.nodes.get(np).ok_or(CoreError::NodeNotFound)?;
                if !matches!(target.kind, NodeKind::Frame { .. } | NodeKind::Group) {
                    return Err(CoreError::InvalidParent);
                }
            }
            let old_parent = doc.nodes[id].parent;
            let old_index = match old_parent {
                None => doc.pages[page_id]
                    .roots
                    .iter()
                    .position(|&r| r == id)
                    .ok_or(CoreError::NodeNotFound)?,
                Some(op) => doc.nodes[op]
                    .children
                    .iter()
                    .position(|&c| c == id)
                    .ok_or(CoreError::NodeNotFound)?,
            };
            let mut dest_index = index;
            if old_parent == new_parent && old_index < dest_index {
                dest_index = dest_index.saturating_sub(1);
            }
            if old_parent == new_parent && old_index == dest_index {
                return Ok(None);
            }
            unlink_node(doc, page_id, old_parent, old_index, id);
            patches.push(Patch::UnlinkNode {
                page: page_id,
                parent: old_parent,
                index: old_index,
                id,
            });
            let max_idx = match new_parent {
                None => doc.pages[page_id].roots.len(),
                Some(np) => doc.nodes[np].children.len(),
            };
            let clamped = dest_index.min(max_idx);
            link_node(doc, page_id, new_parent, clamped, id);
            patches.push(Patch::LinkNode {
                page: page_id,
                parent: new_parent,
                index: clamped,
                id,
            });
            cleanup_or_refit_ancestor_groups(doc, page_id, old_parent, patches);
            cleanup_or_refit_ancestor_groups(doc, page_id, new_parent, patches);
            Ok(None)
        }
        Command::CreatePage { name } => {
            let old_active = doc.active_page;
            let data = Page {
                name,
                background: Color::from_srgb_u8(28, 29, 34, 255),
                roots: Vec::new(),
            };
            let page_id = doc.pages.insert(data.clone());
            let index = doc.page_order.len();
            doc.page_order.push(page_id);
            doc.active_page = Some(page_id);
            patches.push(Patch::InsertPage {
                page: page_id,
                index,
                data,
            });
            patches.push(Patch::SetActivePage {
                old: old_active,
                new: Some(page_id),
            });
            Ok(None)
        }
        Command::RenamePage { id, name } => {
            let page = doc.pages.get_mut(id).ok_or(CoreError::PageNotFound)?;
            if page.name != name {
                let old = std::mem::replace(&mut page.name, name.clone());
                patches.push(Patch::RenamePage {
                    page: id,
                    old,
                    new: name,
                });
            }
            Ok(None)
        }
        Command::DeletePage { id } => {
            if doc.page_order.len() <= 1 {
                return Err(CoreError::CannotDeleteLastPage);
            }
            let index = doc
                .page_order
                .iter()
                .position(|&p| p == id)
                .ok_or(CoreError::PageNotFound)?;
            // Delete all subtrees belonging to this page so no orphans remain in doc.nodes.
            let roots = doc.pages[id].roots.clone();
            for root in roots.into_iter().rev() {
                if let Some(ridx) = doc.pages[id].roots.iter().position(|&r| r == root) {
                    delete_subtree(doc, id, root, None, ridx, patches);
                }
            }
            let data = doc.pages.remove(id).ok_or(CoreError::PageNotFound)?;
            doc.page_order.remove(index);
            let old_active = doc.active_page;
            let new_active = if old_active == Some(id) {
                Some(doc.page_order[index.min(doc.page_order.len() - 1)])
            } else {
                old_active
            };
            doc.active_page = new_active;
            patches.push(Patch::RemovePage {
                page: id,
                index,
                data,
            });
            if old_active != new_active {
                patches.push(Patch::SetActivePage {
                    old: old_active,
                    new: new_active,
                });
            }
            Ok(None)
        }
        Command::SwitchPage { id } => {
            if !doc.pages.contains_key(id) {
                return Err(CoreError::PageNotFound);
            }
            let old = doc.active_page;
            if old != Some(id) {
                doc.active_page = Some(id);
                patches.push(Patch::SetActivePage { old, new: Some(id) });
            }
            Ok(None)
        }
        Command::SetPageBackground { id, color } => {
            let page = doc.pages.get_mut(id).ok_or(CoreError::PageNotFound)?;
            let old = page.background;
            if old != color {
                page.background = color;
                patches.push(Patch::SetPageBackground {
                    page: id,
                    old,
                    new: color,
                });
            }
            Ok(None)
        }
    }
}

fn unlink_node(
    doc: &mut Document,
    page_id: PageId,
    parent: Option<NodeId>,
    index: usize,
    id: NodeId,
) {
    match parent {
        None => {
            if let Some(p) = doc.pages.get_mut(page_id) {
                if p.roots.get(index) == Some(&id) {
                    p.roots.remove(index);
                } else {
                    p.roots.retain(|r| *r != id);
                }
            }
        }
        Some(parent_id) => {
            if let Some(parent_node) = doc.nodes.get_mut(parent_id) {
                if parent_node.children.get(index) == Some(&id) {
                    parent_node.children.remove(index);
                } else {
                    parent_node.children.retain(|c| *c != id);
                }
            }
        }
    }
    if let Some(n) = doc.nodes.get_mut(id) {
        n.parent = None;
    }
}

fn link_node(
    doc: &mut Document,
    page_id: PageId,
    parent: Option<NodeId>,
    index: usize,
    id: NodeId,
) {
    match parent {
        None => {
            if let Some(p) = doc.pages.get_mut(page_id) {
                let pos = index.min(p.roots.len());
                p.roots.insert(pos, id);
            }
        }
        Some(parent_id) => {
            if let Some(parent_node) = doc.nodes.get_mut(parent_id) {
                let pos = index.min(parent_node.children.len());
                parent_node.children.insert(pos, id);
            }
        }
    }
    if let Some(n) = doc.nodes.get_mut(id) {
        n.parent = parent;
    }
}

fn remove_leaf_node(
    doc: &mut Document,
    page_id: PageId,
    parent: Option<NodeId>,
    index: usize,
    id: NodeId,
    patches: &mut Vec<Patch>,
) {
    let Some(node) = doc.nodes.remove(id) else {
        return;
    };
    match parent {
        None => {
            if let Some(p) = doc.pages.get_mut(page_id) {
                if p.roots.get(index) == Some(&id) {
                    p.roots.remove(index);
                } else {
                    p.roots.retain(|r| *r != id);
                }
            }
            patches.push(Patch::RemoveRoot {
                page: page_id,
                index,
                id,
                node,
            });
        }
        Some(parent_id) => {
            if let Some(p) = doc.nodes.get_mut(parent_id) {
                if p.children.get(index) == Some(&id) {
                    p.children.remove(index);
                } else {
                    p.children.retain(|c| *c != id);
                }
            }
            patches.push(Patch::RemoveChild {
                parent: parent_id,
                index,
                id,
                node,
            });
        }
    }
}

fn delete_subtree(
    doc: &mut Document,
    page_id: PageId,
    id: NodeId,
    parent: Option<NodeId>,
    attach_index: usize,
    patches: &mut Vec<Patch>,
) {
    let children = doc
        .nodes
        .get(id)
        .map(|n| n.children.clone())
        .unwrap_or_default();
    for child in children.into_iter().rev() {
        let Some(cidx) = doc
            .nodes
            .get(id)
            .and_then(|n| n.children.iter().position(|&c| c == child))
        else {
            continue;
        };
        delete_subtree(doc, page_id, child, Some(id), cidx, patches);
    }
    remove_leaf_node(doc, page_id, parent, attach_index, id, patches);
}

fn cleanup_or_refit_ancestor_groups(
    doc: &mut Document,
    page_id: PageId,
    mut current: Option<NodeId>,
    patches: &mut Vec<Patch>,
) {
    while let Some(id) = current {
        let Some(node) = doc.nodes.get(id) else {
            break;
        };
        let parent_opt = node.parent;
        if matches!(node.kind, NodeKind::Group) {
            if node.children.is_empty() {
                let idx = match parent_opt {
                    None => doc
                        .pages
                        .get(page_id)
                        .and_then(|p| p.roots.iter().position(|&r| r == id)),
                    Some(p) => doc
                        .nodes
                        .get(p)
                        .and_then(|n| n.children.iter().position(|&c| c == id)),
                };
                if let Some(index) = idx {
                    remove_leaf_node(doc, page_id, parent_opt, index, id, patches);
                }
            } else if let Some(new_bounds) = doc.group_bounds(id) {
                let old = doc.nodes[id].bounds;
                if old != new_bounds {
                    doc.nodes[id].bounds = new_bounds;
                    patches.push(Patch::SetBounds {
                        id,
                        old,
                        new: new_bounds,
                    });
                }
            }
        }
        current = parent_opt;
    }
}

fn apply_forward_patch(doc: &mut Document, patch: &mut Patch) -> Option<IdRemap> {
    match patch {
        Patch::InsertRoot {
            page,
            index,
            id,
            node,
        } => {
            let old_id = *id;
            let new_id = doc.nodes.insert(node.clone());
            *id = new_id;
            if let Some(p) = doc.pages.get_mut(*page) {
                let pos = (*index).min(p.roots.len());
                p.roots.insert(pos, new_id);
            }
            (old_id != new_id).then_some(IdRemap::Node(old_id, new_id))
        }
        Patch::RemoveRoot { page, id, .. } => {
            doc.nodes.remove(*id);
            if let Some(p) = doc.pages.get_mut(*page) {
                p.roots.retain(|r| r != id);
            }
            None
        }
        Patch::InsertChild {
            parent,
            index,
            id,
            node,
        } => {
            let old_id = *id;
            let mut cloned = node.clone();
            cloned.parent = Some(*parent);
            let new_id = doc.nodes.insert(cloned);
            *id = new_id;
            if let Some(p) = doc.nodes.get_mut(*parent) {
                let pos = (*index).min(p.children.len());
                p.children.insert(pos, new_id);
            }
            (old_id != new_id).then_some(IdRemap::Node(old_id, new_id))
        }
        Patch::RemoveChild { parent, id, .. } => {
            doc.nodes.remove(*id);
            if let Some(p) = doc.nodes.get_mut(*parent) {
                p.children.retain(|c| c != id);
            }
            None
        }
        Patch::LinkNode {
            page,
            parent,
            index,
            id,
        } => {
            link_node(doc, *page, *parent, *index, *id);
            None
        }
        Patch::UnlinkNode {
            page,
            parent,
            index,
            id,
        } => {
            unlink_node(doc, *page, *parent, *index, *id);
            None
        }
        Patch::SetClipContent { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Frame { clip_content } = &mut n.kind
            {
                *clip_content = *new;
            }
            None
        }
        Patch::InsertPage { page, index, data } => {
            let old_page = *page;
            let new_page = doc.pages.insert(data.clone());
            *page = new_page;
            let pos = (*index).min(doc.page_order.len());
            doc.page_order.insert(pos, new_page);
            (old_page != new_page).then_some(IdRemap::Page(old_page, new_page))
        }
        Patch::RemovePage { page, .. } => {
            doc.pages.remove(*page);
            doc.page_order.retain(|p| p != page);
            None
        }
        Patch::RenamePage { page, new, .. } => {
            if let Some(p) = doc.pages.get_mut(*page) {
                p.name = new.clone();
            }
            None
        }
        Patch::SetPageBackground { page, new, .. } => {
            if let Some(p) = doc.pages.get_mut(*page) {
                p.background = *new;
            }
            None
        }
        Patch::SetActivePage { new, .. } => {
            doc.active_page = *new;
            None
        }
        Patch::SetBounds { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.bounds = *new;
            }
            None
        }
        Patch::SetFill { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.fill = *new;
            }
            None
        }
        Patch::SetCornerRadius { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                match &mut n.kind {
                    NodeKind::Rect { corner_radius, .. }
                    | NodeKind::Polygon { corner_radius, .. }
                    | NodeKind::Star { corner_radius, .. } => *corner_radius = *new,
                    _ => {}
                }
            }
            None
        }
        Patch::SetCornerSmoothing { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Rect {
                    corner_smoothing, ..
                } = &mut n.kind
            {
                *corner_smoothing = *new;
            }
            None
        }
        Patch::SetEllipseParams { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Ellipse {
                    start_angle,
                    sweep_angle,
                    inner_ratio,
                } = &mut n.kind
            {
                *start_angle = new.0;
                *sweep_angle = new.1;
                *inner_ratio = new.2;
            }
            None
        }
        Patch::SetPolygonParams { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Polygon {
                    sides,
                    corner_radius,
                } = &mut n.kind
            {
                *sides = new.0;
                *corner_radius = new.1;
            }
            None
        }
        Patch::SetStarParams { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Star {
                    points,
                    inner_ratio,
                    corner_radius,
                } = &mut n.kind
            {
                *points = new.0;
                *inner_ratio = new.1;
                *corner_radius = new.2;
            }
            None
        }
        Patch::SetTextContent { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Text { content, .. } = &mut n.kind
            {
                *content = new.clone();
            }
            None
        }
        Patch::SetTextStyle { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Text {
                    font_family,
                    font_size,
                    font_weight,
                    italic,
                    line_height,
                    letter_spacing,
                    align,
                    resize_mode,
                    ..
                } = &mut n.kind
            {
                *font_family = new.font_family.clone();
                *font_size = new.font_size;
                *font_weight = new.font_weight;
                *italic = new.italic;
                *line_height = new.line_height;
                *letter_spacing = new.letter_spacing;
                *align = new.align;
                *resize_mode = new.resize_mode;
            }
            None
        }
        Patch::SetName { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.name = new.clone();
            }
            None
        }
        Patch::SetVisible { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.visible = *new;
            }
            None
        }
        Patch::SetLocked { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.locked = *new;
            }
            None
        }
        Patch::SetStroke { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.stroke = *new;
            }
            None
        }
    }
}

fn apply_inverse_patch(doc: &mut Document, patch: &mut Patch) -> Option<IdRemap> {
    match patch {
        Patch::InsertRoot { page, id, .. } => {
            doc.nodes.remove(*id);
            if let Some(p) = doc.pages.get_mut(*page) {
                p.roots.retain(|r| r != id);
            }
            None
        }
        Patch::RemoveRoot {
            page,
            index,
            id,
            node,
        } => {
            let old_id = *id;
            let new_id = doc.nodes.insert(node.clone());
            *id = new_id;
            if let Some(p) = doc.pages.get_mut(*page) {
                let pos = (*index).min(p.roots.len());
                p.roots.insert(pos, new_id);
            }
            (old_id != new_id).then_some(IdRemap::Node(old_id, new_id))
        }
        Patch::InsertChild { parent, id, .. } => {
            doc.nodes.remove(*id);
            if let Some(p) = doc.nodes.get_mut(*parent) {
                p.children.retain(|c| c != id);
            }
            None
        }
        Patch::RemoveChild {
            parent,
            index,
            id,
            node,
        } => {
            let old_id = *id;
            let mut cloned = node.clone();
            cloned.parent = Some(*parent);
            let new_id = doc.nodes.insert(cloned);
            *id = new_id;
            if let Some(p) = doc.nodes.get_mut(*parent) {
                let pos = (*index).min(p.children.len());
                p.children.insert(pos, new_id);
            }
            (old_id != new_id).then_some(IdRemap::Node(old_id, new_id))
        }
        Patch::LinkNode {
            page,
            parent,
            index,
            id,
        } => {
            unlink_node(doc, *page, *parent, *index, *id);
            None
        }
        Patch::UnlinkNode {
            page,
            parent,
            index,
            id,
        } => {
            link_node(doc, *page, *parent, *index, *id);
            None
        }
        Patch::SetClipContent { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Frame { clip_content } = &mut n.kind
            {
                *clip_content = *old;
            }
            None
        }
        Patch::InsertPage { page, .. } => {
            doc.pages.remove(*page);
            doc.page_order.retain(|p| p != page);
            None
        }
        Patch::RemovePage { page, index, data } => {
            let old_page = *page;
            let new_page = doc.pages.insert(data.clone());
            *page = new_page;
            let pos = (*index).min(doc.page_order.len());
            doc.page_order.insert(pos, new_page);
            (old_page != new_page).then_some(IdRemap::Page(old_page, new_page))
        }
        Patch::RenamePage { page, old, .. } => {
            if let Some(p) = doc.pages.get_mut(*page) {
                p.name = old.clone();
            }
            None
        }
        Patch::SetPageBackground { page, old, .. } => {
            if let Some(p) = doc.pages.get_mut(*page) {
                p.background = *old;
            }
            None
        }
        Patch::SetActivePage { old, .. } => {
            doc.active_page = *old;
            None
        }
        Patch::SetBounds { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.bounds = *old;
            }
            None
        }
        Patch::SetFill { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.fill = *old;
            }
            None
        }
        Patch::SetCornerRadius { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                match &mut n.kind {
                    NodeKind::Rect { corner_radius, .. }
                    | NodeKind::Polygon { corner_radius, .. }
                    | NodeKind::Star { corner_radius, .. } => *corner_radius = *old,
                    _ => {}
                }
            }
            None
        }
        Patch::SetCornerSmoothing { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Rect {
                    corner_smoothing, ..
                } = &mut n.kind
            {
                *corner_smoothing = *old;
            }
            None
        }
        Patch::SetEllipseParams { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Ellipse {
                    start_angle,
                    sweep_angle,
                    inner_ratio,
                } = &mut n.kind
            {
                *start_angle = old.0;
                *sweep_angle = old.1;
                *inner_ratio = old.2;
            }
            None
        }
        Patch::SetPolygonParams { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Polygon {
                    sides,
                    corner_radius,
                } = &mut n.kind
            {
                *sides = old.0;
                *corner_radius = old.1;
            }
            None
        }
        Patch::SetStarParams { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Star {
                    points,
                    inner_ratio,
                    corner_radius,
                } = &mut n.kind
            {
                *points = old.0;
                *inner_ratio = old.1;
                *corner_radius = old.2;
            }
            None
        }
        Patch::SetTextContent { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Text { content, .. } = &mut n.kind
            {
                *content = old.clone();
            }
            None
        }
        Patch::SetTextStyle { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Text {
                    font_family,
                    font_size,
                    font_weight,
                    italic,
                    line_height,
                    letter_spacing,
                    align,
                    resize_mode,
                    ..
                } = &mut n.kind
            {
                *font_family = old.font_family.clone();
                *font_size = old.font_size;
                *font_weight = old.font_weight;
                *italic = old.italic;
                *line_height = old.line_height;
                *letter_spacing = old.letter_spacing;
                *align = old.align;
                *resize_mode = old.resize_mode;
            }
            None
        }
        Patch::SetName { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.name = old.clone();
            }
            None
        }
        Patch::SetVisible { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.visible = *old;
            }
            None
        }
        Patch::SetLocked { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.locked = *old;
            }
            None
        }
        Patch::SetStroke { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.stroke = *old;
            }
            None
        }
    }
}

fn point_to_segment_dist(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let abx = b.0 - a.0;
    let aby = b.1 - a.1;
    let len_sq = abx * abx + aby * aby;
    let t = if len_sq > f32::EPSILON {
        (((px - a.0) * abx + (py - a.1) * aby) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cx = a.0 + abx * t;
    let cy = a.1 + aby * t;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_bus_undo_redo_bounds() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let frame_id = doc.active_roots()[0];
        let id = doc.nodes[frame_id].children[0];
        let orig = doc.nodes[id].bounds;
        let moved = Rect::new(orig.x + 50.0, orig.y + 30.0, orig.w, orig.h);

        bus.execute(&mut doc, "Move", Command::SetBounds { id, bounds: moved })
            .expect("move");
        assert_eq!(doc.nodes[id].bounds, moved);
        assert_eq!(bus.undo_len(), 1);

        bus.undo(&mut doc).expect("undo");
        assert_eq!(doc.nodes[id].bounds, orig);
        assert_eq!(bus.redo_len(), 1);

        bus.redo(&mut doc).expect("redo");
        assert_eq!(doc.nodes[id].bounds, moved);
    }

    #[test]
    fn create_and_undo_node() {
        let mut doc = Document::new("Test");
        let mut bus = CommandBus::new();
        let id = bus
            .execute(
                &mut doc,
                "Add Rect",
                Command::CreateNode {
                    node: Node {
                        name: "Box".into(),
                        kind: NodeKind::Rect {
                            corner_radius: 8.0,
                            corner_smoothing: 0.0,
                        },
                        bounds: Rect::new(10.0, 10.0, 100.0, 60.0),
                        fill: Some(Color::WHITE),
                        stroke: None,
                        opacity: 1.0,
                        visible: true,
                        locked: false,
                        parent: None,
                        children: Vec::new(),
                    },
                },
            )
            .expect("create")
            .expect("node id");
        assert_eq!(doc.active_roots().len(), 1);
        assert!(doc.hit_test(50.0, 40.0) == Some(id));

        bus.undo(&mut doc).expect("undo");
        assert!(doc.active_roots().is_empty());
    }

    #[test]
    fn hit_test_rect_and_selection_bounds() {
        let doc = Document::starter();
        let frame_id = doc.active_roots()[0];
        let children = &doc.nodes[frame_id].children;
        // Starter has Hero Frame (140,90,720,440) with children:
        // Accent Card (190,145,260,180), Glow Orb (500,175,240,240), Pill Button (190,365,210,48).
        let hits = doc.hit_test_rect(Rect::new(420.0, 220.0, -250.0, -100.0));
        assert!(hits.contains(&frame_id));
        assert!(hits.contains(&children[0]));
        assert!(!hits.contains(&children[1]));

        let sel_bounds = doc
            .selection_bounds(&[children[0], children[1]])
            .expect("union bounds");
        assert_eq!(sel_bounds, Rect::new(190.0, 145.0, 550.0, 270.0));
    }

    #[test]
    fn command_bus_batch_undo_redo_move_and_delete() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let frame_id = doc.active_roots()[0];
        let a = doc.nodes[frame_id].children[0];
        let b = doc.nodes[frame_id].children[1];
        let orig_a = doc.nodes[a].bounds;
        let orig_b = doc.nodes[b].bounds;
        let moved_a = Rect::new(orig_a.x + 25.0, orig_a.y + 10.0, orig_a.w, orig_a.h);
        let moved_b = Rect::new(orig_b.x + 25.0, orig_b.y + 10.0, orig_b.w, orig_b.h);

        bus.execute_batch(
            &mut doc,
            "Move 2",
            vec![
                Command::SetBounds {
                    id: a,
                    bounds: moved_a,
                },
                Command::SetBounds {
                    id: b,
                    bounds: moved_b,
                },
            ],
        )
        .expect("batch move");
        assert_eq!(bus.undo_len(), 1);
        assert_eq!(doc.nodes[a].bounds, moved_a);
        assert_eq!(doc.nodes[b].bounds, moved_b);

        bus.undo(&mut doc).expect("undo move");
        assert_eq!(doc.nodes[a].bounds, orig_a);
        assert_eq!(doc.nodes[b].bounds, orig_b);

        let before_del = doc.nodes[frame_id].children.len();
        bus.execute_batch(
            &mut doc,
            "Delete 2",
            vec![Command::DeleteNode { id: b }, Command::DeleteNode { id: a }],
        )
        .expect("batch delete");
        assert_eq!(doc.nodes[frame_id].children.len(), before_del - 2);

        bus.undo(&mut doc).expect("undo delete");
        assert_eq!(doc.nodes[frame_id].children.len(), before_del);

        bus.redo(&mut doc).expect("redo delete");
        assert_eq!(doc.nodes[frame_id].children.len(), before_del - 2);
    }

    #[test]
    fn failed_batch_does_not_delete_non_root_node() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let orphan_id = doc.nodes.insert(Node {
            name: "Detached".into(),
            kind: NodeKind::Ellipse {
                start_angle: 0.0,
                sweep_angle: 360.0,
                inner_ratio: 0.0,
            },
            bounds: Rect::new(0.0, 0.0, 20.0, 20.0),
            fill: Some(Color::WHITE),
            stroke: None,
            opacity: 1.0,
            visible: true,
            locked: false,
            parent: None,
            children: Vec::new(),
        });
        let err = bus.execute_batch(
            &mut doc,
            "Delete Detached",
            vec![Command::DeleteNode { id: orphan_id }],
        );
        assert!(err.is_err());
        assert!(doc.nodes.contains_key(orphan_id));
    }

    #[test]
    fn move_delete_undo_twice_restores_original_bounds() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let frame_id = doc.active_roots()[0];
        let id = doc.nodes[frame_id].children[0];
        let orig = doc.nodes[id].bounds;
        let moved = Rect::new(orig.x + 80.0, orig.y + 40.0, orig.w, orig.h);

        bus.execute(&mut doc, "Move", Command::SetBounds { id, bounds: moved })
            .expect("move");
        bus.execute(&mut doc, "Delete", Command::DeleteNode { id })
            .expect("delete");
        assert_eq!(doc.nodes[frame_id].children.len(), 3);

        bus.undo(&mut doc).expect("undo delete");
        let restored_id = doc.nodes[frame_id].children[0];
        assert_eq!(doc.nodes[restored_id].bounds, moved);

        bus.undo(&mut doc).expect("undo move");
        assert_eq!(doc.nodes[restored_id].bounds, orig);
    }

    #[test]
    fn create_move_undo_twice_redo_twice_keeps_move() {
        let mut doc = Document::new("Redo Test");
        let mut bus = CommandBus::new();
        let orig = Rect::new(10.0, 10.0, 50.0, 50.0);
        let moved = Rect::new(90.0, 60.0, 50.0, 50.0);
        let id = bus
            .execute(
                &mut doc,
                "Create",
                Command::CreateNode {
                    node: Node {
                        name: "Shape".into(),
                        kind: NodeKind::Ellipse {
                            start_angle: 0.0,
                            sweep_angle: 360.0,
                            inner_ratio: 0.0,
                        },
                        bounds: orig,
                        fill: Some(Color::WHITE),
                        stroke: None,
                        opacity: 1.0,
                        visible: true,
                        locked: false,
                        parent: None,
                        children: Vec::new(),
                    },
                },
            )
            .expect("create")
            .expect("id");
        bus.execute(&mut doc, "Move", Command::SetBounds { id, bounds: moved })
            .expect("move");

        bus.undo(&mut doc).expect("undo move");
        bus.undo(&mut doc).expect("undo create");
        assert!(doc.active_roots().is_empty());

        bus.redo(&mut doc).expect("redo create");
        let redone_id = doc.active_roots()[0];
        assert_eq!(doc.nodes[redone_id].bounds, orig);

        bus.redo(&mut doc).expect("redo move");
        assert_eq!(doc.nodes[redone_id].bounds, moved);
    }

    #[test]
    fn dependent_batch_create_and_edit_or_delete_replays_cleanly() {
        let mut doc = Document::new("Batch Test");
        let mut bus = CommandBus::new();
        let id = doc.nodes.insert(Node {
            name: "Seed".into(),
            kind: NodeKind::Ellipse {
                start_angle: 0.0,
                sweep_angle: 360.0,
                inner_ratio: 0.0,
            },
            bounds: Rect::new(0.0, 0.0, 30.0, 30.0),
            fill: Some(Color::WHITE),
            stroke: None,
            opacity: 1.0,
            visible: true,
            locked: false,
            parent: None,
            children: Vec::new(),
        });
        doc.pages[doc.active_page.expect("page")].roots.push(id);

        // Simulate a batch referencing the freshly created node by executing directly via patches:
        let mut patches = Vec::new();
        let created = apply_command(
            &mut doc,
            Command::CreateNode {
                node: Node {
                    name: "Temp".into(),
                    kind: NodeKind::Ellipse {
                        start_angle: 0.0,
                        sweep_angle: 360.0,
                        inner_ratio: 0.0,
                    },
                    bounds: Rect::new(10.0, 10.0, 20.0, 20.0),
                    fill: Some(Color::WHITE),
                    stroke: None,
                    opacity: 1.0,
                    visible: true,
                    locked: false,
                    parent: None,
                    children: Vec::new(),
                },
            },
            &mut patches,
        )
        .expect("create")
        .expect("id");
        apply_command(&mut doc, Command::DeleteNode { id: created }, &mut patches).expect("delete");
        bus.undo_stack.push(Transaction {
            label: "Create+Delete".into(),
            patches,
        });
        assert_eq!(doc.nodes.len(), 1);
        bus.undo(&mut doc).expect("undo create+delete");
        assert_eq!(doc.nodes.len(), 1);
        assert_eq!(doc.active_roots().len(), 1);
        bus.redo(&mut doc).expect("redo create+delete");
        assert_eq!(doc.nodes.len(), 1);
        assert_eq!(doc.active_roots().len(), 1);

        // Batch create + mutate
        let mut patches2 = Vec::new();
        let created2 = apply_command(
            &mut doc,
            Command::CreateNode {
                node: Node {
                    name: "Mutated".into(),
                    kind: NodeKind::Ellipse {
                        start_angle: 0.0,
                        sweep_angle: 360.0,
                        inner_ratio: 0.0,
                    },
                    bounds: Rect::new(10.0, 10.0, 20.0, 20.0),
                    fill: Some(Color::WHITE),
                    stroke: None,
                    opacity: 1.0,
                    visible: true,
                    locked: false,
                    parent: None,
                    children: Vec::new(),
                },
            },
            &mut patches2,
        )
        .expect("create2")
        .expect("id2");
        let new_bounds = Rect::new(50.0, 60.0, 40.0, 40.0);
        apply_command(
            &mut doc,
            Command::SetBounds {
                id: created2,
                bounds: new_bounds,
            },
            &mut patches2,
        )
        .expect("move2");
        bus.undo_stack.push(Transaction {
            label: "Create+Move".into(),
            patches: patches2,
        });
        bus.undo(&mut doc).expect("undo create+move");
        assert_eq!(doc.active_roots().len(), 1);
        bus.redo(&mut doc).expect("redo create+move");
        assert_eq!(doc.active_roots().len(), 2);
        let redone2 = doc.active_roots()[1];
        assert_eq!(doc.nodes[redone2].bounds, new_bounds);
    }

    #[test]
    fn primitive_parameter_commands_undo_redo() {
        let mut doc = Document::new("Primitives");
        let mut bus = CommandBus::new();
        let poly = bus
            .execute(
                &mut doc,
                "Add Poly",
                Command::CreateNode {
                    node: Node {
                        name: "Poly".into(),
                        kind: NodeKind::Polygon {
                            sides: 5,
                            corner_radius: 0.0,
                        },
                        bounds: Rect::new(10.0, 10.0, 100.0, 100.0),
                        fill: Some(Color::WHITE),
                        stroke: None,
                        opacity: 1.0,
                        visible: true,
                        locked: false,
                        parent: None,
                        children: Vec::new(),
                    },
                },
            )
            .expect("create")
            .expect("id");
        bus.execute(
            &mut doc,
            "Edit Poly",
            Command::SetPolygonParams {
                id: poly,
                sides: 8,
                corner_radius: 12.0,
            },
        )
        .expect("edit");
        assert_eq!(
            doc.nodes[poly].kind,
            NodeKind::Polygon {
                sides: 8,
                corner_radius: 12.0
            }
        );
        bus.undo(&mut doc).expect("undo");
        assert_eq!(
            doc.nodes[poly].kind,
            NodeKind::Polygon {
                sides: 5,
                corner_radius: 0.0
            }
        );
        let line = bus
            .execute(
                &mut doc,
                "Add Line",
                Command::CreateNode {
                    node: Node {
                        name: "Line".into(),
                        kind: NodeKind::Line {
                            flip_x: false,
                            flip_y: false,
                        },
                        bounds: Rect::new(20.0, 200.0, 100.0, 0.0),
                        fill: None,
                        stroke: Some((Color::WHITE, 2.0)),
                        opacity: 1.0,
                        visible: true,
                        locked: false,
                        parent: None,
                        children: Vec::new(),
                    },
                },
            )
            .expect("create line")
            .expect("line id");
        assert_eq!(doc.hit_test(60.0, 203.0), Some(line));

        // Diagonal line should not capture clicks far away in its bounding box.
        let diag = bus
            .execute(
                &mut doc,
                "Add Diag",
                Command::CreateNode {
                    node: Node {
                        name: "Diag".into(),
                        kind: NodeKind::Arrow {
                            flip_x: true,
                            flip_y: false,
                        },
                        bounds: Rect::new(0.0, 0.0, 100.0, 100.0),
                        fill: None,
                        stroke: Some((Color::WHITE, 2.0)),
                        opacity: 1.0,
                        visible: true,
                        locked: false,
                        parent: None,
                        children: Vec::new(),
                    },
                },
            )
            .expect("create diag")
            .expect("diag id");
        assert_eq!(doc.hit_test(50.0, 50.0), Some(diag));
        assert_eq!(doc.hit_test(5.0, 5.0), None);
    }

    #[test]
    fn starter_uses_recursive_frame_children() {
        let doc = Document::starter();
        assert_eq!(doc.active_roots().len(), 1);
        let frame_id = doc.active_roots()[0];
        assert_eq!(doc.nodes[frame_id].children.len(), 4);
        let rows = doc.page_layer_rows(doc.active_page.expect("page"), &HashSet::new());
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0], (frame_id, 0, true));
        assert_eq!(rows[1].1, 1);
        assert!(matches!(
            doc.nodes[doc.nodes[frame_id].children[3]].kind,
            NodeKind::Text { .. }
        ));
    }

    #[test]
    fn text_content_and_style_commands_undo_redo() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let frame_id = doc.active_roots()[0];
        let title_id = doc.nodes[frame_id].children[3];

        bus.execute(
            &mut doc,
            "Edit Text",
            Command::SetTextContent {
                id: title_id,
                content: "Hello Parley".into(),
            },
        )
        .expect("set text");
        assert!(bus.dirty().spatial_dirty);
        let _ = bus.take_dirty();
        let new_style = TextStyle {
            font_family: "Inter".into(),
            font_size: 42.0,
            font_weight: 500.0,
            italic: true,
            line_height: Some(48.0),
            letter_spacing: 1.5,
            align: TextAlign::Center,
            resize_mode: TextResizeMode::AutoHeight,
        };
        bus.execute(
            &mut doc,
            "Style Text",
            Command::SetTextStyle {
                id: title_id,
                style: new_style.clone(),
            },
        )
        .expect("set style");

        if let NodeKind::Text {
            content,
            font_size,
            italic,
            align,
            resize_mode,
            ..
        } = &doc.nodes[title_id].kind
        {
            assert_eq!(content, "Hello Parley");
            assert_eq!(*font_size, 42.0);
            assert!(*italic);
            assert_eq!(*align, TextAlign::Center);
            assert_eq!(*resize_mode, TextResizeMode::AutoHeight);
        } else {
            panic!("expected text node");
        }

        bus.undo(&mut doc).expect("undo style");
        bus.undo(&mut doc).expect("undo content");
        if let NodeKind::Text {
            content, font_size, ..
        } = &doc.nodes[title_id].kind
        {
            assert_eq!(content, "Vekta Design");
            assert_eq!(*font_size, 26.0);
        }

        bus.redo(&mut doc).expect("redo content");
        bus.redo(&mut doc).expect("redo style");
        if let NodeKind::Text {
            content,
            font_size,
            italic,
            ..
        } = &doc.nodes[title_id].kind
        {
            assert_eq!(content, "Hello Parley");
            assert_eq!(*font_size, 42.0);
            assert!(*italic);
        }
    }

    #[test]
    fn group_ungroup_hit_test_and_empty_group_cleanup() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let frame_id = doc.active_roots()[0];
        let card = doc.nodes[frame_id].children[0];
        let orb = doc.nodes[frame_id].children[1];

        // Inside Frame, normal click hits child directly.
        assert_eq!(doc.hit_test(220.0, 180.0), Some(card));

        let group_id = bus
            .execute(
                &mut doc,
                "Group",
                Command::GroupNodes {
                    ids: vec![card, orb],
                },
            )
            .expect("group")
            .expect("group id");
        assert_eq!(doc.nodes[group_id].parent, Some(frame_id));
        assert_eq!(doc.nodes[group_id].children, vec![card, orb]);

        // Inside Group, normal click hits Group; deep-select hits child.
        assert_eq!(doc.hit_test(220.0, 180.0), Some(group_id));
        assert_eq!(doc.hit_test_mode(220.0, 180.0, true), Some(card));

        // Deleting last remaining child auto-removes the empty Group.
        bus.execute(&mut doc, "Del Card", Command::DeleteNode { id: card })
            .expect("del card");
        bus.execute(&mut doc, "Del Orb", Command::DeleteNode { id: orb })
            .expect("del orb");
        assert!(!doc.nodes.contains_key(group_id));

        // Undo brings back Group and Orb, then Card.
        bus.undo(&mut doc).expect("undo orb");
        assert_eq!(doc.nodes.len(), 5); // frame + pill + title + group + orb
        bus.undo(&mut doc).expect("undo card");
        assert_eq!(doc.nodes.len(), 6);

        // Undo group restores original flat Frame children.
        bus.undo(&mut doc).expect("undo group");
        assert_eq!(doc.nodes.len(), 5);
        assert_eq!(doc.nodes[frame_id].children.len(), 4);
    }

    #[test]
    fn reparent_rejects_cycles_and_reorders_cleanly() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let frame_id = doc.active_roots()[0];
        let card = doc.nodes[frame_id].children[0];

        // Cannot move Frame into its own child.
        let err = bus.execute(
            &mut doc,
            "Cycle",
            Command::ReparentNode {
                id: frame_id,
                new_parent: Some(card),
                index: 0,
            },
        );
        assert!(matches!(err, Err(CoreError::CycleDetected)));

        // Promote card to page root, then undo back under frame.
        bus.execute(
            &mut doc,
            "Promote",
            Command::ReparentNode {
                id: card,
                new_parent: None,
                index: 1,
            },
        )
        .expect("promote");
        assert_eq!(doc.active_roots(), &[frame_id, card]);
        assert_eq!(doc.nodes[card].parent, None);

        bus.undo(&mut doc).expect("undo promote");
        assert_eq!(doc.active_roots(), &[frame_id]);
        assert_eq!(doc.nodes[card].parent, Some(frame_id));
    }

    #[test]
    fn delete_frame_subtree_undo_redo_restores_all_children() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let frame_id = doc.active_roots()[0];

        bus.execute(
            &mut doc,
            "Delete Frame",
            Command::DeleteNode { id: frame_id },
        )
        .expect("delete frame");
        assert!(doc.active_roots().is_empty());
        assert!(doc.nodes.is_empty());

        bus.undo(&mut doc).expect("undo delete frame");
        assert_eq!(doc.active_roots().len(), 1);
        let restored_frame = doc.active_roots()[0];
        assert_eq!(doc.nodes[restored_frame].children.len(), 4);
        assert_eq!(doc.nodes.len(), 5);

        bus.redo(&mut doc).expect("redo delete frame");
        assert!(doc.nodes.is_empty());
    }

    #[test]
    fn page_crud_and_background_undo_redo() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let p1 = doc.page_order[0];
        assert!(matches!(
            bus.execute(&mut doc, "Del Last", Command::DeletePage { id: p1 }),
            Err(CoreError::CannotDeleteLastPage)
        ));

        bus.execute(
            &mut doc,
            "New Page",
            Command::CreatePage {
                name: "Wireframes".into(),
            },
        )
        .expect("create page");
        assert_eq!(doc.page_order.len(), 2);
        let p2 = doc.page_order[1];
        assert_eq!(doc.active_page, Some(p2));

        let blue = Color::from_srgb_u8(15, 23, 42, 255);
        bus.execute(
            &mut doc,
            "Bg",
            Command::SetPageBackground {
                id: p2,
                color: blue,
            },
        )
        .expect("bg");
        assert_eq!(doc.pages[p2].background, blue);

        bus.execute(
            &mut doc,
            "Rename",
            Command::RenamePage {
                id: p2,
                name: "Components".into(),
            },
        )
        .expect("rename");
        assert_eq!(doc.pages[p2].name, "Components");

        bus.execute(&mut doc, "Delete", Command::DeletePage { id: p2 })
            .expect("delete");
        assert_eq!(doc.page_order.len(), 1);
        assert_eq!(doc.active_page, Some(p1));

        bus.undo(&mut doc).expect("undo delete");
        assert_eq!(doc.page_order.len(), 2);
        let p2_restored = doc.page_order[1];
        assert_eq!(doc.pages[p2_restored].name, "Components");
        assert_eq!(doc.pages[p2_restored].background, blue);
    }

    #[test]
    fn undo_delete_active_page_restores_usable_active_page_and_nodes() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let p1 = doc.page_order[0];
        bus.execute(
            &mut doc,
            "New Page",
            Command::CreatePage {
                name: "Page 2".into(),
            },
        )
        .expect("create p2");
        let p2 = doc.active_page.expect("p2");
        bus.execute(
            &mut doc,
            "Add Box",
            Command::CreateNode {
                node: Node {
                    name: "Box".into(),
                    kind: NodeKind::Rect {
                        corner_radius: 0.0,
                        corner_smoothing: 0.0,
                    },
                    bounds: Rect::new(0.0, 0.0, 40.0, 40.0),
                    fill: Some(Color::WHITE),
                    stroke: None,
                    opacity: 1.0,
                    visible: true,
                    locked: false,
                    parent: None,
                    children: Vec::new(),
                },
            },
        )
        .expect("create node on p2");
        assert_eq!(doc.nodes.len(), 6);

        bus.execute(&mut doc, "Delete p2", Command::DeletePage { id: p2 })
            .expect("delete active p2");
        assert_eq!(doc.active_page, Some(p1));
        assert_eq!(doc.nodes.len(), 5); // no orphan left behind!

        bus.undo(&mut doc).expect("undo delete p2");
        let restored = doc.active_page.expect("active page restored");
        assert!(doc.pages.contains_key(restored));
        assert_eq!(doc.pages[restored].roots.len(), 1);
        assert_eq!(doc.nodes.len(), 6);

        // Creating a new node on the restored active page must succeed!
        bus.execute(
            &mut doc,
            "Add After Undo",
            Command::CreateNode {
                node: Node {
                    name: "Box 2".into(),
                    kind: NodeKind::Rect {
                        corner_radius: 0.0,
                        corner_smoothing: 0.0,
                    },
                    bounds: Rect::new(60.0, 0.0, 40.0, 40.0),
                    fill: Some(Color::WHITE),
                    stroke: None,
                    opacity: 1.0,
                    visible: true,
                    locked: false,
                    parent: None,
                    children: Vec::new(),
                },
            },
        )
        .expect("create after undo");
    }

    #[test]
    fn group_preserves_stacking_order_and_rejects_off_page_nodes() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let frame_id = doc.active_roots()[0];
        let card = doc.nodes[frame_id].children[0];
        let orb = doc.nodes[frame_id].children[1];
        let pill = doc.nodes[frame_id].children[2];
        let title = doc.nodes[frame_id].children[3];

        // Select in reverse order [orb, card]: Group must keep card before orb and pill/title on top!
        let gid = bus
            .execute(
                &mut doc,
                "Group",
                Command::GroupNodes {
                    ids: vec![orb, card],
                },
            )
            .expect("group")
            .expect("group id");
        assert_eq!(doc.nodes[frame_id].children, vec![gid, pill, title]);
        assert_eq!(doc.nodes[gid].children, vec![card, orb]);

        // Off-page node must not crash GroupNodes or pass DeleteNode/ReparentNode.
        bus.execute(
            &mut doc,
            "New Page",
            Command::CreatePage { name: "P2".into() },
        )
        .expect("p2");
        assert!(
            bus.execute(
                &mut doc,
                "Off-page Group",
                Command::GroupNodes { ids: vec![pill] }
            )
            .expect("off-page ignored")
            .is_none()
        );
        assert!(matches!(
            bus.execute(&mut doc, "Off-page Del", Command::DeleteNode { id: pill }),
            Err(CoreError::NodeNotFound)
        ));
    }

    #[test]
    fn normalize_hierarchy_breaks_cycles_and_guards_containers_and_pages() {
        let mut doc = Document::new("Cycle Test");
        let p1 = doc.active_page.expect("p1");
        let a = doc.insert_root_node(
            p1,
            Node {
                name: "A".into(),
                kind: NodeKind::Group,
                bounds: Rect::new(0.0, 0.0, 10.0, 10.0),
                fill: None,
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: None,
                children: Vec::new(),
            },
        );
        let b = doc.insert_root_node(
            p1,
            Node {
                name: "B".into(),
                kind: NodeKind::Group,
                bounds: Rect::new(0.0, 0.0, 10.0, 10.0),
                fill: None,
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: None,
                children: Vec::new(),
            },
        );
        let rect = doc.insert_root_node(
            p1,
            Node {
                name: "Rect".into(),
                kind: NodeKind::Rect {
                    corner_radius: 0.0,
                    corner_smoothing: 0.0,
                },
                bounds: Rect::new(0.0, 0.0, 20.0, 20.0),
                fill: Some(Color::WHITE),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: None,
                children: Vec::new(),
            },
        );
        let orphan_child = doc.insert_root_node(
            p1,
            Node {
                name: "ChildOfRect".into(),
                kind: NodeKind::Rect {
                    corner_radius: 0.0,
                    corner_smoothing: 0.0,
                },
                bounds: Rect::new(0.0, 0.0, 10.0, 10.0),
                fill: Some(Color::WHITE),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: None,
                children: Vec::new(),
            },
        );
        doc.nodes[a].children = vec![b];
        doc.nodes[b].children = vec![a];
        doc.nodes[orphan_child].parent = Some(rect);
        doc.normalize_hierarchy();

        // Cycle broken: A->B survives without B->A.
        assert!(!doc.nodes[b].children.contains(&a));
        // Child claiming a Rect parent remains a root instead of disappearing.
        assert!(doc.active_roots().contains(&orphan_child));
        assert_eq!(doc.nodes[orphan_child].parent, None);
    }

    #[test]
    fn marquee_respects_clipped_frame_bounds() {
        let mut doc = Document::new("Clip Marquee");
        let p = doc.active_page.expect("page");
        let frame = doc.insert_root_node(
            p,
            Node {
                name: "Frame".into(),
                kind: NodeKind::Frame { clip_content: true },
                bounds: Rect::new(0.0, 0.0, 100.0, 100.0),
                fill: Some(Color::BLACK),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: None,
                children: Vec::new(),
            },
        );
        let outside_child = doc.insert_child_node(
            frame,
            Node {
                name: "Outside".into(),
                kind: NodeKind::Rect {
                    corner_radius: 0.0,
                    corner_smoothing: 0.0,
                },
                bounds: Rect::new(150.0, 10.0, 40.0, 40.0),
                fill: Some(Color::WHITE),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: Some(frame),
                children: Vec::new(),
            },
        );
        // Marquee spans the frame's right edge and covers the clipped-away child.
        let hits = doc.hit_test_rect(Rect::new(80.0, 0.0, 120.0, 100.0));
        assert!(hits.contains(&frame));
        assert!(!hits.contains(&outside_child));
    }

    #[test]
    fn dirty_state_tracks_mutations_and_resets() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        assert!(!bus.dirty().is_dirty());

        let frame_id = doc.active_roots()[0];
        let card = doc.nodes[frame_id].children[0];
        bus.execute(
            &mut doc,
            "Fill",
            Command::SetFill {
                id: card,
                fill: Some(Color::BLACK),
            },
        )
        .expect("fill");
        assert!(bus.dirty().scene_dirty);
        assert!(!bus.dirty().spatial_dirty);
        assert!(bus.dirty().dirty_nodes.contains(&card));

        let drained = bus.take_dirty();
        assert!(drained.scene_dirty);
        assert!(!bus.dirty().is_dirty());

        bus.execute(
            &mut doc,
            "Move",
            Command::SetBounds {
                id: card,
                bounds: Rect::new(250.0, 180.0, 100.0, 100.0),
            },
        )
        .expect("move");
        assert!(bus.dirty().spatial_dirty);
        let page = doc.active_page.expect("page");
        let mut bvh = SpatialIndex::default();
        bvh.sync(&doc, page, bus.dirty());
        assert_eq!(bvh.len(), 5);
        let _ = bus.take_dirty();

        // Single bounds edit sets spatial_dirty but NOT structural_dirty (incremental refit).
        bus.execute(
            &mut doc,
            "Move 2",
            Command::SetBounds {
                id: card,
                bounds: Rect::new(300.0, 200.0, 100.0, 100.0),
            },
        )
        .expect("move 2");
        assert!(bus.dirty().spatial_dirty);
        assert!(!bus.dirty().structural_dirty);
        bvh.sync(&doc, page, bus.dirty());
        assert!(bvh.query_point(350.0, 250.0).contains(&card));
    }

    #[test]
    fn spatial_index_bvh_matches_bruteforce_over_500_nodes() {
        let mut doc = Document::new("BVH Test");
        let page = doc.active_page.expect("page");
        for i in 0..500u32 {
            let x = (i % 25) as f32 * 60.0;
            let y = (i / 25) as f32 * 45.0;
            doc.insert_root_node(
                page,
                Node {
                    name: format!("N{i}"),
                    kind: NodeKind::Rect {
                        corner_radius: 0.0,
                        corner_smoothing: 0.0,
                    },
                    bounds: Rect::new(x, y, 40.0, 30.0),
                    fill: Some(Color::WHITE),
                    stroke: None,
                    opacity: 1.0,
                    visible: i % 10 != 0,
                    locked: false,
                    parent: None,
                    children: Vec::new(),
                },
            );
        }
        let bvh = SpatialIndex::build(&doc, page);
        assert_eq!(bvh.len(), 450);

        let query = Rect::new(150.0, 100.0, 300.0, 220.0);
        let mut got: Vec<NodeId> = bvh.query_rect(query);
        got.sort();
        let mut expected: Vec<NodeId> = doc
            .active_roots()
            .iter()
            .copied()
            .filter(|id| doc.nodes[*id].visible && doc.nodes[*id].bounds.intersects(query))
            .collect();
        expected.sort();
        assert_eq!(got, expected);
    }

    proptest::proptest! {
        #[test]
        fn proptest_undo_redo_roundtrip_preserves_document_invariants(
            ops in proptest::collection::vec(0u8..7, 1..20),
            seed in 0u32..1000
        ) {
            let mut doc = Document::starter();
            let mut bus = CommandBus::new();

            let snapshot = |d: &Document| {
                let active_idx = d
                    .active_page
                    .and_then(|ap| d.page_order.iter().position(|&p| p == ap));
                let pages: Vec<(String, Vec<String>)> = d
                    .page_order
                    .iter()
                    .map(|&pid| {
                        let p = &d.pages[pid];
                        let roots = p.roots.iter().map(|id| d.nodes[*id].name.clone()).collect();
                        (p.name.clone(), roots)
                    })
                    .collect();
                let mut nodes: Vec<(String, Rect, bool, bool, Vec<String>)> = d
                    .nodes
                    .values()
                    .map(|n| {
                        let ch = n.children.iter().map(|id| d.nodes[*id].name.clone()).collect();
                        (n.name.clone(), n.bounds, n.visible, n.locked, ch)
                    })
                    .collect();
                nodes.sort_by(|a, b| a.0.cmp(&b.0));
                (active_idx, pages, nodes)
            };

            let initial_snap = snapshot(&doc);
            let mut executed = 0usize;
            for (step, op) in ops.into_iter().enumerate() {
                let Some(active) = doc.active_page else { continue };
                let on_page: Vec<NodeId> = doc
                    .nodes
                    .keys()
                    .filter(|&id| doc.is_on_page(active, id))
                    .collect();
                let res = match op {
                    0 => bus.execute(
                        &mut doc,
                        "Create",
                        Command::CreateNode {
                            node: Node {
                                name: format!("P{seed}_{step}"),
                                kind: NodeKind::Rect {
                                    corner_radius: 4.0,
                                    corner_smoothing: 0.0,
                                },
                                bounds: Rect::new((step as f32) * 10.0, 20.0, 30.0, 30.0),
                                fill: Some(Color::WHITE),
                                stroke: None,
                                opacity: 1.0,
                                visible: true,
                                locked: false,
                                parent: None,
                                children: Vec::new(),
                            },
                        },
                    ),
                    1 if !on_page.is_empty() => {
                        let id = on_page[step % on_page.len()];
                        let b = doc.nodes[id].bounds;
                        bus.execute(
                            &mut doc,
                            "Move",
                            Command::SetBounds {
                                id,
                                bounds: Rect::new(b.x + 15.0, b.y + 5.0, b.w, b.h),
                            },
                        )
                    }
                    2 if !on_page.is_empty() => {
                        let id = on_page[step % on_page.len()];
                        let vis = !doc.nodes[id].visible;
                        bus.execute(&mut doc, "Vis", Command::SetVisible { id, visible: vis })
                    }
                    3 if !on_page.is_empty() => {
                        let id = on_page[step % on_page.len()];
                        bus.execute(&mut doc, "Del", Command::DeleteNode { id })
                    }
                    4 if on_page.len() >= 2 => {
                        let a = on_page[step % on_page.len()];
                        let b = on_page[(step + 1) % on_page.len()];
                        bus.execute(&mut doc, "Grp", Command::GroupNodes { ids: vec![a, b] })
                    }
                    5 => bus.execute(
                        &mut doc,
                        "NewPage",
                        Command::CreatePage {
                            name: format!("Pg{step}"),
                        },
                    ),
                    _ if doc.page_order.len() > 1 => {
                        let pid = doc.page_order[step % doc.page_order.len()];
                        bus.execute(&mut doc, "DelPage", Command::DeletePage { id: pid })
                    }
                    _ => continue,
                };
                if res.is_ok() && bus.undo_len() > executed {
                    executed = bus.undo_len();
                }
            }

            let post_snap = snapshot(&doc);
            proptest::prop_assert!(post_snap.0.is_some());

            for _ in 0..executed {
                bus.undo(&mut doc).expect("undo succeeds");
            }
            proptest::prop_assert_eq!(snapshot(&doc), initial_snap);

            for _ in 0..executed {
                bus.redo(&mut doc).expect("redo succeeds");
            }
            proptest::prop_assert_eq!(snapshot(&doc), post_snap);
        }
    }
}
