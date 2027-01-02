//! Pure interaction tool state definitions for Vekta (zero `egui` dependency).

use vekta_color::Color;
use vekta_core::{Node, NodeId, NodeKind, Rect};

/// Active canvas tool (mirrors Figma default shortcuts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    /// Select / Move (`V`).
    #[default]
    Select,
    /// Frame (`F`).
    Frame,
    /// Rectangle (`R`).
    Rect,
    /// Ellipse (`O`).
    Ellipse,
    /// Hand pan (`H` or `Space`).
    Hand,
}

impl Tool {
    /// Build a default new node when clicking/dragging on the canvas with a creation tool.
    pub fn build_node(self, bounds: Rect, count: usize) -> Option<Node> {
        let (name, kind, fill, stroke) = match self {
            Self::Frame => (
                format!("Frame {}", count + 1),
                NodeKind::Frame { clip_content: true },
                Some(Color::from_srgb_u8(42, 45, 56, 255)),
                Some((Color::from_srgb_u8(255, 255, 255, 42), 1.0)),
            ),
            Self::Rect => (
                format!("Rectangle {}", count + 1),
                NodeKind::Rect {
                    corner_radius: 12.0,
                    corner_smoothing: 0.4,
                },
                Some(Color::from_srgb_u8(99, 102, 241, 255)),
                None,
            ),
            Self::Ellipse => (
                format!("Ellipse {}", count + 1),
                NodeKind::Ellipse,
                Some(Color::from_srgb_u8(56, 189, 248, 255)),
                None,
            ),
            Self::Select | Self::Hand => return None,
        };
        Some(Node {
            name,
            kind,
            bounds,
            fill,
            stroke,
            opacity: 1.0,
            visible: true,
            locked: false,
            parent: None,
            children: Vec::new(),
        })
    }
}

/// Active pointer interaction state on the canvas.
#[derive(Debug, Clone, Copy)]
pub enum DragState {
    /// Idle (no drag in progress).
    None,
    /// Panning the camera viewport.
    Pan {
        /// Last pointer screen X.
        last_x: f32,
        /// Last pointer screen Y.
        last_y: f32,
    },
    /// Moving a selected node in canvas space.
    MoveNode {
        /// Node being dragged.
        id: NodeId,
        /// Original node bounds before drag.
        orig: Rect,
        /// Pointer start X in world coordinates.
        start_wx: f32,
        /// Pointer start Y in world coordinates.
        start_wy: f32,
    },
    /// Drag-creating a new shape or frame in canvas space.
    Create {
        /// Tool used to create the node.
        tool: Tool,
        /// Start X in world coordinates.
        start_wx: f32,
        /// Start Y in world coordinates.
        start_wy: f32,
        /// Current X in world coordinates.
        cur_wx: f32,
        /// Current Y in world coordinates.
        cur_wy: f32,
    },
}
