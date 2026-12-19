//! Solid union is separate from topological repair: an STL can be closed
//! and still have redundant material inside another body.
use super::*;
use golf_boolmesh::prelude::{Manifold, OpType, compute_boolean};
use mesh_core::Aabb;

/// Repair for the desktop and CLI. Never invent a bridge between separate
/// parts. Keep the source geometry of a group if its union cannot be verified.
pub fn autofix(input: &Mesh, options: &Options) -> (Mesh, Summary) {
    let mut source = input.clone();
    let internal = cancel_internal_faces(&mut source);
    let (mut mesh, mut summary) = repair_mode(&source, options, true);
    summary.removed_triangles += internal;
    summary.discarded_shells += discard_debris(&mut mesh);
    join_solids(&mut mesh, &mut summary, options.stitch_tolerance);
    if summary.joined_shells > 0 && options.stitch_tolerance > 0.0 {
        let (_, n) = local::repair(&mut mesh, options.stitch_tolerance);
        summary.retriangulated += n;
    }
    summary.removed_triangles += clean_slivers(&mut mesh, options.stitch_tolerance);
    let after = analyze(&mesh);
    if after.shells.len() <= 1 {
        summary.union_skipped = 0;
    }
    summary.holes_left = after.holes.len();
    (mesh, summary)
}

// Only discard disconnected components with no surface, or an isolated
// single triangle. A small closed solid may be an intentional jewellery detail.
pub(super) fn discard_debris(mesh: &mut Mesh) -> usize {
    let r = analyze(mesh);
    if r.shells.len() < 2 {
        return 0;
    }
    let mut usable: Vec<_> = r.shells.iter().map(|s| s.triangles).collect();
    for &i in &r.degenerate_triangles {
        usable[r.triangle_shell[i as usize] as usize] -= 1;
    }
    let remove: Vec<_> = r.shells.iter().zip(usable).map(|(s, n)| n == 0 || s.triangles == 1).collect();
    let count = remove.iter().filter(|&&b| b).count();
    if count == 0 || count == remove.len() {
        return 0;
    }
    let mut shells = r.triangle_shell.into_iter();
    mesh.triangles.retain(|_| !remove[shells.next().unwrap() as usize]);
    compact(mesh);
    count
}

// Two solids sharing a triangulated face have two opposite walls there.
// Cancel both only if doing so actually improves topology without new holes.
fn cancel_internal_faces(mesh: &mut Mesh) -> usize {
    let before = analyze(mesh);
    if before.duplicate_triangles.is_empty() || before.non_manifold_edges.is_empty() {
        return 0;
    }
    let keys: FxHashSet<_> =
        before.duplicate_triangles.iter().map(|&i| triangle_key(mesh.triangles[i as usize])).collect();
    let mut pairs = FxHashMap::<_, u8>::default();
    for &t in &mesh.triangles {
        let key = triangle_key(t);
        if keys.contains(&key) {
            let [a, b, c] = t;
            *pairs.entry(key).or_default() |= if [a, b, c].min([b, c, a]).min([c, a, b]) == key { 1 } else { 2 };
        }
    }
    let mut candidate = mesh.clone();
    candidate.triangles.retain(|&t| pairs.get(&triangle_key(t)) != Some(&3));
    let n = mesh.triangles.len() - candidate.triangles.len();
    if n == 0 || candidate.triangles.is_empty() {
        return 0;
    }
    let after = analyze(&candidate);
    if after.open_edges.len() > before.open_edges.len() || score(&after) >= score(&before) {
        return 0;
    }
    compact(&mut candidate);
    *mesh = candidate;
    n
}

struct Body {
    mesh: Mesh,
    bounds: Aabb,
    volume: f64,
    shells: usize,
}

fn operand(mesh: &Mesh) -> Option<Manifold> {
    let positions: Vec<_> = mesh.positions.iter().flat_map(|p| p.as_dvec3().to_array()).collect();
    let indices: Vec<_> = mesh.triangles.iter().flatten().map(|&i| i as usize).collect();
    Manifold::new(&positions, &indices).ok()
}

fn union(a: &Body, b: &Body, tolerance: f32) -> Option<Body> {
    // Re-weld after rounding to STL precision. A valid f64 mesh can develop
    // coincident vertices and four-face edges in the actual exported file.
    let soup: Vec<_> = std::panic::catch_unwind(|| {
        let out = compute_boolean(&operand(&a.mesh)?, &operand(&b.mesh)?, OpType::Add).ok()?;
        Some(
            out.hs
                .as_chunks::<3>()
                .0
                .iter()
                .map(|h| [0, 1, 2].map(|i| Vec3::from_array(out.ps[h[i].tail].to_array().map(|x| x as f32))))
                .collect::<Vec<_>>(),
        )
    })
    .ok()??;
    if soup.is_empty() || soup.iter().flatten().any(|p| !p.is_finite()) {
        return None;
    }
    let mut mesh = Mesh::from_triangles(&soup);
    mesh.triangles.retain(|t| !is_collapsed(t));
    cancel_internal_faces(&mut mesh);
    remove_bad_triangles(&mut mesh);
    if tolerance > 0.0 {
        local::repair(&mut mesh, tolerance);
    }
    compact(&mut mesh);
    let r = analyze(&mesh);
    if !r.is_print_ready() || !r.duplicate_triangles.is_empty() || r.shells.len() >= a.shells + b.shells {
        return None;
    }
    let bounds = a.bounds.union(b.bounds);
    let eps = 1e-5 * bounds.size().max_element().max(1.0);
    if !bounds.min.abs_diff_eq(r.bounds.min, eps) || !bounds.max.abs_diff_eq(r.bounds.max, eps) {
        return None;
    }
    let volume: f64 = r.shells.iter().map(|s| s.signed_volume).sum();
    let slack = (a.volume + b.volume) * 1e-5;
    if !volume.is_finite() || volume + slack < a.volume.max(b.volume) || volume > a.volume + b.volume + slack {
        return None;
    }
    Some(Body { mesh, bounds: r.bounds, volume, shells: r.shells.len() })
}

fn append(dest: &mut Mesh, src: &Mesh) {
    let base = dest.positions.len() as u32;
    dest.positions.extend_from_slice(&src.positions);
    dest.triangles.extend(src.triangles.iter().map(|t| t.map(|i| i + base)));
}

// Divide spatially so hundreds of small settings do not each require a
// separate Boolean against the full, high-resolution band.
fn combine(mut bodies: Vec<Body>, tolerance: f32, failed: &mut usize) -> Body {
    if bodies.len() == 1 {
        return bodies.pop().unwrap();
    }
    let extent = Aabb::from_points(bodies.iter().map(|b| &b.bounds.min)).size();
    let axis = (0..3).max_by(|&i, &j| extent[i].total_cmp(&extent[j])).unwrap();
    bodies.sort_by(|a, b| a.bounds.center()[axis].total_cmp(&b.bounds.center()[axis]));
    let right = bodies.split_off(bodies.len() / 2);
    let mut a = combine(bodies, tolerance, failed);
    let b = combine(right, tolerance, failed);
    let overlap = a.bounds.max.min(b.bounds.max) - a.bounds.min.max(b.bounds.min);
    if overlap.min_element() >= 0.0 {
        if let Some(joined) = union(&a, &b, tolerance) {
            return joined;
        }
        *failed += 1;
    }
    append(&mut a.mesh, &b.mesh);
    a.bounds = a.bounds.union(b.bounds);
    a.volume += b.volume;
    a.shells += b.shells;
    a
}

pub(super) fn join_solids(mesh: &mut Mesh, summary: &mut Summary, tolerance: f32) {
    let report = analyze(mesh);
    if report.shells.len() < 2 {
        return;
    }
    let mut parts = vec![Vec::new(); report.shells.len()];
    for (tri, &id) in mesh.iter_triangles().zip(&report.triangle_shell) {
        parts[id as usize].push(tri);
    }
    let mut bodies = Vec::new();
    let mut untouched = Vec::new();
    for (shell, tris) in report.shells.iter().zip(parts) {
        if shell.closed && shell.consistent && shell.signed_volume > 0.0 {
            bodies.push(Body {
                mesh: Mesh::from_triangles(&tris),
                bounds: shell.bounds,
                volume: shell.signed_volume,
                shells: 1,
            });
        } else {
            untouched.extend(tris);
        }
    }
    if bodies.len() < 2 {
        return;
    }
    let n = bodies.len();
    let joined = combine(bodies, tolerance, &mut summary.union_skipped);
    if joined.shells >= n {
        return;
    }
    untouched.extend(joined.mesh.iter_triangles());
    let result = Mesh::from_triangles(&untouched);
    let after = analyze(&result);
    if score(&after) > score(&report) || after.shells.len() >= report.shells.len() {
        summary.union_skipped += 1;
        return;
    }
    summary.joined_shells = n - joined.shells;
    *mesh = result;
}

// A Boolean can leave pairs of almost identical vertices after f32 rounding.
// Collapse only interior edges satisfying the link condition. Do not move
// neighbouring faces through each other or merge two separate components.
fn clean_slivers(mesh: &mut Mesh, tolerance: f32) -> usize {
    if tolerance <= 0.0 {
        return 0;
    }
    let mut count = 0;
    for _ in 0..12 {
        let before = analyze(mesh);
        if before.degenerate_triangles.is_empty() {
            break;
        }
        let mut incident: FxHashMap<u32, Vec<usize>> = FxHashMap::default();
        for &id in &before.degenerate_triangles {
            for v in mesh.triangles[id as usize] {
                incident.entry(v).or_default();
            }
        }
        for (i, t) in mesh.triangles.iter().enumerate() {
            for v in t {
                if let Some(faces) = incident.get_mut(v) {
                    faces.push(i);
                }
            }
        }
        let mut out = mesh.clone();
        let mut busy = FxHashSet::default();
        let pos = |v: u32| mesh.positions[v as usize].as_dvec3();
        let normal = |[i, j, k]: [u32; 3]| (pos(j) - pos(i)).cross(pos(k) - pos(i));
        let neighbours = |v: u32| -> FxHashSet<u32> {
            incident[&v].iter().flat_map(|&i| mesh.triangles[i]).filter(|&u| u != v).collect()
        };
        'face: for &id in &before.degenerate_triangles {
            let [i, j, k] = mesh.triangles[id as usize];
            let mut edges = [(i, j), (j, k), (k, i)];
            edges.sort_by(|&(a, b), &(c, d)| {
                pos(a).distance_squared(pos(b)).total_cmp(&pos(c).distance_squared(pos(d)))
            });
            for (a, b) in edges {
                if a == b
                    || busy.contains(&a)
                    || busy.contains(&b)
                    || pos(a).distance(pos(b)) > f64::from(tolerance.min(0.01))
                {
                    continue;
                }
                let na = neighbours(a);
                let nb = neighbours(b);
                if na.intersection(&nb).count() != 2
                    || incident[&a].iter().filter(|&&i| mesh.triangles[i].contains(&b)).count() != 2
                {
                    continue;
                }
                if na.union(&nb).any(|v| busy.contains(v)) {
                    continue;
                }
                for (src, dst) in [(a, b), (b, a)] {
                    let moved = |t: [u32; 3]| t.map(|v| if v == src { dst } else { v });
                    if incident[&src].iter().any(|&i| {
                        let t = mesh.triangles[i];
                        if t.contains(&dst) {
                            return false;
                        }
                        let (n, m) = (normal(t), normal(moved(t)));
                        n.length() >= 2e-10 && (m.length() < 2e-10 || n.dot(m) <= 0.0)
                    }) {
                        continue;
                    }
                    for &f in &incident[&src] {
                        out.triangles[f] = moved(mesh.triangles[f]);
                    }
                    busy.extend(na.union(&nb).copied());
                    continue 'face;
                }
            }
        }
        if busy.is_empty() {
            break;
        }
        out.triangles.retain(|t| !is_collapsed(t));
        compact(&mut out);
        let after = analyze(&out);
        if after.shells.len() != before.shells.len()
            || score(&after) > score(&before)
            || after.duplicate_triangles.len() > before.duplicate_triangles.len()
            || after.degenerate_triangles.len() >= before.degenerate_triangles.len()
        {
            break;
        }
        count += mesh.triangles.len() - out.triangles.len();
        *mesh = out;
    }
    count
}

/// Close only the requested loop. Never commit a patch which damages a
/// neighbouring boundary or turns a warning into a topological defect.
pub fn fill_hole(input: &Mesh, index: usize) -> Result<(Mesh, Summary), &'static str> {
    let before = analyze(input);
    let hole = before.holes.get(index).ok_or("Delik artık bulunamıyor.")?;
    if !hole.closed || hole.vertices.len() < 3 {
        return Err("Sınır kapalı bir halka oluşturmuyor. Önce açık uçları onarın.");
    }
    let mut mesh = input.clone();
    let mut existing = Existing::around(input, &before);
    for loop_ in simple_loops(&hole.vertices) {
        if loop_.len() <= MAX_TRIANGULATED_HOLE {
            triangulate_min_area(&mut mesh, &loop_, &mut existing);
        } else {
            // For long, ordered rims the centre fan must stay inside the rim.
            let start = mesh.triangles.len();
            fan(&mut mesh, &loop_);
            let normals: Vec<_> = (start..mesh.triangles.len())
                .map(|i| {
                    let [a, b, c] = mesh.triangle(i).map(|p| p.as_dvec3());
                    (b - a).cross(c - a)
                })
                .collect();
            let axis: DVec3 = normals.iter().copied().sum();
            if normals.iter().any(|n| n.dot(axis) <= 0.0) {
                return Err("Deliğin biçimi merkezden kapatmaya uygun değil. Model değiştirilmedi.");
            }
        }
    }
    let added = mesh.triangles.len() - input.triangles.len();
    let after = analyze(&mesh);
    if added == 0
        || after.open_edges.len() + hole.vertices.len() != before.open_edges.len()
        || after.non_manifold_edges.len() > before.non_manifold_edges.len()
        || after.flipped_edges.len() > before.flipped_edges.len()
        || after.duplicate_triangles.len() > before.duplicate_triangles.len()
        || after.degenerate_triangles.len() > before.degenerate_triangles.len()
    {
        return Err("Yeni yüzler başka bir hata oluşturuyor. Model değiştirilmedi.");
    }
    let mut s =
        Summary { holes_filled: 1, holes_left: after.holes.len(), added_triangles: added, ..Default::default() };
    if after.shells[hole.shell as usize].is_inverted() {
        for (t, &id) in mesh.triangles.iter_mut().zip(&after.triangle_shell) {
            if id == hole.shell {
                t.swap(1, 2);
            }
        }
        s.inverted_shells_fixed = 1;
    }
    Ok((mesh, s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mesh_core::primitives::cuboid;

    fn soup(parts: &[Mesh]) -> Mesh {
        Mesh::from_triangles(&parts.iter().flat_map(Mesh::iter_triangles).collect::<Vec<_>>())
    }
    fn cube(x: f32) -> Mesh {
        let p = Vec3::X * x;
        cuboid(p, p + Vec3::ONE)
    }
    fn check_volume(mesh: &Mesh, expected: f64, shells: usize) {
        let saved = soup(std::slice::from_ref(mesh));
        let report = analyze(&saved);
        assert!(report.is_print_ready());
        assert_eq!(report.shells.len(), shells);
        let volume: f64 = report.shells.iter().map(|s| s.signed_volume).sum();
        assert!((volume - expected).abs() < 1e-5, "{volume} instead of {expected}");
    }

    #[test]
    fn unions_intersections_and_removes_enclosed_shells() {
        let tiny = cuboid(Vec3::splat(0.1), Vec3::splat(0.2));
        let input = soup(&[cube(0.0), cube(0.5), tiny]);
        let (fixed, s) = autofix(&input, &Options::default());
        assert_eq!(s.joined_shells, 2);
        check_volume(&fixed, 1.5, 1);
        assert!(!autofix(&fixed, &Options::default()).1.changed());
    }

    #[test]
    fn shared_wall_does_not_remain_inside() {
        let input = soup(&[cube(0.0), cube(1.0)]);
        let (fixed, _) = autofix(&input, &Options::default());
        check_volume(&fixed, 2.0, 1);
        assert!((analyze(&fixed).area - 10.0).abs() < 1e-6);
    }

    #[test]
    fn preserves_detached_details_and_drops_stray_face() {
        let detail = cuboid(Vec3::splat(2.0), Vec3::splat(2.01));
        let mut debris = cube(4.0);
        debris.triangles.truncate(1);
        let input = soup(&[cube(0.0), detail, debris]);
        let (fixed, s) = autofix(&input, &Options::default());
        assert_eq!(s.discarded_shells, 1);
        check_volume(&fixed, 1.000001, 2);
        assert_eq!(analyze(&input).shells.len(), 3);
    }

    #[test]
    fn manual_patch_closes_only_the_selected_boundary() {
        let mut mesh = cube(0.0);
        mesh.triangles.drain(0..4);
        let before = analyze(&mesh);
        assert_eq!(before.holes.len(), 2);
        let (fixed, summary) = fill_hole(&mesh, 1).unwrap();
        assert_eq!(summary.holes_left, 1);
        assert_eq!(analyze(&fixed).holes[0].center, before.holes[0].center);
        assert!(fill_hole(&fixed, 1).is_err());
        check_volume(&fill_hole(&fixed, 0).unwrap().0, 1.0, 1);
        let options = Options { fill_holes: false, ..Default::default() };
        assert_eq!(analyze(&autofix(&mesh, &options).0).holes.len(), 2);
    }
}
