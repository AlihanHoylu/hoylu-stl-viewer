//! Struts from the chosen tips down to the raft.
//!
//! Every support is, from the top: the tip (inside the model, `penetration`
//! deep), the breakaway neck, the head widening to the shaft, the shaft, a
//! base cone and the raft. Head and shaft go straight down when nothing is in
//! the way. Otherwise the shaft leans up to `max_tilt_deg`, or leans first and
//! then drops straight (out of a ring's hole, say); failing that, the head
//! leans too, for tips on a sloping surface among fine detail. Shafts and bases keep
//! `safety_distance` from the model, heads `head_safety_distance`; tip and
//! neck touch it. A tip that cannot be routed is
//! reported, and placement picks another candidate in its place.

use mesh_core::glam::{Vec2, Vec3};
use mesh_query::Bvh;
use serde::Serialize;

use crate::candidates::Candidate;
use crate::profile::Profile;

/// Leaning directions tried around the vertical.
const AZIMUTHS: u32 = 16;
/// Steps of lean tried, up to `max_tilt_deg`.
const TILT_STEPS: u32 = 6;
/// Lengths of the leaning part tried before dropping straight.
const DOGLEG_STEPS: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SegmentKind {
    Tip,
    Neck,
    Head,
    Shaft,
    Base,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Segment {
    pub kind: SegmentKind,
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub r_from: f32,
    pub r_to: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Strut {
    pub candidate: u32,
    pub segments: Vec<Segment>,
    /// Where the shaft bends, if it leans and then drops.
    pub bend: Option<[f32; 3]>,
    /// Lean of the shaft from vertical, degrees.
    pub tilt_deg: f32,
    /// Centre of the base on the raft.
    pub foot: [f32; 2],
    pub length: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteError {
    /// The model sits too low over the raft for the head and base.
    TooLow,
    /// The head would touch the model next to the tip.
    HeadBlocked,
    /// No straight or bent shaft within the lean limit stays clear of the model.
    NoClearPath,
}

pub(crate) fn route(bvh: &Bvh, c: &Candidate, profile: &Profile) -> Result<Strut, RouteError> {
    let s = &profile.supports;
    let p = Vec3::from(c.contact);
    let r_tip = c.tip_diameter * 0.5;
    let r_neck = s.neck.diameter * 0.5;
    let r_head = s.head.diameter * 0.5;
    let r_shaft = s.shaft_diameter * 0.5;
    let floor_z = s.raft.as_ref().map_or(0.0, |r| r.thickness);
    let base_top = floor_z + s.base.height;
    let max_tilt = s.max_tilt_deg.to_radians();

    // The shaft keeps its full clearance once its clearance sphere no longer
    // reaches back past the head; up to there the head's clearance applies.
    let near = r_shaft + s.safety_distance;
    let shaft_clear = |a: Vec3, b: Vec3| {
        let length = a.distance(b);
        let split = a + (b - a) * (near / length.max(1e-6)).min(1.0);
        !bvh.capsule_hits(a, split, r_shaft + s.head_safety_distance)
            && (length <= near || !bvh.capsule_hits(split, b, r_shaft + s.safety_distance))
    };
    let lean = |tilt: f32, az: f32| Vec3::new(tilt.sin() * az.cos(), tilt.sin() * az.sin(), -tilt.cos());

    // Head axes: straight down first, then leaning, in a fixed order.
    let mut axes = vec![(0.0f32, -Vec3::Z)];
    for step in 1..=TILT_STEPS {
        let tilt = max_tilt * step as f32 / TILT_STEPS as f32;
        for k in 0..AZIMUTHS {
            axes.push((tilt, lean(tilt, std::f32::consts::TAU * k as f32 / AZIMUTHS as f32)));
        }
    }
    let mut last_error = RouteError::TooLow;
    for (head_tilt, axis) in axes {
        let neck_end = p + axis * s.neck.length;
        let head_end = neck_end + axis * s.head.length;
        if head_end.z < base_top + r_shaft {
            continue;
        }
        // The head may come close to the model only right at the neck: check
        // it from where its clearance no longer reaches the touched surface.
        let head_check = neck_end + axis * (s.head_safety_distance + r_head);
        if (head_check - neck_end).length() < s.head.length
            && bvh.capsule_hits(head_check, head_end, r_head + s.head_safety_distance)
        {
            last_error = RouteError::HeadBlocked;
            continue;
        }
        let drop = head_end.z - base_top;
        let floor = |q: Vec3| Vec3::new(q.x, q.y, base_top);
        let mut path: Option<(Vec3, Option<Vec3>, f32)> = None; // foot, bend, shaft tilt
        if head_tilt == 0.0 {
            // A straight head: straight down, leaning, or leaning then straight down.
            if shaft_clear(head_end, floor(head_end)) {
                path = Some((floor(head_end), None, 0.0));
            }
            'search: for step in 1..=TILT_STEPS {
                if path.is_some() {
                    break;
                }
                let tilt = max_tilt * step as f32 / TILT_STEPS as f32;
                for k in 0..AZIMUTHS {
                    let dir = lean(tilt, std::f32::consts::TAU * k as f32 / AZIMUTHS as f32);
                    if let Some(found) = lean_or_bend(head_end, dir, tilt, drop, &shaft_clear, &floor) {
                        path = Some(found);
                        break 'search;
                    }
                }
            }
        } else {
            // A leaning head: the shaft carries on in its direction, or bends down.
            path = lean_or_bend(head_end, axis, head_tilt, drop, &shaft_clear, &floor);
        }
        let Some((foot, bend, tilt)) = path else {
            last_error = RouteError::NoClearPath;
            continue;
        };
        return Ok(strut(
            c,
            p,
            axis,
            neck_end,
            head_end,
            foot,
            bend,
            tilt.max(head_tilt),
            profile,
            (r_tip, r_neck, r_head, r_shaft),
        ));
    }
    Err(last_error)
}

/// A shaft from `from` leaning along `dir` all the way to the base, or for a
/// part of the way and then straight down; the first that stays clear.
fn lean_or_bend(
    from: Vec3,
    dir: Vec3,
    tilt: f32,
    drop: f32,
    clear: &impl Fn(Vec3, Vec3) -> bool,
    floor: &impl Fn(Vec3) -> Vec3,
) -> Option<(Vec3, Option<Vec3>, f32)> {
    let full = drop / tilt.cos();
    let foot = from + dir * full;
    if clear(from, foot) {
        return Some((foot, None, tilt));
    }
    (1..DOGLEG_STEPS).find_map(|l| {
        let bend = from + dir * (full * l as f32 / DOGLEG_STEPS as f32);
        (clear(from, bend) && clear(bend, floor(bend))).then(|| (floor(bend), Some(bend), tilt))
    })
}

#[allow(clippy::too_many_arguments)]
fn strut(
    c: &Candidate,
    p: Vec3,
    axis: Vec3,
    neck_end: Vec3,
    head_end: Vec3,
    foot: Vec3,
    bend: Option<Vec3>,
    tilt: f32,
    profile: &Profile,
    (r_tip, r_neck, r_head, r_shaft): (f32, f32, f32, f32),
) -> Strut {
    let s = &profile.supports;
    let tip_top = p - axis * s.penetration;
    let seg = |kind, from: Vec3, to: Vec3, r_from, r_to| Segment {
        kind,
        from: from.to_array(),
        to: to.to_array(),
        r_from,
        r_to,
    };
    let mut segments = vec![
        seg(SegmentKind::Tip, tip_top, p, r_tip, r_tip),
        seg(SegmentKind::Neck, p, neck_end, r_neck, r_neck),
        seg(SegmentKind::Head, neck_end, head_end, r_neck, r_head),
    ];
    match bend {
        Some(b) => {
            segments.push(seg(SegmentKind::Shaft, head_end, b, r_head, r_shaft));
            segments.push(seg(SegmentKind::Shaft, b, foot, r_shaft, r_shaft));
        }
        None => segments.push(seg(SegmentKind::Shaft, head_end, foot, r_head, r_shaft)),
    }
    // Into the raft, or down onto the plate.
    let base_bottom = Vec3::new(foot.x, foot.y, s.raft.as_ref().map_or(0.0, |r| r.thickness * 0.5));
    segments.push(seg(SegmentKind::Base, foot, base_bottom, r_shaft, s.base.diameter * 0.5));
    let length = segments.iter().map(|g| Vec3::from(g.from).distance(Vec3::from(g.to))).sum();
    Strut {
        candidate: c.id,
        segments,
        bend: bend.map(|b| b.to_array()),
        tilt_deg: tilt.to_degrees(),
        foot: Vec2::new(foot.x, foot.y).to_array(),
        length,
    }
}
