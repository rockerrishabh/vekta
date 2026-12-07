use kurbo::{Affine, Point, Rect, Vec2};

const ZERO_EPS: f64 = 1e-12;

/// Normalizes an angle in degrees to `(-180.0, 180.0]`, snapping tiny values near `0` cleanly.
#[must_use]
pub fn normalize_angle_deg(deg: f64) -> f64 {
    let mut wrapped = ((deg % 360.0) + 360.0) % 360.0;
    if wrapped > 180.0 {
        wrapped -= 360.0;
    }
    if wrapped.abs() < ZERO_EPS || (wrapped - 180.0).abs() < ZERO_EPS {
        if (wrapped - 180.0).abs() < ZERO_EPS {
            180.0
        } else {
            0.0
        }
    } else if (wrapped + 180.0).abs() < ZERO_EPS {
        180.0
    } else {
        wrapped
    }
}

/// Computes parent-local affine transform using the center-pivot convention:
/// `local = T(x, y) * T(c) * R(theta) * T(-c)` where `c = (width / 2, height / 2)`.
///
/// Screen coordinates use `+X` right, `+Y` down, and positive `rotation_deg` clockwise.
#[must_use]
pub fn local_affine(x: f64, y: f64, width: f64, height: f64, rotation_deg: f64) -> Affine {
    let cx = width * 0.5;
    let cy = height * 0.5;
    if rotation_deg.abs() < ZERO_EPS {
        return Affine::translate((x, y));
    }
    Affine::translate((x + cx, y + cy))
        * Affine::rotate(rotation_deg.to_radians())
        * Affine::translate((-cx, -cy))
}

/// Converts a page-space movement delta `(world_dx, world_dy)` into parent-local delta using ONLY
/// the 2x2 linear inverse of `parent_world`, ignoring parent translation `(tx, ty)`.
#[must_use]
pub fn world_delta_to_local(parent_world: Affine, world_dx: f64, world_dy: f64) -> Option<Vec2> {
    let [a, b, c, d, _, _] = parent_world.as_coeffs();
    let det = a * d - b * c;
    if !det.is_finite() || det.abs() < ZERO_EPS {
        return None;
    }
    Some(Vec2::new(
        (d * world_dx - c * world_dy) / det,
        (-b * world_dx + a * world_dy) / det,
    ))
}

/// Recovers `(x, y, rotation_deg)` in parent-local coordinates from a target local affine `local`
/// for a box of dimensions `(width, height)` under the center-pivot convention.
#[must_use]
pub fn recover_local_pose(local: Affine, width: f64, height: f64) -> (f64, f64, f64) {
    let [a, b, _, _, _, _] = local.as_coeffs();
    let rotation_deg = normalize_angle_deg(b.atan2(a).to_degrees());
    let cx = width * 0.5;
    let cy = height * 0.5;
    let mapped_center = local * Point::new(cx, cy);
    (mapped_center.x - cx, mapped_center.y - cy, rotation_deg)
}

/// Parent-local bounding box pose with center-pivot rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodePose {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotation_deg: f64,
}

/// Solves new `(x, y)` after resizing `pose` to `(new_w, new_h)` around center pivot so the
/// handle at normalized local fraction `anchor_frac` stays fixed in parent/world coordinates.
#[must_use]
pub fn resize_with_fixed_anchor(
    pose: NodePose,
    anchor_frac: (f64, f64),
    new_size: (f64, f64),
) -> (f64, f64) {
    let old_local = local_affine(pose.x, pose.y, pose.width, pose.height, pose.rotation_deg);
    let anchor_in_parent =
        old_local * Point::new(anchor_frac.0 * pose.width, anchor_frac.1 * pose.height);

    let (new_w, new_h) = new_size;
    let new_cx = new_w * 0.5;
    let new_cy = new_h * 0.5;
    let anchor_rel_new_center = Vec2::new(
        anchor_frac.0 * new_w - new_cx,
        anchor_frac.1 * new_h - new_cy,
    );
    let rotated_rel = Affine::rotate(pose.rotation_deg.to_radians())
        * Point::new(anchor_rel_new_center.x, anchor_rel_new_center.y);

    (
        anchor_in_parent.x - new_cx - rotated_rel.x,
        anchor_in_parent.y - new_cy - rotated_rel.y,
    )
}

/// Transforms the four local box corners `[(0,0), (w,0), (w,h), (0,h)]` by `transform`.
#[must_use]
pub fn corners_of_box(transform: Affine, width: f64, height: f64) -> [Point; 4] {
    [
        transform * Point::new(0.0, 0.0),
        transform * Point::new(width, 0.0),
        transform * Point::new(width, height),
        transform * Point::new(0.0, height),
    ]
}

/// Axis-aligned bounding box enclosing a `(width, height)` box transformed by `transform`.
#[must_use]
pub fn transformed_aabb(transform: Affine, width: f64, height: f64) -> Rect {
    let corners = corners_of_box(transform, width, height);
    let mut min_x = corners[0].x;
    let mut max_x = corners[0].x;
    let mut min_y = corners[0].y;
    let mut max_y = corners[0].y;
    for p in &corners[1..] {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    Rect::new(min_x, min_y, max_x, max_y)
}

/// Returns `true` when `deg` is a right-angle multiple (`0`, `±90`, `180`), so axis scaling causes no shear.
#[must_use]
pub fn is_orthogonal_angle_deg(deg: f64) -> bool {
    let rem = deg.rem_euclid(90.0);
    rem < 1e-6 || (90.0 - rem).abs() < 1e-6
}

/// Exact 2D Separating Axis Theorem intersection test between an axis-aligned rectangle `aabb`
/// and a `(width, height)` box transformed by `transform`.
#[must_use]
pub fn box_intersects_aabb(transform: Affine, width: f64, height: f64, aabb: Rect) -> bool {
    let a = aabb.abs();
    let obb = corners_of_box(transform, width, height);
    let rect_corners = [
        Point::new(a.x0, a.y0),
        Point::new(a.x1, a.y0),
        Point::new(a.x1, a.y1),
        Point::new(a.x0, a.y1),
    ];

    let axes = [
        Vec2::new(1.0, 0.0),
        Vec2::new(0.0, 1.0),
        obb[1] - obb[0],
        obb[3] - obb[0],
    ];

    for axis in axes {
        let len_sq = axis.hypot2();
        if len_sq < ZERO_EPS {
            continue;
        }
        let project_range = |pts: &[Point; 4]| -> (f64, f64) {
            let mut min_p = f64::INFINITY;
            let mut max_p = f64::NEG_INFINITY;
            for p in pts {
                let d = p.x * axis.x + p.y * axis.y;
                min_p = min_p.min(d);
                max_p = max_p.max(d);
            }
            (min_p, max_p)
        };
        let (min_o, max_o) = project_range(&obb);
        let (min_r, max_r) = project_range(&rect_corners);
        if max_o < min_r - 1e-9 || max_r < min_o - 1e-9 {
            return false;
        }
    }
    true
}
