//! Local edits on short STL seams. Work only with balanced edges and keep
//! all original coordinates. Never bridge an open boundary in this pass.
use mesh_core::glam::{DVec3, Vec3};
use mesh_core::{Mesh, topology};
use rustc_hash::FxHashMap;

type Edge = [u32; 2];
type Incidence = FxHashMap<Edge, Vec<usize>>;

fn key(a: u32, b: u32) -> Edge {
    [a.min(b), a.max(b)]
}

fn sides([a, b, c]: [u32; 3]) -> [[u32; 3]; 3] {
    [[a, b, c], [b, c, a], [c, a, b]]
}

fn normal(mesh: &Mesh, t: [u32; 3]) -> DVec3 {
    let [a, b, c] = t.map(|i| mesh.positions[i as usize].as_dvec3());
    (b - a).cross(c - a)
}

fn replace(mesh: &mut Mesh, index: &mut Incidence, f: usize, t: [u32; 3]) {
    if f == mesh.triangles.len() {
        mesh.triangles.push(t);
    } else {
        for [a, b, _] in sides(mesh.triangles[f]) {
            if let Some(faces) = index.get_mut(&key(a, b)) {
                faces.retain(|&i| i != f);
            }
        }
        mesh.triangles[f] = t;
    }
    for [a, b, _] in sides(t) {
        index.entry(key(a, b)).or_default().push(f);
    }
}

// Flip the longest diagonal of a near-collinear face. Its third point lies
// almost on the diagonal, so the adjacent triangle can be split there.
fn flip(mesh: &mut Mesh, index: &mut Incidence, f: usize, limit: f64) -> bool {
    let t = mesh.triangles[f];
    let length =
        |[a, b, _]: [u32; 3]| mesh.positions[a as usize].as_dvec3().distance(mesh.positions[b as usize].as_dvec3());
    let edge = sides(t).into_iter().max_by(|&a, &b| length(a).total_cmp(&length(b))).unwrap();
    let [a, b, c] = edge;
    // A genuinely collinear split can be retriangulated even when the
    // long diagonal exceeds the near-collinear sliver threshold.
    if length(edge) > limit && normal(mesh, t).length() >= 2e-10 {
        return false;
    }
    let adjacent = &index[&key(a, b)];
    if adjacent.len() != 2 {
        return false;
    }
    let g = if adjacent[0] == f { adjacent[1] } else { adjacent[0] };
    let Some([_, _, d]) = sides(mesh.triangles[g]).into_iter().find(|&[x, y, _]| x == b && y == a) else {
        return false;
    };
    if c == d {
        return false;
    }
    // Wait for a neighbouring sliver to be repaired from its other side.
    if sliver(mesh, mesh.triangles[g]) {
        return false;
    }
    let n = normal(mesh, mesh.triangles[g]);
    let pair = [[c, a, d], [b, c, d]];
    if pair.iter().any(|&face| {
        let m = normal(mesh, face);
        m.length() < 2e-10 || m.dot(n) <= 0.0
    }) {
        return false;
    }
    if index.get(&key(c, d)).is_some_and(|v| !v.is_empty()) {
        // A direct flip would make a four-face edge. Subdivide the neighbour
        // around an interior point instead, preserving its boundary.
        let m = mesh.positions.len() as u32;
        let [pa, pb, pd] = [a, b, d].map(|i| mesh.positions[i as usize].as_dvec3());
        mesh.positions.push(((pa + pb + pd) / 3.0).as_vec3());
        let fan = [[c, a, m], [a, d, m], [d, b, m], [b, c, m]];
        if fan.iter().any(|&face| {
            let new = normal(mesh, face);
            new.length() < 2e-10 || new.dot(n) <= 0.0
        }) {
            mesh.positions.pop();
            return false;
        }
        for (i, face) in fan.into_iter().enumerate() {
            let id = match i {
                0 => f,
                1 => g,
                _ => mesh.triangles.len(),
            };
            replace(mesh, index, id, face);
        }
        return true;
    }
    replace(mesh, index, f, pair[0]);
    replace(mesh, index, g, pair[1]);
    true
}

// A four-face contact has two forward and two reverse uses. Pair adjacent
// opposite uses in radial order, keeping the narrower sectors together.
// Give each pair a distinct midpoint so re-reading an STL cannot weld the
// seam back together. Keep each new face facing the same way as its parent.
fn separate(mesh: &mut Mesh, index: &mut Incidence, edge: Edge, limit: f64) -> bool {
    let [p, q] = edge.map(|i| mesh.positions[i as usize].as_dvec3());
    let length = p.distance(q);
    if length > limit || length == 0.0 {
        return false;
    }
    let axis = (q - p) / length;
    let x = axis.any_orthonormal_vector();
    let y = axis.cross(x);
    let mut faces = Vec::with_capacity(4);
    for &f in &index[&edge] {
        let Some(side) = sides(mesh.triangles[f]).into_iter().find(|&[u, v, _]| key(u, v) == edge) else {
            return false;
        };
        let delta = mesh.positions[side[2] as usize].as_dvec3() - p;
        let ray = delta - axis * axis.dot(delta);
        if ray.length() == 0.0 {
            return false;
        }
        faces.push((ray.dot(y).atan2(ray.dot(x)), f, side, ray));
    }
    if faces.len() != 4 {
        return false;
    }
    faces.sort_by(|l, r| l.0.total_cmp(&r.0));
    let Some(start) = (0..2)
        .filter(|&i| (0..=2).step_by(2).all(|k| faces[i + k].2[0] != faces[(i + k + 1) % 4].2[0]))
        .min_by(|&i, &j| {
            let span = |s: usize| {
                [s, s + 2]
                    .iter()
                    .map(|&k| (faces[(k + 1) % 4].0 - faces[k].0).rem_euclid(std::f64::consts::TAU))
                    .sum::<f64>()
            };
            span(i).total_cmp(&span(j))
        })
    else {
        return false;
    };
    faces.rotate_left(start);
    let mid = (p + q) * 0.5;
    let mut points = [Vec3::ZERO; 2];
    for (i, pair) in faces.as_chunks::<2>().0.iter().enumerate() {
        let left = pair[0].3;
        let right = pair[1].3;
        let angle = (pair[1].0 - pair[0].0).rem_euclid(std::f64::consts::TAU) * 0.5 + pair[0].0;
        let distance = (length.min(left.length()).min(right.length()) * 0.05).min(0.0001);
        let point = (mid + distance * (angle.cos() * x + angle.sin() * y)).as_vec3();
        if point == p.as_vec3() || point == q.as_vec3() {
            return false;
        }
        points[i] = point;
    }
    if points[0] == points[1] {
        return false;
    }
    let base = mesh.positions.len();
    mesh.positions.extend(points);
    let mut edits = Vec::with_capacity(4);
    for (k, &(_, f, [u, v, w], _)) in faces.iter().enumerate() {
        let m = (base + k / 2) as u32;
        let n = normal(mesh, [u, v, w]);
        let pair = [[u, m, w], [m, v, w]];
        if pair.iter().any(|&t| {
            let new = normal(mesh, t);
            new.length() < 2e-10 || new.dot(n) <= 0.0
        }) {
            mesh.positions.truncate(base);
            return false;
        }
        edits.push((f, pair));
    }
    for (f, [one, two]) in edits {
        replace(mesh, index, f, one);
        replace(mesh, index, mesh.triangles.len(), two);
    }
    true
}

fn sliver(mesh: &Mesh, t: [u32; 3]) -> bool {
    let area2 = normal(mesh, t).length();
    if area2 >= 1e-7 {
        return false;
    }
    let [a, b, c] = t.map(|v| mesh.positions[v as usize].as_dvec3());
    let span = a.distance(b).max(b.distance(c)).max(c.distance(a));
    area2 < 2e-10 || area2 < span * 1e-6
}

pub(super) fn repair(mesh: &mut Mesh, tolerance: f32) -> (usize, usize) {
    let limit = f64::from(tolerance.min(0.01));
    let uses = topology::edge_uses(&mesh.triangles);
    let seams: Vec<_> = topology::edges(&uses)
        .filter(|g| g.len() == 4 && g.iter().filter(|e| e.reversed()).count() == 2)
        .map(|g| g[0].vertices())
        .collect();
    drop(uses);
    // A narrow triangle can become exactly collinear after translation
    // to plate coordinates and conversion to binary STL (32-bit floats).
    let mut thin: Vec<_> =
        mesh.triangles.iter().enumerate().filter_map(|(i, &t)| sliver(mesh, t).then_some(i)).collect();
    if thin.is_empty() && seams.is_empty() {
        return (0, 0);
    }
    let mut touched = vec![false; mesh.positions.len()];
    for &f in &thin {
        for v in mesh.triangles[f] {
            touched[v as usize] = true;
        }
    }
    for &[a, b] in &seams {
        touched[a as usize] = true;
        touched[b as usize] = true;
    }
    let mut index = Incidence::default();
    for (i, &t) in mesh.triangles.iter().enumerate() {
        for [a, b, _] in sides(t) {
            if touched[a as usize] || touched[b as usize] {
                index.entry(key(a, b)).or_default().push(i);
            }
        }
    }
    let count = thin.len();
    // An adjoining sliver may first need a new neighbour.
    for _ in 0..8 {
        let n = thin.len();
        thin.retain(|&f| !flip(mesh, &mut index, f, limit * 10.0));
        if thin.len() == n {
            break;
        }
    }
    let fixed = seams.into_iter().filter(|&e| separate(mesh, &mut index, e, limit * 10.0)).count();
    (fixed, count - thin.len())
}
