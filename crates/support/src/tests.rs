use super::*;
use mesh_core::glam::Vec2;
use mesh_core::primitives::{cuboid, sphere, torus};

fn profile() -> Profile {
    profile::tests::starting()
}

fn merge(parts: &[Mesh]) -> Mesh {
    let mut out = Mesh::default();
    for p in parts {
        let base = out.positions.len() as u32;
        out.positions.extend(&p.positions);
        out.triangles.extend(p.triangles.iter().map(|t| t.map(|v| v + base)));
    }
    out
}

fn analyse(mesh: &Mesh, rx: f32) -> ModelAnalysis {
    let p = profile();
    let (prepared, _) = prepare(mesh, rx, 0.0, p.supports.elevation);
    analyze(&prepared, &p).expect("analysis")
}

fn ring() -> Mesh {
    torus(Vec3::ZERO, 10.0, 2.0, 96, 32)
}

#[test]
fn prepare_lifts_and_centres_the_model() {
    let (m, t) = prepare(&cuboid(Vec3::new(5.0, 5.0, 5.0), Vec3::new(7.0, 9.0, 6.0)), 90.0, 0.0, 3.0);
    let b = m.bounds();
    assert!((b.min.z - 3.0).abs() < 1e-5);
    assert!(b.center().truncate().length() < 1e-5);
    // Turned about X: the 4 mm Y extent is now the height.
    assert!((b.size().z - 4.0).abs() < 1e-5 && (b.size().y - 1.0).abs() < 1e-5, "{:?}", b.size());
    assert!(t.transform_point3(Vec3::new(6.0, 7.0, 5.5)).distance(b.center()) < 1e-4);
}

#[test]
fn ring_lying_flat_is_recognised_and_supported_along_its_bottom() {
    let a = analyse(&ring(), 0.0);
    let frame = a.features.ring.as_ref().expect("a torus is a ring");
    assert!(Vec3::from(frame.axis).z.abs() > 0.99, "{:?}", frame.axis);
    assert!((frame.inner_radius - 8.0).abs() < 0.3, "{}", frame.inner_radius);
    assert!((frame.band_radius - 12.0).abs() < 0.3, "{}", frame.band_radius);
    assert!(frame.head_sectors.is_empty(), "a plain band has no head");
    for class in [SurfaceClass::RingInner, SurfaceClass::RingOuter, SurfaceClass::RingSide] {
        assert!(a.features.class_area_mm2.iter().any(|(c, area)| *c == class && *area > 1.0), "{class:?}");
    }
    // The bottom of the tube is one annular island on the first layer.
    let islands = &a.layers.islands;
    assert_eq!(islands.len(), 1, "{islands:?}");
    let island = &islands[0];
    assert_eq!(island.layer, 0);
    assert!((8..=30).contains(&island.samples.len()), "{}", island.samples.len());
    for s in &island.samples {
        let r = Vec2::from(*s).length();
        assert!((8.5..=11.5).contains(&r), "sample at radius {r}");
    }
    // The lower half of the tube grows outwards and inwards past each layer.
    assert!(!a.layers.rim.is_empty());
}

#[test]
fn standing_ring_needs_support_under_the_top_of_its_hole() {
    let a = analyse(&ring(), 90.0);
    let frame = a.features.ring.as_ref().expect("still a ring");
    assert!(Vec3::from(frame.axis).y.abs() > 0.99, "{:?}", frame.axis);
    let islands = &a.layers.islands;
    assert_eq!(islands.len(), 1, "only the very bottom starts unsupported: {islands:?}");
    assert_eq!(islands[0].kind, RegionKind::Small);
    // The hole closes 20 mm up: its roof overhangs.
    let elevation = profile().supports.elevation;
    let roof = |layer: u32, xy: [f32; 2]| {
        let z = a.layers.heights[layer as usize] - elevation;
        (17.0..=20.5).contains(&z) && xy[0].abs() < 4.0
    };
    let under_roof = a.layers.rim.iter().filter(|r| roof(r.layer, r.xy)).count()
        + a.layers
            .peninsulas
            .iter()
            .flat_map(|p| p.samples.iter().map(move |s| (p.layer, *s)))
            .filter(|(l, s)| roof(*l, *s))
            .count();
    assert!(under_roof > 0, "no demand under the roof of the hole");
}

#[test]
fn cube_needs_a_spread_of_supports_on_its_base_only() {
    let a = analyse(&cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 5.0)), 0.0);
    assert!(a.features.ring.is_none());
    assert_eq!(a.layers.islands.len(), 1);
    let island = &a.layers.islands[0];
    assert_eq!(island.kind, RegionKind::Thick);
    assert!((4..=16).contains(&island.samples.len()), "{}", island.samples.len());
    assert!((island.area_mm2 - 100.0).abs() < 2.0);
    assert!(
        a.layers.rim.is_empty(),
        "vertical walls do not overhang: {:?}",
        &a.layers.rim[..a.layers.rim.len().min(3)]
    );
    assert!(a.layers.peninsulas.is_empty());
    assert_eq!(a.features.local_minima.len(), 1, "{:?}", a.features.local_minima);
}

#[test]
fn a_shelf_on_a_post_is_a_peninsula() {
    let post = cuboid(Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 5.0));
    let shelf = cuboid(Vec3::new(-5.0, -5.0, 4.9), Vec3::new(5.0, 5.0, 6.0));
    let a = analyse(&merge(&[post, shelf]), 0.0);
    assert_eq!(a.layers.islands.len(), 1, "the post's foot");
    let elevation = profile().supports.elevation;
    let p = &a.layers.peninsulas;
    assert!(!p.is_empty());
    for region in p {
        assert!((a.layers.heights[region.layer as usize] - elevation - 4.9).abs() < 0.05);
        // Only what reaches beyond the self-supporting distance from the post.
        for s in &region.samples {
            assert!(s[0].abs().max(s[1].abs()) > 1.0 + 1.0, "{s:?}");
        }
    }
    let area: f32 = p.iter().map(|r| r.area_mm2).sum();
    // 10 × 10 shelf minus the post grown by 1.5 mm (a rounded square).
    assert!((70.0..=90.0).contains(&area), "{area}");
}

#[test]
fn separate_floating_parts_are_separate_islands() {
    let low = cuboid(Vec3::ZERO, Vec3::splat(2.0));
    let high = cuboid(Vec3::new(5.0, 0.0, 3.0), Vec3::new(7.0, 2.0, 5.0));
    let a = analyse(&merge(&[low, high]), 0.0);
    let layers: Vec<u32> = a.layers.islands.iter().map(|i| i.layer).collect();
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0], 0);
    assert!((a.layers.heights[layers[1] as usize] - profile().supports.elevation - 3.0).abs() < 0.05);
}

#[test]
fn links_connect_each_layer_to_the_one_below() {
    let a = analyse(&cuboid(Vec3::ZERO, Vec3::new(3.0, 3.0, 1.0)), 0.0);
    let layers = a.layers.heights.len() as u32;
    assert_eq!(a.layers.links.len() as u32, layers - 1);
    assert!(a.layers.links.iter().enumerate().all(|(i, l)| l.layer == i as u32 + 1 && l.upper == 0 && l.lower == 0));
}

#[test]
fn analysis_is_deterministic() {
    let mesh = merge(&[ring(), sphere(Vec3::new(0.0, 0.0, 6.0), 2.0, 32, 16)]);
    let once = serde_json::to_string(&analyse(&mesh, 30.0).layers).unwrap();
    let again = serde_json::to_string(&analyse(&mesh, 30.0).layers).unwrap();
    assert_eq!(once, again);
}

#[test]
fn balanced_edge_contact_can_be_supported_without_repair() {
    let a = cuboid(Vec3::ZERO, Vec3::ONE);
    let b = cuboid(Vec3::new(1.0, 1.0, 0.0), Vec3::new(2.0, 2.0, 1.0));
    let soup: Vec<_> = a.iter_triangles().chain(b.iter_triangles()).collect();
    let mesh = Mesh::from_triangles(&soup);
    let report = check_mesh(&mesh);
    assert!(!report.is_print_ready());
    assert_eq!(report.non_manifold_edges.len(), 1);
    assert_eq!(report.unbalanced_edges, 0);
    let p = profile();
    assert!(check_model(&report, &p).is_ok());
    let (prepared, _) = prepare(&mesh, 0.0, 0.0, p.supports.elevation);
    assert!(!generate(&prepared, &p).unwrap().struts.is_empty());
}

#[test]
fn duplicate_face_is_filtered_on_a_copy_without_hiding_other_defects() {
    let p = profile();
    let mut mesh = cuboid(Vec3::ZERO, Vec3::ONE);
    let [a, b, c] = mesh.triangles[0];
    mesh.triangles.push([b, c, a]);
    let report = check_mesh(&mesh);
    assert_eq!(report.unbalanced_edges, 3);
    assert!(retry_without_duplicates(&report));
    let (mut prepared, _) = prepare(&mesh, 0.0, 0.0, p.supports.elevation);
    remove_repeated_faces(&mut prepared);
    assert_eq!(mesh.triangles.len(), 13);
    assert_eq!(prepared.triangles.len(), 12);
    assert!(check_model(&check_mesh(&prepared), &p).is_ok());
    prepared.triangles.push([a, c, b]);
    remove_repeated_faces(&mut prepared);
    assert_eq!(prepared.triangles.len(), 13);
    let preview = generate(&prepared, &p).expect("orange warnings still allow supports");
    assert_eq!(preview.placement.analysis.unbalanced_edges, 3);
    assert!(!preview.validation.ok);
    mesh.triangles.remove(6);
    assert!(!retry_without_duplicates(&check_mesh(&mesh)));
}

#[test]
fn open_meshes_are_refused() {
    let mut open = cuboid(Vec3::ZERO, Vec3::ONE);
    open.triangles.pop();
    let p = profile();
    match analyze(&open, &p) {
        Err(SupportError::NotPrintReady { open_edges, .. }) => assert!(open_edges > 0),
        other => panic!("{other:?}"),
    }
    assert!(analyze(&Mesh::default(), &p).is_err());
}

#[test]
fn a_sphere_has_one_local_minimum_and_thin_plates_are_found() {
    let a = analyse(&sphere(Vec3::ZERO, 3.0, 48, 24), 0.0);
    assert_eq!(a.features.local_minima.len(), 1);
    let plate = cuboid(Vec3::ZERO, Vec3::new(8.0, 8.0, 0.3));
    let a = analyse(&plate, 0.0);
    // Both large faces lie 0.3 mm apart; the edges are far thicker across.
    assert!((a.features.thin_area_mm2 - 128.0).abs() < 1.0, "{}", a.features.thin_area_mm2);
}

#[test]
fn a_ring_with_a_head_has_its_head_found() {
    // A band with a ball where a stone setting would be.
    let solitaire = merge(&[torus(Vec3::ZERO, 9.0, 1.2, 96, 24), sphere(Vec3::new(0.0, 11.0, 0.0), 2.5, 32, 16)]);
    let a = analyse(&solitaire, 0.0);
    let frame = a.features.ring.as_ref().expect("still a ring");
    assert!((frame.band_radius - 10.2).abs() < 0.3, "{}", frame.band_radius);
    assert!(!frame.head_sectors.is_empty() && frame.head_sectors.len() <= 8, "{:?}", frame.head_sectors);
    let center = Vec3::from(frame.center);
    let up = Vec3::Y;
    assert_eq!(frame.classify(center + Vec3::new(0.0, 13.2, 0.0), up), SurfaceClass::RingHead);
    assert_eq!(frame.classify(center + Vec3::new(0.0, -10.2, 0.0), -up), SurfaceClass::RingOuter);
    assert_eq!(frame.classify(center + Vec3::new(7.8, 0.0, 0.0), -Vec3::X), SurfaceClass::RingInner);
    let head: f32 =
        a.features.class_area_mm2.iter().filter(|(c, _)| *c == SurfaceClass::RingHead).map(|(_, a)| a).sum();
    assert!(head > 20.0, "{head}");
}

fn placed(mesh: &Mesh, rx: f32, p: &Profile) -> Placement {
    let (prepared, _) = prepare(mesh, rx, 0.0, p.supports.elevation);
    place(&prepared, p).expect("placement")
}

/// Every demand is reached by a chosen support, or reported.
fn assert_complete(pl: &Placement) {
    let mut reached = vec![false; pl.demands.len()];
    for c in &pl.selection.chosen {
        for &d in &c.covers {
            reached[d as usize] = true;
        }
    }
    for &d in &pl.selection.unreached {
        reached[d as usize] = true;
    }
    assert!(
        reached.iter().all(|&r| r),
        "{} demands neither reached nor reported",
        reached.iter().filter(|r| !**r).count()
    );
}

#[test]
fn every_demand_of_a_flat_ring_is_reached() {
    let pl = placed(&ring(), 0.0, &profile());
    assert_complete(&pl);
    assert!(pl.selection.unreached.is_empty(), "{:?}", pl.selection.unreached);
    let n = pl.selection.chosen.len();
    // The bottom of the tube needs a ring of supports; not one per demand.
    assert!((8..=pl.demands.len()).contains(&n), "{n} supports for {} demands", pl.demands.len());
    // Lying flat, the tube rests on its outer and inner bottom: no head, nothing forbidden.
    for c in &pl.selection.chosen {
        let cand = &pl.candidates[c.candidate as usize];
        assert!(cand.infeasible.is_none() && cand.normal[2] < 0.0);
    }
}

#[test]
fn a_cube_base_gets_a_spread_of_supports() {
    let pl = placed(&cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 5.0)), 0.0, &profile());
    assert_complete(&pl);
    assert!(pl.selection.unreached.is_empty());
    let tips: Vec<[f32; 3]> = pl.selection.chosen.iter().map(|c| pl.candidates[c.candidate as usize].contact).collect();
    assert!((4..=16).contains(&tips.len()), "{}", tips.len());
    let bottom = profile().supports.elevation;
    assert!(tips.iter().all(|t| (t[2] - bottom).abs() < 1e-3), "tips on the base: {tips:?}");
    // Every pixel of the base lies within reach of a tip.
    let reach = profile().influence(0.0);
    for x in 0..=20 {
        for y in 0..=20 {
            let p = Vec2::new(-5.0 + x as f32 * 0.5, -5.0 + y as f32 * 0.5);
            assert!(tips.iter().any(|t| Vec2::new(t[0], t[1]).distance(p) <= reach + 0.05), "{p} unreached");
        }
    }
}

#[test]
fn standing_ring_is_fully_reached() {
    let pl = placed(&ring(), 90.0, &profile());
    assert_complete(&pl);
    assert!(pl.selection.unreached.is_empty(), "{:?}", pl.selection.unreached.len());
    // The roof of the hole closes gradually: its rims are reached through
    // the band from the supports below, as the influence curve allows, and
    // no layer jumps far enough to need its own support there.
    let elevation = profile().supports.elevation;
    assert!(pl.demands.iter().filter(|d| d.z - elevation > 15.0).all(|d| d.source == DemandSource::Rim));
}

#[test]
fn a_high_shelf_gets_supports_of_its_own() {
    let post = cuboid(Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 20.0));
    let shelf = cuboid(Vec3::new(-5.0, -5.0, 19.9), Vec3::new(5.0, 5.0, 21.0));
    let p = profile();
    let pl = placed(&merge(&[post, shelf]), 0.0, &p);
    assert_complete(&pl);
    assert!(pl.selection.unreached.is_empty());
    let shelf_z = p.supports.elevation + 19.9;
    let under_shelf = pl
        .selection
        .chosen
        .iter()
        .filter(|c| (pl.candidates[c.candidate as usize].contact[2] - shelf_z).abs() < 0.1)
        .count();
    assert!(under_shelf >= 2, "the shelf must not lean on the post's foot: {under_shelf}");
}

#[test]
fn forbidden_surfaces_leave_demands_reported() {
    let mut p = profile();
    p.surfaces.generic.allowed = false;
    let pl = placed(&cuboid(Vec3::ZERO, Vec3::splat(4.0)), 0.0, &p);
    assert!(pl.selection.chosen.is_empty());
    assert_eq!(pl.selection.unreached.len(), pl.demands.len());
    assert!(pl.candidates.iter().all(|c| c.infeasible == Some(Infeasible::Forbidden)));
}

#[test]
fn a_heavier_count_weight_never_adds_supports() {
    let mesh = merge(&[ring(), sphere(Vec3::new(0.0, 0.0, 6.0), 2.0, 32, 16)]);
    let light = placed(&mesh, 30.0, &profile()).selection.chosen.len();
    let mut p = profile();
    p.placement.weights.count *= 10.0;
    let heavy = placed(&mesh, 30.0, &p).selection.chosen.len();
    assert!(heavy <= light, "{heavy} > {light}");
}

fn generated(mesh: &Mesh, rx: f32, p: &Profile) -> (Mesh, Generated) {
    let (prepared, _) = prepare(mesh, rx, 0.0, p.supports.elevation);
    let g = generate(&prepared, p).expect("generation");
    (prepared, g)
}

/// Struts keep their distance from the model, apart from tip and neck.
fn assert_clear(model: &Mesh, g: &Generated, p: &Profile) {
    let bvh = mesh_query::Bvh::new(model);
    for strut in &g.struts {
        for seg in strut.segments.iter().filter(|s| matches!(s.kind, SegmentKind::Shaft | SegmentKind::Base)) {
            let d = bvh.segment_distance(Vec3::from(seg.from), Vec3::from(seg.to), f32::INFINITY).unwrap().distance;
            assert!(d >= seg.r_from.max(seg.r_to) + p.supports.safety_distance - 1e-3, "{:?} {d}", seg.kind);
        }
    }
}

#[test]
fn a_cube_gets_printable_supports() {
    let p = profile();
    let (model, g) = generated(&cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 5.0)), 0.0, &p);
    assert!(g.validation.ok, "{:?}", g.validation);
    assert!(g.unroutable.is_empty());
    assert_eq!(g.struts.len(), g.placement.selection.chosen.len());
    assert!(g.struts.iter().all(|s| s.tilt_deg == 0.0 && s.bend.is_none()), "nothing is in the way");
    let reloaded = Mesh::from_triangles(&g.supports.iter_triangles().collect::<Vec<_>>());
    let check = mesh_core::analyze(&reloaded);
    assert_eq!(check.shells.len(), g.struts.len());
    assert!(check.duplicate_triangles.is_empty());
    assert!(check.is_print_ready());
    assert!(check.shells.iter().all(|s| s.signed_volume > 0.0));
    // No raft: every base stands on the plate; the model where prepare put it.
    assert!(p.supports.raft.is_none());
    let b = g.supports.bounds();
    assert!(b.min.z.abs() < 1e-5 && b.max.z > p.supports.elevation);
    let foot = std::f32::consts::PI * (p.supports.base.diameter * 0.5).powi(2);
    let feet = g.validation.raft_area_mm2;
    assert!(feet <= g.struts.len() as f32 * foot * 1.05 && feet > foot * 0.8, "{feet}");
    assert_clear(&model, &g, &p);
}

#[test]
fn a_raft_can_still_be_asked_for() {
    let mut p = profile();
    p.supports.raft = Some(profile::Raft { thickness: 1.0, margin: 1.5, chamfer_deg: 45.0 });
    let (_, g) = generated(&cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 5.0)), 0.0, &p);
    assert!(g.validation.ok, "{:?}", g.validation);
    assert!(g.validation.raft_area_mm2 > 100.0, "one slab under all bases");
    assert!(mesh_core::analyze(&g.supports).is_print_ready());
}

#[test]
fn specks_that_join_the_body_soon_need_no_support() {
    // A block with a shelf on its side; under the shelf, bumps hang like the
    // texture of a band. The block's base is supported, the shelf grows out of it.
    let block = cuboid(Vec3::new(-5.0, -5.0, 0.0), Vec3::new(0.0, 5.0, 5.0));
    let shelf = cuboid(Vec3::new(-0.1, -5.0, 3.0), Vec3::new(5.0, 5.0, 4.0));
    let mut parts = vec![block, shelf];
    // Three bumps hanging 0.1 mm (4 layers) under the shelf: absorbed.
    for i in 0..3 {
        let y = -3.0 + 3.0 * i as f32;
        parts.push(cuboid(Vec3::new(2.0, y, 2.9), Vec3::new(2.3, y + 0.3, 3.05)));
    }
    // One hanging 1 mm (40 layers): too long to cure into the shelf.
    parts.push(cuboid(Vec3::new(4.0, 0.0, 2.0), Vec3::new(4.3, 0.3, 3.05)));
    // One speck that never touches anything.
    parts.push(cuboid(Vec3::new(9.0, 0.0, 2.9), Vec3::new(9.3, 0.3, 3.2)));
    let p = profile();
    let a = analyse(&merge(&parts), 0.0);
    let absorbed: Vec<f32> =
        a.layers.islands.iter().filter(|i| i.absorbed_at.is_some()).map(|i| i.z - p.supports.elevation).collect();
    assert_eq!(absorbed.len(), 3, "{absorbed:?}");
    assert!(absorbed.iter().all(|z| (z - 2.9).abs() < 0.05), "{absorbed:?}");
    let mut kept: Vec<f32> = a.layers.unabsorbed().map(|i| i.z - p.supports.elevation).collect();
    kept.sort_by(f32::total_cmp);
    // The block's base, the long bump, the lone speck.
    assert_eq!(kept.len(), 3, "{kept:?}");
    assert!(kept[0] < 0.05 && (kept[1] - 2.0).abs() < 0.05 && (kept[2] - 2.9).abs() < 0.05, "{kept:?}");
    // Supports go only where needed.
    let pl = placed(&merge(&parts), 0.0, &p);
    assert!(pl.demands.iter().all(|d| match d.source {
        DemandSource::Island(i) => a.layers.islands[i as usize].absorbed_at.is_none(),
        _ => true,
    }));
}

#[test]
fn rings_lying_and_standing_get_printable_supports() {
    let p = profile();
    for rx in [0.0, 90.0] {
        let (model, g) = generated(&ring(), rx, &p);
        assert!(g.validation.ok, "rx {rx}: {:?}", g.validation);
        assert_clear(&model, &g, &p);
        assert!(g.validation.support_volume_mm3 < g.validation.model_volume_mm3 * 3.0, "{:?}", g.validation);
    }
}

#[test]
fn struts_lean_around_what_is_below_them() {
    // A bar over a block, both ends overhanging: the middle of the bar has
    // the block below it, 9 mm down, room enough to lean out within 30°.
    let block = cuboid(Vec3::new(-3.0, -3.0, 0.0), Vec3::new(3.0, 3.0, 3.0));
    let bar = cuboid(Vec3::new(-1.0, -8.0, 12.0), Vec3::new(1.0, 8.0, 13.0));
    let p = profile();
    let (model, g) = generated(&merge(&[block, bar]), 0.0, &p);
    assert!(g.validation.ok, "{:?} unroutable {:?}", g.validation, g.unroutable);
    assert_clear(&model, &g, &p);
    let bar_z = p.supports.elevation + 12.0;
    let under_bar: Vec<&Strut> = g.struts.iter().filter(|s| (s.segments[0].to[2] - bar_z).abs() < 0.1).collect();
    assert!(!under_bar.is_empty());
    // Tips over the block lean or bend out of its way.
    let over_block = |s: &&&Strut| s.segments[0].to[1].abs() < 3.0 + p.supports.shaft_diameter;
    let leaning: Vec<&&Strut> = under_bar.iter().filter(over_block).collect();
    assert!(!leaning.is_empty(), "the middle of the bar needs a tip");
    assert!(leaning.iter().all(|s| s.tilt_deg > 0.0 || s.bend.is_some()));
}

#[test]
fn a_tip_with_no_way_down_is_reported_not_dropped() {
    // The same bar 1.5 mm over a wide block: no head and shaft fit under it.
    let block = cuboid(Vec3::new(-6.0, -4.0, 0.0), Vec3::new(6.0, 4.0, 3.0));
    let bar = cuboid(Vec3::new(-1.0, -8.0, 4.5), Vec3::new(1.0, 8.0, 5.5));
    let (_, g) = generated(&merge(&[block, bar]), 0.0, &profile());
    assert!(!g.validation.ok);
    assert!(g.validation.unreached > 0);
    assert!(!g.unroutable.is_empty());
}

#[test]
fn generation_is_deterministic() {
    let p = profile();
    let mesh = merge(&[ring(), sphere(Vec3::new(0.0, 0.0, 6.0), 2.0, 32, 16)]);
    let a = generated(&mesh, 30.0, &p).1;
    let b = generated(&mesh, 30.0, &p).1;
    assert_eq!(serde_json::to_string(&a.struts).unwrap(), serde_json::to_string(&b.struts).unwrap());
    assert_eq!(a.supports.positions, b.supports.positions);
}

#[test]
fn specks_too_small_to_print_do_not_block_a_model() {
    // A flat sliver shell, its volume far below one printer voxel, wound the wrong way.
    let mut sliver = cuboid(Vec3::new(3.0, 3.0, 1.0), Vec3::new(3.2, 3.2, 1.0 + 1e-5));
    for t in &mut sliver.triangles {
        t.swap(1, 2);
    }
    let mesh = merge(&[cuboid(Vec3::ZERO, Vec3::splat(4.0)), sliver]);
    let p = profile();
    let (prepared, _) = prepare(&mesh, 0.0, 0.0, p.supports.elevation);
    let a = analyze(&prepared, &p).expect("the sliver cannot print, so it does not matter");
    assert_eq!(a.negligible_shells, 1);
    // A real inverted shell still stops the analysis.
    let mut inverted = cuboid(Vec3::new(6.0, 0.0, 0.0), Vec3::new(7.0, 1.0, 1.0));
    for t in &mut inverted.triangles {
        t.swap(1, 2);
    }
    let (bad, _) = prepare(&merge(&[cuboid(Vec3::ZERO, Vec3::splat(4.0)), inverted]), 0.0, 0.0, p.supports.elevation);
    assert!(matches!(analyze(&bad, &p), Err(SupportError::NotPrintReady { inverted_shells: 1, .. })));
}
