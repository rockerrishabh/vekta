//! Pure interaction tool state definitions for Vekta (zero `egui` dependency).

use vekta_color::Color;
use vekta_core::{Node, NodeId, NodeKind, Rect, TextAlign, TextResizeMode};
use vekta_vector::{
    HandleMirroring, Vec2, VectorNetwork, VectorRegion, VectorSegment, VectorVertex,
};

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
    /// Regular Polygon.
    Polygon,
    /// Star.
    Star,
    /// Line (`L`).
    Line,
    /// Arrow (`Shift+L`).
    Arrow,
    /// Pen vector network tool (`P`).
    Pen,
    /// Text typography tool (`T`).
    Text,
    /// Hand pan (`H` or `Space`).
    Hand,
}

impl Tool {
    /// True if this tool creates a straight line or arrow directly from drag endpoints.
    pub const fn is_line_tool(self) -> bool {
        matches!(self, Self::Line | Self::Arrow)
    }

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
                    corner_smoothing: 0.6,
                },
                Some(Color::from_srgb_u8(99, 102, 241, 255)),
                None,
            ),
            Self::Ellipse => (
                format!("Ellipse {}", count + 1),
                NodeKind::Ellipse {
                    start_angle: 0.0,
                    sweep_angle: 360.0,
                    inner_ratio: 0.0,
                },
                Some(Color::from_srgb_u8(56, 189, 248, 255)),
                None,
            ),
            Self::Polygon => (
                format!("Polygon {}", count + 1),
                NodeKind::Polygon {
                    sides: 6,
                    corner_radius: 0.0,
                },
                Some(Color::from_srgb_u8(168, 85, 247, 255)),
                None,
            ),
            Self::Star => (
                format!("Star {}", count + 1),
                NodeKind::Star {
                    points: 5,
                    inner_ratio: 0.45,
                    corner_radius: 0.0,
                },
                Some(Color::from_srgb_u8(245, 158, 11, 255)),
                None,
            ),
            Self::Line => (
                format!("Line {}", count + 1),
                NodeKind::Line {
                    flip_x: false,
                    flip_y: false,
                },
                None,
                Some((Color::from_srgb_u8(226, 232, 240, 255), 2.0)),
            ),
            Self::Arrow => (
                format!("Arrow {}", count + 1),
                NodeKind::Arrow {
                    flip_x: false,
                    flip_y: false,
                },
                None,
                Some((Color::from_srgb_u8(129, 140, 248, 255), 2.0)),
            ),
            Self::Text => {
                return Some(Self::build_text_node(
                    bounds,
                    count,
                    TextResizeMode::AutoWidth,
                ));
            }
            Self::Select | Self::Pen | Self::Hand => return None,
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

    /// Build a new `NodeKind::Text` layer with sensible Figma-like defaults.
    pub fn build_text_node(bounds: Rect, count: usize, resize_mode: TextResizeMode) -> Node {
        Node {
            name: format!("Text {}", count + 1),
            kind: NodeKind::Text {
                content: "Text".to_string(),
                font_family: "Inter".to_string(),
                font_size: 18.0,
                font_weight: 400.0,
                italic: false,
                line_height: None,
                letter_spacing: 0.0,
                align: TextAlign::Left,
                resize_mode,
            },
            bounds,
            fill: Some(Color::from_srgb_u8(243, 244, 246, 255)),
            stroke: None,
            opacity: 1.0,
            visible: true,
            locked: false,
            parent: None,
            children: Vec::new(),
        }
    }

    /// Build a `Line` or `Arrow` node preserving exact drag direction via `flip_y`.
    pub fn build_line_node(
        self,
        start_wx: f32,
        start_wy: f32,
        cur_wx: f32,
        cur_wy: f32,
        count: usize,
    ) -> Option<Node> {
        let x = start_wx.min(cur_wx);
        let y = start_wy.min(cur_wy);
        let w = (cur_wx - start_wx).abs();
        let h = (cur_wy - start_wy).abs();
        let flip_x = cur_wx < start_wx;
        let flip_y = cur_wy < start_wy;
        let (final_w, final_h) = if w < 1.0 && h < 1.0 {
            (120.0, 0.0)
        } else {
            (w, h)
        };
        let (name, kind, color) = match self {
            Self::Line => (
                format!("Line {}", count + 1),
                NodeKind::Line { flip_x, flip_y },
                Color::from_srgb_u8(226, 232, 240, 255),
            ),
            Self::Arrow => (
                format!("Arrow {}", count + 1),
                NodeKind::Arrow { flip_x, flip_y },
                Color::from_srgb_u8(129, 140, 248, 255),
            ),
            _ => return None,
        };
        Some(Node {
            name,
            kind,
            bounds: Rect::new(x, y, final_w, final_h),
            fill: None,
            stroke: Some((color, 2.0)),
            opacity: 1.0,
            visible: true,
            locked: false,
            parent: None,
            children: Vec::new(),
        })
    }
}

/// One of the 8 corner/edge resize handles on a selection bounding box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeHandle {
    /// Top-left corner.
    NorthWest,
    /// Top edge midpoint.
    North,
    /// Top-right corner.
    NorthEast,
    /// Right edge midpoint.
    East,
    /// Bottom-right corner.
    SouthEast,
    /// Bottom edge midpoint.
    South,
    /// Bottom-left corner.
    SouthWest,
    /// Left edge midpoint.
    West,
}

impl ResizeHandle {
    /// All 8 handles in clockwise order starting at top-left.
    pub const ALL: [Self; 8] = [
        Self::NorthWest,
        Self::North,
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
    ];

    /// World-space center position of this handle on `rect`.
    pub fn position(self, rect: Rect) -> (f32, f32) {
        let r = rect.normalized();
        let cx = r.x + r.w * 0.5;
        let cy = r.y + r.h * 0.5;
        match self {
            Self::NorthWest => (r.x, r.y),
            Self::North => (cx, r.y),
            Self::NorthEast => (r.x + r.w, r.y),
            Self::East => (r.x + r.w, cy),
            Self::SouthEast => (r.x + r.w, r.y + r.h),
            Self::South => (cx, r.y + r.h),
            Self::SouthWest => (r.x, r.y + r.h),
            Self::West => (r.x, cy),
        }
    }

    /// Hit-test all 8 resize handles around `rect` using a square hit radius in world units.
    pub fn hit_test(rect: Rect, wx: f32, wy: f32, half_size_world: f32) -> Option<Self> {
        for handle in Self::ALL {
            let (hx, hy) = handle.position(rect);
            if (wx - hx).abs() <= half_size_world && (wy - hy).abs() <= half_size_world {
                return Some(handle);
            }
        }
        None
    }

    /// Apply a world-space drag delta `(dx, dy)` to `orig`, respecting `min_size`.
    pub fn apply_delta(self, orig: Rect, dx: f32, dy: f32, min_size: f32) -> Rect {
        let o = orig.normalized();
        let mut left = o.x;
        let mut top = o.y;
        let mut right = o.x + o.w;
        let mut bottom = o.y + o.h;

        match self {
            Self::NorthWest | Self::West | Self::SouthWest => {
                left = (left + dx).min(right - min_size);
            }
            Self::NorthEast | Self::East | Self::SouthEast => {
                right = (right + dx).max(left + min_size);
            }
            Self::North | Self::South => {}
        }
        match self {
            Self::NorthWest | Self::North | Self::NorthEast => {
                top = (top + dy).min(bottom - min_size);
            }
            Self::SouthWest | Self::South | Self::SouthEast => {
                bottom = (bottom + dy).max(top + min_size);
            }
            Self::West | Self::East => {}
        }
        Rect::new(left, top, right - left, bottom - top)
    }
}

/// Proportionally map a child rectangle from `old_group` bounds into `new_group` bounds.
pub fn scale_rect_within(child: Rect, old_group: Rect, new_group: Rect) -> Rect {
    let og = old_group.normalized();
    let ng = new_group.normalized();
    let sx = if og.w > f32::EPSILON {
        ng.w / og.w
    } else {
        1.0
    };
    let sy = if og.h > f32::EPSILON {
        ng.h / og.h
    } else {
        1.0
    };
    Rect::new(
        ng.x + (child.x - og.x) * sx,
        ng.y + (child.y - og.y) * sy,
        (child.w * sx).max(1.0),
        (child.h * sy).max(1.0),
    )
}

/// In-progress interactive Pen tool (`P`) vector network draft in world space.
#[derive(Debug, Clone, Default)]
pub struct PenDraft {
    /// Draft vector network whose vertices are stored in canvas world coordinates.
    pub network: VectorNetwork,
    /// Current hovered cursor position in world coordinates (for rubber-band preview).
    pub cursor: Option<(f32, f32)>,
    /// Outgoing tangent handle leaving the most recently placed vertex.
    pub pending_out_tangent: Vec2,
    /// Vertex currently having its tangent handles dragged.
    pub dragging_vertex: Option<usize>,
    /// Whether the path has been closed into a loop.
    pub closed: bool,
}

impl PenDraft {
    /// Start a new empty pen draft.
    pub fn new() -> Self {
        Self::default()
    }

    /// True if no vertices have been placed yet.
    pub fn is_empty(&self) -> bool {
        self.network.vertices.is_empty()
    }

    /// True if `(wx, wy)` snaps onto the opening vertex to close the current loop.
    pub fn can_close_at(&self, wx: f32, wy: f32, snap_radius_world: f32) -> bool {
        if self.closed || self.network.vertices.len() < 2 {
            return false;
        }
        let first = self.network.vertices[0].pos;
        let dx = wx - first.x;
        let dy = wy - first.y;
        dx * dx + dy * dy <= snap_radius_world * snap_radius_world
    }

    /// Add a vertex at `(wx, wy)`, or close the path if clicking near vertex `0`.
    ///
    /// Returns `true` when the path closed and is ready to commit.
    pub fn add_or_close_point(&mut self, wx: f32, wy: f32, snap_radius_world: f32) -> bool {
        if self.can_close_at(wx, wy, snap_radius_world) {
            let last_idx = self.network.vertices.len() - 1;
            let seg_idx = self.network.segments.len();
            self.network.segments.push(VectorSegment {
                start: last_idx,
                end: 0,
                tangent_start: self.pending_out_tangent,
                tangent_end: Vec2::new(0.0, 0.0),
            });
            self.network.regions.push(VectorRegion {
                loops: vec![(0..=seg_idx).collect()],
            });
            self.pending_out_tangent = Vec2::new(0.0, 0.0);
            self.dragging_vertex = None;
            self.closed = true;
            return true;
        }

        let new_idx = self.network.vertices.len();
        self.network.vertices.push(VectorVertex {
            pos: Vec2::new(wx, wy),
            corner_radius: 0.0,
            mirroring: HandleMirroring::None,
        });
        if new_idx > 0 {
            self.network.segments.push(VectorSegment {
                start: new_idx - 1,
                end: new_idx,
                tangent_start: self.pending_out_tangent,
                tangent_end: Vec2::new(0.0, 0.0),
            });
        }
        self.pending_out_tangent = Vec2::new(0.0, 0.0);
        self.dragging_vertex = Some(new_idx);
        false
    }

    /// Drag symmetric cubic Bézier tangent handles out from the active vertex.
    pub fn set_drag_handle(&mut self, wx: f32, wy: f32) {
        let Some(v_idx) = self.dragging_vertex else {
            return;
        };
        let Some(vertex) = self.network.vertices.get_mut(v_idx) else {
            return;
        };
        let out = Vec2::new(wx - vertex.pos.x, wy - vertex.pos.y);
        vertex.mirroring = HandleMirroring::AngleAndLength;
        self.pending_out_tangent = out;
        if let Some(prev_seg) = self.network.segments.last_mut()
            && prev_seg.end == v_idx
        {
            prev_seg.tangent_end = Vec2::new(-out.x, -out.y);
        }
    }

    /// Finish dragging tangent handles for the most recently placed vertex.
    pub fn finish_handle_drag(&mut self) {
        self.dragging_vertex = None;
    }

    /// Convert this draft into a normalized `NodeKind::Vector` document node.
    pub fn build_node(&self, count: usize) -> Option<Node> {
        if self.network.vertices.len() < 2 {
            return None;
        }
        let mut net = self.network.clone();
        let (origin, size) = net.normalize_to_origin()?;
        let fill = if self.closed {
            Some(Color::from_srgb_u8(99, 102, 241, 180))
        } else {
            None
        };
        Some(Node {
            name: format!("Vector {}", count + 1),
            kind: NodeKind::Vector { network: net },
            bounds: Rect::new(origin.x, origin.y, size.x.max(1.0), size.y.max(1.0)),
            fill,
            stroke: Some((Color::from_srgb_u8(129, 140, 248, 255), 2.0)),
            opacity: 1.0,
            visible: true,
            locked: false,
            parent: None,
            children: Vec::new(),
        })
    }
}

/// Active pointer interaction state on the canvas.
#[derive(Debug, Clone)]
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
    /// Moving one or more selected nodes together in canvas space.
    MoveSelection {
        /// Selected nodes and their original bounds before drag.
        items: Vec<(NodeId, Rect)>,
        /// Pointer start X in world coordinates.
        start_wx: f32,
        /// Pointer start Y in world coordinates.
        start_wy: f32,
    },
    /// Resizing the current selection using one of the 8 handles.
    Resize {
        /// Active handle being dragged.
        handle: ResizeHandle,
        /// Original union bounding box before resize.
        orig_group: Rect,
        /// Selected nodes and their original bounds before resize.
        items: Vec<(NodeId, Rect)>,
        /// Pointer start X in world coordinates.
        start_wx: f32,
        /// Pointer start Y in world coordinates.
        start_wy: f32,
    },
    /// Dragging a marquee selection box on empty canvas.
    Marquee {
        /// Start X in world coordinates.
        start_wx: f32,
        /// Start Y in world coordinates.
        start_wy: f32,
        /// Current X in world coordinates.
        cur_wx: f32,
        /// Current Y in world coordinates.
        cur_wy: f32,
        /// Selection present before the marquee drag began (non-empty for `Shift`-drag).
        base_selection: Vec<NodeId>,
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
    /// Pulling out cubic Bézier tangent handles while placing a Pen vertex.
    PenHandle,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_handle_updates_bounds_and_clamps_min_size() {
        let orig = Rect::new(100.0, 100.0, 200.0, 150.0);
        let se = ResizeHandle::SouthEast.apply_delta(orig, 40.0, -30.0, 10.0);
        assert_eq!(se, Rect::new(100.0, 100.0, 240.0, 120.0));

        let nw_clamped = ResizeHandle::NorthWest.apply_delta(orig, 500.0, 500.0, 10.0);
        assert_eq!(nw_clamped, Rect::new(290.0, 240.0, 10.0, 10.0));

        assert_eq!(
            ResizeHandle::hit_test(orig, 300.0, 175.0, 6.0),
            Some(ResizeHandle::East)
        );
        assert_eq!(ResizeHandle::hit_test(orig, 200.0, 175.0, 6.0), None);
    }

    #[test]
    fn scale_rect_within_scales_group_children() {
        let old_group = Rect::new(100.0, 100.0, 200.0, 100.0);
        let new_group = Rect::new(100.0, 100.0, 400.0, 200.0);
        let child = Rect::new(150.0, 120.0, 50.0, 30.0);
        let scaled = scale_rect_within(child, old_group, new_group);
        assert_eq!(scaled, Rect::new(200.0, 140.0, 100.0, 60.0));
    }

    #[test]
    fn pen_draft_creates_open_and_closed_vector_networks() {
        let mut draft = PenDraft::new();
        assert!(!draft.add_or_close_point(100.0, 100.0, 8.0));
        assert!(!draft.add_or_close_point(200.0, 100.0, 8.0));
        let open_node = draft.build_node(0).expect("open vector node");
        assert!(open_node.fill.is_none());
        assert_eq!(open_node.bounds, Rect::new(100.0, 100.0, 100.0, 1.0));

        assert!(!draft.add_or_close_point(150.0, 200.0, 8.0));
        assert!(draft.add_or_close_point(102.0, 101.0, 8.0));
        let closed_node = draft.build_node(1).expect("closed vector node");
        assert!(closed_node.fill.is_some());
        assert_eq!(closed_node.bounds, Rect::new(100.0, 100.0, 100.0, 100.0));
        if let NodeKind::Vector { network } = closed_node.kind {
            assert_eq!(network.vertices.len(), 3);
            assert_eq!(network.segments.len(), 3);
            assert_eq!(network.regions.len(), 1);
        } else {
            panic!("expected vector node");
        }
    }

    #[test]
    fn pen_draft_drag_handle_sets_mirrored_tangents() {
        let mut draft = PenDraft::new();
        draft.add_or_close_point(0.0, 0.0, 8.0);
        draft.add_or_close_point(100.0, 0.0, 8.0);
        draft.set_drag_handle(130.0, 20.0);
        assert_eq!(draft.pending_out_tangent, Vec2::new(30.0, 20.0));
        assert_eq!(
            draft.network.segments[0].tangent_end,
            Vec2::new(-30.0, -20.0)
        );
        draft.finish_handle_drag();
        draft.add_or_close_point(200.0, 0.0, 8.0);
        assert_eq!(
            draft.network.segments[1].tangent_start,
            Vec2::new(30.0, 20.0)
        );
    }

    #[test]
    fn line_and_arrow_preserve_drag_direction() {
        let node = Tool::Arrow
            .build_line_node(100.0, 200.0, 260.0, 120.0, 0)
            .expect("arrow");
        assert_eq!(node.bounds, Rect::new(100.0, 120.0, 160.0, 80.0));
        assert_eq!(
            node.kind,
            NodeKind::Arrow {
                flip_x: false,
                flip_y: true
            }
        );

        let left_arrow = Tool::Arrow
            .build_line_node(260.0, 120.0, 100.0, 120.0, 2)
            .expect("left arrow");
        assert_eq!(
            left_arrow.kind,
            NodeKind::Arrow {
                flip_x: true,
                flip_y: false
            }
        );

        let horiz = Tool::Line
            .build_line_node(10.0, 50.0, 110.0, 50.0, 1)
            .expect("line");
        assert_eq!(horiz.bounds, Rect::new(10.0, 50.0, 100.0, 0.0));
        assert_eq!(
            horiz.kind,
            NodeKind::Line {
                flip_x: false,
                flip_y: false
            }
        );
    }

    #[test]
    fn text_tool_builds_default_and_resized_text_nodes() {
        let auto = Tool::Text
            .build_node(Rect::new(10.0, 20.0, 120.0, 32.0), 3)
            .expect("text node");
        assert_eq!(auto.name, "Text 4");
        assert!(matches!(
            auto.kind,
            NodeKind::Text {
                resize_mode: TextResizeMode::AutoWidth,
                ..
            }
        ));
        let fixed = Tool::build_text_node(
            Rect::new(0.0, 0.0, 200.0, 80.0),
            0,
            TextResizeMode::AutoHeight,
        );
        assert!(matches!(
            fixed.kind,
            NodeKind::Text {
                resize_mode: TextResizeMode::AutoHeight,
                ..
            }
        ));
    }
}
