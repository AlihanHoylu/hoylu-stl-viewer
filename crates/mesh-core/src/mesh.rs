use glam::Vec3;
use rustc_hash::FxHashMap;

use crate::stl::Triangle;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub const EMPTY: Aabb = Aabb { min: Vec3::INFINITY, max: Vec3::NEG_INFINITY };

    pub fn from_points<'a>(points: impl IntoIterator<Item = &'a Vec3>) -> Aabb {
        points.into_iter().fold(Aabb::EMPTY, |b, &p| b.with(p))
    }

    pub fn with(self, p: Vec3) -> Aabb {
        Aabb { min: self.min.min(p), max: self.max.max(p) }
    }

    pub fn union(self, o: Aabb) -> Aabb {
        Aabb { min: self.min.min(o.min), max: self.max.max(o.max) }
    }

    pub fn is_empty(&self) -> bool {
        !(self.min.cmple(self.max).all())
    }

    pub fn size(&self) -> Vec3 {
        if self.is_empty() { Vec3::ZERO } else { self.max - self.min }
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}

/// An indexed triangle mesh.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

impl Mesh {
    /// Builds an indexed mesh from a triangle soup, merging vertices whose
    /// coordinates are bit-identical. STL exporters write shared corners with
    /// identical values, so this recovers the original connectivity without
    /// a tolerance (tolerance-based stitching belongs to repair).
    pub fn from_triangles(soup: &[Triangle]) -> Mesh {
        fn key(v: Vec3) -> [u32; 3] {
            // +0.0 and -0.0 must map to the same vertex.
            v.to_array().map(|x| if x == 0.0 { 0 } else { x.to_bits() })
        }
        let mut index: FxHashMap<[u32; 3], u32> =
            FxHashMap::with_capacity_and_hasher(soup.len() / 2 + 3, Default::default());
        let mut positions = Vec::with_capacity(soup.len() / 2 + 3);
        let mut triangles = Vec::with_capacity(soup.len());
        for tri in soup {
            let mut ids = [0u32; 3];
            for (id, &v) in ids.iter_mut().zip(tri) {
                *id = *index.entry(key(v)).or_insert_with(|| {
                    positions.push(v);
                    (positions.len() - 1) as u32
                });
            }
            triangles.push(ids);
        }
        Mesh { positions, triangles }
    }

    pub fn triangle(&self, i: usize) -> Triangle {
        self.triangles[i].map(|v| self.positions[v as usize])
    }

    pub fn iter_triangles(&self) -> impl ExactSizeIterator<Item = Triangle> + '_ {
        (0..self.triangles.len()).map(|i| self.triangle(i))
    }

    pub fn bounds(&self) -> Aabb {
        Aabb::from_points(&self.positions)
    }

    pub fn translate(&mut self, offset: Vec3) {
        for p in &mut self.positions {
            *p += offset;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welds_shared_corners_including_signed_zero() {
        let soup = [[Vec3::ZERO, Vec3::X, Vec3::Y], [Vec3::new(-0.0, 0.0, 0.0), Vec3::Y, Vec3::NEG_X]];
        let m = Mesh::from_triangles(&soup);
        assert_eq!(m.positions.len(), 4);
        assert_eq!(m.triangles, vec![[0, 1, 2], [0, 2, 3]]);
        assert_eq!(m.bounds().size(), Vec3::new(2.0, 1.0, 0.0));
    }
}
