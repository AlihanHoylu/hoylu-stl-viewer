//! Search the sphere of build directions, then compare actual routed and
//! re-sliced results. Only retain the winning mesh and compact alternatives.
use super::{Generated, Profile, SupportError, generate, prepare};
use mesh_core::{
    Aabb, Mesh,
    glam::{Mat4, Vec3},
};
use serde::Serialize;
use std::cmp::Ordering;

#[derive(Clone, Debug, Serialize)]
pub struct Rating {
    pub rotate_deg: [f32; 2],
    pub validated: bool,
    pub floating: usize,
    pub unreached: usize,
    pub supports: usize,
    pub volume_mm3: f64,
    pub peak_area_mm2: f32,
    pub height_mm: f32,
    pub footprint_mm2: f32,
    pub contact_penalty: f32,
    pub score: f64,
}

impl Rating {
    fn compare(&self, other: &Self) -> Ordering {
        // No saving in resin or time outweighs a failed check.
        (!self.validated, self.floating, self.unreached)
            .cmp(&(!other.validated, other.floating, other.unreached))
            .then_with(|| self.score.total_cmp(&other.score))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SearchReport {
    pub screened: usize,
    /// Best first. Each entry has been evaluated with the actual profile.
    pub ranked: Vec<Rating>,
}

pub struct Oriented {
    pub model: Mesh,
    pub transform: Mat4,
    pub generated: Generated,
    pub report: SearchReport,
}

fn fits(size: Vec3, plate: [f32; 3]) -> bool {
    let [w, d, h] = plate;
    size.z <= h && size.x <= w && size.y <= d
}

fn rate(rotate_deg: [f32; 2], model: &Mesh, g: &Generated, profile: &Profile) -> Option<Rating> {
    let bounds = model.bounds().union(g.supports.bounds());
    // The exported mesh is already centred on the model, and a tilted
    // support can extend further on one side. Check the actual placement.
    let mut size = bounds.min.abs().max(bounds.max.abs()) * 2.0;
    size.z = bounds.max.z;
    let a = &g.placement.analysis;
    let peak = a.layers.area_mm2.iter().copied().fold(0.0, f32::max);
    if peak <= 0.0 || !fits(size, profile.printer.plate_mm) || (g.struts.is_empty() && profile.supports.elevation > 0.0)
    {
        return None;
    }
    let v = &g.validation;
    let w = &profile.placement.weights;
    let mut contact = 0.0;
    let mut removal = 0.0;
    for s in &g.struts {
        let c = &g.placement.candidates[s.candidate as usize];
        contact += c.cost.surface;
        removal += c.cost.removal;
    }
    // Dimensionless costs scaled to the same model in every orientation.
    let length = v.model_volume_mm3.abs().cbrt().max(0.1);
    let area = length * length;
    let score = 3.0 * peak as f64 / area
        + size.z as f64 / length
        + w.volume as f64 * v.support_volume_mm3 / length.powi(3)
        + (w.count * g.struts.len() as f32 + w.surface * contact + w.removal * removal) as f64 / 10.0
        + w.footprint as f64 * v.raft_area_mm2 as f64 / area;
    Some(Rating {
        rotate_deg,
        validated: v.ok,
        floating: v.floating.len(),
        unreached: v.unreached,
        supports: g.struts.len(),
        volume_mm3: v.support_volume_mm3,
        peak_area_mm2: peak,
        height_mm: size.z,
        footprint_mm2: v.raft_area_mm2,
        contact_penalty: contact,
        score,
    })
}

fn rotation([x, y]: [f32; 2]) -> Mat4 {
    Mat4::from_rotation_y(y.to_radians()) * Mat4::from_rotation_x(x.to_radians())
}

fn up(angles: [f32; 2]) -> Vec3 {
    rotation(angles).transpose().transform_vector3(Vec3::Z)
}

// A coarse surface estimate keeps full resolution slicing out of the grid
// search. Prefer downward faces nearer the plate and small projected areas.
// Force the current direction, file orientation and principal axes into
// the shortlist even if their estimates are poor.
fn shortlist(mesh: &Mesh, profile: &Profile, current: [f32; 2]) -> (usize, Vec<[f32; 2]>) {
    let mut grid = vec![current, [0., 0.], [90., 0.], [-90., 0.], [180., 0.], [0., 90.], [0., -90.]];
    let seeds = grid.len();
    for y in (-75..=75).step_by(15) {
        for x in (-165..=180).step_by(15) {
            grid.push([x as f32, y as f32]);
        }
    }
    let stride = mesh.triangles.len().div_ceil(24_000).max(1);
    let faces: Vec<_> = mesh
        .iter_triangles()
        .step_by(stride)
        .map(|[a, b, c]| {
            let normal = (b - a).cross(c - a);
            ((a + b + c) / 3.0, normal, normal.length())
        })
        .collect();
    let limit = profile.analysis.critical_angle_deg.to_radians().sin();
    let mut seen: Vec<Vec3> = Vec::new();
    let mut chosen = Vec::new();
    let mut costs = Vec::new();
    for (i, angles) in grid.into_iter().enumerate() {
        let axis = up(angles);
        if !axis.is_finite() || seen.iter().any(|d| d.dot(axis) > 0.999999) {
            continue;
        }
        seen.push(axis);
        let rot = rotation(angles);
        let b = mesh.positions.iter().fold(Aabb::EMPTY, |b, p| b.with(rot.transform_point3(*p)));
        let size = b.size();
        if !fits(size + Vec3::Z * profile.supports.elevation, profile.printer.plate_mm) {
            continue;
        }
        if i < seeds {
            chosen.push(angles);
            continue;
        }
        let mut cost = 0.0f64;
        for &(center, normal, area) in &faces {
            let down = -normal.dot(axis);
            if down > 0.0 {
                let height = (center.dot(axis) - b.min.z) / size.z.max(1e-6);
                let slope = (down - limit * area).max(0.0);
                cost += (down * 0.2 + slope * (1.0 + height)) as f64;
            }
        }
        costs.push((cost, angles));
    }
    costs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let budget = if mesh.triangles.len() > 500_000 { 10 } else { 14 };
    for separation in [30.0f32, 14.0, 0.1] {
        for &(_, angles) in &costs {
            if chosen.len() >= budget {
                break;
            }
            if chosen.iter().all(|&other| up(angles).dot(up(other)) < separation.to_radians().cos()) {
                chosen.push(angles);
            }
        }
    }
    (seen.len(), chosen)
}

/// `mesh` is in its original coordinates. The supplied direction is also
/// tried, so a valid manual choice can compete with the search results.
/// Return false from `progress(completed, total)` to stop between candidates.
pub fn search(
    mesh: &Mesh,
    profile: &Profile,
    current: [f32; 2],
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Oriented, SupportError> {
    if !progress(0, 1) {
        return Err(SupportError::Cancelled);
    }
    super::check_model(&mesh_core::analyze(mesh), profile)?;
    let (screened, mut angles) = shortlist(mesh, profile, current);
    let initial = angles.len();
    let mut best = None;
    let mut best_index = 0;
    let mut ranked: Vec<Rating> = Vec::new();
    for i in 0..initial + 4 {
        if !progress(i, initial + 4) {
            return Err(SupportError::Cancelled);
        }
        if i == initial {
            let Some(winner) = ranked.get(best_index) else { break };
            let [x, y] = winner.rotate_deg;
            let wrap = |a: f32| (a + 180.0).rem_euclid(360.0) - 180.0;
            for next in [[wrap(x + 5.), y], [wrap(x - 5.), y], [x, wrap(y + 5.)], [x, wrap(y - 5.)]] {
                if !angles.contains(&next) {
                    angles.push(next);
                }
            }
        }
        let Some(&angle) = angles.get(i) else { break };
        let (model, transform) = prepare(mesh, angle[0], angle[1], profile.supports.elevation);
        let bounds = model.bounds();
        if !fits(Vec3::new(bounds.size().x, bounds.size().y, bounds.max.z), profile.printer.plate_mm) {
            continue;
        }
        let Ok(generated) = generate(&model, profile) else { continue };
        let Some(candidate) = rate(angle, &model, &generated, profile) else { continue };
        if ranked.get(best_index).is_none_or(|b| candidate.compare(b).is_lt()) {
            best_index = ranked.len();
            best = Some((model, transform, generated));
        }
        ranked.push(candidate);
    }
    if !progress(initial + 4, initial + 4) {
        return Err(SupportError::Cancelled);
    }
    let (model, transform, generated) = best.ok_or(SupportError::NoOrientation)?;
    ranked.sort_by(Rating::compare);
    Ok(Oriented { model, transform, generated, report: SearchReport { screened, ranked } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::tests::starting;
    use mesh_core::primitives::cuboid;

    #[test]
    fn search_uses_the_original_frame_and_retains_three_choices() {
        let mesh = cuboid(Vec3::new(1., 3., 5.), Vec3::new(4., 5., 6.));
        let mut p = starting();
        p.printer.pixel_um = [100.0; 2];
        p.printer.layer_um = 100.0;
        let custom = [-24.0, 11.0];
        let mut fraction = 0.;
        let result = search(&mesh, &p, custom, |i, n| {
            let next = i as f32 / n as f32;
            assert!(next >= fraction);
            fraction = next;
            true
        })
        .unwrap();
        assert_eq!(fraction, 1.0);
        let ranks = &result.report.ranked;
        assert!(ranks.len() >= 3);
        assert!(ranks.iter().any(|r| r.rotate_deg == custom));
        assert!(ranks.iter().any(|r| r.rotate_deg == [0., 0.]));
        assert!(ranks.windows(2).all(|w| !w[0].compare(&w[1]).is_gt()));
        let winner = &ranks[0];
        let [x, y] = winner.rotate_deg;
        let (model, transform) = prepare(&mesh, x, y, p.supports.elevation);
        assert_eq!(result.transform, transform);
        assert_eq!(result.model.positions, model.positions);
        assert_eq!(winner.supports, result.generated.struts.len());
        assert_eq!(winner.validated, result.generated.validation.ok);
        let mut invalid = winner.clone();
        invalid.score = 0.;
        invalid.validated = false;
        invalid.floating += 1;
        assert!(winner.compare(&invalid).is_lt());
    }

    #[test]
    fn cancellation_oversize_and_open_models_do_not_select_a_direction() {
        let mut mesh = cuboid(Vec3::ZERO, Vec3::ONE);
        let mut p = starting();
        assert!(matches!(search(&mesh, &p, [0., 0.], |_, _| false), Err(SupportError::Cancelled)));
        p.printer.plate_mm = [0.5; 3];
        assert!(matches!(search(&mesh, &p, [0., 0.], |_, _| true), Err(SupportError::NoOrientation)));
        mesh.triangles.pop();
        assert!(matches!(search(&mesh, &p, [0., 0.], |_, _| true), Err(SupportError::NotPrintReady { .. })));
    }
}
