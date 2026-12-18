//! Automatic supports for resin-printed jewellery.
//!
//! See `docs/support-engine-architecture.md`. Every production parameter
//! comes from a [`Profile`]; this crate holds no printing defaults.
//!
//! The pipeline so far:
//! 1. [`prepare`] orients the model for printing and lifts it to the profile's elevation;
//! 2. [`analyze`] checks that the mesh is closed and finds what needs support
//!    layer by layer (islands, peninsulas, overhanging rims) and on the surface
//!    (local minima, overhanging and thin areas, the parts of a ring);
//! 3. [`place`] turns that into demands, candidate tip positions and the
//!    cheapest set of supports that reaches every demand;
//! 4. [`generate`] routes a strut from every chosen tip to a raft, builds
//!    their meshes and slices model and supports together to check that
//!    nothing starts in mid-air.

pub mod candidates;
pub mod features;
pub mod layers;
pub mod mesher;
pub mod profile;
pub mod ring;
pub mod select;
pub mod tree;

use std::time::{Duration, Instant};

use mesh_core::glam::{Mat4, Vec3};
use mesh_core::{Mesh, analyze as check_mesh};
use mesh_query::Bvh;
use serde::Serialize;

pub use candidates::{Candidate, CandidateOrigin, Cost, Demand, DemandSource, Infeasible};
pub use features::{Features, SurfaceClass};
pub use layers::{LayerAnalysis, Link, Region, RegionKind, RimSample};
pub use profile::{Profile, ProfileError};
pub use ring::RingFrame;
pub use select::{Choice, Selection};
pub use tree::{RouteError, Segment, SegmentKind, Strut};

/// Why a model cannot be supported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupportError {
    Empty,
    /// Holes or bad edges make the inside of the model ambiguous: repair it first.
    NotPrintReady {
        open_edges: usize,
        non_manifold_edges: usize,
        flipped_edges: usize,
        inverted_shells: usize,
    },
}

impl std::fmt::Display for SupportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SupportError::Empty => f.write_str("Model boş."),
            SupportError::NotPrintReady { open_edges, non_manifold_edges, flipped_edges, inverted_shells } => write!(
                f,
                "Model baskıya hazır değil ({open_edges} açık kenar, {non_manifold_edges} üç yüzün paylaştığı kenar, \
                 {flipped_edges} ters yüz, {inverted_shells} ters kabuk). Önce onarın: hoylu repair"
            ),
        }
    }
}

impl std::error::Error for SupportError {}

/// Rotates the model about X, then Y (degrees, around its centre), and moves
/// it so that its lowest point is `elevation` mm above the plate, centred on
/// the origin in XY. Returns the moved mesh and the transform applied.
pub fn prepare(mesh: &Mesh, rotate_x_deg: f32, rotate_y_deg: f32, elevation: f32) -> (Mesh, Mat4) {
    let center = mesh.bounds().center();
    let rotation = Mat4::from_rotation_y(rotate_y_deg.to_radians()) * Mat4::from_rotation_x(rotate_x_deg.to_radians());
    let turned = rotation * Mat4::from_translation(-center);
    let mut out = mesh.clone();
    for p in &mut out.positions {
        *p = turned.transform_point3(*p);
    }
    let b = out.bounds();
    let lift = Vec3::new(-(b.min.x + b.max.x) * 0.5, -(b.min.y + b.max.y) * 0.5, elevation - b.min.z);
    out.translate(lift);
    (out, Mat4::from_translation(lift) * turned)
}

#[derive(Clone, Debug, Serialize)]
pub struct ModelAnalysis {
    pub triangles: usize,
    /// Closed shells smaller than one printer voxel (pixel × layer): they
    /// cannot print, and turning the model can flip their tiny volume's sign,
    /// so they are not counted as inverted.
    pub negligible_shells: usize,
    pub bounds: [[f32; 3]; 2],
    pub layers: LayerAnalysis,
    pub features: Features,
    pub timings: Timings,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Timings {
    pub check_ms: f64,
    pub index_ms: f64,
    pub layers_ms: f64,
    pub features_ms: f64,
    pub placement_ms: f64,
}

impl ModelAnalysis {
    /// Demands that a support must reach: island and peninsula samples, rim samples.
    pub fn demand_count(&self) -> usize {
        let regions = |rs: &[Region]| rs.iter().map(|r| r.samples.len()).sum::<usize>();
        regions(&self.layers.islands) + regions(&self.layers.peninsulas) + self.layers.rim.len()
    }
}

/// Analyses a prepared (oriented and elevated) model.
pub fn analyze(mesh: &Mesh, profile: &Profile) -> Result<ModelAnalysis, SupportError> {
    analyze_indexed(mesh, profile).map(|(a, _)| a)
}

/// Supports for a prepared model: the analysis, every demand and candidate,
/// and the chosen candidates.
#[derive(Clone, Debug, Serialize)]
pub struct Placement {
    pub analysis: ModelAnalysis,
    pub demands: Vec<Demand>,
    pub candidates: Vec<Candidate>,
    pub selection: Selection,
}

pub fn place(mesh: &Mesh, profile: &Profile) -> Result<Placement, SupportError> {
    let (mut analysis, bvh) = analyze_indexed(mesh, profile)?;
    let start = Instant::now();
    let plan = candidates::plan(mesh, &bvh, &analysis.layers, &analysis.features, profile);
    let selection = select::select(&plan, &[]);
    analysis.timings.placement_ms = start.elapsed().as_secs_f64() * 1000.0;
    Ok(Placement { analysis, demands: plan.demands, candidates: plan.candidates, selection })
}

/// Rounds of choosing again after some chosen tips could not be routed.
const ROUTING_ROUNDS: usize = 5;

/// Supports for a prepared model, ready to print.
#[derive(Clone, Debug, Serialize)]
pub struct Generated {
    pub placement: Placement,
    pub struts: Vec<Strut>,
    /// Chosen tips no strut could be routed from; placement chose others instead.
    pub unroutable: Vec<(u32, RouteError)>,
    pub validation: Validation,
    /// Struts, bases and the raft: one closed shell per part.
    #[serde(skip)]
    pub supports: Mesh,
}

impl Generated {
    /// Model and supports in one mesh, ready for plate layout and export.
    pub fn combined(&self, model: &Mesh) -> Mesh {
        let mut out = model.clone();
        mesher::append(&mut out, &self.supports);
        out
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Validation {
    /// Regions of model and supports, sliced together, that start in mid-air
    /// (anything that begins above the first layer of the raft).
    pub floating: Vec<Floating>,
    /// Demands no support reaches (forbidden or unroutable surfaces).
    pub unreached: usize,
    pub support_volume_mm3: f64,
    pub model_volume_mm3: f64,
    pub support_triangles: usize,
    /// What stands on the plate (raft, or the feet of the struts), mm².
    pub raft_area_mm2: f32,
    pub ok: bool,
    pub validation_ms: f64,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Floating {
    pub layer: u32,
    pub z: f32,
    pub centroid: [f32; 2],
    pub area_mm2: f32,
}

pub fn generate(mesh: &Mesh, profile: &Profile) -> Result<Generated, SupportError> {
    let (mut analysis, bvh) = analyze_indexed(mesh, profile)?;
    let start = Instant::now();
    let plan = candidates::plan(mesh, &bvh, &analysis.layers, &analysis.features, profile);
    let mut excluded = vec![false; plan.candidates.len()];
    let mut unroutable = Vec::new();
    let mut round = 0;
    let (selection, struts) = loop {
        round += 1;
        let selection = select::select(&plan, &excluded);
        let routed: Vec<Result<Strut, RouteError>> = {
            use rayon::prelude::*;
            selection
                .chosen
                .par_iter()
                .map(|c| tree::route(&bvh, &plan.candidates[c.candidate as usize], profile))
                .collect()
        };
        let failed: Vec<(u32, RouteError)> = selection
            .chosen
            .iter()
            .zip(&routed)
            .filter_map(|(c, r)| r.as_ref().err().map(|e| (c.candidate, *e)))
            .collect();
        let done = failed.is_empty() || round >= ROUTING_ROUNDS;
        for &(c, _) in &failed {
            excluded[c as usize] = true;
        }
        unroutable.extend(failed);
        if done {
            break (selection, routed.into_iter().filter_map(Result::ok).collect::<Vec<_>>());
        }
    };
    analysis.timings.placement_ms = start.elapsed().as_secs_f64() * 1000.0;

    let supports = build_supports(&struts, profile);
    let start = Instant::now();
    let mut combined = mesh.clone();
    mesher::append(&mut combined, &supports);
    let check = layers::analyze_layers(&combined, profile);
    let floating: Vec<Floating> = check
        .unabsorbed()
        .filter(|i| i.layer > 0)
        .map(|i| Floating { layer: i.layer, z: i.z, centroid: i.centroid, area_mm2: i.area_mm2 })
        .collect();
    let volume = |m: &Mesh| check_mesh(m).shells.iter().map(|s| s.signed_volume).sum::<f64>();
    let raft_area_mm2 = check.area_mm2.first().copied().unwrap_or(0.0);
    let validation = Validation {
        ok: floating.is_empty() && selection.unreached.is_empty(),
        unreached: selection.unreached.len(),
        floating,
        support_volume_mm3: volume(&supports),
        model_volume_mm3: volume(mesh),
        support_triangles: supports.triangles.len(),
        raft_area_mm2,
        validation_ms: start.elapsed().as_secs_f64() * 1000.0,
    };
    let placement = Placement { analysis, demands: plan.demands, candidates: plan.candidates, selection };
    Ok(Generated { placement, struts, unroutable, validation, supports })
}

/// Meshes of every strut, plus one raft under all their bases.
fn build_supports(struts: &[Strut], profile: &Profile) -> Mesh {
    let s = &profile.supports;
    let mut out = Mesh::default();
    let mut outline = Vec::new();
    let base_r = s.base.diameter * 0.5 + s.raft.as_ref().map_or(0.0, |r| r.margin);
    for strut in struts {
        for g in &strut.segments {
            mesher::frustum(&mut out, Vec3::from(g.from), Vec3::from(g.to), g.r_from, g.r_to, s.segments);
        }
        if let Some(b) = strut.bend {
            mesher::ball(&mut out, Vec3::from(b), s.shaft_diameter * 0.5, s.segments);
        }
        for k in 0..s.segments {
            let a = std::f32::consts::TAU * k as f32 / s.segments as f32;
            outline.push(mesh_core::glam::Vec2::from(strut.foot) + mesh_core::glam::Vec2::from_angle(a) * base_r);
        }
    }
    if let Some(r) = &s.raft {
        let inset = r.thickness / r.chamfer_deg.to_radians().tan().max(1e-3);
        mesher::raft(&mut out, &outline, r.thickness, inset);
    }
    out
}

fn analyze_indexed(mesh: &Mesh, profile: &Profile) -> Result<(ModelAnalysis, Bvh), SupportError> {
    if mesh.triangles.is_empty() {
        return Err(SupportError::Empty);
    }
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let start = Instant::now();
    let report = check_mesh(mesh);
    let voxel = f64::from(profile.printer.pixel_um[0] * profile.printer.pixel_um[1] * profile.printer.layer_um) * 1e-9;
    let negligible = |s: &mesh_core::analysis::Shell| s.signed_volume.abs() < voxel;
    let inverted = report.shells.iter().filter(|s| s.is_inverted() && !negligible(s)).count();
    if !report.open_edges.is_empty()
        || !report.non_manifold_edges.is_empty()
        || !report.flipped_edges.is_empty()
        || inverted > 0
    {
        return Err(SupportError::NotPrintReady {
            open_edges: report.open_edges.len(),
            non_manifold_edges: report.non_manifold_edges.len(),
            flipped_edges: report.flipped_edges.len(),
            inverted_shells: inverted,
        });
    }
    let negligible_shells = report.shells.iter().filter(|s| s.closed && negligible(s)).count();
    let mut timings = Timings { check_ms: ms(start.elapsed()), ..Default::default() };
    let start = Instant::now();
    let bvh = Bvh::new(mesh);
    timings.index_ms = ms(start.elapsed());
    let start = Instant::now();
    let layers = layers::analyze_layers(mesh, profile);
    timings.layers_ms = ms(start.elapsed());
    let start = Instant::now();
    let features = features::analyze_features(mesh, &bvh, profile);
    timings.features_ms = ms(start.elapsed());
    let b = mesh.bounds();
    let analysis = ModelAnalysis {
        triangles: mesh.triangles.len(),
        negligible_shells,
        bounds: [b.min.to_array(), b.max.to_array()],
        layers,
        features,
        timings,
    };
    Ok((analysis, bvh))
}

#[cfg(test)]
mod tests;
