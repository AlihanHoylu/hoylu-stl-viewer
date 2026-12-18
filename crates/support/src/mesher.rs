//! Closed meshes for strut parts: cones and cylinders (frusta), joint
//! spheres and the raft. Each piece is its own outward-facing shell; pieces
//! overlap each other and the model, which a slicer prints as their union.

use mesh_core::Mesh;
use mesh_core::glam::{Vec2, Vec3};

/// Appends a frustum from `a` (radius `ra`) to `b` (radius `rb`) with `sides` sides.
pub fn frustum(out: &mut Mesh, a: Vec3, b: Vec3, ra: f32, rb: f32, sides: u32) {
    let axis = (b - a).normalize_or_zero();
    if axis == Vec3::ZERO {
        return;
    }
    let (u, v) = (axis.any_orthonormal_vector(), axis.cross(axis.any_orthonormal_vector()));
    let base = out.positions.len() as u32;
    out.positions.push(a);
    out.positions.push(b);
    for (center, r) in [(a, ra), (b, rb)] {
        for s in 0..sides {
            let t = std::f32::consts::TAU * s as f32 / sides as f32;
            out.positions.push(center + (u * t.cos() + v * t.sin()) * r);
        }
    }
    let ring_a = |s: u32| base + 2 + s % sides;
    let ring_b = |s: u32| base + 2 + sides + s % sides;
    for s in 0..sides {
        // Cap at `a` faces against the axis, cap at `b` along it.
        out.triangles.push([base, ring_a(s + 1), ring_a(s)]);
        out.triangles.push([base + 1, ring_b(s), ring_b(s + 1)]);
        out.triangles.push([ring_a(s), ring_a(s + 1), ring_b(s + 1)]);
        out.triangles.push([ring_a(s), ring_b(s + 1), ring_b(s)]);
    }
}

/// Appends a small sphere, to round a joint between two struts.
pub fn ball(out: &mut Mesh, center: Vec3, radius: f32, sides: u32) {
    let mesh = mesh_core::primitives::sphere(center, radius, sides, (sides / 2).max(2));
    append(out, &mesh);
}

pub fn append(out: &mut Mesh, part: &Mesh) {
    let base = out.positions.len() as u32;
    out.positions.extend(&part.positions);
    out.triangles.extend(part.triangles.iter().map(|t| t.map(|v| v + base)));
}

/// A slab from z = 0 to `thickness` under the convex hull of `outline`, its
/// top edge drawn in by `inset` (a chamfer that eases lifting the raft off).
pub fn raft(out: &mut Mesh, outline: &[Vec2], thickness: f32, inset: f32) {
    let hull = convex_hull(outline);
    if hull.len() < 3 {
        return;
    }
    let top = inset_polygon(&hull, inset);
    let n = hull.len() as u32;
    let base = out.positions.len() as u32;
    let bottom_center = hull.iter().copied().sum::<Vec2>() / hull.len() as f32;
    let top_center = top.iter().copied().sum::<Vec2>() / top.len() as f32;
    out.positions.push(bottom_center.extend(0.0));
    out.positions.push(top_center.extend(thickness));
    out.positions.extend(hull.iter().map(|p| p.extend(0.0)));
    out.positions.extend(top.iter().map(|p| p.extend(thickness)));
    let b = |i: u32| base + 2 + i % n;
    let t = |i: u32| base + 2 + n + i % n;
    for i in 0..n {
        out.triangles.push([base, b(i + 1), b(i)]);
        out.triangles.push([base + 1, t(i), t(i + 1)]);
        out.triangles.push([b(i), b(i + 1), t(i + 1)]);
        out.triangles.push([b(i), t(i + 1), t(i)]);
    }
}

/// Counter-clockwise convex hull (Andrew's monotone chain).
pub fn convex_hull(points: &[Vec2]) -> Vec<Vec2> {
    let mut pts: Vec<Vec2> = points.to_vec();
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    pts.dedup_by(|a, b| a.distance_squared(*b) < 1e-12);
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    let mut hull: Vec<Vec2> = Vec::with_capacity(pts.len() * 2);
    for pass in 0..2 {
        let start = hull.len();
        let iter: Box<dyn Iterator<Item = &Vec2>> =
            if pass == 0 { Box::new(pts.iter()) } else { Box::new(pts.iter().rev()) };
        for &p in iter {
            while hull.len() >= start + 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

/// Moves each corner of a convex counter-clockwise polygon inwards so that
/// every edge shifts by `d`, keeping the corner count.
fn inset_polygon(poly: &[Vec2], d: f32) -> Vec<Vec2> {
    let n = poly.len();
    // Never more than a third of the polygon's smallest half-width.
    let center = poly.iter().copied().sum::<Vec2>() / n as f32;
    let room = (0..n)
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            let normal = (b - a).perp().normalize_or_zero();
            (center - a).dot(normal)
        })
        .fold(f32::INFINITY, f32::min);
    let d = d.min(room / 3.0).max(0.0);
    (0..n)
        .map(|i| {
            let (prev, p, next) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
            let n1 = (p - prev).perp().normalize_or_zero();
            let n2 = (next - p).perp().normalize_or_zero();
            let bisector = (n1 + n2).normalize_or_zero();
            let cos = bisector.dot(n1).max(0.2);
            p + bisector * (d / cos)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mesh_core::analyze;

    #[test]
    fn pieces_are_closed_outward_shells() {
        let mut m = Mesh::default();
        frustum(&mut m, Vec3::ZERO, Vec3::new(1.0, 2.0, 5.0), 0.5, 0.2, 12);
        ball(&mut m, Vec3::splat(3.0), 0.4, 12);
        let outline: Vec<Vec2> = (0..40).map(|i| Vec2::from_angle(i as f32 * 0.7) * (2.0 + (i % 3) as f32)).collect();
        raft(&mut m, &outline, 1.0, 0.5);
        let r = analyze(&m);
        assert!(r.is_print_ready());
        assert_eq!(r.shells.len(), 3);
        assert!(r.shells.iter().all(|s| s.signed_volume > 0.0));
        // Frustum volume: πh/3 (R² + Rr + r²).
        let h = Vec3::new(1.0, 2.0, 5.0).length() as f64;
        let want = std::f64::consts::PI * h / 3.0 * (0.25 + 0.1 + 0.04);
        assert!((r.shells[0].signed_volume - want).abs() / want < 0.05);
    }

    #[test]
    fn hull_and_inset() {
        let pts = [Vec2::ZERO, Vec2::X * 4.0, Vec2::new(4.0, 4.0), Vec2::Y * 4.0, Vec2::splat(2.0)];
        let hull = convex_hull(&pts);
        assert_eq!(hull.len(), 4);
        let inner = inset_polygon(&hull, 0.5);
        for p in inner {
            assert!(
                (p.x - 0.5).abs().min((p.x - 3.5).abs()) < 1e-5 && (p.y - 0.5).abs().min((p.y - 3.5).abs()) < 1e-5,
                "{p}"
            );
        }
    }
}
