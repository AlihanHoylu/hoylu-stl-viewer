//! Automatic plate layout for flat, pre-supported resin parts.
//!
//! Parts rotate only around Z. Compare a raster first-fit layout with
//! interlocking strips along both axes. Include every projected triangle
//! (including supports) and keep the requested gap in the XY plane.

mod rows;

use mesh_core::glam::{Mat4, Vec2, Vec3};
use mesh_core::{Aabb, Mesh, Triangle};
use rayon::prelude::*;

#[derive(Clone, Debug)]
pub struct Settings {
    /// Plate size in X and Y, mm. The plate is centred on the origin.
    pub plate: Vec2,
    /// Maximum printable height above the plate, if known.
    pub max_height: f32,
    /// Minimum distance between parts, mm.
    pub gap: f32,
    /// Minimum distance between parts and the plate edge, mm.
    pub margin: f32,
    /// Rotation steps around Z: 1 = never rotate, 4 = 90°, 8 = 45°.
    pub rotations: u32,
    /// Grid cell size, mm.
    pub cell: f32,
}

impl Default for Settings {
    fn default() -> Self {
        // Each part loses up to about one cell of space to rasterisation, so a fine grid packs tighter.
        Settings {
            plate: Vec2::new(200.0, 125.0),
            max_height: f32::INFINITY,
            gap: 2.0,
            margin: 2.0,
            rotations: 4,
            cell: 0.25,
        }
    }
}

pub struct Part<'a> {
    pub mesh: &'a Mesh,
    pub count: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub part: usize,
    /// Rotation about Z, radians.
    pub angle: f32,
    /// Applied after the rotation; puts the part on z = 0 inside the plate.
    pub offset: Vec3,
}

impl Placement {
    pub fn transform(&self) -> Mat4 {
        Mat4::from_translation(self.offset) * Mat4::from_rotation_z(self.angle)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Plate {
    pub placements: Vec<Placement>,
    /// Height of the tallest part, which sets the print time.
    pub height: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub plates: Vec<Plate>,
    /// Parts that do not fit even on an empty plate.
    pub too_large: Vec<usize>,
}

pub fn arrange(parts: &[Part], settings: &Settings) -> Layout {
    let cell = settings.cell.max(0.05);
    let pad = settings.gap.max(0.0) * 0.5 + cell;
    let steps = settings.rotations.max(1);
    let angles: Vec<f32> = (0..steps).map(|i| i as f32 * std::f32::consts::TAU / steps as f32).collect();

    let bounds: Vec<Aabb> = parts.iter().map(|p| p.mesh.bounds()).collect();

    // The grid covers the usable area plus `pad`, because inflated silhouettes
    // may reach past the margin by that much.
    let usable = settings.plate - Vec2::splat(2.0 * settings.margin);
    let grid_origin = -usable * 0.5 - Vec2::splat(pad);
    let grid_w = ((usable.x + 2.0 * pad) / cell).floor().max(0.0) as usize;
    let grid_h = ((usable.y + 2.0 * pad) / cell).floor().max(0.0) as usize;

    // Skip parts outside the build volume before allocating their raster grids.
    let footprints: Vec<Vec<Footprint>> = parts
        .par_iter()
        .zip(&bounds)
        .map(|(p, b)| {
            if p.count == 0 || b.size().z > settings.max_height {
                return Vec::new();
            }
            angles.par_iter().filter_map(|&a| Footprint::new(p.mesh, a, cell, pad, usable)).collect()
        })
        .collect();

    let mut order: Vec<_> = (0..parts.len()).filter(|&i| parts[i].count > 0).collect();
    let area = |i: usize| footprints[i].first().map_or(0, |f| f.area);
    order.sort_by(|&a, &b| {
        let height = |i: usize| bounds[i].size().z;
        height(b).total_cmp(&height(a)).then_with(|| area(b).cmp(&area(a)))
    });

    let raster = |sequence: &[usize], prefer_low_top: bool| {
        let mut layout = Layout::default();
        let mut grids: Vec<Grid> = Vec::new();
        for &part in sequence {
            // A full grid can never gain a new spot for the same part.
            let mut start = 0;
            for _ in 0..parts[part].count {
                let spot =
                    grids.iter().enumerate().skip(start).find_map(|(plate, grid)| {
                        best_spot(grid, &footprints[part], prefer_low_top).map(|s| (plate, s))
                    });
                let (plate, (rotation, gx, gy)) = match spot {
                    Some(found) => found,
                    None => {
                        let grid = Grid::new(grid_w, grid_h);
                        let Some(s) = best_spot(&grid, &footprints[part], prefer_low_top) else {
                            layout.too_large.push(part);
                            break;
                        };
                        grids.push(grid);
                        layout.plates.push(Plate::default());
                        (grids.len() - 1, s)
                    }
                };
                start = plate;
                let fp = &footprints[part][rotation];
                grids[plate].occupy(fp, gx, gy);
                let xy = grid_origin + Vec2::new(gx as f32, gy as f32) * cell - fp.origin;
                let size = bounds[part].size();
                let target = &mut layout.plates[plate];
                target.placements.push(Placement { part, angle: fp.angle, offset: xy.extend(-bounds[part].min.z) });
                target.height = target.height.max(size.z);
            }
        }
        layout
    };
    let mut layout = raster(&order, false);
    if order.len() > 1 {
        let mut by_area = order.clone();
        by_area.sort_by_key(|&i| std::cmp::Reverse(area(i)));
        let alternative = raster(&by_area, true);
        if better(&alternative, &layout, &bounds, settings.gap) {
            layout = alternative;
        }
    }
    if order.iter().any(|&i| parts[i].count > 1 || footprints[i].is_empty() || layout.too_large.contains(&i)) {
        let (horizontal, vertical) = rayon::join(
            || rows::arrange(parts, settings, &angles, &order, false),
            || rows::arrange(parts, settings, &angles, &order, true),
        );
        for candidate in [horizontal, vertical] {
            if better(&candidate, &layout, &bounds, settings.gap) {
                layout = candidate;
            }
        }
    }
    layout
}

// Never trade a missing part for a smaller layout. For equal plate counts,
// prefer lower total print height, fuller first plates, then compact bounds.
fn better(a: &Layout, b: &Layout, bounds: &[Aabb], gap: f32) -> bool {
    let count = |l: &Layout| l.plates.iter().map(|p| p.placements.len()).sum::<usize>();
    let height = |l: &Layout| l.plates.iter().map(|p| p.height).sum::<f32>();
    let area = |l: &Layout| {
        l.plates
            .iter()
            .map(|plate| {
                let mut rect = Aabb::EMPTY;
                for p in &plate.placements {
                    let b = bounds[p.part];
                    let m = p.transform();
                    for x in [b.min.x, b.max.x] {
                        for y in [b.min.y, b.max.y] {
                            rect = rect.with(m.transform_point3(Vec3::new(x, y, 0.0)));
                        }
                    }
                }
                let size = rect.size();
                (size.x + gap) * (size.y + gap)
            })
            .sum::<f32>()
    };
    count(a)
        .cmp(&count(b))
        .then_with(|| b.plates.len().cmp(&a.plates.len()))
        .then_with(|| height(b).total_cmp(&height(a)))
        .then_with(|| a.plates.iter().map(|p| p.placements.len()).cmp(b.plates.iter().map(|p| p.placements.len())))
        .then_with(|| area(b).total_cmp(&area(a)))
        .is_gt()
}

/// Stream plate triangles. A full plate of detailed parts can exceed 10M
/// triangles, but the binary STL writer only needs their count in advance.
pub fn plate_triangles(meshes: &[&Mesh], plate: &Plate) -> impl ExactSizeIterator<Item = Triangle> {
    let count: usize = plate.placements.iter().map(|p| meshes[p.part].triangles.len()).sum();
    let mut triangles = plate.placements.iter().flat_map(|p| {
        let m = p.transform();
        meshes[p.part].iter_triangles().map(move |t| t.map(|v| m.transform_point3(v)))
    });
    (0..count).map(move |_| triangles.next().expect("plate triangle count"))
}

/// Lowest (then leftmost) free spot over all rotations: (rotation, x, y).
fn best_spot(grid: &Grid, footprints: &[Footprint], prefer_low_top: bool) -> Option<(usize, usize, usize)> {
    footprints
        .par_iter()
        .enumerate()
        .filter_map(|(r, fp)| grid.find(fp).map(|(x, y)| (r, x, y)))
        .min_by_key(|&(r, x, y)| (if prefer_low_top { y + footprints[r].height } else { y }, x, r))
}

/// A rotated, inflated silhouette as filled runs per row.
struct Footprint {
    angle: f32,
    /// Rotated-space position of the corner of cell (0, 0).
    origin: Vec2,
    width: usize,
    height: usize,
    /// Half-open column ranges per row.
    rows: Vec<Vec<(usize, usize)>>,
    area: usize,
}

impl Footprint {
    fn new(mesh: &Mesh, angle: f32, cell: f32, pad: f32, usable: Vec2) -> Option<Footprint> {
        let (sin, cos) = angle.sin_cos();
        let rotated: Vec<Vec2> =
            mesh.positions.iter().map(|p| Vec2::new(cos * p.x - sin * p.y, sin * p.x + cos * p.y)).collect();
        let (min, max) =
            rotated.iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(lo, hi), &p| (lo.min(p), hi.max(p)));
        if !min.cmple(max).all() || !(max - min).cmple(usable).all() {
            return None;
        }
        let origin = min - Vec2::splat(pad);
        let width = ((max.x - min.x + 2.0 * pad) / cell).ceil() as usize + 1;
        let height = ((max.y - min.y + 2.0 * pad) / cell).ceil() as usize + 1;
        let mut filled = vec![false; width * height];
        let to_cell = |p: Vec2| (p - origin) / cell;

        let mark = |filled: &mut [bool], c: Vec2| {
            let (x, y) = (c.x.floor() as isize, c.y.floor() as isize);
            if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
                filled[y as usize * width + x as usize] = true;
            }
        };
        for t in &mesh.triangles {
            let [a, b, c] = t.map(|v| to_cell(rotated[v as usize]));
            // Edges, sampled every half cell, catch walls seen edge-on from above.
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let steps = (p.distance(q) * 2.0).ceil().max(1.0) as usize;
                for i in 0..=steps {
                    mark(&mut filled, p.lerp(q, i as f32 / steps as f32));
                }
            }
            // Interior: cells whose centre lies inside the triangle.
            let area = cross(b - a, c - a);
            if area == 0.0 {
                continue;
            }
            let lo = a.min(b).min(c).floor().max(Vec2::ZERO);
            let hi = a.max(b).max(c).ceil();
            for y in lo.y as usize..(hi.y as usize).min(height) {
                for x in lo.x as usize..(hi.x as usize).min(width) {
                    let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let (w0, w1, w2) = (cross(c - b, p - b), cross(a - c, p - c), cross(b - a, p - a));
                    let inside = if area > 0.0 {
                        w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0
                    } else {
                        w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0
                    };
                    if inside {
                        filled[y * width + x] = true;
                    }
                }
            }
        }

        let inflated = inflate(&filled, width, height, pad / cell);
        let rows: Vec<Vec<(usize, usize)>> = inflated.chunks(width).map(runs).collect();
        let area = inflated.iter().filter(|&&f| f).count();
        Some(Footprint { angle, origin, width, height, rows, area })
    }
}

fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Stamps a disc of `radius` cells around every boundary cell.
fn inflate(filled: &[bool], width: usize, height: usize, radius: f32) -> Vec<bool> {
    let r = radius.ceil() as isize;
    let disc: Vec<(isize, isize)> = (-r..=r)
        .flat_map(|dy| (-r..=r).map(move |dx| (dx, dy)))
        .filter(|&(dx, dy)| ((dx * dx + dy * dy) as f32) <= radius * radius)
        .collect();
    let at = |x: isize, y: isize| {
        x >= 0 && y >= 0 && x < width as isize && y < height as isize && filled[y as usize * width + x as usize]
    };
    let mut out = filled.to_vec();
    for y in 0..height as isize {
        for x in 0..width as isize {
            let boundary = at(x, y) && !(at(x - 1, y) && at(x + 1, y) && at(x, y - 1) && at(x, y + 1));
            if !boundary {
                continue;
            }
            for &(dx, dy) in &disc {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < width as isize && ny < height as isize {
                    out[ny as usize * width + nx as usize] = true;
                }
            }
        }
    }
    out
}

fn runs(row: &[bool]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (x, &f) in row.iter().chain([&false]).enumerate() {
        match (f, start) {
            (true, None) => start = Some(x),
            (false, Some(s)) => {
                out.push((s, x));
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// Occupied cells of one plate, one bit per cell.
struct Grid {
    width: usize,
    height: usize,
    words: usize,
    bits: Vec<u64>,
}

impl Grid {
    fn new(width: usize, height: usize) -> Grid {
        let words = width.div_ceil(64);
        Grid { width, height, words, bits: vec![0; words * height] }
    }

    fn row(&self, y: usize) -> &[u64] {
        &self.bits[y * self.words..(y + 1) * self.words]
    }

    /// Highest occupied column in `[a, b)` of row `y`.
    fn last_occupied(&self, y: usize, a: usize, b: usize) -> Option<usize> {
        let row = self.row(y);
        let mut x = b;
        while x > a {
            let w = (x - 1) / 64;
            let lo = a.max(w * 64);
            let mask = ones(lo - w * 64, x - w * 64);
            let hits = row[w] & mask;
            if hits != 0 {
                return Some(w * 64 + 63 - hits.leading_zeros() as usize);
            }
            x = lo;
        }
        None
    }

    /// Bottom-left first spot where the footprint fits.
    fn find(&self, fp: &Footprint) -> Option<(usize, usize)> {
        if fp.width == 0 || fp.width > self.width || fp.height > self.height {
            return None;
        }
        for gy in 0..=self.height - fp.height {
            let mut gx = 0;
            'scan: while gx + fp.width <= self.width {
                for (dy, runs) in fp.rows.iter().enumerate() {
                    for &(a, b) in runs {
                        if let Some(hit) = self.last_occupied(gy + dy, gx + a, gx + b) {
                            // Every shift that still covers `hit` collides too.
                            gx = hit + 1 - a;
                            continue 'scan;
                        }
                    }
                }
                return Some((gx, gy));
            }
        }
        None
    }

    fn occupy(&mut self, fp: &Footprint, gx: usize, gy: usize) {
        for (dy, runs) in fp.rows.iter().enumerate() {
            let base = (gy + dy) * self.words;
            for &(a, b) in runs {
                let (a, b) = (gx + a, gx + b);
                let mut x = a;
                while x < b {
                    let w = x / 64;
                    let hi = b.min((w + 1) * 64);
                    self.bits[base + w] |= ones(x - w * 64, hi - w * 64);
                    x = hi;
                }
            }
        }
    }
}

/// Bits `lo..hi` of a word set.
fn ones(lo: usize, hi: usize) -> u64 {
    let upper = if hi >= 64 { u64::MAX } else { (1u64 << hi) - 1 };
    upper & !((1u64 << lo) - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mesh_core::primitives::cuboid;

    fn placed_bounds(mesh: &Mesh, p: &Placement) -> Aabb {
        let m = p.transform();
        Aabb::from_points(&mesh.positions.iter().map(|&v| m.transform_point3(v)).collect::<Vec<_>>())
    }

    fn gap_between(a: Aabb, b: Aabb) -> f32 {
        let dx = (a.min.x - b.max.x).max(b.min.x - a.max.x).max(0.0);
        let dy = (a.min.y - b.max.y).max(b.min.y - a.max.y).max(0.0);
        (dx * dx + dy * dy).sqrt()
    }

    /// Every part inside the margin and at least `gap` from every other part.
    fn assert_valid(meshes: &[&Mesh], layout: &Layout, s: &Settings) {
        let limit = s.plate * 0.5 - Vec2::splat(s.margin);
        for plate in &layout.plates {
            let boxes: Vec<Aabb> = plate.placements.iter().map(|p| placed_bounds(meshes[p.part], p)).collect();
            for b in &boxes {
                assert!(b.min.x >= -limit.x - 1e-3 && b.max.x <= limit.x + 1e-3, "{b:?} outside X");
                assert!(b.min.y >= -limit.y - 1e-3 && b.max.y <= limit.y + 1e-3, "{b:?} outside Y");
                assert!(b.min.z.abs() < 1e-4, "part not on the plate: {b:?}");
            }
            for i in 0..boxes.len() {
                for j in i + 1..boxes.len() {
                    assert!(
                        gap_between(boxes[i], boxes[j]) >= s.gap - 1e-3,
                        "{:?} and {:?} too close",
                        boxes[i],
                        boxes[j]
                    );
                }
            }
        }
    }

    fn settings(plate: f32) -> Settings {
        Settings { plate: Vec2::splat(plate), margin: 0.0, ..Settings::default() }
    }

    #[test]
    fn sixteen_cubes_share_one_plate() {
        let cube = cuboid(Vec3::new(30.0, -7.0, 5.0), Vec3::new(40.0, 3.0, 15.0));
        let s = settings(50.0);
        let layout = arrange(&[Part { mesh: &cube, count: 16 }], &s);
        assert_eq!(layout.plates.len(), 1);
        assert_eq!(layout.plates[0].placements.len(), 16);
        assert!((layout.plates[0].height - 10.0).abs() < 1e-4);
        assert_valid(&[&cube], &layout, &s);
    }

    #[test]
    fn overflow_opens_a_second_plate() {
        let cube = cuboid(Vec3::ZERO, Vec3::splat(10.0));
        let s = settings(50.0);
        let layout = arrange(&[Part { mesh: &cube, count: 20 }], &s);
        assert_eq!(layout.plates.len(), 2);
        assert_eq!(layout.plates.iter().map(|p| p.placements.len()).sum::<usize>(), 20);
        assert_valid(&[&cube], &layout, &s);
    }

    #[test]
    fn long_parts_are_rotated_to_fit() {
        // 45 × 10 mm bars on a 50 mm plate: four fit lying one way, more fit using both orientations.
        let bar = cuboid(Vec3::ZERO, Vec3::new(45.0, 10.0, 5.0));
        let s = settings(50.0);
        let layout = arrange(&[Part { mesh: &bar, count: 4 }], &s);
        assert_eq!(layout.plates.len(), 1);
        assert_valid(&[&bar], &layout, &s);
    }

    #[test]
    fn tall_parts_are_grouped_on_the_first_plate() {
        let tall = cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 60.0));
        let short = cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 5.0));
        let s = settings(46.0);
        let layout = arrange(&[Part { mesh: &short, count: 4 }, Part { mesh: &tall, count: 4 }], &s);
        assert_eq!(layout.plates.len(), 2);
        assert!(layout.plates[0].placements.iter().all(|p| p.part == 1));
        assert!((layout.plates[1].height - 5.0).abs() < 1e-4);
        assert_valid(&[&short, &tall], &layout, &s);
    }

    #[test]
    fn oversized_part_is_reported() {
        let big = cuboid(Vec3::ZERO, Vec3::splat(80.0));
        let small = cuboid(Vec3::ZERO, Vec3::splat(5.0));
        let layout = arrange(&[Part { mesh: &big, count: 2 }, Part { mesh: &small, count: 1 }], &settings(50.0));
        assert_eq!(layout.too_large, vec![0]);
        assert_eq!(layout.plates.len(), 1);
    }

    #[test]
    fn build_height_uses_part_height_after_placing_on_the_plate() {
        let tall = cuboid(Vec3::ZERO, Vec3::new(5.0, 5.0, 21.0));
        let fits = cuboid(Vec3::splat(30.0), Vec3::splat(50.0));
        let s = Settings { max_height: 20.0, ..settings(50.0) };
        let layout = arrange(&[Part { mesh: &tall, count: 2 }, Part { mesh: &fits, count: 1 }], &s);
        assert_eq!(layout.too_large, vec![0]);
        assert_eq!(layout.plates.len(), 1);
        assert_eq!(layout.plates[0].height, 20.0);
        assert_valid(&[&tall, &fits], &layout, &s);
    }

    #[test]
    fn margin_keeps_parts_off_the_edge() {
        let cube = cuboid(Vec3::ZERO, Vec3::splat(10.0));
        let s = Settings { margin: 5.0, ..settings(50.0) };
        let layout = arrange(&[Part { mesh: &cube, count: 9 }], &s);
        assert_valid(&[&cube], &layout, &s);
    }

    #[test]
    fn plate_triangles_follow_the_placements() {
        let cube = cuboid(Vec3::splat(100.0), Vec3::splat(110.0));
        let s = settings(50.0);
        let layout = arrange(&[Part { mesh: &cube, count: 2 }], &s);
        let tris: Vec<_> = plate_triangles(&[&cube], &layout.plates[0]).collect();
        assert_eq!(tris.len(), 24);
        let b = Aabb::from_points(tris.iter().flatten());
        assert!(b.min.z.abs() < 1e-4 && b.max.x <= 25.0 && b.min.x >= -25.0);
    }

    #[test]
    fn stems_nest_with_verified_clearance_and_repeatable_layout() {
        let head = cuboid(Vec3::new(-4.5, 0.0, 0.0), Vec3::new(4.5, 9.5, 3.0));
        let stem = cuboid(Vec3::new(-1.0, -3.5, 0.0), Vec3::new(1.0, 0.0, 2.0));
        let mesh = Mesh::from_triangles(&head.iter_triangles().chain(stem.iter_triangles()).collect::<Vec<_>>());
        let s = Settings { plate: Vec2::new(68.0, 25.0), rotations: 2, ..settings(68.0) };
        let run = || arrange(&[Part { mesh: &mesh, count: 11 }], &s);
        let layout = run();
        assert_eq!(layout.plates.len(), 1);
        let placements = &layout.plates[0].placements;
        assert_eq!(placements.len(), 11);
        assert!(placements.iter().any(|p| p.angle > 3.0));
        for (i, p) in placements.iter().enumerate() {
            let b = placed_bounds(&mesh, p);
            assert!(b.min.x >= -34.001 && b.min.y >= -12.501 && b.max.x <= 34.001 && b.max.y <= 12.501);
            for q in &placements[..i] {
                for a in [&head, &stem] {
                    for b in [&head, &stem] {
                        assert!(gap_between(placed_bounds(a, p), placed_bounds(b, q)) >= s.gap - 1e-4);
                    }
                }
            }
        }
        let again = run();
        for (p, q) in placements.iter().zip(&again.plates[0].placements) {
            assert_eq!(p.angle, q.angle);
            assert_eq!(p.offset, q.offset);
        }
        let locked = arrange(&[Part { mesh: &mesh, count: 11 }], &Settings { rotations: 1, ..s });
        assert!(locked.plates.len() > 1);
        assert!(locked.plates.iter().flat_map(|p| &p.placements).all(|p| p.angle == 0.0));
    }

    #[test]
    fn grid_bit_helpers() {
        assert_eq!(ones(0, 64), u64::MAX);
        assert_eq!(ones(3, 5), 0b11000);
        let mut g = Grid::new(130, 1);
        let fp = Footprint { angle: 0.0, origin: Vec2::ZERO, width: 1, height: 1, rows: vec![vec![(0, 1)]], area: 1 };
        g.occupy(&fp, 70, 0);
        assert_eq!(g.last_occupied(0, 0, 130), Some(70));
        assert_eq!(g.last_occupied(0, 0, 70), None);
        assert_eq!(g.last_occupied(0, 71, 130), None);
    }
}
