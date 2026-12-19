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
pub mod orientation;
pub mod profile;
pub mod ring;
pub mod select;
pub mod tree;

use std::time::{Duration, Instant};

use mesh_core::glam::{Mat4, Vec3};
use mesh_core::{Mesh, Report, analyze as check_mesh};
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
    Cancelled,
    NoOrientation,
    Empty,
    /// Holes or bad edges make the inside of the model ambiguous: repair it first.
    NotPrintReady {
        open_edges: usize,
        flipped_edges: usize,
        inverted_shells: usize,
    },
}

impl std::fmt::Display for SupportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SupportError::Cancelled => f.write_str("Yön araması iptal edildi."),
            SupportError::NoOrientation => {
                f.write_str("Denenen yönlerde baskı hacmine sığan bir destek yerleşimi bulunamadı.")
            }
            SupportError::Empty => f.write_str("Model boş."),
            SupportError::NotPrintReady { open_edges, flipped_edges, inverted_shells } => write!(
                f,
                "Önce modeli onarın ({open_edges} açık kenar, \
                 {flipped_edges} ters yönlü kenar, {inverted_shells} ters kabuk)."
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
    /// Unbalanced contacts allow a preview, but slices may be incomplete.
    pub unbalanced_edges: usize,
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
        let mut selection = select::select(&plan, &excluded);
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
            // At the retry limit, a selected tip may still have no shaft.
            // Only routed supports count towards validation and orientation ranking.
            if routed.iter().any(Result::is_err) {
                selection.chosen.retain(|c| !excluded[c.candidate as usize]);
                let mut covered = vec![false; plan.demands.len()];
                for choice in &selection.chosen {
                    for &id in &choice.covers {
                        covered[id as usize] = true;
                    }
                }
                selection.unreached = (0..covered.len()).filter(|&i| !covered[i]).map(|i| i as u32).collect();
                selection.total_cost =
                    selection.chosen.iter().map(|c| plan.candidates[c.candidate as usize].cost.total).sum();
            }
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
        ok: analysis.unbalanced_edges == 0 && floating.is_empty() && selection.unreached.is_empty(),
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

/// Recheck a supported part after its final plate transform on the printer pixel grid.
pub fn floating_regions(mesh: &Mesh, profile: &Profile) -> usize {
    layers::analyze_layers(mesh, profile).unabsorbed().filter(|i| i.layer > 0).count()
}

/// Meshes of every strut, plus one raft under all their bases.
fn build_supports(struts: &[Strut], profile: &Profile) -> Mesh {
    let s = &profile.supports;
    let mut out = Mesh::default();
    let mut outline = Vec::new();
    let base_r = s.base.diameter * 0.5 + s.raft.as_ref().map_or(0.0, |r| r.margin);
    for strut in struts {
        mesher::strut(&mut out, &strut.segments, s.segments);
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

/// Shared by the panel and the engine. Multiple-face contacts may be
/// previewed. Unbalanced contacts also prevent a positive final validation.
/// Returns the number of closed shells smaller than one printer voxel.
pub fn check_model(report: &Report, profile: &Profile) -> Result<usize, SupportError> {
    if report.triangles == 0 {
        return Err(SupportError::Empty);
    }
    let voxel = f64::from(profile.printer.pixel_um[0] * profile.printer.pixel_um[1] * profile.printer.layer_um) * 1e-9;
    let mut negligible_shells = 0;
    let mut inverted = 0;
    for shell in &report.shells {
        if shell.signed_volume.abs() < voxel {
            negligible_shells += usize::from(shell.closed);
        } else if shell.is_inverted() {
            inverted += 1;
        }
    }
    if !report.open_edges.is_empty() || !report.flipped_edges.is_empty() || inverted > 0 {
        return Err(SupportError::NotPrintReady {
            open_edges: report.open_edges.len(),
            flipped_edges: report.flipped_edges.len(),
            inverted_shells: inverted,
        });
    }
    Ok(negligible_shells)
}

/// A repeated face may be the only reason its three edges look unbalanced.
/// Try a working copy, then run the usual geometry check during generation.
pub fn retry_without_duplicates(report: &Report) -> bool {
    report.unbalanced_edges > 0
        && !report.duplicate_triangles.is_empty()
        && report.open_edges.is_empty()
        && report.flipped_edges.is_empty()
        && report.inverted_shells() == 0
}

/// Remove only exact repetitions in the same winding. Opposite faces can
/// be boundaries of touching solids and must remain paired.
pub fn remove_repeated_faces(prepared: &mut Mesh) {
    let mut seen = std::collections::HashSet::with_capacity(prepared.triangles.len());
    prepared.triangles.retain(|&[a, b, c]| seen.insert([a, b, c].min([b, c, a]).min([c, a, b])));
}

fn analyze_indexed(mesh: &Mesh, profile: &Profile) -> Result<(ModelAnalysis, Bvh), SupportError> {
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let start = Instant::now();
    let report = check_mesh(mesh);
    let negligible_shells = check_model(&report, profile)?;
    let unbalanced_edges = report.unbalanced_edges;
    drop(report);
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
        unbalanced_edges,
        bounds: [b.min.to_array(), b.max.to_array()],
        layers,
        features,
        timings,
    };
    Ok((analysis, bvh))
}

#[cfg(test)]
mod tests;
