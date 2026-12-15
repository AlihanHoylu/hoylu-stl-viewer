use glam::camera::rh::{proj::directx, view};
use glam::{Mat4, Vec2, Vec3};
use mesh_core::Aabb;

const FOV_Y: f32 = 35.0 * std::f32::consts::PI / 180.0;

/// Orbit camera around a target point. World Z is up, like the printer.
pub struct OrbitCamera {
    pub target: Vec3,
    /// 0 looks from the front (-Y); positive values orbit towards +X.
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        // Same angle as the Explorer thumbnails.
        OrbitCamera { target: Vec3::ZERO, yaw: 35f32.to_radians(), pitch: 25f32.to_radians(), distance: 300.0 }
    }
}

impl OrbitCamera {
    fn to_eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(cp * sy, -cp * cy, sp)
    }

    pub fn eye(&self) -> Vec3 {
        self.target + self.to_eye() * self.distance
    }

    fn basis(&self) -> (Vec3, Vec3) {
        let to_eye = self.to_eye();
        let right = Vec3::Z.cross(to_eye).normalize_or(Vec3::X);
        (right, to_eye.cross(right))
    }

    /// Light from over the viewer's left shoulder, moving with the camera.
    pub fn light(&self) -> Vec3 {
        let (right, up) = self.basis();
        (self.to_eye() + up * 0.6 - right * 0.4).normalize()
    }

    pub fn view_proj(&self, aspect: f32, scene_radius: f32) -> Mat4 {
        let view = view::look_at_mat4(self.eye(), self.target, Vec3::Z);
        let near = (self.distance * 0.01).max(0.01);
        let far = self.distance * 4.0 + scene_radius * 4.0;
        directx::perspective(FOV_Y, aspect.max(0.01), near, far) * view
    }

    pub fn rotate(&mut self, drag: Vec2) {
        self.yaw -= drag.x * 0.008;
        self.pitch = (self.pitch + drag.y * 0.008).clamp(-1.55, 1.55);
    }

    /// Moves the target so the scene follows the pointer.
    pub fn pan(&mut self, drag: Vec2, viewport_height: f32) {
        let world_per_px = 2.0 * self.distance * (FOV_Y * 0.5).tan() / viewport_height.max(1.0);
        let (right, up) = self.basis();
        self.target += (-right * drag.x + up * drag.y) * world_per_px;
    }

    pub fn zoom(&mut self, scroll: f32) {
        self.distance = (self.distance * (-scroll * 0.002).exp()).clamp(0.5, 50_000.0);
    }

    pub fn fit(&mut self, bounds: Aabb) {
        if bounds.is_empty() {
            return;
        }
        let radius = (bounds.size().length() * 0.5).max(1.0);
        self.target = bounds.center();
        self.distance = radius / (FOV_Y * 0.5).sin() * 1.1;
    }

    pub fn focus(&mut self, point: Vec3, size: f32) {
        self.target = point;
        self.distance = (size * 3.0).max(5.0);
    }
}
