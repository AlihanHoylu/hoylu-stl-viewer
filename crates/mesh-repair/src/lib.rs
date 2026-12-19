//! Repairs that make a mesh printable, applied in this order:
//!
//! 1. drop triangles with a repeated corner and repeated copies of a triangle;
//! 2. stitch cracks by merging open-edge corners closer than a tolerance;
//! 3. orient every connected patch consistently (the majority wins);
//! 4. fill each closed hole: minimum-area triangulation that avoids edges and
//!    triangles the mesh already has, or a fan around the centre for very long
//!    boundaries; a boundary that touches itself is split into simple loops;
//! 5. retriangulate slivers and separate short four-face contacts;
//! 6. turn closed shells that face inwards the right way out.
//!
//! When stitching leaves the mesh worse than filling the holes as they are,
//! the result without stitching is returned instead.
//!
//! `repair` preserves independent shells. `autofix` also unions solid bodies
//! and leaves long boundaries for interactive `fill_hole`.

mod autofix;
mod local;
pub use autofix::{autofix, fill_hole};

use std::collections::VecDeque;

use mesh_core::glam::{DVec3, Vec3};
use mesh_core::topology::{self, UnionFind};
use mesh_core::{Mesh, Report, analyze};
use rustc_hash::{FxHashMap, FxHashSet};

/// Above this many boundary vertices the O(n³) triangulation is replaced by a fan.
const MAX_TRIANGULATED_HOLE: usize = 400;

#[derive(Clone, Debug)]
pub struct Options {
    /// Tolerance for stitching and local seam corrections in mm. Zero disables both.
    pub stitch_tolerance: f32,
    pub fill_holes: bool,
}

impl Default for Options {
    fn default() -> Self {
        // Far below the XY resolution of resin printers (~20–50 µm).
        Options { stitch_tolerance: 0.01, fill_holes: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Triangles with a repeated corner, or the same corners as an earlier triangle.
    pub removed_triangles: usize,
    pub added_files: usize,
    pub discarded_shells: usize,
    pub joined_shells: usize,
    pub union_skipped: usize,
    pub separated_edges: usize,
    pub retriangulated: usize,
    pub stitched_vertices: usize,
    pub flipped_triangles: usize,
    pub holes_filled: usize,
    /// Boundaries that do not close into a loop; left open.
    pub holes_left: usize,
    pub added_triangles: usize,
    pub inverted_shells_fixed: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    AlreadyReady,
    Repaired,
    Partial,
    Unresolved,
}

impl Summary {
    pub fn changed(&self) -> bool {
        // A boundary left open is a finding, not a change to the mesh.
        self.removed_triangles > 0
            || self.added_files > 0
            || self.discarded_shells > 0
            || self.joined_shells > 0
            || self.separated_edges > 0
            || self.retriangulated > 0
            || self.stitched_vertices > 0
            || self.flipped_triangles > 0
            || self.holes_filled > 0
            || self.added_triangles > 0
            || self.inverted_shells_fixed > 0
    }

    pub fn outcome(&self, after: &Report) -> Outcome {
        match (self.changed(), after.is_print_ready()) {
            (false, true) => Outcome::AlreadyReady,
            (true, true) => Outcome::Repaired,
            (true, false) => Outcome::Partial,
            (false, false) => Outcome::Unresolved,
        }
    }
}

pub fn repair(input: &Mesh, options: &Options) -> (Mesh, Summary) {
    repair_mode(input, options, false)
}

fn repair_mode(input: &Mesh, options: &Options, automatic: bool) -> (Mesh, Summary) {
    let stitched = repair_with(input, options, true, automatic);
    if options.stitch_tolerance <= 0.0 {
        return stitched;
    }
    let report = analyze(&stitched.0);
    if report.is_print_ready() {
        return stitched;
    }
    // Merging nearby corners can tangle a seam that filling the holes as they
    // are would have closed, as hole filling in other tools does.
    let filled = repair_with(input, options, false, automatic);
    let other = analyze(&filled.0);
    if score(&other) < score(&report) { filled } else { stitched }
}

/// Lower is better: printable first, then fewer defective edges.
fn score(report: &Report) -> (bool, usize) {
    let defects = report.open_edges.len()
        + report.non_manifold_edges.len()
        + report.flipped_edges.len()
        + report.inverted_shells();
    (!report.is_print_ready(), defects)
}

fn repair_with(input: &Mesh, options: &Options, stitch_cracks: bool, automatic: bool) -> (Mesh, Summary) {
    let mut mesh = input.clone();
    let mut summary = Summary { removed_triangles: remove_bad_triangles(&mut mesh), ..Default::default() };
    if stitch_cracks && options.stitch_tolerance > 0.0 {
        summary.stitched_vertices = stitch(&mut mesh, options.stitch_tolerance);
        summary.removed_triangles += remove_bad_triangles(&mut mesh);
    }
    if automatic {
        // Try to reconnect cracked faces before classifying isolated debris.
        summary.discarded_shells = autofix::discard_debris(&mut mesh);
    }
    summary.flipped_triangles = orient(&mut mesh);
    if options.fill_holes {
        let before = mesh.triangles.len();
        (summary.holes_filled, summary.holes_left) = fill_holes(&mut mesh, automatic);
        summary.added_triangles = mesh.triangles.len() - before;
    }
    if options.stitch_tolerance > 0.0 {
        (summary.separated_edges, summary.retriangulated) = local::repair(&mut mesh, options.stitch_tolerance);
    }
    summary.inverted_shells_fixed = fix_inverted_shells(&mut mesh);
    compact(&mut mesh);
    (mesh, summary)
}

fn is_collapsed(t: &[u32; 3]) -> bool {
    t[0] == t[1] || t[1] == t[2] || t[0] == t[2]
}

fn remove_bad_triangles(mesh: &mut Mesh) -> usize {
    let before = mesh.triangles.len();
    let mut seen = FxHashSet::default();
    mesh.triangles.retain(|t| {
        let mut corners = *t;
        corners.sort_unstable();
        !is_collapsed(t) && seen.insert(corners)
    });
    before - mesh.triangles.len()
}

/// Merges open-edge corners that lie within `tolerance` of each other, using a
/// hash grid with cells of that size. Returns the number of vertices merged away.
fn stitch(mesh: &mut Mesh, tolerance: f32) -> usize {
    let uses = topology::edge_uses(&mesh.triangles);
    let mut boundary: Vec<u32> =
        topology::edges(&uses).filter(|g| g.len() == 1).flat_map(|g| g[0].vertices()).collect();
    boundary.sort_unstable();
    boundary.dedup();
    if boundary.is_empty() {
        return 0;
    }

    let pos = |v: u32| mesh.positions[v as usize];
    let cell = |p: Vec3| (p / tolerance).floor().to_array().map(|c| c as i64);
    let mut grid: FxHashMap<[i64; 3], Vec<u32>> = FxHashMap::default();
    for &v in &boundary {
        grid.entry(cell(pos(v))).or_default().push(v);
    }
    let mut merged = UnionFind::new(mesh.positions.len());
    let max_dist2 = tolerance * tolerance;
    for &v in &boundary {
        let [cx, cy, cz] = cell(pos(v));
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(nearby) = grid.get(&[cx + dx, cy + dy, cz + dz]) else { continue };
                    for &u in nearby {
                        if u > v && pos(u).distance_squared(pos(v)) <= max_dist2 {
                            merged.union(u, v);
                        }
                    }
                }
            }
        }
    }

    let mut count = 0;
    let remap: Vec<u32> = (0..mesh.positions.len() as u32)
        .map(|v| {
            let root = merged.find(v);
            count += usize::from(root != v);
            root
        })
        .collect();
    for t in &mut mesh.triangles {
        *t = t.map(|v| remap[v as usize]);
    }
    count
}

/// Flips triangles so that the two faces of every manifold edge traverse it
/// in opposite directions. Within each connected patch the orientation of the
/// majority is kept, so the fewest triangles change. Returns how many flipped.
fn orient(mesh: &mut Mesh) -> usize {
    const NONE: u32 = u32::MAX;
    let n = mesh.triangles.len();
    let uses = topology::edge_uses(&mesh.triangles);
    // A triangle has three edges, so at most three manifold neighbours.
    let mut neighbours = vec![[(NONE, false); 3]; n];
    let mut link = |f: u32, g: u32, same_direction: bool| {
        if let Some(slot) = neighbours[f as usize].iter_mut().find(|s| s.0 == NONE) {
            *slot = (g, same_direction);
        }
    };
    for group in topology::edges(&uses) {
        if let [a, b] = group {
            let same = a.reversed() == b.reversed();
            link(a.face(), b.face(), same);
            link(b.face(), a.face(), same);
        }
    }

    let mut flip: Vec<Option<bool>> = vec![None; n];
    let mut queue = VecDeque::new();
    let mut patch = Vec::new();
    let mut flipped = 0;
    for start in 0..n {
        if flip[start].is_some() {
            continue;
        }
        flip[start] = Some(false);
        queue.push_back(start as u32);
        patch.clear();
        while let Some(f) = queue.pop_front() {
            patch.push(f);
            let flip_f = flip[f as usize] == Some(true);
            for &(g, same_direction) in &neighbours[f as usize] {
                if g != NONE && flip[g as usize].is_none() {
                    flip[g as usize] = Some(flip_f ^ same_direction);
                    queue.push_back(g);
                }
            }
        }
        let marked = patch.iter().filter(|&&f| flip[f as usize] == Some(true)).count();
        let keep_marked = marked * 2 > patch.len();
        for &f in &patch {
            if (flip[f as usize] == Some(true)) != keep_marked {
                mesh.triangles[f as usize].swap(1, 2);
                flipped += 1;
            }
        }
    }
    flipped
}

/// Returns (filled, left open).
fn fill_holes(mesh: &mut Mesh, automatic: bool) -> (usize, usize) {
    let report = analyze(mesh);
    let mut existing = Existing::around(mesh, &report);
    let (mut filled, mut left) = (0, 0);
    for hole in &report.holes {
        if !hole.closed || hole.vertices.len() < 3 || (automatic && hole.vertices.len() > MAX_TRIANGULATED_HOLE) {
            left += 1;
            continue;
        }
        let start = mesh.triangles.len();
        for boundary in simple_loops(&hole.vertices) {
            if boundary.len() <= MAX_TRIANGULATED_HOLE {
                triangulate_min_area(mesh, &boundary, &mut existing);
            } else {
                fan(mesh, &boundary);
            }
        }
        if mesh.triangles.len() == start {
            left += 1;
        } else {
            filled += 1;
        }
    }
    (filled, left)
}

/// Edges and triangles that already join boundary vertices. A patch that
/// reused one would give that edge a third face, or the triangle a twin.
#[derive(Default)]
struct Existing {
    edges: FxHashSet<[u32; 2]>,
    triangles: FxHashSet<[u32; 3]>,
}

impl Existing {
    fn around(mesh: &Mesh, report: &Report) -> Existing {
        let boundary: FxHashSet<u32> = report.holes.iter().flat_map(|h| h.vertices.iter().copied()).collect();
        let mut existing = Existing::default();
        for &t in &mesh.triangles {
            let on = t.map(|v| boundary.contains(&v));
            for k in 0..3 {
                if on[k] && on[(k + 1) % 3] {
                    existing.edges.insert(edge_key(t[k], t[(k + 1) % 3]));
                }
            }
            if on.iter().all(|&b| b) {
                existing.triangles.insert(triangle_key(t));
            }
        }
        existing
    }

    fn add(&mut self, t: [u32; 3]) {
        for k in 0..3 {
            self.edges.insert(edge_key(t[k], t[(k + 1) % 3]));
        }
        self.triangles.insert(triangle_key(t));
    }
}

fn edge_key(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

fn triangle_key(mut t: [u32; 3]) -> [u32; 3] {
    t.sort_unstable();
    t
}

/// Splits a boundary loop that passes through a vertex more than once (a
/// pinch, shaped like an 8) into loops that visit each vertex once.
fn simple_loops(boundary: &[u32]) -> Vec<Vec<u32>> {
    let mut loops = Vec::new();
    let mut path: Vec<u32> = Vec::with_capacity(boundary.len());
    let mut position: FxHashMap<u32, usize> = FxHashMap::default();
    for &v in boundary {
        if let Some(&i) = position.get(&v) {
            let pinched: Vec<u32> = path.drain(i..).collect();
            for u in &pinched {
                position.remove(u);
            }
            loops.push(pinched);
        }
        position.insert(v, path.len());
        path.push(v);
    }
    loops.push(path);
    loops.retain(|l| l.len() >= 3);
    loops
}

/// A boundary loop runs along its edges in the direction their faces use them,
/// so a patch triangle must use each boundary edge the other way round.
fn push_patch_triangle(mesh: &mut Mesh, t: [u32; 3]) {
    if !is_collapsed(&t) {
        mesh.triangles.push(t);
    }
}

/// Minimum-area triangulation of a boundary loop by dynamic programming over
/// its diagonals, O(n³) time and O(n²) memory. Diagonals and triangles that
/// already exist in the mesh are avoided whenever another choice exists.
fn triangulate_min_area(mesh: &mut Mesh, boundary: &[u32], existing: &mut Existing) {
    /// Added per reused edge or triangle; far above any real area.
    const CLASH: f64 = 1e12;
    let n = boundary.len();
    let p: Vec<DVec3> = boundary.iter().map(|&v| mesh.positions[v as usize].as_dvec3()).collect();
    let area = |i: usize, k: usize, j: usize| (p[k] - p[i]).cross(p[j] - p[i]).length();
    // Edges along the loop are the boundary itself; only diagonals can clash.
    let diagonal = |a: usize, b: usize| b - a >= 2 && existing.edges.contains(&edge_key(boundary[a], boundary[b]));
    let clash = |i: usize, k: usize, j: usize| {
        let reused = usize::from(diagonal(i, k))
            + usize::from(diagonal(k, j))
            + usize::from(existing.triangles.contains(&triangle_key([boundary[i], boundary[k], boundary[j]])));
        reused as f64 * CLASH
    };
    let mut cost = vec![0.0f64; n * n];
    let mut split = vec![0u32; n * n];
    for span in 2..n {
        for i in 0..n - span {
            let j = i + span;
            let (mut best, mut best_k) = (f64::INFINITY, i + 1);
            for k in i + 1..j {
                let c = cost[i * n + k] + cost[k * n + j] + area(i, k, j) + clash(i, k, j);
                if c < best {
                    (best, best_k) = (c, k);
                }
            }
            cost[i * n + j] = best;
            split[i * n + j] = best_k as u32;
        }
    }
    // If every patch would duplicate a face or reuse an interior edge,
    // leave the rim open instead of creating a new non-manifold seam.
    if cost[n - 1] >= CLASH {
        return;
    }
    let mut pending = vec![(0, n - 1)];
    while let Some((i, j)) = pending.pop() {
        if j - i < 2 {
            continue;
        }
        let k = split[i * n + j] as usize;
        let t = [boundary[j], boundary[k], boundary[i]];
        existing.add(t);
        push_patch_triangle(mesh, t);
        pending.push((i, k));
        pending.push((k, j));
    }
}

/// Fan around a new vertex at the loop's centroid.
fn fan(mesh: &mut Mesh, boundary: &[u32]) {
    let sum: DVec3 = boundary.iter().map(|&v| mesh.positions[v as usize].as_dvec3()).sum();
    let center = mesh.positions.len() as u32;
    mesh.positions.push((sum / boundary.len() as f64).as_vec3());
    for i in 0..boundary.len() {
        let (a, b) = (boundary[i], boundary[(i + 1) % boundary.len()]);
        push_patch_triangle(mesh, [b, a, center]);
    }
}

fn fix_inverted_shells(mesh: &mut Mesh) -> usize {
    let report = analyze(mesh);
    let inverted: Vec<bool> = report.shells.iter().map(|s| s.is_inverted()).collect();
    for (t, &shell) in mesh.triangles.iter_mut().zip(&report.triangle_shell) {
        if inverted[shell as usize] {
            t.swap(1, 2);
        }
    }
    report.inverted_shells()
}

/// Drops vertices no triangle uses any more.
fn compact(mesh: &mut Mesh) {
    const UNUSED: u32 = u32::MAX;
    let mut remap = vec![UNUSED; mesh.positions.len()];
    let mut positions = Vec::with_capacity(mesh.positions.len());
    for t in &mut mesh.triangles {
        for v in t {
            let slot = &mut remap[*v as usize];
            if *slot == UNUSED {
                *slot = positions.len() as u32;
                positions.push(mesh.positions[*v as usize]);
            }
            *v = *slot;
        }
    }
    mesh.positions = positions;
}

#[cfg(test)]
mod tests {
    use super::*;
    use mesh_core::primitives::cuboid;
    use mesh_core::stl;

    fn repaired(mesh: &Mesh) -> (Mesh, Summary, Report) {
        let (fixed, summary) = repair(mesh, &Options::default());
        let report = analyze(&fixed);
        (fixed, summary, report)
    }

    fn volume(report: &Report) -> f64 {
        report.shells.iter().map(|s| s.signed_volume).sum()
    }

    fn unit_cube() -> Mesh {
        cuboid(Vec3::ZERO, Vec3::ONE)
    }

    /// Tube along Z with both ends open and outward-facing walls.
    fn open_tube(segments: u32, radius: f32, height: f32) -> Mesh {
        let ring = |z: f32| {
            (0..segments).map(move |i| {
                let a = i as f32 / segments as f32 * std::f32::consts::TAU;
                Vec3::new(radius * a.cos(), radius * a.sin(), z)
            })
        };
        let positions = ring(0.0).chain(ring(height)).collect();
        let triangles = (0..segments)
            .flat_map(|i| {
                let j = (i + 1) % segments;
                let (b0, b1, t0, t1) = (i, j, segments + i, segments + j);
                [[b0, b1, t1], [b0, t1, t0]]
            })
            .collect();
        Mesh { positions, triangles }
    }

    #[test]
    fn clean_mesh_is_left_unchanged() {
        let (fixed, summary, report) = repaired(&unit_cube());
        assert_eq!(summary.outcome(&report), Outcome::AlreadyReady);
        assert!(!summary.changed());
        let same: Vec<_> = unit_cube().iter_triangles().collect();
        assert_eq!(fixed.iter_triangles().collect::<Vec<_>>(), same);
    }

    #[test]
    fn reports_unresolved_shared_edge_even_when_there_are_no_holes() {
        let a = unit_cube();
        let b = cuboid(Vec3::new(1.0, 1.0, 0.0), Vec3::new(2.0, 2.0, 1.0));
        let mut soup: Vec<_> = a.iter_triangles().chain(b.iter_triangles()).collect();
        let (_, summary, report) = repaired(&Mesh::from_triangles(&soup));
        assert!(report.holes.is_empty());
        assert_eq!(report.non_manifold_edges.len(), 1);
        assert_eq!(summary.outcome(&report), Outcome::Unresolved);

        let mut damaged = cuboid(Vec3::splat(3.0), Vec3::splat(4.0));
        damaged.triangles.pop();
        soup.extend(damaged.iter_triangles());
        let (_, summary, report) = repaired(&Mesh::from_triangles(&soup));
        assert_eq!(summary.holes_filled, 1);
        assert_eq!(summary.outcome(&report), Outcome::Partial);
    }

    #[test]
    fn short_contacts_stay_separate_after_stl_round_trip() {
        let a = cuboid(Vec3::ZERO, Vec3::new(1.0, 1.0, 0.05));
        let b = cuboid(Vec3::new(1.0, 1.0, 0.0), Vec3::new(2.0, 2.0, 0.05));
        let input = Mesh::from_triangles(&a.iter_triangles().chain(b.iter_triangles()).collect::<Vec<_>>());
        let (mesh, summary, report) = repaired(&input);
        assert_eq!(summary.separated_edges, 1);
        assert!(report.is_print_ready());
        assert_eq!(mesh.bounds(), input.bounds());
        let mut bytes = Vec::new();
        stl::write_binary(&mut bytes, mesh.iter_triangles()).unwrap();
        let saved = Mesh::from_triangles(&stl::parse(&bytes).unwrap());
        assert!(analyze(&saved).is_print_ready());
        assert!(!repaired(&saved).1.changed());
        let (_, disabled) = repair(&input, &Options { stitch_tolerance: 0.0, ..Options::default() });
        assert!(!disabled.changed());
    }

    #[test]
    fn collinear_split_is_retriangulated_without_opening_a_hole() {
        let mut m = cuboid(Vec3::ZERO, Vec3::splat(0.005));
        let [a, b, c] = m.triangles[0];
        let v = m.positions.len() as u32;
        m.positions.push((m.positions[a as usize] + m.positions[b as usize]) * 0.5);
        m.triangles[0] = [a, v, c];
        m.triangles.extend([[v, b, c], [a, b, v]]);
        let (_, summary, report) = repaired(&m);
        assert_eq!(summary.retriangulated, 1);
        assert!(report.degenerate_triangles.is_empty());
        assert!(report.is_print_ready());
    }

    #[test]
    fn unfilled_boundaries_alone_do_not_count_as_edits() {
        let summary = Summary { holes_left: 1, ..Summary::default() };
        assert!(!summary.changed());
    }

    #[test]
    fn fills_a_missing_triangle() {
        let mut m = unit_cube();
        m.triangles.remove(4);
        let (_, summary, report) = repaired(&m);
        assert!(report.is_print_ready());
        assert_eq!(summary.outcome(&report), Outcome::Repaired);
        assert_eq!((summary.holes_filled, summary.added_triangles), (1, 1));
        assert!((volume(&report) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn fills_a_missing_face() {
        let mut m = unit_cube();
        m.triangles.drain(0..2);
        let (_, summary, report) = repaired(&m);
        assert!(report.is_print_ready());
        assert_eq!(summary.added_triangles, 2);
        assert!((volume(&report) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn splits_a_pinched_boundary_into_simple_loops() {
        assert_eq!(simple_loops(&[1, 2, 9, 3, 4, 9, 5, 6]), vec![vec![9, 3, 4], vec![1, 2, 9, 5, 6]]);
        assert_eq!(simple_loops(&[9, 1, 2, 9, 3, 4]), vec![vec![9, 1, 2], vec![9, 3, 4]]);
        assert_eq!(simple_loops(&[1, 2, 3]), vec![vec![1, 2, 3]]);
    }

    #[test]
    fn fills_without_reusing_an_existing_diagonal() {
        // An open quad split along a–c. The smallest patch would use a–c too,
        // giving that edge four faces; the fill must take b–d instead.
        let positions = vec![
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 2.0, 0.3),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, -2.0, 0.3),
        ];
        let quad = Mesh { positions, triangles: vec![[0, 2, 1], [0, 3, 2]] };
        let (_, summary, report) = repaired(&quad);
        assert_eq!(summary.holes_filled, 1);
        assert!(report.duplicate_triangles.is_empty());
        assert!(report.is_print_ready());
    }

    #[test]
    fn flips_the_odd_triangle_out() {
        let mut m = unit_cube();
        m.triangles[7].swap(1, 2);
        let (_, summary, report) = repaired(&m);
        assert_eq!(summary.flipped_triangles, 1);
        assert!(report.is_print_ready());
    }

    #[test]
    fn turns_an_inverted_cube_right_way_out() {
        let mut m = unit_cube();
        m.triangles.iter_mut().for_each(|t| t.swap(1, 2));
        let (_, summary, report) = repaired(&m);
        assert_eq!(summary.inverted_shells_fixed, 1);
        assert!(report.is_print_ready());
        assert!((volume(&report) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn stitches_a_cracked_seam() {
        // The top face's corners are written slightly off, as some exporters do.
        let cube = unit_cube();
        let soup: Vec<_> = cube
            .iter_triangles()
            .enumerate()
            .map(|(i, t)| if i == 2 || i == 3 { t.map(|v| v + Vec3::splat(2e-4)) } else { t })
            .collect();
        let cracked = Mesh::from_triangles(&soup);
        assert!(!analyze(&cracked).is_print_ready());
        let (_, summary, report) = repaired(&cracked);
        assert_eq!(summary.stitched_vertices, 4);
        assert_eq!(summary.holes_filled, 0);
        assert!(report.is_print_ready());
    }

    #[test]
    fn removes_collapsed_and_repeated_triangles() {
        let mut m = unit_cube();
        let t = m.triangles[3];
        m.triangles.push([t[0], t[2], t[1]]);
        m.triangles.push([0, 0, 1]);
        let (fixed, summary, report) = repaired(&m);
        assert_eq!(summary.removed_triangles, 2);
        assert_eq!(fixed.triangles.len(), 12);
        assert!(report.is_print_ready());
    }

    #[test]
    fn caps_both_ends_of_a_tube() {
        let (segments, r, h) = (64, 5.0, 10.0);
        let (_, summary, report) = repaired(&open_tube(segments, r, h));
        assert_eq!(summary.holes_filled, 2);
        assert!(report.is_print_ready());
        let n = segments as f64;
        let expected = 0.5 * n * (r as f64).powi(2) * (std::f64::consts::TAU / n).sin() * h as f64;
        assert!((volume(&report) - expected).abs() / expected < 1e-4);
    }

    #[test]
    fn autofix_leaves_long_boundaries_for_individual_fill() {
        let mesh = open_tube(MAX_TRIANGULATED_HOLE as u32 + 50, 20.0, 5.0);
        let (open, s) = autofix(&mesh, &Options::default());
        assert_eq!(s.holes_left, 2);
        let (first, s) = fill_hole(&open, 0).unwrap();
        assert_eq!(s.holes_left, 1);
        let (closed, s) = fill_hole(&first, 0).unwrap();
        assert_eq!(s.holes_left, 0);
        assert!(analyze(&closed).is_print_ready());
    }

    #[test]
    fn caps_long_boundaries_with_a_fan() {
        let (_, summary, report) = repaired(&open_tube(MAX_TRIANGULATED_HOLE as u32 + 50, 20.0, 5.0));
        assert_eq!(summary.holes_filled, 2);
        assert!(report.is_print_ready());
    }

    #[test]
    fn repairs_the_holed_sample_and_keeps_its_shells() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/destekli-delikli.stl");
        let mesh = Mesh::from_triangles(&stl::read_file(path).unwrap());
        let shells = analyze(&mesh).shells.len();
        let (_, summary, report) = repaired(&mesh);
        assert_eq!(summary.holes_filled, 1);
        assert!(report.is_print_ready());
        assert_eq!(report.shells.len(), shells);
    }
}
