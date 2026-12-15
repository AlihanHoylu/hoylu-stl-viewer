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
