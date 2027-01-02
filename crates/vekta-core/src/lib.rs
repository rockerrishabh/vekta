//! Core document model, generational `SlotMap` scene graph, and transactional
//! **Command Bus + Inverse-Delta Patch Stack** (`ADR-0004`).
//!
//! Zero `egui` or platform types live in this crate.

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

/// Node geometry/kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum NodeKind {
    /// Frame container (artboard).
    Frame {
        /// Whether children clip to the frame bounds.
        clip_content: bool,
    },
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
        }

        struct NodeKindVisitor;

        impl<'de> serde::de::Visitor<'de> for NodeKindVisitor {
            type Value = NodeKind;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a NodeKind map or legacy \"Ellipse\" unit variant")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                if v == "Ellipse" {
                    Ok(NodeKind::Ellipse {
                        start_angle: 0.0,
                        sweep_angle: 360.0,
                        inner_ratio: 0.0,
                    })
                } else {
                    Err(E::unknown_variant(
                        v,
                        &[
                            "Frame", "Rect", "Ellipse", "Polygon", "Star", "Line", "Arrow",
                            "Vector",
                        ],
                    ))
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
        doc.insert_root_node(
            page,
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
        doc.insert_root_node(
            page,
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
        doc.insert_root_node(
            page,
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
        doc
    }

    /// Insert a node onto a page's root draw list directly (used during initialization).
    pub fn insert_root_node(&mut self, page_id: PageId, node: Node) -> NodeId {
        let id = self.nodes.insert(node);
        if let Some(page) = self.pages.get_mut(page_id) {
            page.roots.push(id);
        }
        id
    }

    /// Ordered visible nodes on the active page (back-to-front).
    pub fn active_roots(&self) -> &[NodeId] {
        self.active_page
            .and_then(|p| self.pages.get(p))
            .map(|p| p.roots.as_slice())
            .unwrap_or(&[])
    }

    /// Top-most unlocked, visible node hit at canvas coordinate `(x, y)`.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        for &id in self.active_roots().iter().rev() {
            if let Some(node) = self.nodes.get(id)
                && node.visible
                && !node.locked
            {
                let b = node.bounds.normalized();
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
                if hit {
                    return Some(id);
                }
            }
        }
        None
    }

    /// All visible, unlocked root nodes intersecting a marquee rectangle (back-to-front).
    pub fn hit_test_rect(&self, marquee: Rect) -> Vec<NodeId> {
        let target = marquee.normalized();
        self.active_roots()
            .iter()
            .copied()
            .filter(|id| {
                self.nodes
                    .get(*id)
                    .is_some_and(|n| n.visible && !n.locked && n.bounds.intersects(target))
            })
            .collect()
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
    fn rewrite_node_id(&mut self, old: NodeId, new: NodeId) {
        match self {
            Self::InsertRoot { id, .. }
            | Self::RemoveRoot { id, .. }
            | Self::SetBounds { id, .. }
            | Self::SetFill { id, .. }
            | Self::SetCornerRadius { id, .. }
            | Self::SetCornerSmoothing { id, .. }
            | Self::SetEllipseParams { id, .. }
            | Self::SetPolygonParams { id, .. }
            | Self::SetStarParams { id, .. }
            | Self::SetName { id, .. }
            | Self::SetVisible { id, .. }
            | Self::SetLocked { id, .. }
            | Self::SetStroke { id, .. } => {
                if *id == old {
                    *id = new;
                }
            }
        }
    }
}

fn rewrite_tx_stacks(
    undo_stack: &mut [Transaction],
    redo_stack: &mut [Transaction],
    old: NodeId,
    new: NodeId,
) {
    for tx in undo_stack.iter_mut().chain(redo_stack.iter_mut()) {
        for patch in &mut tx.patches {
            patch.rewrite_node_id(old, new);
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

/// Executes commands and maintains the inverse-delta undo/redo stacks.
#[derive(Debug, Default)]
pub struct CommandBus {
    undo_stack: Vec<Transaction>,
    redo_stack: Vec<Transaction>,
}

impl CommandBus {
    /// Create a new empty command bus.
    pub fn new() -> Self {
        Self::default()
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
                        if let Some((old, new)) = apply_inverse_patch(doc, &mut patches[i]) {
                            for (j, p) in patches.iter_mut().enumerate() {
                                if j != i {
                                    p.rewrite_node_id(old, new);
                                }
                            }
                        }
                    }
                    return Err(err);
                }
            }
        }
        if !patches.is_empty() {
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
            if let Some((old, new)) = apply_inverse_patch(doc, &mut tx.patches[i]) {
                for (j, p) in tx.patches.iter_mut().enumerate() {
                    if j != i {
                        p.rewrite_node_id(old, new);
                    }
                }
                rewrite_tx_stacks(&mut self.undo_stack, &mut self.redo_stack, old, new);
            }
        }
        let label = tx.label.clone();
        self.redo_stack.push(tx);
        Ok(label)
    }

    /// Re-apply the most recently undone transaction.
    pub fn redo(&mut self, doc: &mut Document) -> Result<String, CoreError> {
        let mut tx = self.redo_stack.pop().ok_or(CoreError::NothingToRedo)?;
        let len = tx.patches.len();
        for i in 0..len {
            if let Some((old, new)) = apply_forward_patch(doc, &mut tx.patches[i]) {
                for (j, p) in tx.patches.iter_mut().enumerate() {
                    if j != i {
                        p.rewrite_node_id(old, new);
                    }
                }
                rewrite_tx_stacks(&mut self.undo_stack, &mut self.redo_stack, old, new);
            }
        }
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
            if !doc.nodes.contains_key(id) {
                return Err(CoreError::NodeNotFound);
            }
            let index = doc
                .pages
                .get(page_id)
                .ok_or(CoreError::PageNotFound)?
                .roots
                .iter()
                .position(|&r| r == id)
                .ok_or(CoreError::NodeNotFound)?;
            let node = doc.nodes.remove(id).ok_or(CoreError::NodeNotFound)?;
            doc.pages
                .get_mut(page_id)
                .expect("page verified")
                .roots
                .remove(index);
            patches.push(Patch::RemoveRoot {
                page: page_id,
                index,
                id,
                node,
            });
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
    }
}

fn apply_forward_patch(doc: &mut Document, patch: &mut Patch) -> Option<(NodeId, NodeId)> {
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
            (old_id != new_id).then_some((old_id, new_id))
        }
        Patch::RemoveRoot { page, id, .. } => {
            doc.nodes.remove(*id);
            if let Some(p) = doc.pages.get_mut(*page) {
                p.roots.retain(|r| r != id);
            }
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

fn apply_inverse_patch(doc: &mut Document, patch: &mut Patch) -> Option<(NodeId, NodeId)> {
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
            (old_id != new_id).then_some((old_id, new_id))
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
        let id = doc.active_roots()[1];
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
        let roots = doc.active_roots();
        // Starter has Hero Frame (140,90,720,440), Accent Card (190,145,260,180),
        // Glow Orb (500,175,240,240), Pill Button (190,365,210,48).
        let hits = doc.hit_test_rect(Rect::new(420.0, 220.0, -250.0, -100.0));
        assert!(hits.contains(&roots[0]));
        assert!(hits.contains(&roots[1]));
        assert!(!hits.contains(&roots[2]));

        let sel_bounds = doc
            .selection_bounds(&[roots[1], roots[2]])
            .expect("union bounds");
        assert_eq!(sel_bounds, Rect::new(190.0, 145.0, 550.0, 270.0));
    }

    #[test]
    fn command_bus_batch_undo_redo_move_and_delete() {
        let mut doc = Document::starter();
        let mut bus = CommandBus::new();
        let a = doc.active_roots()[1];
        let b = doc.active_roots()[2];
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

        let before_del = doc.active_roots().len();
        bus.execute_batch(
            &mut doc,
            "Delete 2",
            vec![Command::DeleteNode { id: b }, Command::DeleteNode { id: a }],
        )
        .expect("batch delete");
        assert_eq!(doc.active_roots().len(), before_del - 2);

        bus.undo(&mut doc).expect("undo delete");
        assert_eq!(doc.active_roots().len(), before_del);

        bus.redo(&mut doc).expect("redo delete");
        assert_eq!(doc.active_roots().len(), before_del - 2);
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
        let id = doc.active_roots()[1];
        let orig = doc.nodes[id].bounds;
        let moved = Rect::new(orig.x + 80.0, orig.y + 40.0, orig.w, orig.h);

        bus.execute(&mut doc, "Move", Command::SetBounds { id, bounds: moved })
            .expect("move");
        bus.execute(&mut doc, "Delete", Command::DeleteNode { id })
            .expect("delete");
        assert_eq!(doc.active_roots().len(), 3);

        bus.undo(&mut doc).expect("undo delete");
        let restored_id = doc.active_roots()[1];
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
}
