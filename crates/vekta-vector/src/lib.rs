//! Vector network graph model and curve utilities for Vekta.
//!
//! Models Figma-style multi-segment vector networks (vertices, Bézier segments,
//! and closed regions) with `kurbo` interop.

use kurbo::{BezPath, Point};
use serde::{Deserialize, Serialize};

/// 2D point stored in a vector network.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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

    /// Flatten segments into a `kurbo::BezPath` for rendering and hit testing.
    pub fn to_bez_path(&self) -> BezPath {
        let mut path = BezPath::new();
        for seg in &self.segments {
            let (Some(a), Some(b)) = (self.vertices.get(seg.start), self.vertices.get(seg.end))
            else {
                continue;
            };
            path.move_to(a.pos.to_kurbo());
            let c1 = Vec2::new(a.pos.x + seg.tangent_start.x, a.pos.y + seg.tangent_start.y);
            let c2 = Vec2::new(b.pos.x + seg.tangent_end.x, b.pos.y + seg.tangent_end.y);
            path.curve_to(c1.to_kurbo(), c2.to_kurbo(), b.pos.to_kurbo());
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
}
