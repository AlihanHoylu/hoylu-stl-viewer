//! Exact Euclidean distance transform (Felzenszwalb and Huttenlocher,
//! "Distance Transforms of Sampled Functions", 2012) on a layer, in mm, with
//! separate pixel sizes in X and Y.

use mesh_core::glam::Vec2;
use rayon::prelude::*;

use crate::mask::LayerMask;

/// For every pixel, the distance in mm from its centre to the nearest pixel
/// centre whose value is `target`: `distance_to(mask, true, …)` is the
/// distance to the set pixels, `distance_to(mask, false, …)` how deep each set
/// pixel lies inside its region. Rows first, then columns; both in parallel.
/// Infinite where there is no such pixel. Row-major, `width × height`.
pub fn distance_to(mask: &LayerMask, target: bool, pitch: Vec2) -> Vec<f32> {
    let (w, h) = (mask.width(), mask.height());
    if w == 0 || h == 0 {
        return Vec::new();
    }
    // Squared distance along each row.
    let mut rows = vec![0f64; w * h];
    rows.par_chunks_mut(w).enumerate().for_each_init(Envelope::default, |env, (y, out)| {
        let f: Vec<f64> = (0..w).map(|x| if mask.get(x, y) == target { 0.0 } else { f64::INFINITY }).collect();
        env.transform(&f, f64::from(pitch.x), out);
    });
    // Then along each column, on a transposed copy for cache-friendly access.
    let mut cols = vec![0f64; w * h];
    cols.par_chunks_mut(h).enumerate().for_each_init(Envelope::default, |env, (x, out)| {
        let f: Vec<f64> = (0..h).map(|y| rows[y * w + x]).collect();
        env.transform(&f, f64::from(pitch.y), out);
    });
    let mut out = vec![0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, d) in row.iter_mut().enumerate() {
            *d = cols[x * h + y].sqrt() as f32;
        }
    });
    out
}

/// Lower envelope of parabolas `(s − s_q)² + f(q)`, `s_q = q·step`, reused per line.
#[derive(Default)]
struct Envelope {
    /// Indices of the parabolas on the envelope.
    v: Vec<usize>,
    /// Where each one starts being the lowest.
    z: Vec<f64>,
}

impl Envelope {
    fn transform(&mut self, f: &[f64], step: f64, out: &mut [f64]) {
        self.v.clear();
        self.z.clear();
        let s = |q: usize| q as f64 * step;
        // Parabolas of infinite height never take part.
        for q in (0..f.len()).filter(|&q| f[q].is_finite()) {
            loop {
                let Some(&p) = self.v.last() else {
                    self.v.push(q);
                    self.z.push(f64::NEG_INFINITY);
                    break;
                };
                // Where parabola q meets parabola p.
                let x = ((f[q] + s(q) * s(q)) - (f[p] + s(p) * s(p))) / (2.0 * (s(q) - s(p)));
                if x <= *self.z.last().unwrap() {
                    self.v.pop();
                    self.z.pop();
                } else {
                    self.v.push(q);
                    self.z.push(x);
                    break;
                }
            }
        }
        if self.v.is_empty() {
            out.fill(f64::INFINITY);
            return;
        }
        let mut k = 0;
        for (i, o) in out.iter_mut().enumerate() {
            let x = s(i);
            while k + 1 < self.v.len() && self.z[k + 1] < x {
                k += 1;
            }
            let d = x - s(self.v[k]);
            *o = d * d + f[self.v[k]];
        }
    }
}

/// An approximation of the medial axis of the set pixels: those whose depth
/// (`inside = distance_to(mask, false, …)`) is a local maximum across at
/// least one of the four line directions, strictly against one neighbour.
/// Pixels shallower than `min_depth` mm are left out.
pub fn ridge(mask: &LayerMask, inside: &[f32], min_depth: f32) -> LayerMask {
    let (w, h) = (mask.width(), mask.height());
    assert_eq!(inside.len(), w * h, "depth map does not match the mask");
    let depth = |x: isize, y: isize| {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize { 0.0 } else { inside[y as usize * w + x as usize] }
    };
    let mut out = LayerMask::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let d = inside[y * w + x];
            if !mask.get(x, y) || d < min_depth {
                continue;
            }
            let (xi, yi) = (x as isize, y as isize);
            let on_ridge = [(1, 0), (0, 1), (1, 1), (1, -1)].iter().any(|&(dx, dy)| {
                let (a, b) = (depth(xi - dx, yi - dy), depth(xi + dx, yi + dy));
                d >= a && d >= b && (d > a || d > b)
            });
            if on_ridge {
                out.set(x, y, true);
            }
        }
    }
    out
}
