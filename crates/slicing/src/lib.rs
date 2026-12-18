//! Layer analysis at printer resolution.
//!
//! A resin printer exposes each layer as pixels. Slicing the mesh into the
//! same pixels, rather than into exact polygons, analyses what the printer
//! will actually cure, and needs no polygon clipping: [`Slicer`] cuts every
//! layer at its mid height and fills it with the nonzero winding rule, so
//! shells that overlap (a model and its supports) print as their union.
//! [`components`] finds connected regions of a layer, [`distance_to`] the
//! distance from every pixel to a set of pixels.
//!
//! Meshes must be closed and consistently oriented; check them with
//! `mesh_core::analyze` first.

mod components;
mod distance;
mod mask;

pub use components::{ComponentStats, Components, Connectivity, components};
pub use distance::{distance_to, ridge};
pub use mask::{LayerMask, Run};

use mesh_core::glam::{Vec2, Vec3};
use mesh_core::{Aabb, Mesh};
use rayon::prelude::*;

/// Pixel grid of a layer, in plate coordinates (mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerGrid {
    /// Lower-left corner of pixel (0, 0).
    pub origin: Vec2,
    /// Pixel size in X and Y.
    pub pitch: Vec2,
    pub width: usize,
    pub height: usize,
}

impl LayerGrid {
    /// The smallest grid aligned to multiples of `pitch` that covers `bounds`
    /// in XY, plus `margin` pixels on each side. Aligning to the plate keeps
    /// the pixels of different objects in step, as on the printer.
    pub fn covering(bounds: Aabb, pitch: Vec2, margin: usize) -> LayerGrid {
        assert!(pitch.x > 0.0 && pitch.y > 0.0, "pixel size must be positive");
        if bounds.is_empty() {
            return LayerGrid { origin: Vec2::ZERO, pitch, width: 0, height: 0 };
        }
        let m = margin as f32;
        let lo = ((bounds.min.truncate() / pitch).floor() - Vec2::splat(m)) * pitch;
        let hi = ((bounds.max.truncate() / pitch).ceil() + Vec2::splat(m)) * pitch;
        let size = ((hi - lo) / pitch).round();
        LayerGrid { origin: lo, pitch, width: size.x as usize, height: size.y as usize }
    }

    pub fn center(&self, x: usize, y: usize) -> Vec2 {
        self.origin + (Vec2::new(x as f32, y as f32) + 0.5) * self.pitch
    }

    /// The pixel containing `p`, if it is on the grid.
    pub fn pixel(&self, p: Vec2) -> Option<(usize, usize)> {
        let g = ((p - self.origin) / self.pitch).floor();
        (g.x >= 0.0 && g.y >= 0.0 && (g.x as usize) < self.width && (g.y as usize) < self.height)
            .then_some((g.x as usize, g.y as usize))
    }

    pub fn pixel_area(&self) -> f32 {
        self.pitch.x * self.pitch.y
    }

    pub fn empty_mask(&self) -> LayerMask {
        LayerMask::new(self.width, self.height)
    }
}

/// Mid heights of the printer layers from z = 0 that overlap `z_min..z_max`.
/// Layer k spans `k·thickness..(k+1)·thickness`.
pub fn layer_centers(z_min: f32, z_max: f32, thickness: f32) -> Vec<f32> {
    assert!(thickness > 0.0, "layer thickness must be positive");
    let first = (z_min.max(0.0) / thickness).floor() as usize;
    let last = (z_max / thickness).ceil() as usize;
    (first..last).map(|k| (k as f32 + 0.5) * thickness).collect()
}

/// Cuts a mesh into pixel layers. Building one indexes which triangles cross
/// which layer; layers can then be sliced in any order or in parallel.
pub struct Slicer {
    grid: LayerGrid,
    heights: Vec<f32>,
    tris: Vec<[Vec3; 3]>,
    /// Triangles crossing layer k: `crossing[offsets[k]..offsets[k + 1]]`.
    offsets: Vec<usize>,
    crossing: Vec<u32>,
}

impl Slicer {
    /// `heights` must be ascending, e.g. from [`layer_centers`].
    pub fn new(mesh: &Mesh, grid: LayerGrid, heights: Vec<f32>) -> Slicer {
        assert!(heights.is_sorted(), "layer heights must be ascending");
        let tris: Vec<[Vec3; 3]> = mesh.iter_triangles().collect();
        // A triangle crosses height z when some corner is above z and some is
        // not, that is z_min <= z < z_max.
        let span = |t: &[Vec3; 3]| {
            let lo = t[0].z.min(t[1].z).min(t[2].z);
            let hi = t[0].z.max(t[1].z).max(t[2].z);
            (heights.partition_point(|&z| z < lo), heights.partition_point(|&z| z < hi))
        };
        let mut counts = vec![0usize; heights.len() + 1];
        for t in &tris {
            let (a, b) = span(t);
            for c in &mut counts[a..b] {
                *c += 1;
            }
        }
        let mut offsets = Vec::with_capacity(heights.len() + 1);
        let mut total = 0;
        for &c in &counts[..heights.len()] {
            offsets.push(total);
            total += c;
        }
        offsets.push(total);
        let mut fill = offsets.clone();
        let mut crossing = vec![0u32; total];
        for (i, t) in tris.iter().enumerate() {
            let (a, b) = span(t);
            for k in a..b {
                crossing[fill[k]] = i as u32;
                fill[k] += 1;
            }
        }
        Slicer { grid, heights, tris, offsets, crossing }
    }

    pub fn grid(&self) -> &LayerGrid {
        &self.grid
    }

    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    pub fn len(&self) -> usize {
        self.heights.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    /// The pixels of layer `k` inside the mesh.
    pub fn slice(&self, k: usize) -> LayerMask {
        let mut scratch = Scratch::default();
        self.slice_with(k, &mut scratch)
    }

    /// Slices every layer in parallel and keeps only what `f` makes of each,
    /// so memory does not grow with the number of layers.
    pub fn map_layers<T: Send>(&self, f: impl Fn(usize, LayerMask) -> T + Sync) -> Vec<T> {
        (0..self.len()).into_par_iter().map_init(Scratch::default, |s, k| f(k, self.slice_with(k, s))).collect()
    }

    fn slice_with(&self, k: usize, s: &mut Scratch) -> LayerMask {
        let g = &self.grid;
        let z = self.heights[k];
        let mut mask = g.empty_mask();
        s.segments.clear();
        for &i in &self.crossing[self.offsets[k]..self.offsets[k + 1]] {
            if let Some(seg) = cut(&self.tris[i as usize], z) {
                s.segments.push(seg);
            }
        }
        // Row y samples the pixel centres at origin.y + (y + 0.5)·pitch.y.
        let row_of = |v: f32| ((v - g.origin.y) / g.pitch.y - 0.5).ceil().clamp(0.0, g.height as f32) as usize;
        s.counts.clear();
        s.counts.resize(g.height + 1, 0);
        for &(p, q) in &s.segments {
            let (a, b) = (row_of(p.y.min(q.y)), row_of(p.y.max(q.y)));
            for c in &mut s.counts[a..b] {
                *c += 1;
            }
        }
        let mut start = 0;
        for c in s.counts.iter_mut() {
            let n = *c;
            *c = start;
            start += n;
        }
        s.crossings.clear();
        s.crossings.resize(start, (0.0, 0));
        s.fill.clear();
        s.fill.extend_from_slice(&s.counts);
        for &(p, q) in &s.segments {
            let up = q.y > p.y;
            let (lo, hi) = if up { (p, q) } else { (q, p) };
            for y in row_of(lo.y)..row_of(hi.y) {
                let cy = g.origin.y + (y as f32 + 0.5) * g.pitch.y;
                let x = lo.x + (cy - lo.y) * (hi.x - lo.x) / (hi.y - lo.y);
                s.crossings[s.fill[y]] = (x, if up { 1 } else { -1 });
                s.fill[y] += 1;
            }
        }
        let col_of = |v: f32| ((v - g.origin.x) / g.pitch.x - 0.5).ceil().clamp(0.0, g.width as f32) as usize;
        for y in 0..g.height {
            let row = &mut s.crossings[s.counts[y]..s.counts[y + 1]];
            row.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            // Nonzero winding: inside wherever the crossings so far do not cancel out.
            let (mut winding, mut from) = (0, 0);
            for &(x, dir) in row.iter() {
                let before = winding;
                winding += dir;
                if before == 0 {
                    from = col_of(x);
                } else if winding == 0 {
                    mask.set_range(y, from, col_of(x));
                }
            }
        }
        mask
    }
}

/// Reused buffers of one slicing thread.
#[derive(Default)]
struct Scratch {
    segments: Vec<(Vec2, Vec2)>,
    counts: Vec<usize>,
    fill: Vec<usize>,
    crossings: Vec<(f32, i32)>,
}

/// Where a triangle crosses the plane at height `z`, as a segment oriented so
/// that the inside of an outward-facing mesh lies on its left (outer contours
/// run counter-clockwise seen from above).
fn cut(t: &[Vec3; 3], z: f32) -> Option<(Vec2, Vec2)> {
    let above = t.map(|v| v.z > z);
    let (mut up, mut down) = (None, None);
    for i in 0..3 {
        let (a, b) = (t[i], t[(i + 1) % 3]);
        if above[i] == above[(i + 1) % 3] {
            continue;
        }
        let s = (z - a.z) / (b.z - a.z);
        let p = (a + (b - a) * s).truncate();
        if above[i] { down = Some(p) } else { up = Some(p) }
    }
    // Going round the triangle, the boundary leaves the half-space below at
    // `up` and returns at `down`; the cut runs from `down` to `up`.
    Some((down?, up?))
}

#[cfg(test)]
mod tests;
