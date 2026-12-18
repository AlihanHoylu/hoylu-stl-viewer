//! What must be supported (demands), where a support could touch the model
//! (candidates), and which candidates reach which demands.
//!
//! A candidate reaches a demand when the demand is on or above it, within
//! the influence radius for that height, and the two are joined by cured
//! material by the demand's layer: regions merge as the print grows, so
//! connectivity is answered "as of layer k" from a union-find that records
//! when each merge happened. Islands and peninsulas start without anything
//! below them that could carry them, so only a tip on their own layer
//! reaches them; the influence radius grows with height only for rims.

use mesh_core::Mesh;
use mesh_core::glam::{Vec2, Vec3};
use mesh_query::Bvh;
use rayon::prelude::*;
use serde::Serialize;
use slicing::{Connectivity, LayerGrid, Slicer, components};

use crate::features::{Features, SurfaceClass, centroid};
use crate::layers::LayerAnalysis;
use crate::profile::{self, Profile};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum DemandSource {
    Island(u32),
    Peninsula(u32),
    Rim,
}

/// A point of a layer that a support must reach.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Demand {
    pub id: u32,
    pub layer: u32,
    pub z: f32,
    pub xy: [f32; 2],
    /// Region label on its layer.
    pub component: u32,
    pub source: DemandSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateOrigin {
    /// Under a demand sample.
    Demand(u32),
    LocalMinimum,
    /// On a face that points down more steeply than the critical angle.
    Slope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Infeasible {
    /// The surface class is not allowed in the profile.
    Forbidden,
    /// The wall is thinner than `surfaces.thin.below_mm` and thin walls are not allowed.
    Thin,
    /// The surface does not face down, so no tip can reach it from below.
    FacesUp,
    /// Geometry could not route a strut from here (set by the routing stage).
    Unroutable,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Cost {
    pub surface: f32,
    pub volume: f32,
    pub removal: f32,
    pub footprint: f32,
    pub symmetry: f32,
    /// Weighted sum, including the cost of one more support.
    pub total: f32,
}

/// A place where a support tip could touch the model.
#[derive(Clone, Debug, Serialize)]
pub struct Candidate {
    pub id: u32,
    pub contact: [f32; 3],
    pub normal: [f32; 3],
    pub triangle: u32,
    pub class: SurfaceClass,
    pub thickness: f32,
    pub tip_diameter: f32,
    pub origin: CandidateOrigin,
    /// The layer whose material rests on the tip, and its region there.
    pub layer: u32,
    pub component: u32,
    /// Nothing of the model lies straight below the tip.
    pub clear_below: bool,
    pub cost: Cost,
    pub infeasible: Option<Infeasible>,
}

pub struct Plan {
    pub demands: Vec<Demand>,
    pub candidates: Vec<Candidate>,
    /// Demands each candidate reaches.
    pub covers: Vec<Vec<u32>>,
}

pub(crate) fn plan(mesh: &Mesh, bvh: &Bvh, layers: &LayerAnalysis, features: &Features, profile: &Profile) -> Plan {
    let demands = demands(layers, profile);
    let mut candidates = Vec::new();
    let layer = layers.layer_mm;
    let near = layers.pitch[0].max(layers.pitch[1]) * 2.0 + layer;
    for d in &demands {
        let top = Vec3::new(d.xy[0], d.xy[1], d.z + layer * 0.5);
        // Straight under the demand; for a speck the pixels and the mesh may
        // disagree, so else the nearest surface nearby that faces down.
        let contact = contact_under(bvh, top, 3.0 * layer).or_else(|| {
            let hit = bvh.closest_point(Vec3::new(d.xy[0], d.xy[1], d.z), near)?;
            (features.normal[hit.triangle as usize].z < 0.0).then_some((hit.point, hit.triangle))
        });
        if let Some(c) = contact {
            candidates.push((c, CandidateOrigin::Demand(d.id)));
        }
    }
    for m in &features.local_minima {
        let p = Vec3::from(*m);
        if let Some(hit) = bvh.closest_point(p, 1e-3) {
            candidates.push(((p, hit.triangle), CandidateOrigin::LocalMinimum));
        }
    }
    // Slope faces, one per cell of `overhang_sample_mm`.
    let limit = profile.analysis.critical_angle_deg.to_radians().sin();
    let cell = profile.placement.overhang_sample_mm;
    let mut seen = std::collections::HashSet::new();
    for (i, normal) in features.normal.iter().enumerate() {
        if -normal.z <= limit {
            continue;
        }
        let c = centroid(mesh, i);
        let key = ((c.x / cell).floor() as i32, (c.y / cell).floor() as i32, (c.z / cell).floor() as i32);
        if seen.insert(key) {
            candidates.push(((c, i as u32), CandidateOrigin::Slope));
        }
    }

    // Region of the layer resting on each tip: slice just those layers again.
    let grid = LayerGrid {
        origin: Vec2::from(layers.origin),
        pitch: Vec2::from(layers.pitch),
        width: layers.width,
        height: layers.height,
    };
    let slicer = Slicer::new(mesh, grid, layers.heights.clone());
    let at_layer: Vec<u32> = candidates
        .iter()
        .map(|((p, _), _)| (layers.heights.partition_point(|&z| z < p.z) as u32).min(layers.heights.len() as u32 - 1))
        .collect();
    let mut wanted: Vec<u32> = at_layer.clone();
    wanted.sort_unstable();
    wanted.dedup();
    let connectivity = match profile.analysis.connectivity {
        profile::Connectivity::Four => Connectivity::Four,
        profile::Connectivity::Eight => Connectivity::Eight,
    };
    let labelled: Vec<(u32, Vec<slicing::Run>, Vec<u32>)> = wanted
        .par_iter()
        .map(|&k| {
            let c = components(&slicer.slice(k as usize), connectivity);
            (k, c.runs, c.labels)
        })
        .collect();
    let region_at = |k: u32, xy: Vec2| -> Option<u32> {
        let (_, runs, labels) = &labelled[labelled.binary_search_by_key(&k, |l| l.0).ok()?];
        let (px, py) = grid.pixel(xy)?;
        // The pixel itself, else the nearest run on its row or the rows next to it.
        let mut best: Option<(u32, u32)> = None;
        for (r, &l) in runs.iter().zip(labels) {
            if r.row.abs_diff(py as u32) > 1 {
                continue;
            }
            let x = px as u32;
            let gap = if x < r.start { r.start - x } else { x.saturating_sub(r.end - 1) } + r.row.abs_diff(py as u32);
            if best.is_none_or(|(g, _)| gap < g) {
                best = Some((gap, l));
            }
        }
        best.filter(|(gap, _)| *gap <= 2).map(|(_, l)| l)
    };

    let height = (mesh.bounds().max.z).max(1e-3);
    let rules = &profile.surfaces;
    let w = &profile.placement.weights;
    let max_penalty = [&rules.ring_inner, &rules.ring_outer, &rules.ring_side, &rules.ring_head, &rules.generic]
        .iter()
        .map(|r| r.penalty)
        .fold(rules.thin.penalty, f32::max)
        .max(1e-6);
    let mut out: Vec<Candidate> = Vec::with_capacity(candidates.len());
    for (((p, tri), origin), k) in candidates.into_iter().zip(at_layer) {
        let Some(component) = region_at(k, p.truncate()) else { continue };
        let t = tri as usize;
        let class = features.class[t];
        let rule = match class {
            SurfaceClass::RingInner => &rules.ring_inner,
            SurfaceClass::RingOuter => &rules.ring_outer,
            SurfaceClass::RingSide => &rules.ring_side,
            SurfaceClass::RingHead => &rules.ring_head,
            SurfaceClass::Generic => &rules.generic,
        };
        let thickness = features.thickness[t];
        let thin = thickness < rules.thin.below_mm;
        let normal = features.normal[t];
        let infeasible = if !rule.allowed {
            Some(Infeasible::Forbidden)
        } else if thin && !rules.thin.allowed {
            Some(Infeasible::Thin)
        } else if normal.z >= 0.0 {
            Some(Infeasible::FacesUp)
        } else {
            None
        };
        let clear_below = !bvh.ray_any(p - Vec3::Z * 1e-3, -Vec3::Z, p.z);
        let surface = (rule.penalty + if thin { rules.thin.penalty } else { 0.0 }) / max_penalty;
        let volume = p.z / height;
        let removal = if clear_below { 0.0 } else { 1.0 };
        let cost = Cost {
            surface,
            volume,
            removal,
            footprint: 0.0,
            symmetry: 0.0,
            total: w.count + w.surface * surface + w.volume * volume + w.removal * removal,
        };
        out.push(Candidate {
            id: out.len() as u32,
            contact: p.to_array(),
            normal: normal.to_array(),
            triangle: tri,
            class,
            thickness,
            tip_diameter: rule.tip_diameter.unwrap_or(profile.supports.tip_diameter),
            origin,
            layer: k,
            component,
            clear_below,
            cost,
            infeasible,
        });
    }
    // Drop near duplicates (closer than a tip), keeping the first.
    let tip = profile.supports.tip_diameter;
    let mut kept: Vec<Candidate> = Vec::with_capacity(out.len());
    let mut index: std::collections::HashMap<(i32, i32, i32), Vec<usize>> = Default::default();
    let key = |p: Vec3| ((p.x / tip).floor() as i32, (p.y / tip).floor() as i32, (p.z / tip).floor() as i32);
    for c in out {
        let p = Vec3::from(c.contact);
        let (kx, ky, kz) = key(p);
        let near = (-1..=1).any(|dx| {
            (-1..=1).any(|dy| {
                (-1..=1).any(|dz| {
                    index
                        .get(&(kx + dx, ky + dy, kz + dz))
                        .is_some_and(|ids| ids.iter().any(|&i| Vec3::from(kept[i].contact).distance(p) < tip))
                })
            })
        });
        if !near {
            index.entry((kx, ky, kz)).or_default().push(kept.len());
            let id = kept.len() as u32;
            kept.push(Candidate { id, ..c });
        }
    }
    let covers = coverage(&demands, &kept, layers, profile);
    Plan { demands, candidates: kept, covers }
}

/// Island and peninsula samples, and rim samples thinned to one per cell of
/// `overhang_sample_mm` in all three directions and per region.
fn demands(layers: &LayerAnalysis, profile: &Profile) -> Vec<Demand> {
    let mut out = Vec::new();
    for (regions, source) in [
        (&layers.islands, DemandSource::Island as fn(u32) -> DemandSource),
        (&layers.peninsulas, DemandSource::Peninsula),
    ] {
        for r in regions.iter().filter(|r| r.absorbed_at.is_none()) {
            for s in &r.samples {
                out.push(Demand {
                    id: 0,
                    layer: r.layer,
                    z: r.z,
                    xy: *s,
                    component: r.component,
                    source: source(r.id),
                });
            }
        }
    }
    let cell = profile.placement.overhang_sample_mm;
    let mut seen = std::collections::HashSet::new();
    for r in &layers.rim {
        let z = layers.heights[r.layer as usize];
        let key = ((r.xy[0] / cell).floor() as i32, (r.xy[1] / cell).floor() as i32, (z / cell).floor() as i32);
        if seen.insert(key) {
            out.push(Demand { id: 0, layer: r.layer, z, xy: r.xy, component: r.component, source: DemandSource::Rim });
        }
    }
    out.sort_by(|a, b| {
        (a.layer, a.component)
            .cmp(&(b.layer, b.component))
            .then(a.xy[1].total_cmp(&b.xy[1]))
            .then(a.xy[0].total_cmp(&b.xy[0]))
    });
    for (i, d) in out.iter_mut().enumerate() {
        d.id = i as u32;
    }
    out
}

/// The underside of the material below `top`: the first surface a ray going
/// down from inside leaves the model through, within `max_t`.
fn contact_under(bvh: &Bvh, top: Vec3, max_t: f32) -> Option<(Vec3, u32)> {
    let hit = bvh.ray(top, -Vec3::Z, max_t)?;
    (!hit.front).then_some((hit.point, hit.triangle))
}

/// Which demands each candidate reaches.
fn coverage(demands: &[Demand], candidates: &[Candidate], layers: &LayerAnalysis, profile: &Profile) -> Vec<Vec<u32>> {
    let history = History::new(layers);
    let reach = profile.placement.influence_curve.iter().map(|p| p[1]).fold(0.0f32, f32::max);
    let mut grid: std::collections::HashMap<(i32, i32), Vec<u32>> = Default::default();
    for d in demands {
        grid.entry(((d.xy[0] / reach).floor() as i32, (d.xy[1] / reach).floor() as i32)).or_default().push(d.id);
    }
    let half_layer = layers.layer_mm * 0.5;
    // How far under its own layer a tip on an island or peninsula may sit.
    let own_layer = layers.layer_mm * 2.0;
    candidates
        .par_iter()
        .map(|c| {
            let mut out = Vec::new();
            if c.infeasible.is_some() {
                return out;
            }
            let p = Vec3::from(c.contact);
            let (gx, gy) = ((p.x / reach).floor() as i32, (p.y / reach).floor() as i32);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for &id in grid.get(&(gx + dx, gy + dy)).into_iter().flatten() {
                        let d = &demands[id as usize];
                        // On or above the tip (a tip sits up to half a layer under its first layer).
                        if d.z + half_layer < p.z || d.layer < c.layer {
                            continue;
                        }
                        if d.source != DemandSource::Rim && d.z - p.z > own_layer {
                            continue;
                        }
                        let r = profile.influence(d.z - p.z);
                        if Vec2::from(d.xy).distance(p.truncate()) > r {
                            continue;
                        }
                        if history.connected((c.layer, c.component), (d.layer, d.component), d.layer) {
                            out.push(id);
                        }
                    }
                }
            }
            out.sort_unstable();
            out
        })
        .collect()
}

/// Union-find over (layer, region) that remembers the layer of every merge,
/// without path compression, so that it answers "connected as of layer k".
struct History {
    offsets: Vec<u32>,
    parent: Vec<u32>,
    /// Layer at which a node got its parent.
    since: Vec<u32>,
    size: Vec<u32>,
}

impl History {
    fn new(layers: &LayerAnalysis) -> History {
        let mut offsets = Vec::with_capacity(layers.labels.len() + 1);
        let mut total = 0;
        for &n in &layers.labels {
            offsets.push(total);
            total += n;
        }
        offsets.push(total);
        let mut h = History {
            offsets,
            parent: (0..total).collect(),
            since: vec![u32::MAX; total as usize],
            size: vec![1; total as usize],
        };
        // Links are in layer order: merges happen as the print grows.
        for l in &layers.links {
            let a = h.node(l.layer, l.upper);
            let b = h.node(l.layer - 1, l.lower);
            h.union(a, b, l.layer);
        }
        h
    }

    fn node(&self, layer: u32, label: u32) -> u32 {
        self.offsets[layer as usize] + label
    }

    fn root(&self, mut x: u32, by: u32) -> u32 {
        while self.parent[x as usize] != x && self.since[x as usize] <= by {
            x = self.parent[x as usize];
        }
        x
    }

    fn union(&mut self, a: u32, b: u32, layer: u32) {
        let (ra, rb) = (self.root(a, u32::MAX), self.root(b, u32::MAX));
        if ra == rb {
            return;
        }
        let (big, small) = if self.size[ra as usize] >= self.size[rb as usize] { (ra, rb) } else { (rb, ra) };
        self.parent[small as usize] = big;
        self.since[small as usize] = layer;
        self.size[big as usize] += self.size[small as usize];
    }

    fn connected(&self, a: (u32, u32), b: (u32, u32), by: u32) -> bool {
        if a.0 as usize >= self.offsets.len() - 1 || b.0 as usize >= self.offsets.len() - 1 {
            return false;
        }
        self.root(self.node(a.0, a.1), by) == self.root(self.node(b.0, b.1), by)
    }
}
