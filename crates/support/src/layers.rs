//! What each printed layer needs, found at printer resolution.
//!
//! - **Islands:** regions that do not rest on the layer below. They start
//!   unsupported and must get supports on their own first layer, unless they
//!   are specks that join an already supported region within a few layers:
//!   the next exposures cure them into it (`absorb_island_*` in the profile).
//! - **Peninsulas:** parts of a supported region that reach farther than
//!   `resin.self_support_mm` past the layer below, as at the underside of a
//!   shelf. They are supported like islands.
//! - **Rim samples:** where a layer grows past the one below by more than
//!   the critical angle allows. Each must end up within reach of a support
//!   (the influence curve), like PrusaSlicer's overhang sampling.
//! - **Links:** which region rests on which region of the layer below, so
//!   that a support is only credited for regions it is connected to.

use mesh_core::Mesh;
use mesh_core::glam::Vec2;
use rayon::prelude::*;
use serde::Serialize;
use slicing::{Components, Connectivity, LayerGrid, LayerMask, Slicer, components, distance_to, layer_centers};

use crate::profile::{self, Profile};

#[derive(Clone, Debug, Serialize)]
pub struct LayerAnalysis {
    /// Analysis pixel grid: lower-left corner of pixel (0, 0) and pixel size, mm.
    pub origin: [f32; 2],
    pub pitch: [f32; 2],
    pub width: usize,
    pub height: usize,
    pub layer_mm: f32,
    /// Mid height of every layer, mm.
    pub heights: Vec<f32>,
    /// Cured area of every layer, mm².
    pub area_mm2: Vec<f32>,
    /// Regions of every layer, after dropping noise.
    pub regions: Vec<u32>,
    /// Region labels of every layer, noise included: labels run `0..labels[k]`.
    pub labels: Vec<u32>,
    pub links: Vec<Link>,
    pub islands: Vec<Region>,
    pub peninsulas: Vec<Region>,
    pub rim: Vec<RimSample>,
}

/// Region `upper` of `layer` rests on region `lower` of the layer below.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Link {
    pub layer: u32,
    pub upper: u32,
    pub lower: u32,
    pub pixels: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RegionKind {
    /// One support reaches all of it.
    Small,
    /// Narrower than one support's reach: samples follow its middle.
    Thin,
    Thick,
}

#[derive(Clone, Debug, Serialize)]
pub struct Region {
    pub id: u32,
    pub layer: u32,
    pub z: f32,
    /// Region index on its layer (for islands; the host region for peninsulas).
    pub component: u32,
    pub area_mm2: f32,
    pub centroid: [f32; 2],
    pub min: [f32; 2],
    pub max: [f32; 2],
    /// Twice the deepest point's distance to the edge, mm.
    pub width_mm: f32,
    pub kind: RegionKind,
    /// Points that, supported, reach every pixel of the region within the
    /// influence radius at zero height.
    pub samples: Vec<[f32; 2]>,
    /// For a speck of an island: the layer at which it joins a supported
    /// region, so it needs no support of its own.
    pub absorbed_at: Option<u32>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct RimSample {
    pub layer: u32,
    pub component: u32,
    pub xy: [f32; 2],
    /// How far this pixel reaches past the layer below, mm.
    pub step_mm: f32,
}

pub(crate) fn analyze_layers(mesh: &Mesh, profile: &Profile) -> LayerAnalysis {
    let pitch = Vec2::from(profile.analysis_pitch());
    let bounds = mesh.bounds();
    let grid = LayerGrid::covering(bounds, pitch, 2);
    let heights = layer_centers(bounds.min.z, bounds.max.z, profile.layer_mm());
    let slicer = Slicer::new(mesh, grid, heights.clone());
    let ctx = Context::new(profile, &grid);

    let per_layer: Vec<LayerResult> = (0..slicer.len())
        .into_par_iter()
        .map(|k| {
            let cur = slicer.slice(k);
            let prev = if k > 0 { slicer.slice(k - 1) } else { grid.empty_mask() };
            ctx.layer(k as u32, heights[k], &cur, &prev)
        })
        .collect();

    let mut out = LayerAnalysis {
        origin: grid.origin.to_array(),
        pitch: grid.pitch.to_array(),
        width: grid.width,
        height: grid.height,
        layer_mm: profile.layer_mm(),
        heights,
        area_mm2: Vec::with_capacity(per_layer.len()),
        regions: Vec::with_capacity(per_layer.len()),
        labels: Vec::with_capacity(per_layer.len()),
        links: Vec::new(),
        islands: Vec::new(),
        peninsulas: Vec::new(),
        rim: Vec::new(),
    };
    for r in per_layer {
        out.area_mm2.push(r.area_mm2);
        out.regions.push(r.regions);
        out.labels.push(r.labels);
        out.links.extend(r.links);
        for mut island in r.islands {
            island.id = out.islands.len() as u32;
            out.islands.push(island);
        }
        for mut p in r.peninsulas {
            p.id = out.peninsulas.len() as u32;
            out.peninsulas.push(p);
        }
        out.rim.extend(r.rim);
    }
    absorb(&mut out, profile.analysis.absorb_island_area_mm2, profile.analysis.absorb_island_layers);
    out
}

impl LayerAnalysis {
    /// Islands that need supports of their own.
    pub fn unabsorbed(&self) -> impl Iterator<Item = &Region> {
        self.islands.iter().filter(|i| i.absorbed_at.is_none())
    }
}

/// Marks islands smaller than `max_area` that join a supported region within
/// `max_layers` layers. A region counts as supported once it holds an island
/// that is not absorbed (a large one at once, a small one when its window
/// passes), so specks that only meet other specks still get supports.
fn absorb(out: &mut LayerAnalysis, max_area: f32, max_layers: u32) {
    if out.islands.is_empty() || max_layers == 0 || max_area <= 0.0 {
        return;
    }
    let mut offsets = Vec::with_capacity(out.labels.len() + 1);
    let mut total = 0u32;
    for &n in &out.labels {
        offsets.push(total);
        total += n;
    }
    let node = |layer: u32, label: u32| (offsets[layer as usize] + label) as usize;
    let mut parent: Vec<u32> = (0..total).collect();
    let mut anchored = vec![false; total as usize];
    fn find(parent: &mut [u32], mut x: u32) -> u32 {
        while parent[x as usize] != x {
            parent[x as usize] = parent[parent[x as usize] as usize];
            x = parent[x as usize];
        }
        x
    }
    // Islands waiting for their window to close: (index, deadline layer).
    let mut pending: Vec<(usize, u32)> = Vec::new();
    let mut next_island = 0;
    let mut link = 0;
    for layer in 0..out.labels.len() as u32 {
        while link < out.links.len() && out.links[link].layer == layer {
            let l = out.links[link];
            let (a, b) =
                (find(&mut parent, node(layer, l.upper) as u32), find(&mut parent, node(layer - 1, l.lower) as u32));
            if a != b {
                parent[a as usize] = b;
                anchored[b as usize] |= anchored[a as usize];
            }
            link += 1;
        }
        while next_island < out.islands.len() && out.islands[next_island].layer == layer {
            let island = &out.islands[next_island];
            if island.area_mm2 >= max_area {
                let root = find(&mut parent, node(layer, island.component) as u32);
                anchored[root as usize] = true;
            } else {
                pending.push((next_island, layer + max_layers));
            }
            next_island += 1;
        }
        pending.retain(|&(i, deadline)| {
            let island = &out.islands[i];
            let root = find(&mut parent, node(island.layer, island.component) as u32);
            if layer > island.layer && anchored[root as usize] {
                out.islands[i].absorbed_at = Some(layer);
                return false;
            }
            if layer >= deadline {
                anchored[root as usize] = true; // it gets supports of its own
                return false;
            }
            true
        });
    }
    for (i, _) in pending {
        let island = &out.islands[i];
        let root = find(&mut parent, node(island.layer, island.component) as u32);
        anchored[root as usize] = true;
    }
}

struct LayerResult {
    area_mm2: f32,
    regions: u32,
    labels: u32,
    links: Vec<Link>,
    islands: Vec<Region>,
    peninsulas: Vec<Region>,
    rim: Vec<RimSample>,
}

/// Values every layer needs, derived once from the profile.
struct Context {
    grid: LayerGrid,
    connectivity: Connectivity,
    min_pixels: usize,
    island_min_pixels: usize,
    island_overlap_ratio: f32,
    self_support: f32,
    /// New pixels must reach past the layer below by more than this to count as overhang.
    rim_step: f32,
    rim_cell: f32,
    cover: f32,
    edge: f32,
}

impl Context {
    fn new(p: &Profile, grid: &LayerGrid) -> Context {
        let a = &p.analysis;
        let (pmin, pmax) = (grid.pitch.min_element(), grid.pitch.max_element());
        // A pixel next to the layer below lies one pitch away: that is either a
        // wall that is not quite vertical or raster jitter, never an overhang.
        let slope_step = p.layer_mm() * a.critical_angle_deg.to_radians().tan();
        Context {
            grid: *grid,
            connectivity: match a.connectivity {
                profile::Connectivity::Four => Connectivity::Four,
                profile::Connectivity::Eight => Connectivity::Eight,
            },
            min_pixels: a.min_region_pixels as usize,
            island_min_pixels: a.island_min_pixels as usize,
            island_overlap_ratio: a.island_overlap_ratio,
            self_support: p.resin.self_support_mm,
            rim_step: slope_step.max(pmax) + 0.5 * pmin,
            rim_cell: p.placement.overhang_sample_mm,
            cover: p.influence(0.0),
            edge: p.supports.tip_diameter * 0.5,
        }
    }

    fn layer(&self, layer: u32, z: f32, cur: &LayerMask, prev: &LayerMask) -> LayerResult {
        let g = &self.grid;
        let comps = components(cur, self.connectivity);
        let keep: Vec<bool> = comps.stats.iter().map(|s| s.area >= self.min_pixels).collect();
        let mut result = LayerResult {
            area_mm2: cur.count() as f32 * g.pixel_area(),
            regions: keep.iter().filter(|&&k| k).count() as u32,
            labels: comps.len() as u32,
            links: Vec::new(),
            islands: Vec::new(),
            peninsulas: Vec::new(),
            rim: Vec::new(),
        };
        if comps.is_empty() {
            return result;
        }
        let below = if prev.is_empty() { Components::default() } else { components(prev, self.connectivity) };
        let below_keep: Vec<bool> = below.stats.iter().map(|s| s.area >= self.min_pixels).collect();
        let pairs = overlaps(&comps, &below);

        // Rests on the layer below, or starts here as an island.
        let mut resting = vec![0usize; comps.len()];
        for &(a, b, n) in &pairs {
            if below_keep[b as usize] {
                resting[a as usize] += n as usize;
            }
        }
        let mut supported = vec![false; comps.len()];
        for a in 0..comps.len() {
            if !keep[a] {
                continue;
            }
            let area = comps.stats[a].area;
            let needed = self.island_min_pixels.min((self.island_overlap_ratio * area as f32).ceil() as usize).max(1);
            if resting[a] >= needed {
                supported[a] = true;
            } else {
                let s = comps.stats[a];
                let bounds = (s.min.0 as usize, s.min.1 as usize, s.max.0 as usize, s.max.1 as usize);
                let depth = Window::of(cur, false, g, bounds, 1);
                let pixels: Vec<(u32, u32)> = pixels_of(&comps, a as u32);
                result.islands.push(self.region(layer, z, a as u32, &pixels, &depth));
            }
        }
        for &(a, b, n) in &pairs {
            if supported[a as usize] && below_keep[b as usize] {
                result.links.push(Link { layer, upper: a, lower: b, pixels: n });
            }
        }

        // Growth of supported regions past the layer below.
        if prev.is_empty() || !supported.iter().any(|&s| s) {
            return result;
        }
        // A new pixel next to the layer below (in any of eight directions) lies
        // closer than `rim_step`: it is a steep wall or raster jitter. Only
        // the rest needs a distance, so a layer without them costs nothing more.
        let grown = cur.and_not(&prev.dilate());
        let Some(bounds) = grown.bounds() else { return result };
        let margin = (self.self_support / g.pitch.min_element()).ceil() as usize + 2;
        let reach = Window::of(prev, true, g, bounds, margin);
        let mut far = g.empty_mask();
        let mut cells: std::collections::HashSet<(i32, i32, u32)> = Default::default();
        for (run, &label) in comps.runs.iter().zip(&comps.labels) {
            if !supported[label as usize] {
                continue;
            }
            let y = run.row as usize;
            if grown.count_range(y, run.start as usize, run.end as usize) == 0 {
                continue;
            }
            for x in run.start as usize..run.end as usize {
                if !grown.get(x, y) {
                    continue;
                }
                let d = reach.at(x, y);
                if d > self.self_support {
                    far.set(x, y, true);
                } else if d > self.rim_step {
                    let c = g.center(x, y);
                    let cell = ((c.x / self.rim_cell).floor() as i32, (c.y / self.rim_cell).floor() as i32, label);
                    if cells.insert(cell) {
                        result.rim.push(RimSample { layer, component: label, xy: c.to_array(), step_mm: d });
                    }
                }
            }
        }
        if let Some(bounds) = far.bounds() {
            let parts = components(&far, self.connectivity);
            let far_depth = Window::of(&far, false, g, bounds, 1);
            for p in 0..parts.len() as u32 {
                if parts.stats[p as usize].area < self.min_pixels {
                    continue;
                }
                let pixels = pixels_of(&parts, p);
                let (x, y) = pixels[0];
                let host = comps
                    .runs
                    .iter()
                    .zip(&comps.labels)
                    .find_map(|(r, &l)| (r.row == y && r.start <= x && x < r.end).then_some(l));
                result.peninsulas.push(self.region(layer, z, host.unwrap_or(u32::MAX), &pixels, &far_depth));
            }
        }
        result
    }

    /// Statistics and support samples of one region of pixels.
    fn region(&self, layer: u32, z: f32, component: u32, pixels: &[(u32, u32)], depth: &Window) -> Region {
        let g = &self.grid;
        let d = |&(x, y): &(u32, u32)| depth.at(x as usize, y as usize);
        let (mut lo, mut hi, mut sum) = (Vec2::INFINITY, Vec2::NEG_INFINITY, Vec2::ZERO);
        let mut deepest = 0.0f32;
        for p in pixels {
            let c = g.center(p.0 as usize, p.1 as usize);
            lo = lo.min(c);
            hi = hi.max(c);
            sum += c;
            deepest = deepest.max(d(p));
        }
        let samples = spread(g, pixels, &d, self.cover, self.edge);
        let width = 2.0 * deepest;
        let kind = if samples.len() <= 1 {
            RegionKind::Small
        } else if width < self.cover {
            RegionKind::Thin
        } else {
            RegionKind::Thick
        };
        Region {
            id: 0,
            layer,
            z,
            component,
            area_mm2: pixels.len() as f32 * g.pixel_area(),
            centroid: (sum / pixels.len() as f32).to_array(),
            min: (lo - g.pitch * 0.5).to_array(),
            max: (hi + g.pitch * 0.5).to_array(),
            width_mm: width,
            kind,
            samples: samples.iter().map(|&(x, y)| g.center(x as usize, y as usize).to_array()).collect(),
            absorbed_at: None,
        }
    }
}

/// A distance map over part of a layer, so that small regions do not pay for
/// the whole layer. Pixels outside the window read as infinitely far.
struct Window {
    x0: usize,
    y0: usize,
    width: usize,
    height: usize,
    distance: Vec<f32>,
}

impl Window {
    /// Distances to the pixels of `mask` equal to `target`, over `bounds`
    /// (inclusive pixel bounds) grown by `margin` pixels. Only pixels inside
    /// the window count as targets, so the margin must reach as far as the
    /// distances that matter.
    fn of(
        mask: &LayerMask,
        target: bool,
        g: &LayerGrid,
        bounds: (usize, usize, usize, usize),
        margin: usize,
    ) -> Window {
        let (x0, y0) = (bounds.0.saturating_sub(margin), bounds.1.saturating_sub(margin));
        let x1 = (bounds.2 + margin + 1).min(g.width);
        let y1 = (bounds.3 + margin + 1).min(g.height);
        let crop = mask.crop(x0, y0, x1 - x0, y1 - y0);
        Window { x0, y0, width: x1 - x0, height: y1 - y0, distance: distance_to(&crop, target, g.pitch) }
    }

    fn at(&self, x: usize, y: usize) -> f32 {
        if x < self.x0 || y < self.y0 || x >= self.x0 + self.width || y >= self.y0 + self.height {
            return f32::INFINITY;
        }
        self.distance[(y - self.y0) * self.width + (x - self.x0)]
    }
}

/// Pairs (region above, region below, overlapping pixels), sorted.
fn overlaps(above: &Components, below: &Components) -> Vec<(u32, u32, u32)> {
    let mut pairs: Vec<(u32, u32, u32)> = Vec::new();
    if below.is_empty() {
        return pairs;
    }
    // Runs of both layers are in row order; walk them together row by row.
    let mut j0 = 0;
    for (run, &a) in above.runs.iter().zip(&above.labels) {
        while j0 < below.runs.len() && below.runs[j0].row < run.row {
            j0 += 1;
        }
        let mut j = j0;
        while j < below.runs.len() && below.runs[j].row == run.row {
            let r = below.runs[j];
            let n = run.end.min(r.end).saturating_sub(run.start.max(r.start));
            if n > 0 {
                pairs.push((a, below.labels[j], n));
            }
            j += 1;
        }
    }
    pairs.sort_unstable();
    // Merge counts of the same pair.
    let mut merged: Vec<(u32, u32, u32)> = Vec::with_capacity(pairs.len());
    for p in pairs {
        match merged.last_mut() {
            Some(last) if last.0 == p.0 && last.1 == p.1 => last.2 += p.2,
            _ => merged.push(p),
        }
    }
    merged
}

fn pixels_of(comps: &Components, label: u32) -> Vec<(u32, u32)> {
    comps.runs_of(label).flat_map(|r| (r.start..r.end).map(move |x| (x, r.row))).collect()
}

/// Farthest-point sampling: support points, kept at least `edge` mm inside the
/// region where it is that wide, until every pixel of the region is within
/// `cover` mm of one. The first point is the deepest pixel.
///
/// A large region (a raft, a flat bottom) is first reduced to one pixel per
/// cell of about a 32nd of `cover`, the deepest of the cell. Every pixel
/// lies within a cell diagonal of its cell's pixel, so coverage is checked
/// against `cover` less that diagonal: the result errs towards more points.
fn spread(
    grid: &LayerGrid,
    pixels: &[(u32, u32)],
    depth: &impl Fn(&(u32, u32)) -> f32,
    cover: f32,
    edge: f32,
) -> Vec<(u32, u32)> {
    /// Guards against a profile with a tiny reach on a huge region.
    const MAX_SAMPLES: usize = 4096;
    /// Regions smaller than this are sampled pixel by pixel.
    const DIRECT: usize = 20_000;
    if pixels.is_empty() {
        return Vec::new();
    }
    let step = ((cover / 32.0 / grid.pitch.max_element()).floor() as u32).max(1);
    let (pixels, goal) = if pixels.len() > DIRECT && step > 1 {
        let mut best: std::collections::HashMap<(u32, u32), (u32, u32)> = Default::default();
        for p in pixels {
            let cell = (p.0 / step, p.1 / step);
            best.entry(cell)
                .and_modify(|q| {
                    if depth(p) > depth(q) {
                        *q = *p;
                    }
                })
                .or_insert(*p);
        }
        let mut reduced: Vec<(u32, u32)> = best.into_values().collect();
        reduced.sort_unstable_by_key(|&(x, y)| (y, x));
        let diagonal = grid.pitch.length() * step as f32;
        (std::borrow::Cow::Owned(reduced), (cover - diagonal).max(cover * 0.5))
    } else {
        (std::borrow::Cow::Borrowed(pixels), cover)
    };
    let pixels = &pixels[..];

    let at = |p: &(u32, u32)| grid.center(p.0 as usize, p.1 as usize);
    let deepest = pixels.iter().map(depth).fold(0.0f32, f32::max);
    let inset = edge.min(deepest);
    let candidates: Vec<usize> = (0..pixels.len()).filter(|&i| depth(&pixels[i]) >= inset).collect();
    // Deepest first; ties go to the first pixel in row order, so the result is deterministic.
    let first = candidates
        .iter()
        .copied()
        .max_by(|&a, &b| depth(&pixels[a]).total_cmp(&depth(&pixels[b])).then(b.cmp(&a)))
        .unwrap();
    let mut samples = vec![pixels[first]];
    let mut dist: Vec<f32> = pixels.iter().map(|p| at(p).distance(at(&pixels[first]))).collect();
    while samples.len() < MAX_SAMPLES {
        let (far, &worst) = dist.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(&a.0))).unwrap();
        if worst <= goal {
            break;
        }
        let target = at(&pixels[far]);
        let pick = candidates
            .iter()
            .copied()
            .min_by(|&a, &b| {
                at(&pixels[a])
                    .distance_squared(target)
                    .total_cmp(&at(&pixels[b]).distance_squared(target))
                    .then(a.cmp(&b))
            })
            .unwrap();
        if samples.contains(&pixels[pick]) {
            // The nearest candidate is already a sample: the far pixel lies
            // beyond the inset area and nothing closer can be chosen.
            dist[far] = 0.0;
            continue;
        }
        let s = at(&pixels[pick]);
        samples.push(pixels[pick]);
        for (i, p) in pixels.iter().enumerate() {
            dist[i] = dist[i].min(at(p).distance(s));
        }
    }
    samples
}
