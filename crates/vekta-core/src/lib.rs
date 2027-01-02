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

    /// Test whether point `(px, py)` lies inside the rectangle.
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// Node geometry/kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
        /// Corner smoothing (`0.0` circular .. `0.6` squircle).
        corner_smoothing: f32,
    },
    /// Ellipse primitive.
    Ellipse,
    /// Multi-segment vector network.
    Vector {
        /// Graph geometry.
        network: VectorNetwork,
    },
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
                kind: NodeKind::Ellipse,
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
                && node.bounds.contains(x, y)
            {
                return Some(id);
            }
        }
        None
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
    /// Update corner radius on a rectangle node.
    SetCornerRadius {
        /// Target node ID.
        id: NodeId,
        /// New corner radius.
        radius: f32,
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
        let tx = self.undo_stack.pop().ok_or(CoreError::NothingToUndo)?;
        for patch in tx.patches.iter().rev() {
            apply_inverse_patch(doc, patch);
        }
        let label = tx.label.clone();
        self.redo_stack.push(tx);
        Ok(label)
    }

    /// Re-apply the most recently undone transaction.
    pub fn redo(&mut self, doc: &mut Document) -> Result<String, CoreError> {
        let tx = self.redo_stack.pop().ok_or(CoreError::NothingToRedo)?;
        for patch in &tx.patches {
            apply_forward_patch(doc, patch);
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
            let node = doc.nodes.remove(id).ok_or(CoreError::NodeNotFound)?;
            let page = doc.pages.get_mut(page_id).ok_or(CoreError::PageNotFound)?;
            let index = page
                .roots
                .iter()
                .position(|&r| r == id)
                .ok_or(CoreError::NodeNotFound)?;
            page.roots.remove(index);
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
            if let NodeKind::Rect { corner_radius, .. } = &mut node.kind {
                let old = *corner_radius;
                let clamped = radius.max(0.0);
                if (old - clamped).abs() > f32::EPSILON {
                    *corner_radius = clamped;
                    patches.push(Patch::SetCornerRadius {
                        id,
                        old,
                        new: clamped,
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

fn apply_forward_patch(doc: &mut Document, patch: &Patch) {
    match patch {
        Patch::InsertRoot {
            page,
            index,
            id,
            node,
        } => {
            doc.nodes.insert(node.clone());
            // Re-insert keeping deterministic order if slot keys differ isn't needed for Remove/Insert
            // unless we retain exact key; track via swap below.
            let _ = id;
            if let Some(p) = doc.pages.get_mut(*page)
                && let Some((last_id, _)) = doc.nodes.iter().last()
            {
                let pos = (*index).min(p.roots.len());
                p.roots.insert(pos, last_id);
            }
        }
        Patch::RemoveRoot { page, id, .. } => {
            doc.nodes.remove(*id);
            if let Some(p) = doc.pages.get_mut(*page) {
                p.roots.retain(|r| r != id);
            }
        }
        Patch::SetBounds { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.bounds = *new;
            }
        }
        Patch::SetFill { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.fill = *new;
            }
        }
        Patch::SetCornerRadius { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Rect { corner_radius, .. } = &mut n.kind
            {
                *corner_radius = *new;
            }
        }
        Patch::SetName { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.name = new.clone();
            }
        }
        Patch::SetVisible { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.visible = *new;
            }
        }
        Patch::SetLocked { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.locked = *new;
            }
        }
        Patch::SetStroke { id, new, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.stroke = *new;
            }
        }
    }
}

fn apply_inverse_patch(doc: &mut Document, patch: &Patch) {
    match patch {
        Patch::InsertRoot { page, id, .. } => {
            doc.nodes.remove(*id);
            if let Some(p) = doc.pages.get_mut(*page) {
                p.roots.retain(|r| r != id);
            }
        }
        Patch::RemoveRoot {
            page, index, node, ..
        } => {
            let new_id = doc.nodes.insert(node.clone());
            if let Some(p) = doc.pages.get_mut(*page) {
                let pos = (*index).min(p.roots.len());
                p.roots.insert(pos, new_id);
            }
        }
        Patch::SetBounds { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.bounds = *old;
            }
        }
        Patch::SetFill { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.fill = *old;
            }
        }
        Patch::SetCornerRadius { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id)
                && let NodeKind::Rect { corner_radius, .. } = &mut n.kind
            {
                *corner_radius = *old;
            }
        }
        Patch::SetName { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.name = old.clone();
            }
        }
        Patch::SetVisible { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.visible = *old;
            }
        }
        Patch::SetLocked { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.locked = *old;
            }
        }
        Patch::SetStroke { id, old, .. } => {
            if let Some(n) = doc.nodes.get_mut(*id) {
                n.stroke = *old;
            }
        }
    }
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
}
