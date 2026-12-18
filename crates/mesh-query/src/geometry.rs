//! Exact primitive tests used by the hierarchy queries.

use mesh_core::glam::Vec3;

/// Barycentric slack, so that a ray through a shared edge hits one of its triangles.
const EDGE_SLACK: f32 = 1e-6;

/// Möller–Trumbore, both sides: distance along `dir` and whether the ray
/// arrived against the triangle's normal. Hits at or behind the origin are ignored.
pub(crate) fn ray_triangle(origin: Vec3, dir: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<(f32, bool)> {
    let (e1, e2) = (*b - *a, *c - *a);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-20 {
        return None;
    }
    let inv = 1.0 / det;
    let s = origin - *a;
    let u = s.dot(p) * inv;
    if !(-EDGE_SLACK..=1.0 + EDGE_SLACK).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < -EDGE_SLACK || u + v > 1.0 + EDGE_SLACK {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t > 0.0).then_some((t, det > 0.0))
}

/// Like [`ray_triangle`] without edge slack, for counting crossings: a ray
/// through a shared edge then counts at most one side more often than not.
pub(crate) fn ray_triangle_strict(origin: Vec3, dir: Vec3, [a, b, c]: &[Vec3; 3]) -> bool {
    let (e1, e2) = (*b - *a, *c - *a);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-20 {
        return false;
    }
    let inv = 1.0 / det;
    let s = origin - *a;
    let u = s.dot(p) * inv;
    if !(0.0..1.0).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    v >= 0.0 && u + v < 1.0 && e2.dot(q) * inv > 0.0
}

/// The point of triangle `abc` closest to `p` (Ericson, Real-Time Collision Detection, 5.1.5).
pub fn closest_on_triangle(p: Vec3, [a, b, c]: &[Vec3; 3]) -> Vec3 {
    let (a, b, c) = (*a, *b, *c);
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// Closest points between segments `p1`–`q1` and `p2`–`q2` (Ericson, 5.1.9).
pub fn closest_on_segments(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (Vec3, Vec3) {
    const EPS: f32 = 1e-12;
    let (d1, d2, r) = (q1 - p1, q2 - p2, p1 - p2);
    let (a, e, f) = (d1.length_squared(), d2.length_squared(), d2.dot(r));
    let (s, t);
    if a <= EPS && e <= EPS {
        return (p1, p2);
    }
    if a <= EPS {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = d1.dot(r);
        if e <= EPS {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let s0 = if denom > EPS { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            let t0 = (b * s0 + f) / e;
            if t0 < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t0 > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            } else {
                t = t0;
                s = s0;
            }
        }
    }
    (p1 + d1 * s, p2 + d2 * t)
}

/// Squared distance between segment `p`–`q` and a triangle, with the closest
/// points on each. Zero where the segment pierces the triangle.
pub(crate) fn segment_triangle(p: Vec3, q: Vec3, tri: &[Vec3; 3]) -> (f32, Vec3, Vec3) {
    let d = q - p;
    let len = d.length();
    if len > 0.0
        && let Some((t, _)) = ray_triangle(p, d / len, tri)
        && t <= len
    {
        let x = p + d * (t / len);
        return (0.0, x, x);
    }
    // Otherwise the closest pair involves a segment end or a triangle edge.
    let mut best = (f32::INFINITY, p, p);
    let mut consider = |on_seg: Vec3, on_tri: Vec3| {
        let d2 = on_seg.distance_squared(on_tri);
        if d2 < best.0 {
            best = (d2, on_seg, on_tri);
        }
    };
    consider(p, closest_on_triangle(p, tri));
    consider(q, closest_on_triangle(q, tri));
    for i in 0..3 {
        let (s, e) = closest_on_segments(p, q, tri[i], tri[(i + 1) % 3]);
        consider(s, e);
    }
    best
}
