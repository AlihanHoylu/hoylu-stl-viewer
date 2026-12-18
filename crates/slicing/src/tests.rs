use super::*;
use mesh_core::primitives::{cuboid, sphere, torus};

fn grid_for(mesh: &Mesh, pitch: f32) -> LayerGrid {
    LayerGrid::covering(mesh.bounds(), Vec2::splat(pitch), 2)
}

/// Area in mm² of one layer at height `z`.
fn area_at(mesh: &Mesh, pitch: f32, z: f32) -> f32 {
    let grid = grid_for(mesh, pitch);
    let slicer = Slicer::new(mesh, grid, vec![z]);
    slicer.slice(0).count() as f32 * grid.pixel_area()
}

/// A mesh made of several meshes, one shell each.
fn merge(parts: &[Mesh]) -> Mesh {
    let mut out = Mesh::default();
    for p in parts {
        let base = out.positions.len() as u32;
        out.positions.extend(&p.positions);
        out.triangles.extend(p.triangles.iter().map(|t| t.map(|v| v + base)));
    }
    out
}

fn flipped(mut m: Mesh) -> Mesh {
    for t in &mut m.triangles {
        t.swap(1, 2);
    }
    m
}

#[test]
fn grid_is_aligned_to_the_plate() {
    let b = Aabb { min: Vec3::new(0.12, -1.0, 0.0), max: Vec3::new(1.0, 1.04, 1.0) };
    let g = LayerGrid::covering(b, Vec2::splat(0.05), 1);
    assert!((g.origin.x - 0.05).abs() < 1e-6 && (g.origin.y + 1.05).abs() < 1e-6, "{:?}", g.origin);
    assert_eq!((g.width, g.height), (20, 43));
    assert_eq!(g.pixel(g.center(3, 7)), Some((3, 7)));
    assert_eq!(g.pixel(Vec2::new(-5.0, 0.0)), None);
}

#[test]
fn layers_start_on_the_plate() {
    assert_eq!(layer_centers(0.0, 0.1, 0.05), vec![0.025, 0.075]);
    assert_eq!(layer_centers(0.06, 0.12, 0.05), vec![0.075, 0.125]);
    assert_eq!(layer_centers(0.0, 0.0, 0.05), Vec::<f32>::new());
}

#[test]
fn box_section_matches_its_area() {
    let cube = cuboid(Vec3::new(0.013, 0.021, 0.0), Vec3::new(10.013, 6.021, 4.0));
    let area = area_at(&cube, 0.05, 2.0);
    // Within one pixel row around the perimeter.
    assert!((area - 60.0).abs() <= 32.0 * 0.05, "{area}");
    // Outside the height range the layer is empty.
    assert_eq!(area_at(&cube, 0.05, 4.5), 0.0);
}

#[test]
fn sphere_sections_match_circles() {
    let r = 5.0;
    let ball = sphere(Vec3::new(0.0, 0.0, r), r, 128, 64);
    for z in [0.5, 2.0, 5.0, 8.7] {
        let rz = (r * r - (z - r) * (z - r)).sqrt();
        let want = std::f32::consts::PI * rz * rz;
        let got = area_at(&ball, 0.025, z);
        // The tessellation is slightly inside the true sphere, plus a pixel
        // row of raster error around the perimeter.
        let tolerance = 0.01 * want + 2.0 * std::f32::consts::PI * rz * 0.025;
        assert!((got - want).abs() <= tolerance, "z {z}: {got} vs {want}");
    }
}

#[test]
fn overlapping_shells_print_as_their_union() {
    let a = cuboid(Vec3::ZERO, Vec3::new(4.0, 4.0, 2.0));
    let b = cuboid(Vec3::new(2.0, 2.0, 0.0), Vec3::new(6.0, 6.0, 2.0));
    let area = area_at(&merge(&[a, b]), 0.05, 1.0);
    assert!((area - 28.0).abs() < 0.5, "{area}");
}

#[test]
fn inward_shell_cuts_a_hole() {
    let outer = cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 3.0));
    let void = flipped(cuboid(Vec3::new(3.0, 3.0, 1.0), Vec3::new(7.0, 7.0, 2.0)));
    let hollow = merge(&[outer, void]);
    let grid = grid_for(&hollow, 0.05);
    let slicer = Slicer::new(&hollow, grid, vec![0.5, 1.5]);
    let (solid, holed) = (slicer.slice(0), slicer.slice(1));
    assert!((solid.count() as f32 * grid.pixel_area() - 100.0).abs() < 1.0);
    assert!((holed.count() as f32 * grid.pixel_area() - 84.0).abs() < 1.0);
    let (cx, cy) = grid.pixel(Vec2::splat(5.0)).unwrap();
    assert!(solid.get(cx, cy) && !holed.get(cx, cy));
    let parts = components(&holed, Connectivity::Four);
    assert_eq!(parts.len(), 1, "a frame is one region");
}

#[test]
fn ring_section_is_an_annulus() {
    let ring = torus(Vec3::new(0.0, 0.0, 2.0), 10.0, 2.0, 160, 48);
    let grid = grid_for(&ring, 0.05);
    let slicer = Slicer::new(&ring, grid, vec![2.0]);
    let layer = slicer.slice(0);
    let want = std::f32::consts::PI * (12.0f32 * 12.0 - 8.0 * 8.0);
    let got = layer.count() as f32 * grid.pixel_area();
    assert!((got - want).abs() / want < 0.02, "{got} vs {want}");
    let (cx, cy) = grid.pixel(Vec2::ZERO).unwrap();
    assert!(!layer.get(cx, cy), "the middle of the ring is empty");
}

#[test]
fn parallel_slicing_matches_single_layers() {
    let ring = torus(Vec3::new(0.0, 0.0, 2.0), 10.0, 2.0, 96, 32);
    let grid = grid_for(&ring, 0.1);
    let slicer = Slicer::new(&ring, grid, layer_centers(0.0, 4.0, 0.1));
    let counts = slicer.map_layers(|_, mask| mask.count());
    assert_eq!(counts.len(), 40);
    for (k, &c) in counts.iter().enumerate() {
        assert_eq!(c, slicer.slice(k).count());
    }
    // Symmetric about the ring's mid plane.
    for k in 0..20 {
        assert!(counts[k].abs_diff(counts[39 - k]) <= counts[k] / 50 + 4, "{k}: {counts:?}");
    }
}

fn mask_from(rows: &[&str]) -> LayerMask {
    // Row 0 is the bottom row, as on the plate.
    let mut m = LayerMask::new(rows[0].len(), rows.len());
    for (y, row) in rows.iter().rev().enumerate() {
        for (x, c) in row.chars().enumerate() {
            m.set(x, y, c == '#');
        }
    }
    m
}

#[test]
fn components_follow_the_connectivity() {
    let m = mask_from(&["#..##", ".#..#", "....#", "##..."]);
    let four = components(&m, Connectivity::Four);
    let eight = components(&m, Connectivity::Eight);
    assert_eq!(four.len(), 4);
    assert_eq!(eight.len(), 3, "the diagonal pair joins");
    let areas: usize = four.stats.iter().map(|s| s.area).sum();
    assert_eq!(areas, m.count());
}

#[test]
fn a_u_shape_that_joins_late_is_one_component() {
    let m = mask_from(&["#####", "#...#", "#...#", "#...#"]);
    let c = components(&m, Connectivity::Four);
    assert_eq!(c.len(), 1);
    let s = c.stats[0];
    assert_eq!((s.area, s.min, s.max), (11, (0, 0), (4, 3)));
    assert!((s.centroid.0 - 2.0).abs() < 1e-9);
    // The bottom-left run comes first, so the labels follow the first pixel.
    let two = mask_from(&["...##", "##..."]);
    let c = components(&two, Connectivity::Four);
    assert_eq!(c.stats[0].min, (0, 0));
    assert_eq!(c.stats[1].min, (3, 1));
}

#[test]
fn overlap_counts_pixels_on_the_layer_below() {
    let upper = mask_from(&["##..##", "##..##"]);
    let lower = mask_from(&["#.....", "#....."]);
    let c = components(&upper, Connectivity::Four);
    assert_eq!(c.overlap(&lower), vec![2, 0]);
    assert_eq!(c.mask_of(1, 6, 2).count(), 4);
}

#[test]
fn distance_transform_matches_brute_force() {
    let (w, h) = (37, 23);
    let mut m = LayerMask::new(w, h);
    let mut seed = 11u64;
    for y in 0..h {
        for x in 0..w {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            m.set(x, y, seed >> 61 == 0);
        }
    }
    let pitch = Vec2::new(0.05, 0.03);
    for target in [true, false] {
        let d = distance_to(&m, target, pitch);
        for y in 0..h {
            for x in 0..w {
                let mut best = f32::INFINITY;
                for v in 0..h {
                    for u in 0..w {
                        if m.get(u, v) == target {
                            let dx = (x as f32 - u as f32) * pitch.x;
                            let dy = (y as f32 - v as f32) * pitch.y;
                            best = best.min((dx * dx + dy * dy).sqrt());
                        }
                    }
                }
                assert!((d[y * w + x] - best).abs() < 1e-5, "({x},{y}) {target}: {} vs {best}", d[y * w + x]);
            }
        }
    }
    let empty = LayerMask::new(4, 3);
    assert!(distance_to(&empty, true, pitch).iter().all(|d| d.is_infinite()));
}

#[test]
fn ridge_runs_along_the_middle_of_a_bar() {
    // A bar 41 × 11 pixels: the axis is the middle row.
    let mut m = LayerMask::new(45, 15);
    for y in 2..13 {
        m.set_range(y, 2, 43);
    }
    let inside = distance_to(&m, false, Vec2::splat(0.1));
    let axis = ridge(&m, &inside, 0.25);
    for x in 8..37 {
        assert!(axis.get(x, 7), "middle row at {x}");
        for y in [3, 4, 5, 9, 10, 11] {
            assert!(!axis.get(x, y), "off-axis pixel ({x},{y})");
        }
    }
}

/// `cargo test -p slicing --release -- --ignored --nocapture`
#[test]
#[ignore]
fn timings_on_a_large_part() {
    let ball = sphere(Vec3::new(0.0, 0.0, 12.5), 12.5, 600, 250);
    let grid = grid_for(&ball, 0.025);
    let heights = layer_centers(0.0, 25.0, 0.025);
    let start = std::time::Instant::now();
    let slicer = Slicer::new(&ball, grid, heights);
    let index = start.elapsed();
    let start = std::time::Instant::now();
    let stats = slicer.map_layers(|_, mask| {
        let parts = components(&mask, Connectivity::Four);
        (mask.count(), parts.len())
    });
    let pixels: usize = stats.iter().map(|s| s.0).sum();
    println!(
        "{} triangles, {} layers of {}×{} px: index {index:?}, slice + components {:?} ({pixels} px set)",
        ball.triangles.len(),
        slicer.len(),
        grid.width,
        grid.height,
        start.elapsed()
    );
    let mid = slicer.slice(slicer.len() / 2);
    let start = std::time::Instant::now();
    let _ = distance_to(&mid, true, grid.pitch);
    println!("distance transform of one {}×{} layer: {:?}", grid.width, grid.height, start.elapsed());
}
