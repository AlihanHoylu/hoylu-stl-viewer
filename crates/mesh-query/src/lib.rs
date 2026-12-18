//! Spatial queries on a triangle mesh, accelerated by a bounding volume
//! hierarchy: the closest ray hit, the closest point, the distance from a
//! segment (a support strut's axis) and whether a point is inside a closed mesh.
//!
//! The hierarchy is built once with binned surface area heuristic splits and
//! keeps its own copy of the triangle corners, so queries touch one array.

mod geometry;

use mesh_core::glam::Vec3;
use mesh_core::{Aabb, Mesh};

pub use geometry::{closest_on_segments, closest_on_triangle};

/// Most triangles in a leaf.
const LEAF_SIZE: usize = 4;
/// Candidate split planes per axis.
const BINS: usize = 12;
/// Below this depth splits fall back to the median, so the tree stays
/// shallower than `STACK`.
const MAX_SAH_DEPTH: usize = 64;
/// At most `MAX_SAH_DEPTH` + log2(triangles) + 1 entries are ever pending.
const STACK: usize = 128;

#[derive(Clone, Copy, Debug)]
struct Node {
    min: Vec3,
    max: Vec3,
    /// Leaf: first triangle. Inner node: index of the right child; the left
    /// child follows the node directly.
    index: u32,
    /// Triangles in a leaf; zero for inner nodes.
    count: u32,
}

/// Bounding volume hierarchy over the triangles of one mesh.
pub struct Bvh {
    nodes: Vec<Node>,
    /// Triangle corners in leaf order.
    tris: Vec<[Vec3; 3]>,
    /// Index into the mesh's triangles for each entry of `tris`.
    ids: Vec<u32>,
}

/// The closest intersection of a ray with the mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Distance along the (unit) ray direction.
    pub t: f32,
    pub triangle: u32,
    pub point: Vec3,
    /// The ray arrived against the triangle's normal (from outside a closed mesh).
    pub front: bool,
}

/// The mesh point closest to a query point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Closest {
    pub point: Vec3,
    pub distance: f32,
    pub triangle: u32,
}

/// The closest pair between a segment and the mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentDistance {
    pub distance: f32,
    pub on_segment: Vec3,
    pub on_mesh: Vec3,
    pub triangle: u32,
}

enum Visit<'a> {
    Node(&'a Node),
    /// Index into `Bvh::tris`.
    Triangle(usize),
}

#[derive(Clone, Copy)]
struct Item {
    min: Vec3,
    max: Vec3,
    centroid: Vec3,
    id: u32,
}

impl Bvh {
    pub fn new(mesh: &Mesh) -> Bvh {
        let mut items: Vec<Item> = (0..mesh.triangles.len())
            .map(|i| {
                let [a, b, c] = mesh.triangle(i);
                let (min, max) = (a.min(b).min(c), a.max(b).max(c));
                Item { min, max, centroid: (a + b + c) / 3.0, id: i as u32 }
            })
            .collect();
        let mut nodes = Vec::with_capacity(2 * items.len() / LEAF_SIZE + 1);
        if !items.is_empty() {
            build(&mut items, 0, 0, &mut nodes);
        }
        let tris = items.iter().map(|it| mesh.triangle(it.id as usize)).collect();
        let ids = items.iter().map(|it| it.id).collect();
        Bvh { nodes, tris, ids }
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    pub fn bounds(&self) -> Aabb {
        self.nodes.first().map_or(Aabb::EMPTY, |n| Aabb { min: n.min, max: n.max })
    }

    /// The closest hit from `origin` along unit `dir` within `max_t`.
    /// Triangles are hit from both sides.
    pub fn ray(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<Hit> {
        let inv = dir.recip();
        let mut best: Option<Hit> = None;
        let mut limit = max_t;
        self.walk(|visit| match visit {
            Visit::Node(n) => ray_box(origin, inv, n.min, n.max, limit),
            Visit::Triangle(k) => {
                if let Some((t, front)) = geometry::ray_triangle(origin, dir, &self.tris[k])
                    && t <= limit
                {
                    limit = t;
                    best = Some(Hit { t, triangle: self.ids[k], point: origin + dir * t, front });
                }
                false
            }
        });
        best
    }

    /// Every hit along `dir` within `max_t`, nearest first.
    pub fn ray_hits(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Vec<Hit> {
        let inv = dir.recip();
        let mut hits = Vec::new();
        self.walk(|visit| match visit {
            Visit::Node(n) => ray_box(origin, inv, n.min, n.max, max_t),
            Visit::Triangle(k) => {
                if let Some((t, front)) = geometry::ray_triangle(origin, dir, &self.tris[k])
                    && t <= max_t
                {
                    hits.push(Hit { t, triangle: self.ids[k], point: origin + dir * t, front });
                }
                false
            }
        });
        hits.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.triangle.cmp(&b.triangle)));
        hits
    }

    /// How far a ray starting just inside the material travels before it
    /// leaves it, counting overlapping closed shells as one solid: each
    /// surface it crosses against its normal enters a shell, each one along
    /// its normal leaves one. `None` if it never gets out within `max_t`.
    pub fn exit_distance(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<f32> {
        let mut depth = 1i32;
        let mut last: Option<(f32, bool)> = None;
        for hit in self.ray_hits(origin, dir, max_t) {
            // A ray through an edge or corner hits every triangle there:
            // one crossing, not several.
            if last.is_some_and(|(t, front)| front == hit.front && hit.t - t <= 1e-5 * (1.0 + t)) {
                continue;
            }
            last = Some((hit.t, hit.front));
            depth += if hit.front { 1 } else { -1 };
            if depth <= 0 {
                return Some(hit.t);
            }
        }
        None
    }

    /// Whether anything lies along `dir` within `max_t`.
    pub fn ray_any(&self, origin: Vec3, dir: Vec3, max_t: f32) -> bool {
        let inv = dir.recip();
        let mut hit = false;
        self.walk(|visit| match visit {
            Visit::Node(n) => ray_box(origin, inv, n.min, n.max, max_t),
            Visit::Triangle(k) => {
                hit = geometry::ray_triangle(origin, dir, &self.tris[k]).is_some_and(|(t, _)| t <= max_t);
                hit
            }
        });
        hit
    }

    /// The closest mesh point to `p`, if one is within `max_distance`.
    pub fn closest_point(&self, p: Vec3, max_distance: f32) -> Option<Closest> {
        let mut best: Option<Closest> = None;
        let mut limit2 = max_distance * max_distance;
        self.walk(|visit| match visit {
            Visit::Node(n) => box_distance2(p, n.min, n.max) <= limit2,
            Visit::Triangle(k) => {
                let q = closest_on_triangle(p, &self.tris[k]);
                let d2 = p.distance_squared(q);
                if d2 <= limit2 {
                    limit2 = d2;
                    best = Some(Closest { point: q, distance: d2.sqrt(), triangle: self.ids[k] });
                }
                false
            }
        });
        best
    }

    /// The closest pair between segment `a`–`b` and the mesh, if within `max_distance`.
    pub fn segment_distance(&self, a: Vec3, b: Vec3, max_distance: f32) -> Option<SegmentDistance> {
        let d = b - a;
        let inv = d.recip();
        let mut best: Option<SegmentDistance> = None;
        let mut limit = max_distance;
        self.walk(|visit| match visit {
            Visit::Node(n) => segment_box(a, inv, n.min - Vec3::splat(limit), n.max + Vec3::splat(limit)),
            Visit::Triangle(k) => {
                let (dist2, on_segment, on_mesh) = geometry::segment_triangle(a, b, &self.tris[k]);
                if dist2 <= limit * limit {
                    limit = dist2.sqrt();
                    best = Some(SegmentDistance { distance: limit, on_segment, on_mesh, triangle: self.ids[k] });
                }
                false
            }
        });
        best
    }

    /// Whether any triangle comes within `radius` of segment `a`–`b`: a strut
    /// of that radius around the segment would touch the mesh.
    pub fn capsule_hits(&self, a: Vec3, b: Vec3, radius: f32) -> bool {
        let inv = (b - a).recip();
        let r = Vec3::splat(radius);
        let mut hit = false;
        self.walk(|visit| match visit {
            Visit::Node(n) => segment_box(a, inv, n.min - r, n.max + r),
            Visit::Triangle(k) => {
                hit = geometry::segment_triangle(a, b, &self.tris[k]).0 <= radius * radius;
                hit
            }
        });
        hit
    }

    /// Whether `p` is inside a closed mesh, by the parity of crossings along
    /// three fixed directions (majority vote, so a ray grazing an edge does not decide).
    pub fn contains(&self, p: Vec3) -> bool {
        const DIRS: [Vec3; 3] = [
            Vec3::new(0.546_918_9, 0.274_131_2, 0.791_068_2),
            Vec3::new(-0.701_480_6, 0.533_271_3, 0.472_833_4),
            Vec3::new(0.230_659_3, -0.872_149_4, -0.431_510_7),
        ];
        let inside = DIRS.iter().filter(|&&dir| self.crossings(p, dir) % 2 == 1).count();
        inside >= 2
    }

    fn crossings(&self, origin: Vec3, dir: Vec3) -> usize {
        let inv = dir.recip();
        let mut count = 0;
        self.walk(|visit| match visit {
            Visit::Node(n) => ray_box(origin, inv, n.min, n.max, f32::INFINITY),
            Visit::Triangle(k) => {
                count += usize::from(geometry::ray_triangle_strict(origin, dir, &self.tris[k]));
                false
            }
        });
        count
    }

    /// Depth-first traversal. For a node, `visit` says whether its box is worth
    /// entering; for a triangle, whether to stop.
    fn walk(&self, mut visit: impl FnMut(Visit) -> bool) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = [0u32; STACK];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = &self.nodes[stack[top] as usize];
            if !visit(Visit::Node(node)) {
                continue;
            }
            if node.count > 0 {
                let start = node.index as usize;
                for k in start..start + node.count as usize {
                    if visit(Visit::Triangle(k)) {
                        return;
                    }
                }
            } else {
                let here = stack[top];
                stack[top] = node.index;
                stack[top + 1] = here + 1;
                top += 2;
            }
        }
    }
}

/// Builds the subtree over `items` (which start at `offset` in leaf order) and
/// returns its node index.
fn build(items: &mut [Item], offset: usize, depth: usize, nodes: &mut Vec<Node>) -> u32 {
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let (mut cmin, mut cmax) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for it in items.iter() {
        min = min.min(it.min);
        max = max.max(it.max);
        cmin = cmin.min(it.centroid);
        cmax = cmax.max(it.centroid);
    }
    // A little slack so that boxes never cut off a triangle lying on their face.
    let pad = Vec3::splat((max - min).max_element() * 1e-6 + 1e-7);
    let index = nodes.len();
    nodes.push(Node { min: min - pad, max: max + pad, index: offset as u32, count: items.len() as u32 });
    if items.len() <= LEAF_SIZE {
        return index as u32;
    }
    let sah = if depth < MAX_SAH_DEPTH { split(items, cmin, cmax) } else { None };
    let mid = sah.unwrap_or_else(|| median(items, cmax - cmin));
    let (left, right) = items.split_at_mut(mid);
    nodes[index].count = 0;
    build(left, offset, depth + 1, nodes);
    let right_index = build(right, offset + mid, depth + 1, nodes);
    nodes[index].index = right_index;
    index as u32
}

/// Reorders `items` around the cheapest binned SAH plane and returns the
/// split position; `None` when every candidate leaves a side empty.
fn split(items: &mut [Item], cmin: Vec3, cmax: Vec3) -> Option<usize> {
    let extent = cmax - cmin;
    let mut best: Option<(f32, usize, usize)> = None; // cost, axis, bin
    for axis in 0..3 {
        if extent[axis] <= 0.0 {
            continue;
        }
        let scale = BINS as f32 / extent[axis];
        let bin_of = |it: &Item| (((it.centroid[axis] - cmin[axis]) * scale) as usize).min(BINS - 1);
        let mut bins = [(0usize, Vec3::INFINITY, Vec3::NEG_INFINITY); BINS];
        for it in items.iter() {
            let b = &mut bins[bin_of(it)];
            b.0 += 1;
            b.1 = b.1.min(it.min);
            b.2 = b.2.max(it.max);
        }
        // Cost of splitting after bin i: area-weighted triangle counts on each side.
        let mut left = [(0usize, 0.0f32); BINS];
        let (mut n, mut lo, mut hi) = (0, Vec3::INFINITY, Vec3::NEG_INFINITY);
        for i in 0..BINS {
            n += bins[i].0;
            lo = lo.min(bins[i].1);
            hi = hi.max(bins[i].2);
            left[i] = (n, area(lo, hi));
        }
        let (mut n, mut lo, mut hi) = (0, Vec3::INFINITY, Vec3::NEG_INFINITY);
        for i in (1..BINS).rev() {
            n += bins[i].0;
            lo = lo.min(bins[i].1);
            hi = hi.max(bins[i].2);
            let (nl, al) = left[i - 1];
            if nl == 0 || n == 0 {
                continue;
            }
            let cost = nl as f32 * al + n as f32 * area(lo, hi);
            if best.is_none_or(|(c, _, _)| cost < c) {
                best = Some((cost, axis, i));
            }
        }
    }
    let (_, axis, bin) = best?;
    let scale = BINS as f32 / extent[axis];
    let mut mid = 0;
    for k in 0..items.len() {
        let b = (((items[k].centroid[axis] - cmin[axis]) * scale) as usize).min(BINS - 1);
        if b < bin {
            items.swap(k, mid);
            mid += 1;
        }
    }
    (mid > 0 && mid < items.len()).then_some(mid)
}

/// Halves `items` along the widest centroid axis.
fn median(items: &mut [Item], extent: Vec3) -> usize {
    let axis = if extent.x >= extent.y && extent.x >= extent.z {
        0
    } else if extent.y >= extent.z {
        1
    } else {
        2
    };
    let mid = items.len() / 2;
    items.select_nth_unstable_by(mid, |a, b| a.centroid[axis].total_cmp(&b.centroid[axis]));
    mid
}

fn area(min: Vec3, max: Vec3) -> f32 {
    let d = (max - min).max(Vec3::ZERO);
    d.x * d.y + d.y * d.z + d.z * d.x
}

/// Slab test for a ray within `0..=max_t`.
fn ray_box(origin: Vec3, inv: Vec3, min: Vec3, max: Vec3, max_t: f32) -> bool {
    let t1 = (min - origin) * inv;
    let t2 = (max - origin) * inv;
    let near = t1.min(t2).max_element().max(0.0);
    let far = t1.max(t2).min_element().min(max_t);
    near <= far
}

/// Slab test for the segment `a + s·d`, `s ∈ 0..=1`, given `inv = 1/d`.
fn segment_box(a: Vec3, inv: Vec3, min: Vec3, max: Vec3) -> bool {
    ray_box(a, inv, min, max, 1.0)
}

fn box_distance2(p: Vec3, min: Vec3, max: Vec3) -> f32 {
    (min - p).max(p - max).max(Vec3::ZERO).length_squared()
}

#[cfg(test)]
mod tests;
