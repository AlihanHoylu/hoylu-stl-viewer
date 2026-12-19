//! Topology checks that decide whether a mesh is printable.
//!
//! Everything is derived from one sorted list of edges: an edge used by one
//! face is open (part of a hole), by three or more faces is non-manifold, and
//! two faces that traverse a shared edge in the same direction disagree on
//! orientation.
//!
//! Pre-supported models legitimately consist of many shells (model, supports,
//! raft) that intersect each other; resin slicers handle that fine, so
//! intersections between shells are not reported. Only defects inside a shell are.

use glam::{DVec3, Vec3};
use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::mesh::{Aabb, Mesh};
use crate::topology::{self, UnionFind};

#[derive(Clone, Debug)]
pub struct Shell {
    pub triangles: usize,
    pub bounds: Aabb,
    pub signed_volume: f64,
    /// Every edge is shared by exactly two faces.
    pub closed: bool,
    /// Every shared edge is traversed in opposite directions by its two faces.
    pub consistent: bool,
}

impl Shell {
    /// A closed, consistently oriented shell whose normals all point inwards.
    pub fn is_inverted(&self) -> bool {
        self.closed && self.consistent && self.signed_volume < 0.0
    }
}

#[derive(Clone, Debug)]
pub struct Hole {
    /// Boundary vertices in loop order.
    pub vertices: Vec<u32>,
    /// False when the boundary chain could not be followed back to its start
    /// (it runs through a non-manifold vertex).
    pub closed: bool,
    pub perimeter: f32,
    pub center: Vec3,
    pub shell: u32,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub vertices: usize,
    pub triangles: usize,
    pub bounds: Aabb,
    pub area: f64,
    pub shells: Vec<Shell>,
    /// Shell index of every triangle.
    pub triangle_shell: Vec<u32>,
    /// Edges used by exactly one face, oriented as in that face.
    pub open_edges: Vec<[u32; 2]>,
    /// Open edges chained into loops, largest perimeter first.
    pub holes: Vec<Hole>,
    /// Edges shared by three or more faces.
    pub non_manifold_edges: Vec<[u32; 2]>,
    /// Of those, how many have unequal numbers of faces in the two directions.
    /// Balanced contacts still close a contour for nonzero-winding slicing.
    pub unbalanced_edges: usize,
    /// Edges whose two faces traverse them in the same direction.
    pub flipped_edges: Vec<[u32; 2]>,
    pub degenerate_triangles: Vec<u32>,
    pub duplicate_triangles: Vec<u32>,
}

impl Report {
    pub fn inverted_shells(&self) -> usize {
        self.shells.iter().filter(|s| s.is_inverted()).count()
    }

    /// No defect that would make a slicer guess what is inside the part.
    /// Degenerate and duplicate triangles are harmless warnings.
    pub fn is_print_ready(&self) -> bool {
        self.open_edges.is_empty()
            && self.non_manifold_edges.is_empty()
            && self.flipped_edges.is_empty()
            && self.inverted_shells() == 0
    }
}

/// Area below which a triangle counts as degenerate, in mm².
const DEGENERATE_AREA: f64 = 1e-10;

pub fn analyze(mesh: &Mesh) -> Report {
    let tris = &mesh.triangles;
    let pos = |v: u32| mesh.positions[v as usize];

    let uses = topology::edge_uses(tris);
    let mut shells_uf = UnionFind::new(tris.len());
    let mut open_edges = Vec::new();
    let mut open_faces = Vec::new();
    let mut non_manifold_edges = Vec::new();
    let mut unbalanced_edges = 0;
    let mut flipped_edges = Vec::new();
    let mut not_closed_faces = Vec::new();
    let mut inconsistent_faces = Vec::new();

    for group in topology::edges(&uses) {
        for e in &group[1..] {
            shells_uf.union(group[0].face(), e.face());
        }
        match group {
            [e] => {
                open_edges.push(e.directed());
                open_faces.push(e.face());
                not_closed_faces.push(e.face());
            }
            [a, b] if a.reversed() == b.reversed() => {
                flipped_edges.push(a.vertices());
                inconsistent_faces.push(a.face());
            }
            [_, _] => {}
            _ => {
                non_manifold_edges.push(group[0].vertices());
                if group.iter().filter(|e| e.reversed()).count() * 2 != group.len() {
                    unbalanced_edges += 1;
                }
                not_closed_faces.push(group[0].face());
            }
        }
    }

    // Shells, numbered in order of their first triangle.
    let mut shell_of_root = FxHashMap::default();
    let triangle_shell: Vec<u32> = (0..tris.len() as u32)
        .map(|f| {
            let root = shells_uf.find(f);
            let next = shell_of_root.len() as u32;
            *shell_of_root.entry(root).or_insert(next)
        })
        .collect();
    let mut shells =
        vec![
            Shell { triangles: 0, bounds: Aabb::EMPTY, signed_volume: 0.0, closed: true, consistent: true };
            shell_of_root.len()
        ];
    let mut area = 0.0;
    let mut degenerate_triangles = Vec::new();
    for (f, t) in tris.iter().enumerate() {
        let [a, b, c] = t.map(|v| pos(v).as_dvec3());
        let cross = (b - a).cross(c - a);
        let tri_area = 0.5 * cross.length();
        area += tri_area;
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] || tri_area < DEGENERATE_AREA {
            degenerate_triangles.push(f as u32);
        }
        let s = &mut shells[triangle_shell[f] as usize];
        s.triangles += 1;
        s.signed_volume += a.dot(b.cross(c)) / 6.0;
        s.bounds = t.iter().fold(s.bounds, |bb, &v| bb.with(pos(v)));
    }
    for &f in &not_closed_faces {
        shells[triangle_shell[f as usize] as usize].closed = false;
    }
    for &f in &inconsistent_faces {
        shells[triangle_shell[f as usize] as usize].consistent = false;
    }

    let duplicate_triangles = find_duplicates(tris);
    let mut holes = chain_holes(&open_edges, &open_faces, &triangle_shell, pos);
    holes.sort_by(|a, b| b.perimeter.total_cmp(&a.perimeter));

    Report {
        vertices: mesh.positions.len(),
        triangles: tris.len(),
        bounds: mesh.bounds(),
        area,
        shells,
        triangle_shell,
        open_edges,
        holes,
        non_manifold_edges,
        unbalanced_edges,
        flipped_edges,
        degenerate_triangles,
        duplicate_triangles,
    }
}

/// Triangles that reuse the vertex set of an earlier triangle, in either winding.
fn find_duplicates(tris: &[[u32; 3]]) -> Vec<u32> {
    let mut keyed: Vec<([u32; 3], u32)> = tris
        .par_iter()
        .enumerate()
        .map(|(f, t)| {
            let mut k = *t;
            k.sort_unstable();
            (k, f as u32)
        })
        .collect();
    keyed.par_sort_unstable();
    keyed.chunk_by(|a, b| a.0 == b.0).flat_map(|g| g[1..].iter().map(|&(_, f)| f)).collect()
}

/// Follows open edges head to tail. A face lies to the left of each of its
/// edges, so chaining them in face order walks around the hole.
fn chain_holes(open: &[[u32; 2]], faces: &[u32], triangle_shell: &[u32], pos: impl Fn(u32) -> Vec3) -> Vec<Hole> {
    let mut starting_at: FxHashMap<u32, Vec<usize>> = FxHashMap::default();
    for (i, e) in open.iter().enumerate() {
        starting_at.entry(e[0]).or_default().push(i);
    }
    let mut used = vec![false; open.len()];
    let mut holes = Vec::new();
    for start in 0..open.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let first = open[start][0];
        let mut vertices = vec![first];
        let mut current = open[start][1];
        let closed = loop {
            if current == first {
                break true;
            }
            vertices.push(current);
            let next = starting_at.get_mut(&current).and_then(|c| {
                while let Some(i) = c.pop() {
                    if !used[i] {
                        return Some(i);
                    }
                }
                None
            });
            let Some(i) = next else { break false };
            used[i] = true;
            current = open[i][1];
        };
        let points: Vec<Vec3> = vertices.iter().map(|&v| pos(v)).collect();
        let mut perimeter: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
        if closed {
            perimeter += points[points.len() - 1].distance(points[0]);
        }
        let center = points.iter().map(|p| p.as_dvec3()).sum::<DVec3>() / points.len() as f64;
        holes.push(Hole {
            vertices,
            closed,
            perimeter,
            center: center.as_vec3(),
            shell: triangle_shell[faces[start] as usize],
        });
    }
    holes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::cuboid;

    fn unit_cube() -> Mesh {
        cuboid(Vec3::ZERO, Vec3::ONE)
    }

    #[test]
    fn closed_cube_is_print_ready() {
        let r = analyze(&unit_cube());
        assert!(r.is_print_ready());
        assert_eq!(r.shells.len(), 1);
        assert!((r.shells[0].signed_volume - 1.0).abs() < 1e-9);
        assert!((r.area - 6.0).abs() < 1e-9);
        assert!(r.holes.is_empty() && r.degenerate_triangles.is_empty());
    }

    #[test]
    fn missing_triangle_is_one_hole_with_three_edges() {
        let mut m = unit_cube();
        m.triangles.remove(4);
        let r = analyze(&m);
        assert_eq!(r.open_edges.len(), 3);
        assert_eq!(r.holes.len(), 1);
        assert!(r.holes[0].closed);
        assert_eq!(r.holes[0].vertices.len(), 3);
        assert!(!r.shells[0].closed);
        assert!(!r.is_print_ready());
    }

    #[test]
    fn flipped_triangle_breaks_orientation() {
        let mut m = unit_cube();
        m.triangles[0].swap(1, 2);
        let r = analyze(&m);
        assert_eq!(r.flipped_edges.len(), 3);
        assert!(r.open_edges.is_empty());
        assert!(!r.shells[0].consistent);
    }

    #[test]
    fn fully_reversed_cube_is_inverted() {
        let mut m = unit_cube();
        for t in &mut m.triangles {
            t.swap(1, 2);
        }
        let r = analyze(&m);
        assert!(r.flipped_edges.is_empty());
        assert_eq!(r.inverted_shells(), 1);
    }

    #[test]
    fn cubes_sharing_an_edge_are_non_manifold() {
        let a = unit_cube();
        let b = cuboid(Vec3::new(1.0, 1.0, 0.0), Vec3::new(2.0, 2.0, 1.0));
        let soup: Vec<_> = a.iter_triangles().chain(b.iter_triangles()).collect();
        let r = analyze(&Mesh::from_triangles(&soup));
        assert_eq!(r.non_manifold_edges.len(), 1);
        assert!(r.open_edges.is_empty());
    }

    #[test]
    fn separate_bodies_are_separate_shells() {
        let a = unit_cube();
        let b = cuboid(Vec3::splat(3.0), Vec3::splat(4.0));
        let soup: Vec<_> = a.iter_triangles().chain(b.iter_triangles()).collect();
        let r = analyze(&Mesh::from_triangles(&soup));
        assert_eq!(r.shells.len(), 2);
        assert!(r.is_print_ready());
        assert_eq!(r.triangle_shell[0], 0);
        assert_eq!(r.triangle_shell[12], 1);
    }

    #[test]
    fn duplicate_and_degenerate_triangles_are_listed() {
        let mut m = unit_cube();
        let dup = m.triangles[3];
        m.triangles.push([dup[0], dup[2], dup[1]]);
        m.triangles.push([0, 0, 1]);
        let r = analyze(&m);
        assert_eq!(r.duplicate_triangles.len(), 1);
        assert_eq!(r.degenerate_triangles, vec![13]);
    }
}
