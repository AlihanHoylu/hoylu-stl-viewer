//! Tiny software renderer for STL thumbnails.
//!
//! No GPU: an orthographic 3/4 view, a depth buffer and flat two-sided
//! shading, supersampled 2x for smooth edges. Triangles are drawn one at a
//! time, so a file can be streamed through it without being held in memory.

use std::io::{Read, Seek, SeekFrom};

use mesh_core::glam::{Mat3, Vec3};
use mesh_core::stl::{self, StlError, Triangle};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error(transparent)]
    Stl(#[from] StlError),
    #[error("the file contains no drawable triangles")]
    Empty,
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Straight-alpha RGBA8, rows top to bottom.
    pub rgba: Vec<u8>,
}

impl Image {
    /// Premultiplied BGRA, the layout Windows expects for `WTSAT_ARGB` thumbnails.
    pub fn to_premultiplied_bgra(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.rgba.len());
        for px in self.rgba.as_chunks::<4>().0 {
            let a = px[3] as u32;
            let pm = |c: u8| ((c as u32 * a + 127) / 255) as u8;
            out.extend_from_slice(&[pm(px[2]), pm(px[1]), pm(px[0]), px[3]]);
        }
        out
    }
}

/// The view used for thumbnails: from the front-right and slightly above. World Z is up.
pub fn default_view() -> Mat3 {
    view(35f32.to_radians(), 25f32.to_radians())
}

/// Rotation into view space, where x points right, y up and z towards the viewer.
pub fn view(yaw: f32, pitch: f32) -> Mat3 {
    let eye = Vec3::new(yaw.sin() * pitch.cos(), -yaw.cos() * pitch.cos(), pitch.sin());
    let right = Vec3::Z.cross(eye).normalize();
    let up = eye.cross(right);
    Mat3::from_cols(right, up, eye).transpose()
}

/// Renders an STL from a seekable stream in two passes (framing, then
/// drawing), keeping memory use independent of the file size.
pub fn render_stl<R: Read + Seek>(mut reader: R, size: u32) -> Result<Image, RenderError> {
    let rot = default_view();
    let mut bounds = ViewBounds::new(rot);
    stl::visit(&mut reader, |t| bounds.add(t))?;
    let mut renderer = bounds.renderer(size).ok_or(RenderError::Empty)?;
    reader.seek(SeekFrom::Start(0)).map_err(StlError::from)?;
    stl::visit(&mut reader, |t| renderer.draw(t))?;
    Ok(renderer.finish())
}

pub fn render_triangles(triangles: &[Triangle], size: u32) -> Result<Image, RenderError> {
    let mut bounds = ViewBounds::new(default_view());
    triangles.iter().for_each(|t| bounds.add(t));
    let mut renderer = bounds.renderer(size).ok_or(RenderError::Empty)?;
    triangles.iter().for_each(|t| renderer.draw(t));
    Ok(renderer.finish())
}

/// View-space bounding box, so framing is tight for the chosen view angle.
pub struct ViewBounds {
    rot: Mat3,
    min: Vec3,
    max: Vec3,
}

impl ViewBounds {
    pub fn new(rot: Mat3) -> Self {
        ViewBounds { rot, min: Vec3::INFINITY, max: Vec3::NEG_INFINITY }
    }

    pub fn add(&mut self, tri: &Triangle) {
        for &p in tri {
            let v = self.rot * p;
            if v.is_finite() {
                self.min = self.min.min(v);
                self.max = self.max.max(v);
            }
        }
    }

    pub fn renderer(&self, size: u32) -> Option<Renderer> {
        (size > 0 && self.min.cmple(self.max).all()).then(|| Renderer::new(size, self.rot, self.min, self.max))
    }
}

const EMPTY: f32 = f32::NEG_INFINITY;
const BASE_COLOR: Vec3 = Vec3::new(0.66, 0.71, 0.78);
const MARGIN: f32 = 0.05;

pub struct Renderer {
    rot: Mat3,
    supersample: usize,
    side: usize,
    scale: f32,
    center: Vec3,
    /// Depth difference (view units) treated as a crease when outlining.
    crease: f32,
    key_light: Vec3,
    fill_light: Vec3,
    half_vector: Vec3,
    depth: Vec<f32>,
    shade: Vec<f32>,
}

impl Renderer {
    fn new(size: u32, rot: Mat3, view_min: Vec3, view_max: Vec3) -> Self {
        let supersample = if size <= 512 { 2 } else { 1 };
        let side = size as usize * supersample;
        let extent = (view_max - view_min).truncate().max_element().max(1e-6);
        let key_light = Vec3::new(-0.35, 0.55, 0.75).normalize();
        Renderer {
            rot,
            supersample,
            side,
            scale: side as f32 * (1.0 - 2.0 * MARGIN) / extent,
            center: (view_min + view_max) * 0.5,
            crease: extent * 0.015,
            key_light,
            fill_light: Vec3::new(0.6, -0.25, 0.5).normalize(),
            half_vector: (key_light + Vec3::Z).normalize(),
            depth: vec![EMPTY; side * side],
            shade: vec![0.0; side * side],
        }
    }

    fn shade(&self, n: Vec3) -> f32 {
        let key = n.dot(self.key_light).max(0.0);
        let fill = n.dot(self.fill_light).max(0.0);
        let spec = n.dot(self.half_vector).max(0.0).powi(24);
        (0.28 + 0.62 * key + 0.2 * fill + 0.15 * spec).min(1.15)
    }

    pub fn draw(&mut self, tri: &Triangle) {
        let [ra, rb, rc] = tri.map(|p| self.rot * p - self.center);
        let normal = (rb - ra).cross(rc - ra);
        let len = normal.length();
        if !(len > 0.0 && len.is_finite()) {
            return;
        }
        // Two-sided: open shells and inverted normals still read correctly.
        let normal = normal / len;
        let shade = self.shade(if normal.z < 0.0 { -normal } else { normal });

        let half = self.side as f32 * 0.5;
        let px = |v: Vec3| Vec3::new(half + v.x * self.scale, half - v.y * self.scale, v.z);
        let (a, b, c) = (px(ra), px(rb), px(rc));

        let max_px = (self.side - 1) as f32;
        let lo_x = a.x.min(b.x).min(c.x).floor().max(0.0);
        let hi_x = a.x.max(b.x).max(c.x).ceil().min(max_px);
        let lo_y = a.y.min(b.y).min(c.y).floor().max(0.0);
        let hi_y = a.y.max(b.y).max(c.y).ceil().min(max_px);
        if lo_x > hi_x || lo_y > hi_y {
            return;
        }

        let area = edge(a, b, c);
        let mut covered = false;
        if area != 0.0 {
            for y in lo_y as usize..=hi_y as usize {
                for x in lo_x as usize..=hi_x as usize {
                    let p = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, 0.0);
                    let (w0, w1, w2) = (edge(b, c, p), edge(c, a, p), edge(a, b, p));
                    let inside = if area > 0.0 {
                        w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0
                    } else {
                        w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0
                    };
                    if inside {
                        covered = true;
                        let z = (w0 * a.z + w1 * b.z + w2 * c.z) / area;
                        self.plot(x, y, z, shade);
                    }
                }
            }
        }
        // Dense meshes have triangles smaller than a pixel that miss every
        // pixel centre; splat them so the surface does not render with gaps.
        if !covered && hi_x - lo_x <= 1.0 && hi_y - lo_y <= 1.0 {
            let centroid = (a + b + c) / 3.0;
            let x = centroid.x.clamp(0.0, max_px) as usize;
            let y = centroid.y.clamp(0.0, max_px) as usize;
            self.plot(x, y, a.z.max(b.z).max(c.z), shade);
        }
    }

    fn plot(&mut self, x: usize, y: usize, z: f32, shade: f32) {
        let i = y * self.side + x;
        if z > self.depth[i] {
            self.depth[i] = z;
            self.shade[i] = shade;
        }
    }

    /// Darkens silhouettes and depth steps so shapes stay readable at icon size.
    fn outline(&self, x: usize, y: usize) -> f32 {
        let d = self.depth[y * self.side + x];
        let mut factor: f32 = 1.0;
        for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
            let (nx, ny) = (x as isize + dx, y as isize + dy);
            let neighbour = if nx < 0 || ny < 0 || nx >= self.side as isize || ny >= self.side as isize {
                EMPTY
            } else {
                self.depth[ny as usize * self.side + nx as usize]
            };
            if neighbour == EMPTY {
                factor = factor.min(0.55);
            } else if neighbour - d > self.crease {
                factor = factor.min(0.75);
            }
        }
        factor
    }

    pub fn finish(self) -> Image {
        let ss = self.supersample;
        let size = self.side / ss;
        let mut rgba = Vec::with_capacity(size * size * 4);
        for oy in 0..size {
            for ox in 0..size {
                let mut color = Vec3::ZERO;
                let mut covered = 0;
                for sy in 0..ss {
                    for sx in 0..ss {
                        let (x, y) = (ox * ss + sx, oy * ss + sy);
                        if self.depth[y * self.side + x] != EMPTY {
                            covered += 1;
                            color += BASE_COLOR * self.shade[y * self.side + x] * self.outline(x, y);
                        }
                    }
                }
                if covered == 0 {
                    rgba.extend_from_slice(&[0, 0, 0, 0]);
                    continue;
                }
                let c = (color / covered as f32).clamp(Vec3::ZERO, Vec3::ONE) * 255.0;
                let alpha = (covered * 255 / (ss * ss)) as u8;
                rgba.extend_from_slice(&[c.x as u8, c.y as u8, c.z as u8, alpha]);
            }
        }
        Image { width: size as u32, height: size as u32, rgba }
    }
}

/// Twice the signed area of (a, b, p) in the image plane.
fn edge(a: Vec3, b: Vec3, p: Vec3) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mesh_core::primitives::cuboid;
    use std::io::Cursor;

    fn cube_stl() -> Vec<u8> {
        let mut bytes = Vec::new();
        stl::write_binary(&mut bytes, cuboid(Vec3::ZERO, Vec3::splat(10.0)).iter_triangles()).unwrap();
        bytes
    }

    #[test]
    fn cube_fills_the_centre_and_leaves_corners_transparent() {
        let img = render_stl(Cursor::new(cube_stl()), 64).unwrap();
        assert_eq!((img.width, img.height, img.rgba.len()), (64, 64, 64 * 64 * 4));
        let alpha = |x: usize, y: usize| img.rgba[(y * 64 + x) * 4 + 3];
        assert_eq!(alpha(32, 32), 255);
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(63, 63), 0);
    }

    #[test]
    fn streamed_and_in_memory_renders_match() {
        let bytes = cube_stl();
        let streamed = render_stl(Cursor::new(&bytes), 48).unwrap();
        let in_memory = render_triangles(&stl::parse(&bytes).unwrap(), 48).unwrap();
        assert_eq!(streamed.rgba, in_memory.rgba);
    }

    #[test]
    fn empty_file_is_an_error() {
        let mut bytes = Vec::new();
        stl::write_binary(&mut bytes, std::iter::empty::<Triangle>()).unwrap();
        assert!(matches!(render_stl(Cursor::new(bytes), 32), Err(RenderError::Empty)));
    }

    #[test]
    fn bgra_is_premultiplied() {
        let img = Image { width: 1, height: 1, rgba: vec![200, 100, 50, 128] };
        assert_eq!(img.to_premultiplied_bgra(), vec![25, 50, 100, 128]);
    }
}
