//! Vector network graph model and curve utilities for Vekta.
//!
//! Models Figma-style multi-segment vector networks (vertices, Bézier segments,
//! and closed regions) with `kurbo` interop.

use kurbo::{BezPath, Point};
use serde::{Deserialize, Serialize};

/// 2D point stored in a vector network.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    /// X coordinate in local node space.
    pub x: f32,
    /// Y coordinate in local node space.
    pub y: f32,
}

impl Vec2 {
    /// Construct a new 2D vector/point.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Convert to a `kurbo::Point`.
    pub fn to_kurbo(self) -> Point {
        Point::new(f64::from(self.x), f64::from(self.y))
    }
}

/// Handle mirroring constraint at a vector vertex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HandleMirroring {
    /// Both handles are completely independent.
    #[default]
    None,
    /// Handles stay collinear (opposite angle), independent lengths.
    Angle,
    /// Handles stay collinear and equal length.
    AngleAndLength,
}

/// Vertex inside a [`VectorNetwork`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VectorVertex {
    /// Position in node-local coordinates.
    pub pos: Vec2,
    /// Per-vertex corner radius override.
    pub corner_radius: f32,
    /// Handle mirroring behavior.
    pub mirroring: HandleMirroring,
}

/// Edge connecting two vertices in a [`VectorNetwork`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VectorSegment {
    /// Start vertex index.
    pub start: usize,
    /// End vertex index.
    pub end: usize,
    /// Tangent handle leaving `start` (relative offset).
    pub tangent_start: Vec2,
    /// Tangent handle entering `end` (relative offset).
    pub tangent_end: Vec2,
}

/// Closed fill region referencing a loop of segment indices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VectorRegion {
    /// Ordered segment loops bounding this region.
    pub loops: Vec<Vec<usize>>,
}

/// Figma-style multi-segment vector network graph.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VectorNetwork {
    /// Graph vertices.
    pub vertices: Vec<VectorVertex>,
    /// Graph segments.
    pub segments: Vec<VectorSegment>,
    /// Closed fillable regions.
    pub regions: Vec<VectorRegion>,
}

impl VectorNetwork {
    /// Create a simple closed polygon/rectangle vector network.
    pub fn rectangle(width: f32, height: f32) -> Self {
        let vertices = vec![
            VectorVertex {
                pos: Vec2::new(0.0, 0.0),
                corner_radius: 0.0,
                mirroring: HandleMirroring::None,
            },
            VectorVertex {
                pos: Vec2::new(width, 0.0),
                corner_radius: 0.0,
                mirroring: HandleMirroring::None,
            },
            VectorVertex {
                pos: Vec2::new(width, height),
                corner_radius: 0.0,
                mirroring: HandleMirroring::None,
            },
            VectorVertex {
                pos: Vec2::new(0.0, height),
                corner_radius: 0.0,
                mirroring: HandleMirroring::None,
            },
        ];
        let z = Vec2::new(0.0, 0.0);
        let segments = (0..4)
            .map(|i| VectorSegment {
                start: i,
                end: (i + 1) % 4,
                tangent_start: z,
                tangent_end: z,
            })
            .collect();
        let regions = vec![VectorRegion {
            loops: vec![vec![0, 1, 2, 3]],
        }];
        Self {
            vertices,
            segments,
            regions,
        }
    }

    /// Compute the axis-aligned bounding box `(min, max)` covering all curves and vertices.
    pub fn bounds(&self) -> Option<(Vec2, Vec2)> {
        if self.vertices.is_empty() {
            return None;
        }
        if !self.segments.is_empty() {
            use kurbo::Shape;
            let bbox = self.to_bez_path().bounding_box();
            return Some((
                Vec2::new(bbox.x0 as f32, bbox.y0 as f32),
                Vec2::new(bbox.x1 as f32, bbox.y1 as f32),
            ));
        }
        let first = self.vertices[0].pos;
        let mut min_x = first.x;
        let mut min_y = first.y;
        let mut max_x = first.x;
        let mut max_y = first.y;
        for v in &self.vertices[1..] {
            min_x = min_x.min(v.pos.x);
            min_y = min_y.min(v.pos.y);
            max_x = max_x.max(v.pos.x);
            max_y = max_y.max(v.pos.y);
        }
        Some((Vec2::new(min_x, min_y), Vec2::new(max_x, max_y)))
    }

    /// Shift all vertices so their anchor minimum sits at `(0, 0)`.
    ///
    /// Returns `(origin, size)` in the previous coordinate space.
    pub fn normalize_to_origin(&mut self) -> Option<(Vec2, Vec2)> {
        let (min, max) = self.bounds()?;
        for v in &mut self.vertices {
            v.pos.x -= min.x;
            v.pos.y -= min.y;
        }
        Some((min, Vec2::new(max.x - min.x, max.y - min.y)))
    }

    /// Flatten segments into a `kurbo::BezPath` for rendering and hit testing.
    ///
    /// Connected segment chains share a continuous subpath so closed loops fill
    /// cleanly as single contours.
    pub fn to_bez_path(&self) -> BezPath {
        let mut path = BezPath::new();
        let mut current_end: Option<usize> = None;
        let mut contour_start: Option<usize> = None;
        for seg in &self.segments {
            let (Some(a), Some(b)) = (self.vertices.get(seg.start), self.vertices.get(seg.end))
            else {
                continue;
            };
            if current_end != Some(seg.start) {
                path.move_to(a.pos.to_kurbo());
                contour_start = Some(seg.start);
            }
            let c1 = Vec2::new(a.pos.x + seg.tangent_start.x, a.pos.y + seg.tangent_start.y);
            let c2 = Vec2::new(b.pos.x + seg.tangent_end.x, b.pos.y + seg.tangent_end.y);
            let is_straight =
                seg.tangent_start == Vec2::new(0.0, 0.0) && seg.tangent_end == Vec2::new(0.0, 0.0);
            if is_straight {
                path.line_to(b.pos.to_kurbo());
            } else {
                path.curve_to(c1.to_kurbo(), c2.to_kurbo(), b.pos.to_kurbo());
            }
            if contour_start == Some(seg.end) {
                path.close_path();
                current_end = None;
                contour_start = None;
            } else {
                current_end = Some(seg.end);
            }
        }
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangle_network_has_four_segments() {
        let net = VectorNetwork::rectangle(120.0, 80.0);
        assert_eq!(net.vertices.len(), 4);
        assert_eq!(net.segments.len(), 4);
        assert_eq!(net.regions.len(), 1);
    }

    #[test]
    fn closed_network_produces_closed_bez_path() {
        let net = VectorNetwork::rectangle(100.0, 50.0);
        let path = net.to_bez_path();
        assert!(
            path.elements()
                .iter()
                .any(|el| matches!(el, kurbo::PathEl::ClosePath))
        );
    }

    #[test]
    fn normalize_shifts_vertices_to_origin() {
        let mut net = VectorNetwork::rectangle(40.0, 20.0);
        for v in &mut net.vertices {
            v.pos.x += 100.0;
            v.pos.y += 50.0;
        }
        let (origin, size) = net.normalize_to_origin().expect("bounds");
        assert_eq!(origin, Vec2::new(100.0, 50.0));
        assert_eq!(size, Vec2::new(40.0, 20.0));
        assert_eq!(net.vertices[0].pos, Vec2::new(0.0, 0.0));
    }

    #[test]
    fn bounds_includes_cubic_curve_extrema() {
        let net = VectorNetwork {
            vertices: vec![
                VectorVertex {
                    pos: Vec2::new(0.0, 0.0),
                    corner_radius: 0.0,
                    mirroring: HandleMirroring::None,
                },
                VectorVertex {
                    pos: Vec2::new(100.0, 0.0),
                    corner_radius: 0.0,
                    mirroring: HandleMirroring::None,
                },
            ],
            segments: vec![VectorSegment {
                start: 0,
                end: 1,
                tangent_start: Vec2::new(0.0, 80.0),
                tangent_end: Vec2::new(0.0, 80.0),
            }],
            regions: Vec::new(),
        };
        let (min, max) = net.bounds().expect("curve bounds");
        assert!(min.x <= 0.0 && max.x >= 100.0);
        assert!(
            max.y > 50.0,
            "expected curve bulge above anchors, got {max:?}"
        );
    }

    #[test]
    fn bounds_includes_cubic_curve_extrema() {
        let net = VectorNetwork {
            vertices: vec![
                VectorVertex {
                    pos: Vec2::new(0.0, 0.0),
                    corner_radius: 0.0,
                    mirroring: HandleMirroring::None,
                },
                VectorVertex {
                    pos: Vec2::new(100.0, 0.0),
                    corner_radius: 0.0,
                    mirroring: HandleMirroring::None,
                },
            ],
            segments: vec![VectorSegment {
                start: 0,
                end: 1,
                tangent_start: Vec2::new(0.0, 80.0),
                tangent_end: Vec2::new(0.0, 80.0),
            }],
            regions: Vec::new(),
        };
        let (min, max) = net.bounds().expect("curve bounds");
        assert!(min.x <= 0.0 && max.x >= 100.0);
        assert!(
            max.y > 50.0,
            "expected curve bulge above anchors, got {max:?}"
        );
    }
}
