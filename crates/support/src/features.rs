//! Per-triangle and per-vertex properties of the model: where it points
//! down, how thick it is, which vertices are local minima, and on a ring,
//! which side of the band each triangle is on.

use mesh_core::Mesh;
use mesh_core::glam::Vec3;
use mesh_query::Bvh;
use rayon::prelude::*;
use serde::Serialize;
use spatial::GridHash;

use crate::profile::Profile;
use crate::ring::{self, RingFrame};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceClass {
    /// Inside of a ring's band, facing the finger.
    RingInner,
    /// Outside of the band.
    RingOuter,
    /// Edges of the band, facing along the ring's axis.
    RingSide,
    /// The head (setting) that reaches beyond the band.
    RingHead,
    /// Not a ring, or the ring could not be recognised.
    Generic,
}

#[derive(Clone, Debug, Serialize)]
pub struct Features {
    /// Lowest points that nothing nearby undercuts, mm.
    pub local_minima: Vec<[f32; 3]>,
    /// Area facing down more steeply than the critical angle, mm².
    pub overhang_area_mm2: f32,
    /// Area of walls thinner than `surfaces.thin.below_mm`, mm².
    pub thin_area_mm2: f32,
    pub ring: Option<RingFrame>,
    /// Area of each surface class, mm².
    pub class_area_mm2: Vec<(SurfaceClass, f32)>,
    /// Per triangle; not written to reports.
    #[serde(skip)]
    pub class: Vec<SurfaceClass>,
    /// Wall thickness behind each triangle, mm (infinite if the ray found no wall).
    #[serde(skip)]
    pub thickness: Vec<f32>,
    /// Unit outward normal of each triangle (zero for degenerate ones).
    #[serde(skip)]
    pub normal: Vec<Vec3>,
    #[serde(skip)]
    pub area: Vec<f32>,
}

pub(crate) fn analyze_features(mesh: &Mesh, bvh: &Bvh, profile: &Profile) -> Features {
    let n = mesh.triangles.len();
    let (normal, area): (Vec<Vec3>, Vec<f32>) = (0..n)
        .map(|i| {
            let [a, b, c] = mesh.triangle(i);
            let cross = (b - a).cross(c - a);
            (cross.normalize_or_zero(), cross.length() * 0.5)
        })
        .unzip();

    // Facing down more steeply than the critical angle from vertical.
    let limit = profile.analysis.critical_angle_deg.to_radians().sin();
    let overhang_area_mm2 = (0..n).filter(|&i| -normal[i].z > limit).map(|i| area[i]).sum();

    // Thickness: from the middle of each triangle straight inwards to where
    // the material ends. Shells that overlap (beads sunk into a band) count
    // as one solid, as they print.
    let thickness: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let [a, b, c] = mesh.triangle(i);
            if normal[i] == Vec3::ZERO {
                return f32::INFINITY;
            }
            let start = (a + b + c) / 3.0 - normal[i] * 1e-4;
            bvh.exit_distance(start, -normal[i], f32::INFINITY).map_or(f32::INFINITY, |t| t + 1e-4)
        })
        .collect();
    let thin = profile.surfaces.thin.below_mm;
    let thin_area_mm2 = (0..n).filter(|&i| thickness[i] < thin).map(|i| area[i]).sum();

    let ring = ring::frame(mesh, bvh, &normal, &area, profile);
    let class: Vec<SurfaceClass> = match &ring {
        Some(r) => (0..n).map(|i| r.classify(centroid(mesh, i), normal[i])).collect(),
        None => vec![SurfaceClass::Generic; n],
    };
    let mut class_area_mm2: Vec<(SurfaceClass, f32)> = Vec::new();
    for (c, a) in class.iter().zip(&area) {
        match class_area_mm2.iter_mut().find(|(k, _)| k == c) {
            Some(entry) => entry.1 += a,
            None => class_area_mm2.push((*c, *a)),
        }
    }

    Features {
        local_minima: local_minima(mesh, profile.analysis.local_minimum_radius_mm),
        overhang_area_mm2,
        thin_area_mm2,
        ring,
        class_area_mm2,
        class,
        thickness,
        normal,
        area,
    }
}

pub(crate) fn centroid(mesh: &Mesh, i: usize) -> Vec3 {
    let [a, b, c] = mesh.triangle(i);
    (a + b + c) / 3.0
}

/// Vertices lower than all their neighbours, ordered by (z, index) so a flat
/// bottom yields one, with no lower vertex within `radius`.
fn local_minima(mesh: &Mesh, radius: f32) -> Vec<[f32; 3]> {
    let pos = &mesh.positions;
    let below = |a: usize, b: usize| (pos[a].z, a) < (pos[b].z, b);
    let mut lowest = vec![true; pos.len()];
    let mut used = vec![false; pos.len()];
    for t in &mesh.triangles {
        for k in 0..3 {
            let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
            used[a] = true;
            if below(a, b) {
                lowest[b] = false;
            } else {
                lowest[a] = false;
            }
        }
    }
    let minima: Vec<usize> = (0..pos.len()).filter(|&v| used[v] && lowest[v]).collect();
    // Drop minima that another, lower vertex undercuts nearby.
    let grid = GridHash::new(pos, radius);
    minima
        .into_iter()
        .filter(|&v| !grid.near(pos[v], radius).any(|u| u != v && below(u, v)))
        .map(|v| pos[v].to_array())
        .collect()
}

/// A tiny spatial hash over points, enough for neighbourhood queries here.
mod spatial {
    use std::collections::HashMap;

    use mesh_core::glam::Vec3;

    pub(crate) struct GridHash<'a> {
        points: &'a [Vec3],
        cell: f32,
        cells: HashMap<(i32, i32, i32), Vec<u32>>,
    }

    impl<'a> GridHash<'a> {
        pub(crate) fn new(points: &'a [Vec3], cell: f32) -> Self {
            let cell = cell.max(1e-3);
            let mut cells: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
            for (i, p) in points.iter().enumerate() {
                cells.entry(key(*p, cell)).or_default().push(i as u32);
            }
            GridHash { points, cell, cells }
        }

        /// Points within `radius` of `p`.
        pub(crate) fn near(&self, p: Vec3, radius: f32) -> impl Iterator<Item = usize> + '_ {
            let reach = (radius / self.cell).ceil() as i32;
            let (cx, cy, cz) = key(p, self.cell);
            let r2 = radius * radius;
            (-reach..=reach)
                .flat_map(move |dx| (-reach..=reach).flat_map(move |dy| (-reach..=reach).map(move |dz| (dx, dy, dz))))
                .filter_map(move |(dx, dy, dz)| self.cells.get(&(cx + dx, cy + dy, cz + dz)))
                .flatten()
                .map(|&i| i as usize)
                .filter(move |&i| self.points[i].distance_squared(p) <= r2)
        }
    }

    fn key(p: Vec3, cell: f32) -> (i32, i32, i32) {
        ((p.x / cell).floor() as i32, (p.y / cell).floor() as i32, (p.z / cell).floor() as i32)
    }
}
