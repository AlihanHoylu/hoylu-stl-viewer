//! Small generated meshes for tests and demos.

use glam::Vec3;

use crate::mesh::Mesh;

/// Axis-aligned box with outward-facing, counter-clockwise triangles.
pub fn cuboid(min: Vec3, max: Vec3) -> Mesh {
    // Corner i takes x from bit 0, y from bit 1 and z from bit 2.
    let positions = (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            )
        })
        .collect();
    let triangles = vec![
        [0, 2, 1],
        [1, 2, 3], // -Z
        [4, 5, 6],
        [5, 7, 6], // +Z
        [0, 1, 5],
        [0, 5, 4], // -Y
        [2, 6, 7],
        [2, 7, 3], // +Y
        [0, 4, 6],
        [0, 6, 2], // -X
        [1, 3, 7],
        [1, 7, 5], // +X
    ];
    Mesh { positions, triangles }
}

/// Closed UV sphere: `segments` around Z (≥ 3), `rings` from pole to pole (≥ 2).
pub fn sphere(center: Vec3, radius: f32, segments: u32, rings: u32) -> Mesh {
    let (segments, rings) = (segments.max(3), rings.max(2));
    let mut positions = vec![center + Vec3::Z * radius, center - Vec3::Z * radius];
    for r in 1..rings {
        let polar = std::f32::consts::PI * r as f32 / rings as f32;
        for s in 0..segments {
            let azimuth = std::f32::consts::TAU * s as f32 / segments as f32;
            let dir = Vec3::new(polar.sin() * azimuth.cos(), polar.sin() * azimuth.sin(), polar.cos());
            positions.push(center + dir * radius);
        }
    }
    let ring = |r: u32, s: u32| 2 + (r - 1) * segments + s % segments;
    let mut triangles = Vec::new();
    for s in 0..segments {
        triangles.push([0, ring(1, s), ring(1, s + 1)]);
        triangles.push([1, ring(rings - 1, s + 1), ring(rings - 1, s)]);
    }
    for r in 1..rings - 1 {
        for s in 0..segments {
            let (a, b, c, d) = (ring(r, s), ring(r, s + 1), ring(r + 1, s), ring(r + 1, s + 1));
            triangles.push([a, c, d]);
            triangles.push([a, d, b]);
        }
    }
    Mesh { positions, triangles }
}

/// Closed cylinder standing on `base` along +Z, with `segments` sides (≥ 3).
pub fn cylinder(base: Vec3, radius: f32, height: f32, segments: u32) -> Mesh {
    let segments = segments.max(3);
    let mut positions = vec![base, base + Vec3::Z * height];
    for level in [0.0, height] {
        for s in 0..segments {
            let a = std::f32::consts::TAU * s as f32 / segments as f32;
            positions.push(base + Vec3::new(a.cos() * radius, a.sin() * radius, level));
        }
    }
    let bottom = |s: u32| 2 + s % segments;
    let top = |s: u32| 2 + segments + s % segments;
    let mut triangles = Vec::new();
    for s in 0..segments {
        triangles.push([0, bottom(s + 1), bottom(s)]);
        triangles.push([1, top(s), top(s + 1)]);
        triangles.push([bottom(s), bottom(s + 1), top(s + 1)]);
        triangles.push([bottom(s), top(s + 1), top(s)]);
    }
    Mesh { positions, triangles }
}

/// Closed torus around the Z axis through `center`: `major` is the distance
/// from the axis to the tube centre, `minor` the tube radius. A stand-in for a ring.
pub fn torus(center: Vec3, major: f32, minor: f32, segments: u32, sides: u32) -> Mesh {
    let (segments, sides) = (segments.max(3), sides.max(3));
    let mut positions = Vec::with_capacity((segments * sides) as usize);
    for s in 0..segments {
        let u = std::f32::consts::TAU * s as f32 / segments as f32;
        for t in 0..sides {
            let v = std::f32::consts::TAU * t as f32 / sides as f32;
            let r = major + minor * v.cos();
            positions.push(center + Vec3::new(r * u.cos(), r * u.sin(), minor * v.sin()));
        }
    }
    let id = |s: u32, t: u32| (s % segments) * sides + t % sides;
    let mut triangles = Vec::with_capacity((2 * segments * sides) as usize);
    for s in 0..segments {
        for t in 0..sides {
            let (a, b, c, d) = (id(s, t), id(s + 1, t), id(s, t + 1), id(s + 1, t + 1));
            triangles.push([a, b, d]);
            triangles.push([a, d, c]);
        }
    }
    Mesh { positions, triangles }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze;

    #[test]
    fn generated_solids_are_closed_and_face_outwards() {
        let solids = [
            cuboid(Vec3::ZERO, Vec3::ONE),
            sphere(Vec3::new(1.0, 2.0, 3.0), 2.0, 24, 12),
            cylinder(Vec3::ZERO, 1.5, 4.0, 20),
            torus(Vec3::ZERO, 10.0, 1.5, 48, 16),
        ];
        let pi = std::f64::consts::PI;
        let volumes =
            [1.0, 4.0 / 3.0 * pi * 2.0f64.powi(3), pi * 1.5f64.powi(2) * 4.0, 2.0 * pi.powi(2) * 10.0 * 1.5f64.powi(2)];
        for (mesh, volume) in solids.iter().zip(volumes) {
            let report = analyze(mesh);
            assert!(report.is_print_ready(), "{:?}", report.open_edges.len());
            assert_eq!(report.shells.len(), 1);
            let v = report.shells[0].signed_volume;
            assert!(v > 0.0 && (v - volume).abs() / volume < 0.05, "{v} vs {volume}");
        }
    }
}
