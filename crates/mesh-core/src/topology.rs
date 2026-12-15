//! Edge incidence and union-find, shared by analysis and repair.

use rayon::prelude::*;

/// One triangle's use of an edge.
#[derive(Clone, Copy, Debug)]
pub struct EdgeUse {
    /// Undirected edge: lower vertex in the high half, higher vertex in the low half.
    key: u64,
    /// Face index shifted left by one; the low bit is set when the face runs high → low.
    packed: u32,
}

impl EdgeUse {
    /// The edge's vertices, lower index first.
    pub fn vertices(&self) -> [u32; 2] {
        [(self.key >> 32) as u32, self.key as u32]
    }

    pub fn face(&self) -> u32 {
        self.packed >> 1
    }

    /// True when the face traverses the edge from the higher to the lower vertex.
    pub fn reversed(&self) -> bool {
        self.packed & 1 == 1
    }

    /// The edge in the direction its face traverses it.
    pub fn directed(&self) -> [u32; 2] {
        let [lo, hi] = self.vertices();
        if self.reversed() { [hi, lo] } else { [lo, hi] }
    }

    pub fn same_edge(&self, other: &EdgeUse) -> bool {
        self.key == other.key
    }
}

/// Every edge of every triangle, sorted so that uses of the same undirected
/// edge are adjacent. Edges between a repeated corner are skipped.
pub fn edge_uses(triangles: &[[u32; 3]]) -> Vec<EdgeUse> {
    let mut uses: Vec<EdgeUse> = triangles
        .par_iter()
        .enumerate()
        .flat_map_iter(|(f, t)| {
            (0..3).filter_map(move |k| {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                (a != b).then(|| {
                    let (lo, hi, rev) = if a < b { (a, b, 0) } else { (b, a, 1) };
                    EdgeUse { key: (lo as u64) << 32 | hi as u64, packed: (f as u32) << 1 | rev }
                })
            })
        })
        .collect();
    uses.par_sort_unstable_by_key(|e| e.key);
    uses
}

/// Groups the uses of each undirected edge.
pub fn edges(uses: &[EdgeUse]) -> impl Iterator<Item = &[EdgeUse]> {
    uses.chunk_by(|a, b| a.same_edge(b))
}

pub struct UnionFind {
    parent: Vec<u32>,
}

impl UnionFind {
    pub fn new(n: usize) -> Self {
        UnionFind { parent: (0..n as u32).collect() }
    }

    pub fn find(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            let grandparent = self.parent[self.parent[x as usize] as usize];
            self.parent[x as usize] = grandparent;
            x = grandparent;
        }
        x
    }

    /// Joins two sets; the smaller index becomes the root.
    pub fn union(&mut self, a: u32, b: u32) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.parent[ra.max(rb) as usize] = ra.min(rb);
        }
    }
}
