use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::camera::rh::{proj::directx, view};
use glam::{Mat4, Vec2, Vec3};
use mesh_core::Aabb;

const FOV_Y: f32 = 35.0 * PI / 180.0;
/// Free space around the scene when fitting, as a fraction of its size.
const FIT_MARGIN: f32 = 1.12;

/// Standard viewing directions. World Z is up, like the printer; the front of
/// the plate faces -Y.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Iso,
    Top,
    Front,
    Right,
    Left,
    Back,
    Bottom,
}

impl View {
    pub const ALL: [View; 7] = [View::Iso, View::Top, View::Front, View::Right, View::Left, View::Back, View::Bottom];

    pub fn label(self) -> &'static str {
        match self {
            View::Iso => "3B",
            View::Top => "Üst",
            View::Front => "Ön",
            View::Right => "Sağ",
            View::Left => "Sol",
            View::Back => "Arka",
            View::Bottom => "Alt",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            View::Iso => "Eğik açıdan bak",
            View::Top => "Üstten bak",
            View::Front => "Önden bak",
            View::Right => "Sağdan bak",
            View::Left => "Soldan bak",
            View::Back => "Arkadan bak",
            View::Bottom => "Alttan bak",
        }
    }

    /// (yaw, pitch) in radians.
    fn angles(self) -> (f32, f32) {
        match self {
            // Same angle as the Explorer thumbnails.
            View::Iso => (35f32.to_radians(), 25f32.to_radians()),
            View::Top => (0.0, FRAC_PI_2),
            View::Bottom => (0.0, -FRAC_PI_2),
            View::Front => (0.0, 0.0),
            View::Back => (PI, 0.0),
            View::Right => (FRAC_PI_2, 0.0),
            View::Left => (-FRAC_PI_2, 0.0),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Pose {
    target: Vec3,
    /// 0 looks from the front (-Y); positive values orbit towards +X.
    yaw: f32,
    /// -90° looks from below, 90° from above.
    pitch: f32,
    distance: f32,
}

/// Orbit camera around a target point, with animated moves to standard views.
pub struct OrbitCamera {
    pose: Pose,
    /// Where an animated move is heading.
    goal: Option<Pose>,
    /// Orthographic projection: sizes do not shrink with depth.
    pub ortho: bool,
    /// Width / height of the viewport, for fitting.
    aspect: f32,
    /// Part of the viewport height covered by a toolbar at the top; the
    /// picture is centred in the rest.
    inset: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        let (yaw, pitch) = View::Iso.angles();
        OrbitCamera {
            pose: Pose { target: Vec3::ZERO, yaw, pitch, distance: 300.0 },
            goal: None,
            ortho: false,
            aspect: 1.5,
            inset: 0.0,
        }
    }
}

/// Camera right, up and towards-the-eye directions for the given angles.
/// Right comes from the yaw alone, so looking straight down still has a basis.
fn basis(yaw: f32, pitch: f32) -> (Vec3, Vec3, Vec3) {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let to_eye = Vec3::new(cp * sy, -cp * cy, sp);
    let right = Vec3::new(cy, sy, 0.0);
    (right, to_eye.cross(right), to_eye)
}

/// Same angle in (-π, π].
fn wrap(angle: f32) -> f32 {
    let a = (angle + PI).rem_euclid(TAU) - PI;
    if a <= -PI { a + TAU } else { a }
}

impl OrbitCamera {
    fn current(&self) -> Pose {
        self.goal.unwrap_or(self.pose)
    }

    /// Right, up and towards-the-eye directions of the view as it is drawn.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        basis(self.pose.yaw, self.pose.pitch)
    }

    /// Light from over the viewer's left shoulder, moving with the camera.
    pub fn light(&self) -> Vec3 {
        let (right, up, to_eye) = self.basis();
        (to_eye + up * 0.6 - right * 0.4).normalize()
    }

    /// Viewport size in points, and how much of its top a toolbar covers.
    pub fn set_viewport(&mut self, width: f32, height: f32, top_inset: f32) {
        self.aspect = (width / height.max(1.0)).max(0.05);
        self.inset = (top_inset / height.max(1.0)).clamp(0.0, 0.5);
    }

    /// View-projection matrix and the eye position used for shading.
    /// `scene` bounds everything drawn, so it stays between the clip planes.
    pub fn matrices(&self, scene: Aabb) -> (Mat4, Vec3) {
        let p = self.pose;
        // Moves the picture down by half the inset, into the uncovered part.
        let shift = Mat4::from_translation(Vec3::new(0.0, -self.inset, 0.0));
        let (_, up, to_eye) = self.basis();
        let reach = if scene.is_empty() {
            1.0
        } else {
            (scene.center() - p.target).length() + scene.size().length() * 0.5 + 1.0
        };
        if self.ortho {
            // Keep the eye outside the scene; the zoom comes from `distance`.
            let back = reach + 1.0;
            let eye = p.target + to_eye * back;
            let half_h = p.distance * (FOV_Y * 0.5).tan();
            let half_w = half_h * self.aspect;
            let proj = directx::orthographic(-half_w, half_w, -half_h, half_h, 0.5, back + reach + 1.0);
            (shift * proj * view::look_at_mat4(eye, p.target, up), eye)
        } else {
            let eye = p.target + to_eye * p.distance;
            let near = (p.distance * 0.01).max(0.01);
            let far = p.distance * 2.0 + reach * 2.0;
            let proj = directx::perspective(FOV_Y, self.aspect, near, far);
            (shift * proj * view::look_at_mat4(eye, p.target, up), eye)
        }
    }

    /// Moves `pose` towards `goal`; true while still moving.
    pub fn animate(&mut self, dt: f32) -> bool {
        let Some(goal) = self.goal else { return false };
        let t = 1.0 - (-dt.clamp(0.0, 0.1) * 14.0).exp();
        let p = &mut self.pose;
        p.target = p.target.lerp(goal.target, t);
        p.yaw = wrap(p.yaw + wrap(goal.yaw - p.yaw) * t);
        p.pitch += (goal.pitch - p.pitch) * t;
        p.distance += (goal.distance - p.distance) * t;
        let done = p.target.distance(goal.target) < goal.distance * 1e-3
            && wrap(goal.yaw - p.yaw).abs() < 1e-3
            && (goal.pitch - p.pitch).abs() < 1e-3
            && (goal.distance - p.distance).abs() < goal.distance * 1e-3;
        if done {
            self.pose = goal;
            self.goal = None;
        }
        !done
    }

    pub fn is_animating(&self) -> bool {
        self.goal.is_some()
    }

    pub fn rotate(&mut self, drag: Vec2) {
        self.settle();
        let p = &mut self.pose;
        p.yaw = wrap(p.yaw - drag.x * 0.008);
        p.pitch = (p.pitch + drag.y * 0.008).clamp(-FRAC_PI_2, FRAC_PI_2);
    }

    /// Moves the target so the scene follows the pointer.
    pub fn pan(&mut self, drag: Vec2, viewport_height: f32) {
        self.settle();
        let world_per_px = 2.0 * self.pose.distance * (FOV_Y * 0.5).tan() / viewport_height.max(1.0);
        let (right, up, _) = self.basis();
        self.pose.target += (-right * drag.x + up * drag.y) * world_per_px;
    }

    pub fn zoom(&mut self, scroll: f32) {
        self.settle();
        self.pose.distance = (self.pose.distance * (-scroll * 0.002).exp()).clamp(0.5, 50_000.0);
    }

    /// Ends an animated move where it is, so direct input takes over.
    fn settle(&mut self) {
        self.goal = None;
    }

    /// Shows all of `bounds` from the current direction.
    pub fn fit(&mut self, bounds: Aabb) {
        let p = self.current();
        self.look(bounds, p.yaw, p.pitch);
    }

    /// Turns to a standard direction and shows all of `bounds`.
    pub fn view(&mut self, view: View, bounds: Aabb) {
        let (yaw, pitch) = view.angles();
        self.look(bounds, yaw, pitch);
    }

    /// The standard view the camera shows or is moving to, if any.
    pub fn current_view(&self) -> Option<View> {
        let p = self.current();
        View::ALL.into_iter().find(|v| {
            let (yaw, pitch) = v.angles();
            (pitch - p.pitch).abs() < 1e-3 && (pitch.abs() > 1.5 || wrap(yaw - p.yaw).abs() < 1e-3)
        })
    }

    fn look(&mut self, bounds: Aabb, yaw: f32, pitch: f32) {
        let (target, distance) = if bounds.is_empty() {
            let p = self.current();
            (p.target, p.distance)
        } else {
            (bounds.center(), self.fit_distance(bounds, yaw, pitch))
        };
        self.goal = Some(Pose { target, yaw, pitch, distance });
    }

    /// Distance from the centre of `bounds` at which all eight corners are in view.
    fn fit_distance(&self, bounds: Aabb, yaw: f32, pitch: f32) -> f32 {
        let (right, up, to_eye) = basis(yaw, pitch);
        let center = bounds.center();
        let tan_y = (FOV_Y * 0.5).tan();
        let tan_x = tan_y * self.aspect;
        // Only the part below the toolbar is free.
        let tan_y = tan_y * (1.0 - self.inset);
        let mut distance: f32 = 1.0;
        for i in 0..8 {
            let corner = Vec3::new(
                if i & 1 == 0 { bounds.min.x } else { bounds.max.x },
                if i & 2 == 0 { bounds.min.y } else { bounds.max.y },
                if i & 4 == 0 { bounds.min.z } else { bounds.max.z },
            );
            let d = corner - center;
            let (x, y) = (d.dot(right).abs() * FIT_MARGIN, d.dot(up).abs() * FIT_MARGIN);
            let needed = (y / tan_y).max(x / tan_x);
            // Perspective: a corner nearer the eye needs more room.
            let depth = if self.ortho { 0.0 } else { d.dot(to_eye) };
            distance = distance.max(needed + depth);
        }
        distance
    }

    /// Moves to look at `point` from close by, keeping the direction.
    pub fn focus(&mut self, point: Vec3, size: f32) {
        let p = self.current();
        self.goal = Some(Pose { target: point, distance: (size * 3.0).max(5.0), ..p });
    }

    /// Jumps to the end of any animated move.
    pub fn finish(&mut self) {
        if let Some(goal) = self.goal.take() {
            self.pose = goal;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(camera: &OrbitCamera, point: Vec3, scene: Aabb) -> Vec2 {
        let (m, _) = camera.matrices(scene);
        let clip = m * point.extend(1.0);
        Vec2::new(clip.x / clip.w, clip.y / clip.w)
    }

    fn cube() -> Aabb {
        Aabb { min: Vec3::splat(-10.0), max: Vec3::splat(10.0) }
    }

    fn at(view: View, ortho: bool) -> OrbitCamera {
        let mut camera = OrbitCamera { ortho, ..Default::default() };
        camera.view(view, cube());
        camera.finish();
        camera
    }

    #[test]
    fn top_view_has_x_right_and_y_up() {
        for ortho in [false, true] {
            let camera = at(View::Top, ortho);
            let right = project(&camera, Vec3::new(5.0, 0.0, 0.0), cube());
            let back = project(&camera, Vec3::new(0.0, 5.0, 0.0), cube());
            assert!(right.x > 0.05 && right.y.abs() < 1e-3, "{right:?}");
            assert!(back.y > 0.05 && back.x.abs() < 1e-3, "{back:?}");
        }
    }

    #[test]
    fn side_views_look_along_the_axes() {
        // From the right (+X) the back of the plate (+Y) is on the right of the screen.
        let right = project(&at(View::Right, false), Vec3::new(0.0, 5.0, 0.0), cube());
        assert!(right.x > 0.05, "{right:?}");
        let left = project(&at(View::Left, false), Vec3::new(0.0, 5.0, 0.0), cube());
        assert!(left.x < -0.05, "{left:?}");
        let front = project(&at(View::Front, false), Vec3::new(0.0, 0.0, 5.0), cube());
        assert!(front.y > 0.05 && front.x.abs() < 1e-3, "{front:?}");
    }

    #[test]
    fn fitted_corners_are_on_screen() {
        for view in View::ALL {
            for ortho in [false, true] {
                let camera = at(view, ortho);
                for i in 0..8 {
                    let c = Vec3::new(
                        if i & 1 == 0 { -10.0 } else { 10.0 },
                        if i & 2 == 0 { -10.0 } else { 10.0 },
                        if i & 4 == 0 { -10.0 } else { 10.0 },
                    );
                    let p = project(&camera, c, cube());
                    assert!(p.x.abs() < 1.0 && p.y.abs() < 1.0, "{view:?} {ortho} {p:?}");
                }
                assert_eq!(camera.current_view(), Some(view));
            }
        }
    }

    #[test]
    fn fitted_scene_stays_below_the_toolbar() {
        for view in View::ALL {
            for ortho in [false, true] {
                let mut camera = OrbitCamera { ortho, ..Default::default() };
                // A toolbar over the top tenth of the view.
                camera.set_viewport(1500.0, 1000.0, 100.0);
                camera.view(view, cube());
                camera.finish();
                for i in 0..8 {
                    let c = Vec3::new(
                        if i & 1 == 0 { -10.0 } else { 10.0 },
                        if i & 2 == 0 { -10.0 } else { 10.0 },
                        if i & 4 == 0 { -10.0 } else { 10.0 },
                    );
                    let p = project(&camera, c, cube());
                    assert!(p.x.abs() < 1.0 && p.y > -1.0 && p.y < 0.8, "{view:?} {ortho} {p:?}");
                }
            }
        }
    }

    #[test]
    fn animation_reaches_the_goal() {
        let mut camera = OrbitCamera::default();
        camera.view(View::Back, cube());
        let mut frames = 0;
        while camera.animate(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 600);
        }
        assert_eq!(camera.current_view(), Some(View::Back));
    }
}
