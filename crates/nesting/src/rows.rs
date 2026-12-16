//! Interlocking rows for repeated parts. Bound the projected surface with
//! narrow vertical strips, sweeping every triangle edge (including supports).
//! Search both plate axes and every lateral phase of a periodic pair of rows.
//! A shortest-path DP packs the resulting strips into the available height.

use std::sync::OnceLock;

use super::{Layout, Mesh, Placement, Plate, Settings};
use mesh_core::glam::{Mat4, Vec2};
use rayon::prelude::*;

// Physical clearance includes a small allowance for float transforms.
const EPS: f32 = 0.0005;
const SLICES: usize = 512;

fn axes(p: Vec2, swap: bool) -> Vec2 {
    if swap { Vec2::new(p.y, p.x) } else { p }
}

struct Profile {
    angle: f32,
    min: Vec2,
    size: Vec2,
    bottom: Vec<f32>,
    top: Vec<f32>,
}

impl Profile {
    fn new(mesh: &Mesh, angle: f32, swap: bool, usable: Vec2, gap: f32) -> Option<Self> {
        let rotation = Mat4::from_rotation_z(angle);
        let xy: Vec<_> = mesh.positions.iter().map(|&p| axes(rotation.transform_point3(p).truncate(), swap)).collect();
        let (min, max) = xy.iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(lo, hi), &p| (lo.min(p), hi.max(p)));
        let size = max - min;
        if !size.cmpge(Vec2::ZERO).all() || !size.cmple(usable).all() {
            return None;
        }
        let step = (size.x + gap) / SLICES as f32;
        let mut bottom = vec![f32::INFINITY; SLICES];
        let mut top = vec![f32::NEG_INFINITY; SLICES];
        let column = |x: f32| ((x / step) as usize).min(SLICES - 1);
        for tri in &mesh.triangles {
            let [a, b, c] = tri.map(|i| xy[i as usize] - min);
            for (mut p, mut q) in [(a, b), (b, c), (c, a)] {
                if p.x > q.x {
                    std::mem::swap(&mut p, &mut q);
                }
                let (start, end) = (column(p.x), column(q.x));
                let mut y = p.y;
                for i in start..=end {
                    let next = if i == end {
                        q.y
                    } else {
                        let t = (((i + 1) as f32 * step - p.x) / (q.x - p.x)).clamp(0.0, 1.0);
                        p.y + (q.y - p.y) * t
                    };
                    bottom[i] = bottom[i].min(y.min(next));
                    top[i] = top[i].max(y.max(next));
                    y = next;
                }
            }
        }
        Some(Self { angle, min, size, bottom, top })
    }

    // Upper envelope of the entire periodic row plus a disc of radius gap.
    // The nearest two points in columns k apart can be (k-1) columns apart.
    fn expanded(&self, pitch: f32, gap: f32) -> Vec<f32> {
        let step = pitch / SLICES as f32;
        let mut expanded = vec![f32::NEG_INFINITY; SLICES];
        let radius = ((gap / step).ceil() as usize + 1).min(SLICES / 2);
        for k in 0..=radius {
            let dx = k.saturating_sub(1) as f32 * step;
            if dx > gap {
                break;
            }
            let dy = (gap * gap - dx * dx).sqrt();
            for (i, &height) in self.top.iter().enumerate() {
                for j in [(i + k) % SLICES, (i + SLICES - k) % SLICES] {
                    expanded[j] = expanded[j].max(height + dy);
                }
            }
        }
        expanded
    }
}

#[derive(Clone, Copy)]
struct Row {
    angle: f32,
    offset: Vec2,
    pitch: f32,
    count: usize,
}

#[derive(Clone, Copy)]
struct Band {
    first: Row,
    second: Option<Row>,
    height: f32,
    shift: f32,
}

impl Band {
    fn count(self) -> usize {
        self.first.count + self.second.map_or(0, |row| row.count)
    }
}

fn bands(mesh: &Mesh, angles: &[f32], swap: bool, usable: Vec2, gap: f32, count: usize) -> Vec<Band> {
    let profiles: Vec<_> = angles.par_iter().filter_map(|&a| Profile::new(mesh, a, swap, usable, gap)).collect();
    let mut options = Vec::<Band>::new();
    // For a given capacity only the shortest band matters.
    let mut add = |b: Band| {
        if b.height > usable.y {
            return;
        }
        if let Some(old) = options.iter_mut().find(|o| o.count() == b.count()) {
            if old.height > b.height {
                *old = b;
            }
        } else {
            options.push(b);
        }
    };
    for a in &profiles {
        let pitch = a.size.x + gap;
        let columns = |shift: f32| (((usable.x + gap - shift) / pitch).floor() as usize).min(count);
        let first = Row { angle: a.angle, offset: -a.min, pitch, count: columns(0.0) };
        if first.count == 0 {
            continue;
        }
        add(Band { first, second: None, height: a.size.y, shift: 0.0 });
        if count == 1 {
            continue;
        }
        let expanded = a.expanded(pitch, gap);
        for b in &profiles {
            // Equal periods keep the phase constant along the entire row.
            if (a.size.x - b.size.x).abs() > EPS * 0.1 {
                continue;
            }
            for phase in 0..SLICES {
                let shift = pitch * phase as f32 / SLICES as f32;
                let nx = columns(shift);
                if nx == 0 {
                    continue;
                }
                let mut dy = 0.0f32;
                for (i, &y) in b.bottom.iter().enumerate() {
                    dy = dy.max(expanded[(i + phase) % SLICES] - y);
                }
                let second = Row { angle: b.angle, offset: Vec2::new(shift, dy) - b.min, pitch, count: nx };
                add(Band { first, second: Some(second), height: a.size.y.max(dy + b.size.y), shift });
            }
        }
    }
    options
}

/// Band options of every part along both axes, computed once and reused by
/// every layout attempt (plate filling tries many copy counts).
pub(super) struct Strips<'a> {
    meshes: &'a [&'a Mesh],
    angles: &'a [f32],
    settings: &'a Settings,
    cache: Vec<[OnceLock<Vec<Band>>; 2]>,
}

impl<'a> Strips<'a> {
    pub(super) fn new(meshes: &'a [&'a Mesh], angles: &'a [f32], settings: &'a Settings) -> Self {
        Strips { meshes, angles, settings, cache: meshes.iter().map(|_| Default::default()).collect() }
    }

    /// Bands for up to `count` copies: rows longer than that are cut short,
    /// then only the lowest band per capacity is kept.
    fn bands(&self, part: usize, swap: bool, count: usize) -> Vec<Band> {
        let s = self.settings;
        let usable = axes(s.plate - Vec2::splat(2.0 * s.margin), swap);
        let gap = s.gap.max(0.0) + EPS;
        let all = self.cache[part][usize::from(swap)]
            .get_or_init(|| bands(self.meshes[part], self.angles, swap, usable, gap, usize::MAX));
        let mut options: Vec<Band> = Vec::new();
        for &band in all {
            let mut b = band;
            b.first.count = b.first.count.min(count);
            if let Some(second) = &mut b.second {
                second.count = second.count.min(count);
            }
            if let Some(old) = options.iter_mut().find(|o| o.count() == b.count()) {
                if old.height > b.height {
                    *old = b;
                }
            } else {
                options.push(b);
            }
        }
        options
    }
}

// Minimum height to fit n items. The last row can be partially occupied.
fn select(options: &[Band], count: usize, height: f32, gap: f32) -> Vec<Band> {
    let mut best = vec![(0.0, 0, 0)];
    for n in 1..=count {
        let mut choice = (f32::INFINITY, 0, 0);
        for (i, band) in options.iter().enumerate() {
            let rest = n.saturating_sub(band.count());
            let h = best[rest].0 + band.height + if rest == 0 { 0.0 } else { gap };
            if h < choice.0 {
                choice = (h, rest, i);
            }
        }
        if choice.0 > height {
            break;
        }
        best.push(choice);
    }
    let mut plan = Vec::new();
    let mut n = best.len() - 1;
    while n != 0 {
        let (_, rest, i) = best[n];
        plan.push(options[i]);
        n = rest;
    }
    plan
}

pub(super) fn arrange(strips: &Strips, counts: &[usize], order: &[usize], swap: bool) -> Layout {
    let s = strips.settings;
    let usable = axes(s.plate - Vec2::splat(2.0 * s.margin), swap);
    let gap = s.gap.max(0.0) + EPS;
    let mut layout = Layout::default();
    let mut heights = Vec::new();
    for &part in order {
        let bounds = strips.meshes[part].bounds();
        let height = bounds.size().z;
        let options = if height > s.max_height { Vec::new() } else { strips.bands(part, swap, counts[part]) };
        if options.is_empty() {
            layout.too_large.push(part);
            continue;
        }
        let mut left = counts[part];
        let mut index = 0;
        while left > 0 {
            let y = heights.get(index).copied().unwrap_or(0.0);
            let mut plan = select(&options, left, usable.y - y, gap);
            // On the last batch minimise the reserved rectangle, even when
            // a single long row would also hold all remaining copies.
            if part == *order.last().unwrap() && plan.len() == 1 && plan[0].count() >= left {
                let area = |b: &Band| {
                    let width = if b.second.is_some() {
                        (left.div_ceil(2) as f32 * b.first.pitch).max((left / 2) as f32 * b.first.pitch + b.shift)
                    } else {
                        left as f32 * b.first.pitch
                    };
                    width * (b.height + gap)
                };
                for &b in &options {
                    if b.count() >= left && b.height <= usable.y - y && area(&b) < area(&plan[0]) {
                        plan[0] = b;
                    }
                }
            }
            if plan.is_empty() {
                if index == heights.len() {
                    layout.too_large.push(part);
                    break;
                }
                index += 1;
                continue;
            }
            if index == heights.len() {
                layout.plates.push(Plate::default());
                heights.push(0.0);
            }
            let plate = &mut layout.plates[index];
            plate.height = plate.height.max(height);
            for band in plan {
                let origin = Vec2::new(0.0, heights[index]) - usable * 0.5;
                for col in 0..band.first.count {
                    for row in [Some(band.first), band.second].into_iter().flatten() {
                        if col >= row.count || left == 0 {
                            continue;
                        }
                        let pos = origin + row.offset + Vec2::new(row.pitch * col as f32, 0.0);
                        let offset = axes(pos, swap).extend(-bounds.min.z);
                        plate.placements.push(Placement { part, angle: row.angle, offset });
                        left -= 1;
                    }
                }
                heights[index] += band.height + gap;
            }
            index += 1;
        }
    }
    layout
}
