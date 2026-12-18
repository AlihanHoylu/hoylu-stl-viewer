//! Automatic plate layout for flat, pre-supported resin parts.
//!
//! Everything goes on a single plate. Parts rotate only around Z. Compare a
//! raster first-fit layout with interlocking strips along both axes, then
//! fill the gaps each leaves, in any allowed rotation. Include every projected
//! triangle (including supports) and keep the requested gap in the XY plane.
//!
//! [`arrange`] places set copy counts and reports the copies that do not fit;
//! [`fill`] packs the plate as full as it goes, giving each part a share of
//! the occupied area.

mod rows;

use std::sync::atomic::{AtomicUsize, Ordering};

use mesh_core::glam::{Mat4, Vec2, Vec3};
use mesh_core::{Aabb, Mesh, Triangle};
use rayon::prelude::*;

/// Rotation steps for "any angle": every 5°.
pub const FREE_ROTATION: u32 = 72;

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
    /// Equal rotation steps around Z: 1 = never rotate, 4 = 90°, 8 = 45°,
    /// [`FREE_ROTATION`] = every 5°.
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
    /// The plate, or none when nothing could be placed.
    pub plates: Vec<Plate>,
    /// Parts that do not fit even on an empty plate.
    pub too_large: Vec<usize>,
    /// Copies of each part that were asked for but are not on the plate,
    /// including every copy of a part in `too_large`. All zero after [`fill`],
    /// which asks for no set count.
    pub unplaced: Vec<usize>,
    /// Plate area each part takes, gap included, mm²; zero for parts not laid out.
    pub areas: Vec<f32>,
}

impl Layout {
    /// Copies of each part on `plate`.
    pub fn counts(&self, plate: usize, parts: usize) -> Vec<usize> {
        let mut counts = vec![0; parts];
        for p in self.plates.get(plate).map_or(&[][..], |p| &p.placements) {
            counts[p.part] += 1;
        }
        counts
    }
}

/// Lays out `count` copies of every part on one plate. Copies that do not
/// fit are left off and counted in [`Layout::unplaced`]; the plate then holds
/// about the same fraction of every part's count, at least one copy of each
/// where that fits, and is filled up from the parts furthest below their count.
pub fn arrange(parts: &[Part], settings: &Settings) -> Layout {
    let meshes: Vec<&Mesh> = parts.iter().map(|p| p.mesh).collect();
    let wanted: Vec<bool> = parts.iter().map(|p| p.count > 0).collect();
    let counts: Vec<usize> = parts.iter().map(|p| p.count).collect();
    let angles = rotation_angles(settings);
    let prepared = Prepared::new(&meshes, &angles, &wanted, settings);
    let mut layout = prepared.single(&counts);
    layout.areas = prepared.areas();
    layout
}

/// Fills one plate as far as it goes. Each part gets about `shares[i]` of the
/// occupied area relative to the others (50 and 50 split it evenly); parts
/// with a share of zero are left out. Leftover gaps go to whichever part is
/// furthest below its share and still fits.
pub fn fill(meshes: &[&Mesh], shares: &[f32], settings: &Settings) -> Layout {
    let wanted: Vec<bool> = shares.iter().map(|&s| s > 0.0).collect();
    let angles = rotation_angles(settings);
    let prepared = Prepared::new(meshes, &angles, &wanted, settings);
    let mut layout = prepared.fill(shares);
    layout.unplaced = vec![0; meshes.len()];
    layout.areas = prepared.areas();
    layout
}

fn rotation_angles(settings: &Settings) -> Vec<f32> {
    let steps = settings.rotations.max(1);
    (0..steps).map(|i| i as f32 * std::f32::consts::TAU / steps as f32).collect()
}

/// Rasterised silhouettes and the plate grid, shared by every layout attempt.
struct Prepared<'a> {
    meshes: &'a [&'a Mesh],
    settings: &'a Settings,
    strips: rows::Strips<'a>,
    bounds: Vec<Aabb>,
    /// Per part, one per rotation that fits the plate; empty for parts left out.
    footprints: Vec<Vec<Footprint>>,
    cell: f32,
    grid_origin: Vec2,
    grid_w: usize,
    grid_h: usize,
}

impl<'a> Prepared<'a> {
    fn new(meshes: &'a [&'a Mesh], angles: &'a [f32], wanted: &[bool], settings: &'a Settings) -> Self {
        let cell = settings.cell.max(0.05);
        let pad = settings.gap.max(0.0) * 0.5 + cell;
        let bounds: Vec<Aabb> = meshes.iter().map(|m| m.bounds()).collect();

        // The grid covers the usable area plus `pad`, because inflated silhouettes
        // may reach past the margin by that much.
        let usable = settings.plate - Vec2::splat(2.0 * settings.margin);
        let grid_origin = -usable * 0.5 - Vec2::splat(pad);
        let grid_w = ((usable.x + 2.0 * pad) / cell).floor().max(0.0) as usize;
        let grid_h = ((usable.y + 2.0 * pad) / cell).floor().max(0.0) as usize;

        // Skip parts outside the build volume before allocating their raster grids.
        let footprints = meshes
            .par_iter()
            .zip(&bounds)
            .zip(wanted)
            .map(|((mesh, b), &wanted)| {
                if !wanted || b.size().z > settings.max_height {
                    return Vec::new();
                }
                angles.par_iter().filter_map(|&a| Footprint::new(mesh, a, cell, pad, usable)).collect()
            })
            .collect();
        let strips = rows::Strips::new(meshes, angles, settings);
        Prepared { meshes, settings, strips, bounds, footprints, cell, grid_origin, grid_w, grid_h }
    }

    /// Smallest silhouette of each part over its rotations, in cells.
    fn unit(&self, part: usize) -> usize {
        self.footprints[part].iter().map(|f| f.area).min().unwrap_or(0)
    }

    fn areas(&self) -> Vec<f32> {
        (0..self.meshes.len()).map(|i| self.unit(i) as f32 * self.cell * self.cell).collect()
    }

    fn layout(&self, counts: &[usize]) -> Layout {
        self.layout_with(counts, true)
    }

    /// Without `raster`, only the strip layouts are tried when they apply,
    /// which is much faster with many rotations.
    fn layout_with(&self, counts: &[usize], raster: bool) -> Layout {
        self.pick(self.candidates(counts, raster))
    }

    fn pick(&self, layouts: Vec<Layout>) -> Layout {
        let mut best = Layout::default();
        for (i, layout) in layouts.into_iter().enumerate() {
            if i == 0 || better(&layout, &best, &self.bounds, self.settings.gap) {
                best = layout;
            }
        }
        best
    }

    /// Every layout attempt for `counts`, compacted.
    fn candidates(&self, counts: &[usize], raster: bool) -> Vec<Layout> {
        let mut order: Vec<_> = (0..counts.len()).filter(|&i| counts[i] > 0).collect();
        order.sort_by(|&a, &b| {
            let height = |i: usize| self.bounds[i].size().z;
            height(b).total_cmp(&height(a)).then_with(|| self.unit(b).cmp(&self.unit(a)))
        });

        let strips = order.iter().any(|&i| counts[i] > 1 || self.footprints[i].is_empty());
        let mut candidates = Vec::new();
        if raster || !strips {
            candidates.push(self.raster(&order, counts, false));
            if order.len() > 1 {
                let mut by_area = order.clone();
                by_area.sort_by_key(|&i| std::cmp::Reverse(self.unit(i)));
                candidates.push(self.raster(&by_area, counts, true));
            }
        }
        if strips || candidates.first().is_some_and(|c| !c.too_large.is_empty()) {
            let (horizontal, vertical) = rayon::join(
                || rows::arrange(&self.strips, counts, &order, false),
                || rows::arrange(&self.strips, counts, &order, true),
            );
            candidates.extend([horizontal, vertical]);
        }
        candidates.into_par_iter().map(|l| self.compact(l)).collect()
    }

    /// Places copies one at a time at the lowest free spot over all rotations.
    fn raster(&self, sequence: &[usize], counts: &[usize], prefer_low_top: bool) -> Layout {
        let mut layout = Layout::default();
        let mut grids: Vec<Grid> = Vec::new();
        for &part in sequence {
            // A full grid can never gain a new spot for the same part.
            let mut start = 0;
            for _ in 0..counts[part] {
                let spot = grids.iter().enumerate().skip(start).find_map(|(plate, grid)| {
                    best_spot(grid, &self.footprints[part], prefer_low_top).map(|s| (plate, s))
                });
                let (plate, (rotation, gx, gy)) = match spot {
                    Some(found) => found,
                    None => {
                        let grid = Grid::new(self.grid_w, self.grid_h);
                        let Some(s) = best_spot(&grid, &self.footprints[part], prefer_low_top) else {
                            layout.too_large.push(part);
                            break;
                        };
                        grids.push(grid);
                        layout.plates.push(Plate::default());
                        (grids.len() - 1, s)
                    }
                };
                start = plate;
                self.place(&mut grids[plate], &mut layout.plates[plate], part, rotation, gx, gy);
            }
        }
        layout
    }

    fn place(&self, grid: &mut Grid, plate: &mut Plate, part: usize, rotation: usize, gx: usize, gy: usize) {
        let fp = &self.footprints[part][rotation];
        grid.occupy(fp, gx as isize, gy as isize);
        let xy = self.grid_origin + Vec2::new(gx as f32, gy as f32) * self.cell - fp.origin;
        let bounds = self.bounds[part];
        plate.placements.push(Placement { part, angle: fp.angle, offset: xy.extend(-bounds.min.z) });
        plate.height = plate.height.max(bounds.size().z);
    }

    /// Grid of a plate with every placement marked, rounded outwards to whole cells.
    fn grid_of(&self, plate: &Plate) -> Option<Grid> {
        let mut grid = Grid::new(self.grid_w, self.grid_h);
        for p in &plate.placements {
            let fp = self.footprints[p.part].iter().find(|f| (f.angle - p.angle).abs() < 1e-5)?;
            let g = (p.offset.truncate() + fp.origin - self.grid_origin) / self.cell;
            let (x, y) = (g.x.floor() as isize, g.y.floor() as isize);
            let (dx, dy) = (isize::from(g.x - g.x.floor() > 1e-3), isize::from(g.y - g.y.floor() > 1e-3));
            for sx in 0..=dx {
                for sy in 0..=dy {
                    grid.occupy(fp, x + sx, y + sy);
                }
            }
        }
        Some(grid)
    }

    /// Moves parts from later plates into gaps on earlier ones, in any allowed
    /// rotation, and drops plates that end up empty. Layout attempts overflow
    /// onto extra plates; this is how their copies get back onto the first.
    fn compact(&self, mut layout: Layout) -> Layout {
        if layout.plates.len() < 2 {
            return layout;
        }
        let Some(mut grids) = layout.plates.iter().map(|p| self.grid_of(p)).collect::<Option<Vec<_>>>() else {
            return layout;
        };
        // A grid only fills up, so once a part finds no spot on it, later
        // copies of that part need not look again.
        let mut full = vec![vec![false; self.meshes.len()]; grids.len()];
        for source in (1..layout.plates.len()).rev() {
            let moving = std::mem::take(&mut layout.plates[source].placements);
            let mut kept = Vec::new();
            for p in moving {
                let target = (0..source).find_map(|t| {
                    if full[t][p.part] {
                        return None;
                    }
                    let spot = best_spot(&grids[t], &self.footprints[p.part], false);
                    full[t][p.part] = spot.is_none();
                    spot.map(|s| (t, s))
                });
                match target {
                    Some((t, (rotation, gx, gy))) => {
                        self.place(&mut grids[t], &mut layout.plates[t], p.part, rotation, gx, gy)
                    }
                    None => kept.push(p),
                }
            }
            let plate = &mut layout.plates[source];
            plate.height = kept.iter().map(|p| self.bounds[p.part].size().z).fold(0.0, f32::max);
            plate.placements = kept;
        }
        layout.plates.retain(|p| !p.placements.is_empty());
        layout
    }

    /// Up to `counts[i]` copies of each part on one plate.
    fn single(&self, counts: &[usize]) -> Layout {
        let n = self.meshes.len();
        let caps: Vec<usize> = (0..n).map(|i| if self.footprints[i].is_empty() { 0 } else { counts[i] }).collect();
        let too_large: Vec<usize> = (0..n).filter(|&i| counts[i] > 0 && self.footprints[i].is_empty()).collect();
        // Usually everything fits.
        let mut best = self.layout(&caps);
        if !fits(&best, &caps) {
            // Keep the parts in proportion, rounding up so that each part
            // keeps a copy for as long as one of each fits.
            let counts_for = |t: f64| caps.iter().map(|&c| ((t * c as f64).ceil() as usize).min(c)).collect::<Vec<_>>();
            let mut found = self.largest_fit(1.0, counts_for);
            // Then the part furthest below its count takes as many more
            // copies as still fit, then the next one.
            let per_copy: Vec<f64> = caps.iter().map(|&c| 1.0 / c.max(1) as f64).collect();
            let mut open: Vec<usize> = (0..n).filter(|&i| found[i] < caps[i]).collect();
            while !open.is_empty() {
                let behind = |i: usize| found[i] as f64 * per_copy[i];
                let (k, _) = open.iter().enumerate().min_by(|a, b| behind(*a.1).total_cmp(&behind(*b.1))).unwrap();
                let part = open.remove(k);
                // `lo` copies fit, `hi` do not.
                let (mut lo, mut hi) = (found[part], caps[part] + 1);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    let mut trial = found.clone();
                    trial[part] = mid;
                    if fits(&self.layout_with(&trial, false), &trial) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                found[part] = lo;
            }
            let parts: Vec<usize> = (0..n).filter(|&i| caps[i] > 0).collect();
            best = self.finish(&found, |l| self.top_up(l, &parts, &per_copy, &caps));
        }
        let placed = best.counts(0, n);
        best.unplaced = (0..n).map(|i| counts[i].saturating_sub(placed[i])).collect();
        best.too_large = too_large;
        best
    }

    fn fill(&self, shares: &[f32]) -> Layout {
        let n = self.meshes.len();
        let parts: Vec<usize> = (0..n).filter(|&i| shares[i] > 0.0 && !self.footprints[i].is_empty()).collect();
        let too_large: Vec<usize> = (0..n).filter(|&i| shares[i] > 0.0 && self.footprints[i].is_empty()).collect();
        let total: f32 = parts.iter().map(|&i| shares[i]).sum();
        let counts_for = |area: f64| -> Vec<usize> {
            let mut counts = vec![0; n];
            for &i in &parts {
                counts[i] = (area * f64::from(shares[i] / total) / self.unit(i) as f64).floor() as usize;
            }
            counts
        };
        // A part's area over its share: the lowest is furthest behind.
        let per_copy: Vec<f64> =
            (0..n).map(|i| if shares[i] > 0.0 { self.unit(i) as f64 / f64::from(shares[i]) } else { 0.0 }).collect();
        let caps = vec![usize::MAX; n];
        // The largest total area, split by the shares, that still fits on one plate.
        let found = self.largest_fit((self.grid_w * self.grid_h) as f64, counts_for);
        let mut best = self.finish(&found, |l| self.top_up(l, &parts, &per_copy, &caps));
        best.too_large = too_large;
        best
    }

    /// Bisects `0..=hi` for the largest `t` whose `counts_for(t)` all fit on
    /// one plate and returns those counts. `counts_for` must not decrease as
    /// `t` grows.
    fn largest_fit(&self, hi: f64, counts_for: impl Fn(f64) -> Vec<usize>) -> Vec<usize> {
        let mut best = vec![0; self.meshes.len()];
        let mut failed: Option<Vec<usize>> = None;
        let (mut lo, mut hi) = (0.0, hi);
        for _ in 0..24 {
            let mid = (lo + hi) * 0.5;
            let counts = counts_for(mid);
            if counts == best {
                lo = mid;
            } else if failed.as_ref() == Some(&counts) {
                hi = mid;
            } else if fits(&self.layout_with(&counts, false), &counts) {
                (lo, best) = (mid, counts);
            } else {
                (hi, failed) = (mid, Some(counts));
            }
        }
        best
    }

    /// The best one-plate layout of `counts` once `top_up` has filled its
    /// gaps. The searches above only try strips when they apply; strips keep
    /// exactly the gap, which the grid that fills gaps cannot match, so a
    /// raster attempt may leave more room to fill. Every attempt is filled.
    fn finish(&self, counts: &[usize], top_up: impl Fn(&mut Layout) + Sync) -> Layout {
        let mut options = Vec::new();
        if counts.iter().any(|&c| c > 0) {
            options = self.candidates(counts, true).into_iter().filter(|l| l.plates.len() <= 1).collect();
        }
        if options.is_empty() {
            options.push(Layout::default());
        }
        self.pick(
            options
                .into_par_iter()
                .map(|mut l| {
                    top_up(&mut l);
                    l
                })
                .collect(),
        )
    }

    /// Adds copies to the single plate until nothing more fits or every part
    /// has `caps[i]` copies, always trying first the part with the lowest
    /// `copies × per_copy[i]`, the one furthest below its target.
    fn top_up(&self, layout: &mut Layout, parts: &[usize], per_copy: &[f64], caps: &[usize]) {
        if parts.is_empty() {
            return;
        }
        if layout.plates.is_empty() {
            layout.plates.push(Plate::default());
        }
        let Some(mut grid) = self.grid_of(&layout.plates[0]) else { return };
        let mut copies = layout.counts(0, self.meshes.len());
        let mut open: Vec<usize> = parts.iter().copied().filter(|&i| copies[i] < caps[i]).collect();
        while !open.is_empty() {
            let behind = |i: usize| copies[i] as f64 * per_copy[i];
            let (k, &part) = open.iter().enumerate().min_by(|a, b| behind(*a.1).total_cmp(&behind(*b.1))).unwrap();
            match best_spot(&grid, &self.footprints[part], false) {
                Some((rotation, gx, gy)) => {
                    self.place(&mut grid, &mut layout.plates[0], part, rotation, gx, gy);
                    copies[part] += 1;
                    if copies[part] >= caps[part] {
                        open.remove(k);
                    }
                }
                None => {
                    open.remove(k);
                }
            }
        }
        if layout.plates[0].placements.is_empty() {
            layout.plates.clear();
        }
    }
}

/// Every one of `counts` placed, on at most one plate.
fn fits(layout: &Layout, counts: &[usize]) -> bool {
    let placed: usize = layout.plates.iter().map(|p| p.placements.len()).sum();
    layout.plates.len() <= 1 && placed == counts.iter().sum::<usize>()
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
/// With `prefer_low_top`, the spot whose top edge is lowest wins instead.
fn best_spot(grid: &Grid, footprints: &[Footprint], prefer_low_top: bool) -> Option<(usize, usize, usize)> {
    // Once one rotation fits at some height, the others need not search higher.
    let bound = AtomicUsize::new(usize::MAX);
    let key = |r: usize, y: usize| if prefer_low_top { y + footprints[r].height } else { y };
    footprints
        .par_iter()
        .enumerate()
        .filter_map(|(r, fp)| {
            let limit = bound.load(Ordering::Relaxed);
            let lift = if prefer_low_top { fp.height } else { 0 };
            let (x, y) = grid.find(fp, limit.checked_sub(lift)?)?;
            bound.fetch_min(key(r, y), Ordering::Relaxed);
            Some((r, x, y))
        })
        .min_by_key(|&(r, x, y)| (key(r, y), x, r))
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

    /// Bottom-left first spot where the footprint fits, no higher than `max_y`.
    fn find(&self, fp: &Footprint, max_y: usize) -> Option<(usize, usize)> {
        if fp.width == 0 || fp.width > self.width || fp.height > self.height {
            return None;
        }
        for gy in 0..=(self.height - fp.height).min(max_y) {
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

    /// Marks the footprint's cells at (gx, gy); cells off the grid are skipped.
    fn occupy(&mut self, fp: &Footprint, gx: isize, gy: isize) {
        for (dy, runs) in fp.rows.iter().enumerate() {
            let y = gy + dy as isize;
            if y < 0 || y >= self.height as isize {
                continue;
            }
            let base = y as usize * self.words;
            for &(a, b) in runs {
                let a = (gx + a as isize).clamp(0, self.width as isize) as usize;
                let b = (gx + b as isize).clamp(0, self.width as isize) as usize;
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
        assert_eq!(layout.unplaced, vec![0]);
        assert!((layout.plates[0].height - 10.0).abs() < 1e-4);
        assert_valid(&[&cube], &layout, &s);
    }

    #[test]
    fn overflow_stays_on_one_plate_and_counts_the_rest() {
        // 10 mm cubes 2 mm apart: four rows of four fit on 50 mm.
        let cube = cuboid(Vec3::ZERO, Vec3::splat(10.0));
        let s = settings(50.0);
        let layout = arrange(&[Part { mesh: &cube, count: 20 }], &s);
        assert_eq!(layout.plates.len(), 1);
        assert_eq!(layout.plates[0].placements.len(), 16);
        assert_eq!(layout.unplaced, vec![4]);
        assert_valid(&[&cube], &layout, &s);
    }

    #[test]
    fn overflow_keeps_the_parts_in_proportion() {
        // Four 20 mm squares fit on 46 mm; eight are asked for, four of each.
        let tall = cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 60.0));
        let short = cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 5.0));
        let s = settings(46.0);
        let layout = arrange(&[Part { mesh: &short, count: 4 }, Part { mesh: &tall, count: 4 }], &s);
        assert_eq!(layout.plates.len(), 1);
        assert_eq!(layout.counts(0, 2), vec![2, 2]);
        assert_eq!(layout.unplaced, vec![2, 2]);
        assert!((layout.plates[0].height - 60.0).abs() < 1e-4);
        assert_valid(&[&short, &tall], &layout, &s);
    }

    #[test]
    fn overflow_keeps_a_part_asked_for_only_twice() {
        let cube = cuboid(Vec3::ZERO, Vec3::splat(10.0));
        let other = cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 4.0));
        let s = settings(50.0);
        let layout = arrange(&[Part { mesh: &cube, count: 2 }, Part { mesh: &other, count: 100 }], &s);
        assert_eq!(layout.plates.len(), 1);
        let counts = layout.counts(0, 2);
        assert!(counts[0] >= 1, "{counts:?}");
        assert_eq!(counts[0] + counts[1], 16, "{counts:?}");
        assert_eq!(layout.unplaced, vec![2 - counts[0], 100 - counts[1]]);
        assert_valid(&[&cube, &other], &layout, &s);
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
    fn oversized_part_is_reported() {
        let big = cuboid(Vec3::ZERO, Vec3::splat(80.0));
        let small = cuboid(Vec3::ZERO, Vec3::splat(5.0));
        let layout = arrange(&[Part { mesh: &big, count: 2 }, Part { mesh: &small, count: 1 }], &settings(50.0));
        assert_eq!(layout.too_large, vec![0]);
        assert_eq!(layout.plates.len(), 1);
        assert_eq!(layout.unplaced, vec![2, 0]);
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
        assert_eq!(layout.unplaced, vec![2, 0]);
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
        assert_eq!(locked.plates.len(), 1);
        assert!(locked.unplaced[0] > 0);
        assert!(locked.plates[0].placements.iter().all(|p| p.angle == 0.0));
    }

    #[test]
    fn later_plates_fill_gaps_on_earlier_ones() {
        // One 30 mm block leaves an L-shaped gap that holds every small cube,
        // which a second plate holds here only to start with.
        let block = cuboid(Vec3::ZERO, Vec3::new(30.0, 30.0, 10.0));
        let small = cuboid(Vec3::ZERO, Vec3::splat(8.0));
        let s = settings(50.0);
        let meshes = [&block, &small];
        let angles = rotation_angles(&s);
        let prepared = Prepared::new(&meshes, &angles, &[true, true], &s);
        let at = |part: usize, x: f32, y: f32| {
            let b = meshes[part].bounds();
            Placement { part, angle: 0.0, offset: Vec3::new(x - b.min.x, y - b.min.y, -b.min.z) }
        };
        let first = Plate { placements: vec![at(0, -25.0, -25.0)], height: 10.0 };
        let second = Plate { placements: (0..5).map(|i| at(1, -25.0 + 10.0 * i as f32, -25.0)).collect(), height: 8.0 };
        let layout = prepared.compact(Layout { plates: vec![first, second], ..Default::default() });
        assert_eq!(layout.plates.len(), 1);
        assert_eq!(layout.plates[0].placements.len(), 6);
        assert_valid(&meshes, &layout, &s);
    }

    #[test]
    fn taller_parts_also_move_onto_the_first_plate() {
        let low = cuboid(Vec3::ZERO, Vec3::new(30.0, 30.0, 5.0));
        let tall = cuboid(Vec3::ZERO, Vec3::splat(8.0));
        let s = settings(50.0);
        let meshes = [&low, &tall];
        let angles = rotation_angles(&s);
        let prepared = Prepared::new(&meshes, &angles, &[true, true], &s);
        let b = tall.bounds();
        let first = Plate {
            placements: vec![Placement { part: 0, angle: 0.0, offset: Vec3::new(-25.0, -25.0, 0.0) }],
            height: 5.0,
        };
        let second = Plate {
            placements: vec![Placement { part: 1, angle: 0.0, offset: Vec3::new(-b.min.x, -b.min.y, -b.min.z) }],
            height: 8.0,
        };
        let layout = prepared.compact(Layout { plates: vec![first, second], ..Default::default() });
        assert_eq!(layout.plates.len(), 1);
        assert_eq!(layout.plates[0].height, 8.0);
        assert_valid(&meshes, &layout, &s);
    }

    #[test]
    fn fill_splits_the_plate_by_share() {
        let big = cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 5.0));
        let small = cuboid(Vec3::ZERO, Vec3::new(5.0, 5.0, 5.0));
        let s = Settings { gap: 1.0, ..settings(60.0) };
        let layout = fill(&[&big, &small], &[50.0, 50.0], &s);
        assert_eq!(layout.plates.len(), 1);
        let counts = layout.counts(0, 2);
        assert!(counts[0] > 0 && counts[1] > 0, "{counts:?}");
        let area = |i: usize| counts[i] as f32 * layout.areas[i];
        let share = area(0) / (area(0) + area(1));
        assert!((0.35..=0.65).contains(&share), "{share} {counts:?}");
        // Nothing more fits: a full plate leaves no room for one more small cube.
        let more = arrange(&[Part { mesh: &big, count: counts[0] }, Part { mesh: &small, count: counts[1] + 1 }], &s);
        assert!(more.unplaced.iter().sum::<usize>() > 0, "{counts:?}");
        assert_valid(&[&big, &small], &layout, &s);
    }

    #[test]
    fn fill_with_one_part_fills_the_plate() {
        let cube = cuboid(Vec3::ZERO, Vec3::splat(10.0));
        let s = settings(50.0);
        let layout = fill(&[&cube], &[100.0], &s);
        assert_eq!(layout.counts(0, 1), vec![16]);
        assert_eq!(layout.unplaced, vec![0]);
        assert_valid(&[&cube], &layout, &s);
        assert!(fill(&[&cube], &[0.0], &s).plates.is_empty());
    }

    #[test]
    fn free_rotation_fits_a_bar_across_the_diagonal() {
        let bar = cuboid(Vec3::ZERO, Vec3::new(60.0, 4.0, 2.0));
        let s = settings(50.0);
        assert_eq!(arrange(&[Part { mesh: &bar, count: 1 }], &s).too_large, vec![0]);
        let free = Settings { rotations: FREE_ROTATION, ..s };
        let layout = arrange(&[Part { mesh: &bar, count: 1 }], &free);
        assert!(layout.too_large.is_empty());
        let angle = layout.plates[0].placements[0].angle.to_degrees();
        assert!((angle % 90.0 - 45.0).abs() < 15.0, "{angle}");
        assert_valid(&[&bar], &layout, &free);
    }

    #[test]
    fn grid_bit_helpers() {
        assert_eq!(ones(0, 64), u64::MAX);
        assert_eq!(ones(3, 5), 0b11000);
        let mut g = Grid::new(130, 1);
        let fp = Footprint { angle: 0.0, origin: Vec2::ZERO, width: 1, height: 1, rows: vec![vec![(0, 1)]], area: 1 };
        g.occupy(&fp, 70, 0);
        g.occupy(&fp, -5, 0);
        g.occupy(&fp, 200, 0);
        assert_eq!(g.last_occupied(0, 0, 130), Some(70));
        assert_eq!(g.last_occupied(0, 0, 70), None);
        assert_eq!(g.last_occupied(0, 71, 130), None);
    }
}
