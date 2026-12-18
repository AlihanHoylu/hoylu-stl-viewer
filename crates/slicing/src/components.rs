//! Connected regions of a layer, found on runs of pixels rather than single
//! pixels: a run joins the runs of the row below that it touches.

use crate::mask::{LayerMask, Run};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connectivity {
    /// Pixels touch through an edge only. Resin cures through shared edges,
    /// so this is the safe default (UVtools does the same).
    Four,
    /// Diagonal neighbours touch as well.
    Eight,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComponentStats {
    /// Pixels.
    pub area: usize,
    /// Pixel bounds, inclusive.
    pub min: (u32, u32),
    pub max: (u32, u32),
    /// Mean pixel position (pixel units; add 0.5 for the centre of the pixel).
    pub centroid: (f64, f64),
}

/// Connected regions of one layer, numbered in order of their first pixel
/// (row by row, left to right), so the numbering is deterministic.
#[derive(Clone, Debug, Default)]
pub struct Components {
    pub runs: Vec<Run>,
    /// Component of each run.
    pub labels: Vec<u32>,
    pub stats: Vec<ComponentStats>,
}

impl Components {
    pub fn len(&self) -> usize {
        self.stats.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stats.is_empty()
    }

    /// Pixels of each component that are also set in `other`, e.g. the layer below.
    pub fn overlap(&self, other: &LayerMask) -> Vec<usize> {
        let mut counts = vec![0; self.len()];
        for (run, &label) in self.runs.iter().zip(&self.labels) {
            counts[label as usize] += other.count_range(run.row as usize, run.start as usize, run.end as usize);
        }
        counts
    }

    /// Runs of one component.
    pub fn runs_of(&self, label: u32) -> impl Iterator<Item = &Run> {
        self.runs.iter().zip(&self.labels).filter(move |(_, l)| **l == label).map(|(r, _)| r)
    }

    /// The pixels of one component as a mask of `width` × `height`.
    pub fn mask_of(&self, label: u32, width: usize, height: usize) -> LayerMask {
        let mut mask = LayerMask::new(width, height);
        for run in self.runs_of(label) {
            mask.set_range(run.row as usize, run.start as usize, run.end as usize);
        }
        mask
    }
}

pub fn components(mask: &LayerMask, connectivity: Connectivity) -> Components {
    let mut runs = Vec::new();
    // Index of the first run of every row, plus one past the end.
    let mut row_start = Vec::with_capacity(mask.height() + 1);
    for y in 0..mask.height() {
        row_start.push(runs.len());
        mask.row_runs(y, &mut runs);
    }
    row_start.push(runs.len());

    // Runs in neighbouring rows touch when their pixel ranges overlap; with
    // diagonal contact a gap of zero pixels between their ends is enough.
    let reach = u32::from(connectivity == Connectivity::Eight);
    let mut parent: Vec<u32> = (0..runs.len() as u32).collect();
    for y in 1..mask.height() {
        let (above, below) = (row_start[y]..row_start[y + 1], row_start[y - 1]..row_start[y]);
        let mut j = below.start;
        for i in above {
            let r = runs[i];
            // Runs are sorted, so skip those of the row below that end too early.
            while j < below.end && runs[j].end + reach <= r.start {
                j += 1;
            }
            let mut k = j;
            while k < below.end && runs[k].start < r.end + reach {
                union(&mut parent, i as u32, k as u32);
                k += 1;
            }
        }
    }

    let mut labels = vec![0u32; runs.len()];
    let mut label_of_root = vec![u32::MAX; runs.len()];
    let mut stats: Vec<ComponentStats> = Vec::new();
    let mut sums: Vec<(f64, f64)> = Vec::new();
    for (i, run) in runs.iter().enumerate() {
        let root = find(&mut parent, i as u32) as usize;
        if label_of_root[root] == u32::MAX {
            label_of_root[root] = stats.len() as u32;
            stats.push(ComponentStats { area: 0, min: (u32::MAX, u32::MAX), max: (0, 0), centroid: (0.0, 0.0) });
            sums.push((0.0, 0.0));
        }
        let label = label_of_root[root];
        labels[i] = label;
        let s = &mut stats[label as usize];
        let n = run.len();
        s.area += n;
        s.min = (s.min.0.min(run.start), s.min.1.min(run.row));
        s.max = (s.max.0.max(run.end - 1), s.max.1.max(run.row));
        // Sum of x over start..end is n·(start + end − 1)/2.
        let sum = &mut sums[label as usize];
        sum.0 += n as f64 * (run.start as f64 + run.end as f64 - 1.0) / 2.0;
        sum.1 += n as f64 * run.row as f64;
    }
    for (s, sum) in stats.iter_mut().zip(&sums) {
        s.centroid = (sum.0 / s.area as f64, sum.1 / s.area as f64);
    }
    Components { runs, labels, stats }
}

fn find(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        parent[x as usize] = parent[parent[x as usize] as usize];
        x = parent[x as usize];
    }
    x
}

fn union(parent: &mut [u32], a: u32, b: u32) {
    let (ra, rb) = (find(parent, a), find(parent, b));
    if ra != rb {
        // The older run stays the root, which keeps the labelling in first-pixel order.
        let (lo, hi) = (ra.min(rb), ra.max(rb));
        parent[hi as usize] = lo;
    }
}
