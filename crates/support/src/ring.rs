//! Recognising a ring: its axis, the hole through it, the band and the head.
//!
//! The axis is the direction in which the surface spreads least (smallest
//! principal component), which holds for bands whose width along the finger
//! is smaller than their diameter. It is accepted only if a point inside the
//! hole sees the inner surface, and never the inside of the material, in
//! nearly every direction around the axis.

use mesh_core::Mesh;
use mesh_core::glam::{DMat3, DVec3, Vec3};
use mesh_query::Bvh;
use serde::Serialize;

use crate::features::{SurfaceClass, centroid};
use crate::profile::Profile;

/// Rays around the axis from a point in the hole.
const PROBES: usize = 24;
/// Directions that may see no inner surface: open and bypass rings have a gap.
const MAX_MISSES: usize = PROBES / 4;
/// Angular sectors used to tell the head from the band.
const SECTORS: usize = 36;

#[derive(Clone, Debug, Serialize)]
pub struct RingFrame {
    /// Centre of the hole, mm.
    pub center: [f32; 3],
    /// Unit axis through the hole.
    pub axis: [f32; 3],
    pub inner_radius: f32,
    /// Typical outer radius of the band, without the head.
    pub band_radius: f32,
    /// Sectors (of `SECTORS` around the axis) where the head reaches out.
    pub head_sectors: Vec<u32>,
    /// Outer radius from which a triangle in a head sector belongs to the head.
    pub head_from: f32,
}

impl RingFrame {
    pub fn classify(&self, at: Vec3, normal: Vec3) -> SurfaceClass {
        let (c, axis) = (Vec3::from(self.center), Vec3::from(self.axis));
        let rel = at - c;
        let radial = rel - axis * rel.dot(axis);
        let rho = radial.length();
        let dir = if rho > 0.0 { radial / rho } else { Vec3::ZERO };
        if rho >= self.head_from && self.head_sectors.contains(&self.sector(rel)) {
            return SurfaceClass::RingHead;
        }
        let (along, across) = (normal.dot(axis), normal.dot(dir));
        if along.abs() >= across.abs() {
            SurfaceClass::RingSide
        } else if across < 0.0 {
            SurfaceClass::RingInner
        } else {
            SurfaceClass::RingOuter
        }
    }

    fn sector(&self, rel: Vec3) -> u32 {
        let (u, v) = basis(Vec3::from(self.axis));
        let angle = rel.dot(v).atan2(rel.dot(u)).rem_euclid(std::f32::consts::TAU);
        ((angle / std::f32::consts::TAU * SECTORS as f32) as u32).min(SECTORS as u32 - 1)
    }
}

pub(crate) fn frame(mesh: &Mesh, bvh: &Bvh, normal: &[Vec3], area: &[f32], profile: &Profile) -> Option<RingFrame> {
    let total: f64 = area.iter().map(|&a| f64::from(a)).sum();
    if total <= 0.0 {
        return None;
    }
    let mean = (0..area.len()).map(|i| centroid(mesh, i).as_dvec3() * f64::from(area[i])).sum::<DVec3>() / total;
    let mut cov = DMat3::ZERO;
    for (i, &a) in area.iter().enumerate() {
        let d = centroid(mesh, i).as_dvec3() - mean;
        cov += DMat3::from_cols(d * d.x, d * d.y, d * d.z) * f64::from(a);
    }
    let axis = smallest_eigenvector(cov / total).as_vec3().normalize();

    // Try the area centroid, then the middle of the bounds, as a point in the hole.
    let b = mesh.bounds();
    for start in [mean.as_vec3(), b.center()] {
        if let Some(frame) = probe(mesh, bvh, normal, area, axis, start, profile) {
            return Some(frame);
        }
    }
    None
}

fn probe(
    mesh: &Mesh,
    bvh: &Bvh,
    normal: &[Vec3],
    area: &[f32],
    axis: Vec3,
    start: Vec3,
    profile: &Profile,
) -> Option<RingFrame> {
    if bvh.contains(start) {
        return None;
    }
    let (u, v) = basis(axis);
    let reach = mesh.bounds().size().length();
    // Probe in three planes across the band, so a slit between overlapping
    // ends is seen past: the half width of the band along the axis.
    let half = {
        let (lo, hi) = mesh.positions.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            let t = (*p - start).dot(axis);
            (lo.min(t), hi.max(t))
        });
        (hi - lo) * 0.5
    };
    let offsets = [0.0, 0.3 * half, -0.3 * half];
    let mut center = start;
    let mut inner = 0.0;
    // Fit a circle to the inner surface, then once more from its centre.
    for _ in 0..2 {
        let mut hits = Vec::with_capacity(PROBES);
        for k in 0..PROBES {
            let a = std::f32::consts::TAU * k as f32 / PROBES as f32;
            let dir = u * a.cos() + v * a.sin();
            let Some(hit) = offsets.iter().find_map(|&o| bvh.ray(center + axis * o, dir, reach)) else { continue };
            if !hit.front {
                return None; // inside the material, not in the hole
            }
            let at = hit.point - center;
            hits.push((at.dot(u), at.dot(v)));
        }
        if hits.len() + MAX_MISSES < PROBES {
            return None;
        }
        let (cx, cy, r) = fit_circle(&hits)?;
        center += u * cx + v * cy;
        inner = r;
    }
    if bvh.contains(center) {
        return None;
    }

    // Band radius: the median of the outermost reach in each sector; sectors
    // reaching well beyond it hold the head.
    let rel = |p: Vec3| p - center;
    let radius = |p: Vec3| {
        let r = rel(p);
        (r - axis * r.dot(axis)).length()
    };
    let sector = |p: Vec3| {
        let r = rel(p);
        let angle = r.dot(v).atan2(r.dot(u)).rem_euclid(std::f32::consts::TAU);
        ((angle / std::f32::consts::TAU * SECTORS as f32) as usize).min(SECTORS - 1)
    };
    let mut reach_of = [0.0f32; SECTORS];
    for (i, n) in normal.iter().enumerate().take(area.len()) {
        let c = centroid(mesh, i);
        let r = rel(c);
        let dir = (r - axis * r.dot(axis)).normalize_or_zero();
        if n.dot(dir) > 0.0 {
            let s = sector(c);
            reach_of[s] = reach_of[s].max(radius(c));
        }
    }
    let mut filled: Vec<f32> = reach_of.iter().copied().filter(|&r| r > 0.0).collect();
    if filled.len() < SECTORS / 2 {
        return None;
    }
    filled.sort_by(f32::total_cmp);
    let band = filled[filled.len() / 2];
    if band <= inner {
        return None;
    }
    let margin = profile.surfaces.ring_head_margin_mm;
    let head_sectors = (0..SECTORS as u32).filter(|&s| reach_of[s as usize] > band + margin).collect();
    Some(RingFrame {
        center: center.to_array(),
        axis: axis.to_array(),
        inner_radius: inner,
        band_radius: band,
        head_sectors,
        head_from: band + margin * 0.5,
    })
}

/// Two unit vectors completing `axis` to a right-handed basis.
fn basis(axis: Vec3) -> (Vec3, Vec3) {
    let u = axis.any_orthonormal_vector();
    (u, axis.cross(u))
}

/// Least-squares circle through points (Kåsa fit): centre and radius.
fn fit_circle(points: &[(f32, f32)]) -> Option<(f32, f32, f32)> {
    // Solve for x² + y² = 2ax + 2by + c.
    let mut m = DMat3::ZERO;
    let mut rhs = DVec3::ZERO;
    for &(x, y) in points {
        let row = DVec3::new(2.0 * f64::from(x), 2.0 * f64::from(y), 1.0);
        m += DMat3::from_cols(row * row.x, row * row.y, row * row.z);
        rhs += row * (f64::from(x).powi(2) + f64::from(y).powi(2));
    }
    if m.determinant().abs() < 1e-12 {
        return None;
    }
    let s = m.inverse() * rhs;
    let r2 = s.z + s.x * s.x + s.y * s.y;
    (r2 > 0.0).then(|| (s.x as f32, s.y as f32, r2.sqrt() as f32))
}

/// Eigenvector of the smallest eigenvalue of a symmetric 3×3 matrix (cyclic Jacobi).
fn smallest_eigenvector(mut a: DMat3) -> DVec3 {
    let mut v = DMat3::IDENTITY;
    for _ in 0..32 {
        let off = a.x_axis.y.powi(2) + a.x_axis.z.powi(2) + a.y_axis.z.powi(2);
        if off < 1e-24 {
            break;
        }
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            let apq = a.col(q)[p];
            if apq.abs() < 1e-30 {
                continue;
            }
            let (app, aqq) = (a.col(p)[p], a.col(q)[q]);
            let theta = (aqq - app) / (2.0 * apq);
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let t = if theta == 0.0 { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            let mut rot = DMat3::IDENTITY;
            *rot.col_mut(p) = DVec3::ZERO;
            *rot.col_mut(q) = DVec3::ZERO;
            rot.col_mut(p)[p] = c;
            rot.col_mut(q)[q] = c;
            rot.col_mut(q)[p] = s;
            rot.col_mut(p)[q] = -s;
            a = rot.transpose() * a * rot;
            v *= rot;
        }
    }
    let diag = [a.x_axis.x, a.y_axis.y, a.z_axis.z];
    let k = (0..3).min_by(|&i, &j| diag[i].total_cmp(&diag[j])).unwrap();
    v.col(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jacobi_finds_the_flat_direction() {
        let m = DMat3::from_cols(DVec3::new(4.0, 1.0, 0.0), DVec3::new(1.0, 3.0, 0.0), DVec3::new(0.0, 0.0, 0.5));
        let e = smallest_eigenvector(m);
        assert!(e.z.abs() > 0.999, "{e}");
        let tilted = DMat3::from_cols(DVec3::new(2.0, 0.0, 0.0), DVec3::new(0.0, 1.5, 1.5), DVec3::new(0.0, 1.5, 1.5));
        let e = smallest_eigenvector(tilted);
        assert!((e.y + e.z).abs() < 1e-9 && e.x.abs() < 1e-9, "{e}");
    }

    #[test]
    fn circle_fit_recovers_centre_and_radius() {
        let pts: Vec<(f32, f32)> =
            (0..12).map(|k| (k as f32 * 0.5).sin_cos()).map(|(s, c)| (1.0 + 3.0 * c, -2.0 + 3.0 * s)).collect();
        let (x, y, r) = fit_circle(&pts).unwrap();
        assert!((x - 1.0).abs() < 1e-4 && (y + 2.0).abs() < 1e-4 && (r - 3.0).abs() < 1e-4);
    }
}
