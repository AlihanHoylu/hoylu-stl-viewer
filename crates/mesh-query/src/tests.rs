use super::*;
use mesh_core::primitives::{cuboid, sphere, torus};

/// SplitMix64: deterministic test input without a dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn f(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn point(&mut self, lo: f32, hi: f32) -> Vec3 {
        Vec3::new(self.f(lo, hi), self.f(lo, hi), self.f(lo, hi))
    }

    fn dir(&mut self) -> Vec3 {
        loop {
            let v = self.point(-1.0, 1.0);
            if (0.01..=1.0).contains(&v.length_squared()) {
                return v.normalize();
            }
        }
    }
}

/// A random soup of small triangles, plus a torus and a sphere.
fn scenes() -> Vec<Mesh> {
    let mut rng = Rng(7);
    let mut soup = Vec::new();
    for _ in 0..300 {
        let a = rng.point(-20.0, 20.0);
        soup.push([a, a + rng.point(-3.0, 3.0), a + rng.point(-3.0, 3.0)]);
    }
    vec![
        Mesh::from_triangles(&soup),
        torus(Vec3::ZERO, 10.0, 2.0, 64, 24),
        sphere(Vec3::new(1.0, -2.0, 3.0), 6.0, 40, 20),
    ]
}

fn brute_ray(mesh: &Mesh, o: Vec3, d: Vec3) -> Option<(f32, u32)> {
    (0..mesh.triangles.len())
        .filter_map(|i| geometry::ray_triangle(o, d, &mesh.triangle(i)).map(|(t, _)| (t, i as u32)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

#[test]
fn ray_hits_match_brute_force() {
    let mut rng = Rng(1);
    for mesh in scenes() {
        let bvh = Bvh::new(&mesh);
        for _ in 0..2000 {
            let (o, d) = (rng.point(-25.0, 25.0), rng.dir());
            let got = bvh.ray(o, d, f32::INFINITY).map(|h| h.t);
            let want = brute_ray(&mesh, o, d).map(|h| h.0);
            match (got, want) {
                (Some(g), Some(w)) => assert!((g - w).abs() < 1e-4, "{g} vs {w}"),
                (None, None) => {}
                other => panic!("{other:?} for {o} {d}"),
            }
            assert_eq!(bvh.ray_any(o, d, f32::INFINITY), want.is_some());
            if let Some(w) = want {
                assert!(!bvh.ray_any(o, d, w * 0.999 - 1e-4) || brute_ray(&mesh, o, d).is_some_and(|h| h.0 < w));
            }
        }
    }
}

#[test]
fn all_hits_match_brute_force() {
    let mut rng = Rng(8);
    for mesh in scenes() {
        let bvh = Bvh::new(&mesh);
        for _ in 0..500 {
            let (o, d) = (rng.point(-25.0, 25.0), rng.dir());
            let got: Vec<f32> = bvh.ray_hits(o, d, 30.0).iter().map(|h| h.t).collect();
            let mut want: Vec<f32> = (0..mesh.triangles.len())
                .filter_map(|i| geometry::ray_triangle(o, d, &mesh.triangle(i)).map(|h| h.0))
                .filter(|&t| t <= 30.0)
                .collect();
            want.sort_by(f32::total_cmp);
            assert_eq!(got.len(), want.len());
            assert!(got.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-5));
        }
    }
}

#[test]
fn exit_distance_treats_overlapping_shells_as_one_solid() {
    // A 1 mm bead half sunk into a 4 mm block: from the bead's bottom face
    // straight up, the material only ends at the top of the block.
    let mut parts = cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 4.0));
    let bead = cuboid(Vec3::new(4.0, 4.0, -0.5), Vec3::new(5.0, 5.0, 0.5));
    let base = parts.positions.len() as u32;
    parts.positions.extend(&bead.positions);
    parts.triangles.extend(bead.triangles.iter().map(|t| t.map(|v| v + base)));
    let bvh = Bvh::new(&parts);
    let start = Vec3::new(4.5, 4.5, -0.5 + 1e-4);
    let d = bvh.exit_distance(start, Vec3::Z, 100.0).unwrap();
    assert!((d - 4.5).abs() < 1e-3, "{d}");
    // Through the diagonal of the bead's top face: two triangles, one crossing.
    assert_eq!(bvh.ray_hits(start, Vec3::Z, 100.0).len(), 4);
    // Only the bead's own shell would say 1 mm.
    assert!((bvh.ray(start, Vec3::Z, 100.0).unwrap().t - 0.5).abs() < 1e-3);
}

#[test]
fn closest_points_match_brute_force() {
    let mut rng = Rng(2);
    for mesh in scenes() {
        let bvh = Bvh::new(&mesh);
        for _ in 0..2000 {
            let p = rng.point(-25.0, 25.0);
            let want = (0..mesh.triangles.len())
                .map(|i| p.distance(closest_on_triangle(p, &mesh.triangle(i))))
                .fold(f32::INFINITY, f32::min);
            let got = bvh.closest_point(p, f32::INFINITY).unwrap();
            assert!((got.distance - want).abs() < 1e-4, "{} vs {want}", got.distance);
            assert!((got.point.distance(p) - got.distance).abs() < 1e-4);
            // A limit below the true distance finds nothing.
            assert!(bvh.closest_point(p, want * 0.99 - 1e-3).is_none());
        }
    }
}

#[test]
fn segment_distances_match_brute_force() {
    let mut rng = Rng(3);
    for mesh in scenes() {
        let bvh = Bvh::new(&mesh);
        for _ in 0..1000 {
            let a = rng.point(-25.0, 25.0);
            let b = a + rng.dir() * rng.f(0.0, 15.0);
            let want = (0..mesh.triangles.len())
                .map(|i| geometry::segment_triangle(a, b, &mesh.triangle(i)).0.sqrt())
                .fold(f32::INFINITY, f32::min);
            let got = bvh.segment_distance(a, b, f32::INFINITY).unwrap();
            assert!((got.distance - want).abs() < 1e-4, "{} vs {want}", got.distance);
            assert!((got.on_segment.distance(got.on_mesh) - got.distance).abs() < 1e-3);
            for r in [want * 0.9, want * 1.1 + 1e-3] {
                assert_eq!(bvh.capsule_hits(a, b, r), r >= want, "r {r} want {want}");
            }
        }
    }
}

#[test]
fn segment_triangle_distance_is_the_true_minimum() {
    // Check the exact routine against dense sampling of both shapes.
    let mut rng = Rng(4);
    for _ in 0..300 {
        let tri = [rng.point(-2.0, 2.0), rng.point(-2.0, 2.0), rng.point(-2.0, 2.0)];
        let (p, q) = (rng.point(-3.0, 3.0), rng.point(-3.0, 3.0));
        let exact = geometry::segment_triangle(p, q, &tri).0.sqrt();
        let mut sampled = f32::INFINITY;
        for i in 0..=60 {
            let s = p + (q - p) * (i as f32 / 60.0);
            sampled = sampled.min(s.distance(closest_on_triangle(s, &tri)));
        }
        assert!(exact <= sampled + 1e-4, "{exact} > {sampled}");
        assert!(sampled - exact < 0.1, "{exact} far below {sampled}");
    }
}

#[test]
fn inside_test_on_closed_meshes() {
    let ball = sphere(Vec3::ZERO, 5.0, 48, 24);
    let bvh = Bvh::new(&ball);
    let mut rng = Rng(5);
    for _ in 0..2000 {
        let p = rng.point(-7.0, 7.0);
        let r = p.length();
        if r < 4.8 {
            assert!(bvh.contains(p), "{p} should be inside");
        } else if r > 5.05 {
            assert!(!bvh.contains(p), "{p} should be outside");
        }
    }
    let ring = Bvh::new(&torus(Vec3::ZERO, 10.0, 2.0, 64, 24));
    assert!(ring.contains(Vec3::new(10.0, 0.0, 0.0)));
    assert!(!ring.contains(Vec3::ZERO), "the hole of the ring is outside");
    let cube = Bvh::new(&cuboid(Vec3::ZERO, Vec3::ONE));
    assert!(cube.contains(Vec3::splat(0.5)));
    assert!(!cube.contains(Vec3::splat(1.5)));
}

#[test]
fn hits_report_the_side_and_the_mesh_triangle() {
    let cube = cuboid(Vec3::ZERO, Vec3::ONE);
    let bvh = Bvh::new(&cube);
    let from_below = bvh.ray(Vec3::new(0.3, 0.4, -1.0), Vec3::Z, 10.0).unwrap();
    assert!(from_below.front && (from_below.t - 1.0).abs() < 1e-6);
    assert!(cube.triangles[from_below.triangle as usize].iter().all(|&v| cube.positions[v as usize].z == 0.0));
    let from_inside = bvh.ray(Vec3::splat(0.5), Vec3::Z, 10.0).unwrap();
    assert!(!from_inside.front && (from_inside.t - 0.5).abs() < 1e-6);
    assert!(bvh.ray(Vec3::new(0.3, 0.4, -1.0), Vec3::Z, 0.5).is_none(), "beyond max_t");
}

#[test]
fn empty_mesh_answers_nothing() {
    let bvh = Bvh::new(&Mesh::default());
    assert!(bvh.is_empty());
    assert!(bvh.ray(Vec3::ZERO, Vec3::Z, 1.0).is_none());
    assert!(bvh.closest_point(Vec3::ZERO, f32::INFINITY).is_none());
    assert!(!bvh.capsule_hits(Vec3::ZERO, Vec3::Z, 1.0));
    assert!(!bvh.contains(Vec3::ZERO));
}

/// `cargo test -p mesh-query --release -- --ignored --nocapture`
#[test]
#[ignore]
fn timings_on_a_large_ring() {
    let ring = torus(Vec3::ZERO, 10.0, 2.0, 750, 200);
    let start = std::time::Instant::now();
    let bvh = Bvh::new(&ring);
    println!("{} triangles: build {:?}", ring.triangles.len(), start.elapsed());
    let mut rng = Rng(6);
    let queries: Vec<(Vec3, Vec3)> = (0..100_000).map(|_| (rng.point(-14.0, 14.0), rng.dir())).collect();
    let start = std::time::Instant::now();
    let hits = queries.iter().filter(|(o, d)| bvh.ray(*o, *d, f32::INFINITY).is_some()).count();
    println!("100k rays: {:?} ({hits} hits)", start.elapsed());
    let start = std::time::Instant::now();
    let near = queries.iter().filter(|(o, _)| bvh.closest_point(*o, 1.0).is_some()).count();
    println!("100k closest points within 1 mm: {:?} ({near} found)", start.elapsed());
    let start = std::time::Instant::now();
    let touching = queries.iter().filter(|(o, d)| bvh.capsule_hits(*o, *o + *d * 5.0, 0.5)).count();
    println!("100k capsules 5 mm × r 0.5 mm: {:?} ({touching} touching)", start.elapsed());
}
