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

/// Build a Figma-style rounded rectangle path with continuous-curvature corner
/// smoothing (`0.0` = circular arc, `0.6` = iOS/Figma squircle, `1.0` = max).
pub fn squircle_rect_path(
    width: f32,
    height: f32,
    corner_radius: f32,
    corner_smoothing: f32,
) -> BezPath {
    let w = f64::from(width.max(0.0));
    let h = f64::from(height.max(0.0));
    let min_side = w.min(h);
    let r = f64::from(corner_radius.max(0.0)).min(0.5 * min_side);
    let mut path = BezPath::new();
    if r <= f64::EPSILON || min_side <= f64::EPSILON {
        path.move_to((0.0, 0.0));
        path.line_to((w, 0.0));
        path.line_to((w, h));
        path.line_to((0.0, h));
        path.close_path();
        return path;
    }

    let s = f64::from(corner_smoothing.clamp(0.0, 1.0));
    // Quarter-circle cubic control ratio: 4/3 * tan(pi/8) ≈ 0.55228475.
    // Increasing `p` and pulling controls toward the corner smoothly flattens
    // the curvature transition into the straight edges.
    let p = (r * (1.0 + 0.55 * s)).min(0.5 * min_side);
    let k = 0.552_284_75 * r + 0.35 * (p - r);
    let c = (p - k).max(0.0);

    path.move_to((p, 0.0));
    path.line_to((w - p, 0.0));
    // Top-right corner
    path.curve_to((w - c, 0.0), (w, c), (w, p));
    path.line_to((w, h - p));
    // Bottom-right corner
    path.curve_to((w, h - c), (w - c, h), (w - p, h));
    path.line_to((p, h));
    // Bottom-left corner
    path.curve_to((c, h), (0.0, h - c), (0.0, h - p));
    path.line_to((0.0, p));
    // Top-left corner
    path.curve_to((0.0, c), (c, 0.0), (p, 0.0));
    path.close_path();
    path
}

/// Build an ellipse, pie arc, or ring/donut path using exact cubic Bézier arcs.
pub fn ellipse_arc_path(
    width: f32,
    height: f32,
    start_angle_deg: f32,
    sweep_angle_deg: f32,
    inner_ratio: f32,
) -> BezPath {
    let rx = f64::from(width.max(0.0)) * 0.5;
    let ry = f64::from(height.max(0.0)) * 0.5;
    let cx = rx;
    let cy = ry;
    let sweep = f64::from(sweep_angle_deg.clamp(-360.0, 360.0));
    let inner = f64::from(inner_ratio.clamp(0.0, 0.99));
    let mut path = BezPath::new();
    if rx <= f64::EPSILON || ry <= f64::EPSILON || sweep.abs() <= f64::EPSILON {
        return path;
    }

    let start = f64::from(start_angle_deg).to_radians();
    let total = sweep.to_radians();
    let is_full = sweep.abs() >= 359.99;

    append_elliptical_arc(&mut path, (cx, cy), (rx, ry), start, total, true);
    if is_full {
        path.close_path();
        if inner > f64::EPSILON {
            // Reverse winding on the inner contour so NonZero fill cuts the hole cleanly.
            append_elliptical_arc(
                &mut path,
                (cx, cy),
                (rx * inner, ry * inner),
                start,
                -total,
                true,
            );
            path.close_path();
        }
    } else if inner > f64::EPSILON {
        let end = start + total;
        append_elliptical_arc(
            &mut path,
            (cx, cy),
            (rx * inner, ry * inner),
            end,
            -total,
            false,
        );
        path.close_path();
    } else {
        path.line_to((cx, cy));
        path.close_path();
    }
    path
}

fn append_elliptical_arc(
    path: &mut BezPath,
    center: (f64, f64),
    radii: (f64, f64),
    start_rad: f64,
    sweep_rad: f64,
    move_first: bool,
) {
    let steps = (sweep_rad.abs() / std::f64::consts::FRAC_PI_2)
        .ceil()
        .max(1.0) as usize;
    let delta = sweep_rad / steps as f64;
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();
    let (cx, cy) = center;
    let (rx, ry) = radii;

    for i in 0..steps {
        let t0 = start_rad + delta * i as f64;
        let t1 = t0 + delta;
        let (sin0, cos0) = t0.sin_cos();
        let (sin1, cos1) = t1.sin_cos();
        let p0 = (cx + rx * cos0, cy + ry * sin0);
        let p1 = (cx + rx * cos1, cy + ry * sin1);
        let c1 = (p0.0 - alpha * rx * sin0, p0.1 + alpha * ry * cos0);
        let c2 = (p1.0 + alpha * rx * sin1, p1.1 - alpha * ry * cos1);
        if i == 0 {
            if move_first {
                path.move_to(p0);
            } else {
                path.line_to(p0);
            }
        }
        path.curve_to(c1, c2, p1);
    }
}

/// Build a regular `sides`-sided polygon inscribed in `(width, height)`.
pub fn polygon_path(width: f32, height: f32, sides: u32, corner_radius: f32) -> BezPath {
    let n = sides.clamp(3, 60) as usize;
    let rx = f64::from(width.max(0.0)) * 0.5;
    let ry = f64::from(height.max(0.0)) * 0.5;
    let pts: Vec<Point> = (0..n)
        .map(|i| {
            let angle =
                -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (i as f64 / n as f64);
            Point::new(rx + rx * angle.cos(), ry + ry * angle.sin())
        })
        .collect();
    rounded_polyline_closed(&pts, f64::from(corner_radius.max(0.0)))
}

/// Build a `points`-pointed star inscribed in `(width, height)`.
pub fn star_path(
    width: f32,
    height: f32,
    points: u32,
    inner_ratio: f32,
    corner_radius: f32,
) -> BezPath {
    let n = points.clamp(3, 60) as usize;
    let rx = f64::from(width.max(0.0)) * 0.5;
    let ry = f64::from(height.max(0.0)) * 0.5;
    let inner = f64::from(inner_ratio.clamp(0.05, 0.95));
    let total = n * 2;
    let pts: Vec<Point> = (0..total)
        .map(|i| {
            let angle =
                -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (i as f64 / total as f64);
            let scale = if i % 2 == 0 { 1.0 } else { inner };
            Point::new(rx + rx * scale * angle.cos(), ry + ry * scale * angle.sin())
        })
        .collect();
    rounded_polyline_closed(&pts, f64::from(corner_radius.max(0.0)))
}

fn rounded_polyline_closed(pts: &[Point], radius: f64) -> BezPath {
    let mut path = BezPath::new();
    let n = pts.len();
    if n < 3 {
        return path;
    }
    if radius <= f64::EPSILON {
        path.move_to(pts[0]);
        for &p in &pts[1..] {
            path.line_to(p);
        }
        path.close_path();
        return path;
    }
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let d_prev = curr.distance(prev);
        let d_next = curr.distance(next);
        let trim = radius.min(0.45 * d_prev).min(0.45 * d_next);
        if trim <= f64::EPSILON {
            if i == 0 {
                path.move_to(curr);
            } else {
                path.line_to(curr);
            }
            continue;
        }
        let u_prev = (prev - curr) / d_prev;
        let u_next = (next - curr) / d_next;
        let p_in = curr + u_prev * trim;
        let p_out = curr + u_next * trim;
        if i == 0 {
            path.move_to(p_in);
        } else {
            path.line_to(p_in);
        }
        path.quad_to(curr, p_out);
    }
    path.close_path();
    path
}

/// Build a line segment spanning the diagonal of `(width, height)`.
pub fn line_path(width: f32, height: f32, flip_y: bool) -> BezPath {
    let w = f64::from(width.max(0.0));
    let h = f64::from(height.max(0.0));
    let mut path = BezPath::new();
    if flip_y {
        path.move_to((0.0, h));
        path.line_to((w, 0.0));
    } else {
        path.move_to((0.0, 0.0));
        path.line_to((w, h));
    }
    path
}

/// Build a stroked line with a symmetric V-shaped arrowhead at its endpoint.
pub fn arrow_path(width: f32, height: f32, flip_y: bool, head_size: f32) -> BezPath {
    let w = f64::from(width.max(0.0));
    let h = f64::from(height.max(0.0));
    let (start, end) = if flip_y {
        (Point::new(0.0, h), Point::new(w, 0.0))
    } else {
        (Point::new(0.0, 0.0), Point::new(w, h))
    };
    let mut path = BezPath::new();
    path.move_to(start);
    path.line_to(end);

    let dir = end - start;
    let len = dir.hypot();
    if len > f64::EPSILON {
        let u = dir / len;
        let perp = kurbo::Vec2::new(-u.y, u.x);
        let hs = f64::from(head_size.max(4.0)).min(len * 0.6);
        let wing_a = end - u * hs + perp * (hs * 0.55);
        let wing_b = end - u * hs - perp * (hs * 0.55);
        path.move_to(wing_a);
        path.line_to(end);
        path.line_to(wing_b);
    }
    path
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
    fn squircle_and_primitives_generate_closed_valid_paths() {
        use kurbo::Shape;
        let sq = squircle_rect_path(200.0, 120.0, 24.0, 0.6);
        let sq_bb = sq.bounding_box();
        assert!((sq_bb.width() - 200.0).abs() < 1.0);
        assert!((sq_bb.height() - 120.0).abs() < 1.0);
        assert!(
            sq.elements()
                .iter()
                .any(|el| matches!(el, kurbo::PathEl::ClosePath))
        );

        let arc = ellipse_arc_path(100.0, 100.0, 0.0, 270.0, 0.5);
        assert!(
            arc.elements()
                .iter()
                .any(|el| matches!(el, kurbo::PathEl::ClosePath))
        );

        let donut = ellipse_arc_path(100.0, 100.0, 0.0, 360.0, 0.5);
        let closes = donut
            .elements()
            .iter()
            .filter(|el| matches!(el, kurbo::PathEl::ClosePath))
            .count();
        assert_eq!(closes, 2);

        let poly = polygon_path(100.0, 100.0, 6, 8.0);
        assert!(
            poly.elements()
                .iter()
                .any(|el| matches!(el, kurbo::PathEl::ClosePath))
        );

        let star = star_path(120.0, 120.0, 5, 0.45, 4.0);
        assert!(
            star.elements()
                .iter()
                .any(|el| matches!(el, kurbo::PathEl::ClosePath))
        );

        let arrow = arrow_path(100.0, 0.0, false, 12.0);
        assert!(arrow.elements().len() >= 4);
    }
}

/// Build a Figma-style rounded rectangle path with continuous-curvature corner
/// smoothing (`0.0` = circular arc, `0.6` = iOS/Figma squircle, `1.0` = max).
pub fn squircle_rect_path(
    width: f32,
    height: f32,
    corner_radius: f32,
    corner_smoothing: f32,
) -> BezPath {
    let w = f64::from(width.max(0.0));
    let h = f64::from(height.max(0.0));
    let min_side = w.min(h);
    let r = f64::from(corner_radius.max(0.0)).min(0.5 * min_side);
    let mut path = BezPath::new();
    if r <= f64::EPSILON || min_side <= f64::EPSILON {
        path.move_to((0.0, 0.0));
        path.line_to((w, 0.0));
        path.line_to((w, h));
        path.line_to((0.0, h));
        path.close_path();
        return path;
    }

    let s = f64::from(corner_smoothing.clamp(0.0, 1.0));
    // Quarter-circle cubic control ratio: 4/3 * tan(pi/8) ≈ 0.55228475.
    // Increasing `p` and pulling controls toward the corner smoothly flattens
    // the curvature transition into the straight edges.
    let p = (r * (1.0 + 0.55 * s)).min(0.5 * min_side);
    let k = 0.552_284_75 * r + 0.35 * (p - r);
    let c = (p - k).max(0.0);

    path.move_to((p, 0.0));
    path.line_to((w - p, 0.0));
    // Top-right corner
    path.curve_to((w - c, 0.0), (w, c), (w, p));
    path.line_to((w, h - p));
    // Bottom-right corner
    path.curve_to((w, h - c), (w - c, h), (w - p, h));
    path.line_to((p, h));
    // Bottom-left corner
    path.curve_to((c, h), (0.0, h - c), (0.0, h - p));
    path.line_to((0.0, p));
    // Top-left corner
    path.curve_to((0.0, c), (c, 0.0), (p, 0.0));
    path.close_path();
    path
}

/// Build an ellipse, pie arc, or ring/donut path using exact cubic Bézier arcs.
pub fn ellipse_arc_path(
    width: f32,
    height: f32,
    start_angle_deg: f32,
    sweep_angle_deg: f32,
    inner_ratio: f32,
) -> BezPath {
    let rx = f64::from(width.max(0.0)) * 0.5;
    let ry = f64::from(height.max(0.0)) * 0.5;
    let cx = rx;
    let cy = ry;
    let sweep = f64::from(sweep_angle_deg.clamp(-360.0, 360.0));
    let inner = f64::from(inner_ratio.clamp(0.0, 0.99));
    let mut path = BezPath::new();
    if rx <= f64::EPSILON || ry <= f64::EPSILON || sweep.abs() <= f64::EPSILON {
        return path;
    }

    let start = f64::from(start_angle_deg).to_radians();
    let total = sweep.to_radians();
    let is_full = sweep.abs() >= 359.99;

    append_elliptical_arc(&mut path, (cx, cy), (rx, ry), start, total, true);
    if is_full {
        path.close_path();
        if inner > f64::EPSILON {
            // Reverse winding on the inner contour so NonZero fill cuts the hole cleanly.
            append_elliptical_arc(
                &mut path,
                (cx, cy),
                (rx * inner, ry * inner),
                start,
                -total,
                true,
            );
            path.close_path();
        }
    } else if inner > f64::EPSILON {
        let end = start + total;
        append_elliptical_arc(
            &mut path,
            (cx, cy),
            (rx * inner, ry * inner),
            end,
            -total,
            false,
        );
        path.close_path();
    } else {
        path.line_to((cx, cy));
        path.close_path();
    }
    path
}

fn append_elliptical_arc(
    path: &mut BezPath,
    center: (f64, f64),
    radii: (f64, f64),
    start_rad: f64,
    sweep_rad: f64,
    move_first: bool,
) {
    let steps = (sweep_rad.abs() / std::f64::consts::FRAC_PI_2)
        .ceil()
        .max(1.0) as usize;
    let delta = sweep_rad / steps as f64;
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();
    let (cx, cy) = center;
    let (rx, ry) = radii;

    for i in 0..steps {
        let t0 = start_rad + delta * i as f64;
        let t1 = t0 + delta;
        let (sin0, cos0) = t0.sin_cos();
        let (sin1, cos1) = t1.sin_cos();
        let p0 = (cx + rx * cos0, cy + ry * sin0);
        let p1 = (cx + rx * cos1, cy + ry * sin1);
        let c1 = (p0.0 - alpha * rx * sin0, p0.1 + alpha * ry * cos0);
        let c2 = (p1.0 + alpha * rx * sin1, p1.1 - alpha * ry * cos1);
        if i == 0 {
            if move_first {
                path.move_to(p0);
            } else {
                path.line_to(p0);
            }
        }
        path.curve_to(c1, c2, p1);
    }
}

/// Build a regular `sides`-sided polygon inscribed in `(width, height)`.
pub fn polygon_path(width: f32, height: f32, sides: u32, corner_radius: f32) -> BezPath {
    let n = sides.clamp(3, 60) as usize;
    let rx = f64::from(width.max(0.0)) * 0.5;
    let ry = f64::from(height.max(0.0)) * 0.5;
    let pts: Vec<Point> = (0..n)
        .map(|i| {
            let angle =
                -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (i as f64 / n as f64);
            Point::new(rx + rx * angle.cos(), ry + ry * angle.sin())
        })
        .collect();
    rounded_polyline_closed(&pts, f64::from(corner_radius.max(0.0)))
}

/// Build a `points`-pointed star inscribed in `(width, height)`.
pub fn star_path(
    width: f32,
    height: f32,
    points: u32,
    inner_ratio: f32,
    corner_radius: f32,
) -> BezPath {
    let n = points.clamp(3, 60) as usize;
    let rx = f64::from(width.max(0.0)) * 0.5;
    let ry = f64::from(height.max(0.0)) * 0.5;
    let inner = f64::from(inner_ratio.clamp(0.05, 0.95));
    let total = n * 2;
    let pts: Vec<Point> = (0..total)
        .map(|i| {
            let angle =
                -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (i as f64 / total as f64);
            let scale = if i % 2 == 0 { 1.0 } else { inner };
            Point::new(rx + rx * scale * angle.cos(), ry + ry * scale * angle.sin())
        })
        .collect();
    rounded_polyline_closed(&pts, f64::from(corner_radius.max(0.0)))
}

fn rounded_polyline_closed(pts: &[Point], radius: f64) -> BezPath {
    let mut path = BezPath::new();
    let n = pts.len();
    if n < 3 {
        return path;
    }
    if radius <= f64::EPSILON {
        path.move_to(pts[0]);
        for &p in &pts[1..] {
            path.line_to(p);
        }
        path.close_path();
        return path;
    }
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let d_prev = curr.distance(prev);
        let d_next = curr.distance(next);
        let trim = radius.min(0.45 * d_prev).min(0.45 * d_next);
        if trim <= f64::EPSILON {
            if i == 0 {
                path.move_to(curr);
            } else {
                path.line_to(curr);
            }
            continue;
        }
        let u_prev = (prev - curr) / d_prev;
        let u_next = (next - curr) / d_next;
        let p_in = curr + u_prev * trim;
        let p_out = curr + u_next * trim;
        if i == 0 {
            path.move_to(p_in);
        } else {
            path.line_to(p_in);
        }
        path.quad_to(curr, p_out);
    }
    path.close_path();
    path
}

/// Build a line segment spanning the diagonal of `(width, height)`.
pub fn line_path(width: f32, height: f32, flip_y: bool) -> BezPath {
    let w = f64::from(width.max(0.0));
    let h = f64::from(height.max(0.0));
    let mut path = BezPath::new();
    if flip_y {
        path.move_to((0.0, h));
        path.line_to((w, 0.0));
    } else {
        path.move_to((0.0, 0.0));
        path.line_to((w, h));
    }
    path
}

/// Build a stroked line with a symmetric V-shaped arrowhead at its endpoint.
pub fn arrow_path(width: f32, height: f32, flip_y: bool, head_size: f32) -> BezPath {
    let w = f64::from(width.max(0.0));
    let h = f64::from(height.max(0.0));
    let (start, end) = if flip_y {
        (Point::new(0.0, h), Point::new(w, 0.0))
    } else {
        (Point::new(0.0, 0.0), Point::new(w, h))
    };
    let mut path = BezPath::new();
    path.move_to(start);
    path.line_to(end);

    let dir = end - start;
    let len = dir.hypot();
    if len > f64::EPSILON {
        let u = dir / len;
        let perp = kurbo::Vec2::new(-u.y, u.x);
        let hs = f64::from(head_size.max(4.0)).min(len * 0.6);
        let wing_a = end - u * hs + perp * (hs * 0.55);
        let wing_b = end - u * hs - perp * (hs * 0.55);
        path.move_to(wing_a);
        path.line_to(end);
        path.line_to(wing_b);
    }
    path
}
