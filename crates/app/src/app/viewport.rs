//! The 3D view both work screens share: mouse and keyboard camera control,
//! the fit button, a clickable axis gizmo and an empty-state prompt.

use eframe::egui::{self, Align2, Color32, Id, Key, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2};
use eframe::egui_wgpu;
use glam::{Mat4, Vec2, Vec3};
use mesh_core::Aabb;

use crate::camera::{OrbitCamera, View};
use crate::scene::{Draw, SceneCallback};
use crate::theme::{self, Button, Icon};

pub struct Scene {
    pub draws: Vec<Draw>,
    /// Everything drawn, so it stays between the clip planes.
    pub bounds: Aabb,
    /// What fitting and the standard views frame.
    pub fit: Aabb,
}

/// Shown over the view while there is nothing to look at.
pub struct Empty<'a> {
    pub title: &'a str,
    pub hint: &'a str,
    pub button: &'a str,
}

pub struct Shown {
    pub rect: Rect,
    pub view_proj: Mat4,
    /// The empty-state button was clicked.
    pub open: bool,
}

pub const HINT: &str = "Sol tık: döndür · Sağ tık: kaydır · Tekerlek: yakınlaştır · 1–7: görünümler · F: sığdır · P: perspektif/ortografik";

const VIEW_KEYS: [Key; 7] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7];

pub fn show(
    ui: &mut egui::Ui,
    id: &str,
    camera: &mut OrbitCamera,
    scene: Scene,
    empty: Option<Empty>,
    settings: &super::Settings,
) -> Shown {
    let colors = theme::colors(ui);
    let id = Id::unique(id);
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    camera.set_viewport(rect.width(), rect.height(), 0.0);

    let drag = Vec2::new(response.drag_delta().x, response.drag_delta().y);
    if response.dragged_by(egui::PointerButton::Primary) {
        camera.rotate(drag);
    }
    if response.dragged_by(egui::PointerButton::Secondary) || response.dragged_by(egui::PointerButton::Middle) {
        camera.pan(drag, rect.height());
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            camera.zoom(scroll);
        }
    }
    if response.double_clicked() {
        camera.fit(scene.fit);
    }
    shortcuts(ui.ctx(), camera, scene.fit);
    if camera.animate(ui.input(|i| i.stable_dt)) {
        ui.ctx().request_repaint();
    }

    let painter = ui.painter_at(rect);
    background(&painter, rect, colors);
    let (view_proj, eye) = camera.matrices(scene.bounds);
    let callback = SceneCallback { view_proj, eye, light: camera.light(), draws: scene.draws };
    painter.add(egui_wgpu::Callback::new_paint_callback(rect, callback));

    let mut open = false;
    match empty {
        Some(empty) => open = empty_state(ui, rect, &empty),
        None if settings.show_axes => gizmo(ui, id, rect, camera, scene.fit),
        None => {}
    }
    if ui.input(|i| !i.raw.hovered_files.is_empty()) {
        painter.rect(
            rect.shrink(8.0),
            12,
            colors.accent.gamma_multiply(0.08),
            Stroke::new(2.0, colors.accent),
            StrokeKind::Inside,
        );
        painter.text(rect.center(), Align2::CENTER_CENTER, "Dosyaları bırakın", theme::bold(22.0), colors.text);
    }
    Shown { rect, view_proj, open }
}

fn shortcuts(ctx: &egui::Context, camera: &mut OrbitCamera, fit: Aabb) {
    if ctx.egui_wants_keyboard_input() || ctx.memory(|m| m.top_modal_layer().is_some()) {
        return;
    }
    let (view, fit_pressed) = ctx.input(|i| {
        let plain = i.modifiers.is_none();
        let view = VIEW_KEYS.iter().position(|&k| plain && i.key_pressed(k)).map(|n| View::ALL[n]);
        (view, plain && i.key_pressed(Key::F))
    });
    if let Some(view) = view {
        camera.view(view, fit);
    }
    if fit_pressed {
        camera.fit(fit);
    }
}

fn background(painter: &egui::Painter, rect: Rect, palette: &theme::Palette) {
    let top = palette.view_top;
    let bottom = palette.view_bottom;
    let mut mesh = egui::epaint::Mesh::default();
    for (pos, color) in
        [(rect.left_top(), top), (rect.right_top(), top), (rect.right_bottom(), bottom), (rect.left_bottom(), bottom)]
    {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// Lives in the work screen header so the full canvas is available to the model.
pub(super) fn fit_button(ui: &mut egui::Ui, camera: &mut OrbitCamera, fit: Aabb) {
    if ui.add(Button::ghost("Sığdır").icon(Icon::Fit)).on_hover_text("Tümünü göster (F veya çift tık)").clicked()
    {
        camera.fit(fit);
    }
}

/// Axis directions as the camera sees them; clicking an axis looks along it.
fn gizmo(ui: &mut egui::Ui, id: Id, rect: Rect, camera: &mut OrbitCamera, fit: Aabb) {
    let colors = theme::colors(ui);
    struct Tip {
        pos: Pos2,
        depth: f32,
        color: Color32,
        label: &'static str,
        positive: bool,
        view: View,
    }
    let center = pos2(rect.left() + 66.0, rect.bottom() - 66.0);
    let len = 38.0;
    let (right, up, to_eye) = camera.basis();
    let axes = [
        (Vec3::X, "X", Color32::from_rgb(232, 88, 88), View::Right, View::Left),
        (Vec3::Y, "Y", Color32::from_rgb(110, 196, 96), View::Back, View::Front),
        (Vec3::Z, "Z", Color32::from_rgb(86, 146, 245), View::Top, View::Bottom),
    ];
    let mut tips = Vec::new();
    for (axis, label, color, toward, away) in axes {
        for positive in [true, false] {
            let d = if positive { axis } else { -axis };
            tips.push(Tip {
                pos: center + vec2(d.dot(right), -d.dot(up)) * len,
                depth: d.dot(to_eye),
                color,
                label,
                positive,
                view: if positive { toward } else { away },
            });
        }
    }
    tips.sort_by(|a, b| a.depth.total_cmp(&b.depth));

    let painter = ui.painter_at(rect);
    painter.circle_filled(center, len + 16.0, colors.panel.gamma_multiply(0.65));
    for tip in tips {
        let radius = if tip.positive { 10.0 } else { 7.0 };
        let hit = Rect::from_center_size(tip.pos, egui::Vec2::splat(radius * 2.0 + 4.0));
        let response = ui.interact(hit, id.with(("gizmo", tip.label, tip.positive)), Sense::click());
        if tip.positive {
            painter.line_segment([center, tip.pos], Stroke::new(2.0, tip.color));
            painter.circle_filled(tip.pos, radius, tip.color);
            painter.text(tip.pos, Align2::CENTER_CENTER, tip.label, theme::bold(12.0), Color32::from_rgb(18, 20, 25));
        } else {
            painter.circle_filled(tip.pos, radius, tip.color.gamma_multiply(0.3));
            painter.circle_stroke(tip.pos, radius, Stroke::new(1.0, tip.color.gamma_multiply(0.8)));
        }
        if response.hovered() {
            painter.circle_stroke(tip.pos, radius + 2.0, Stroke::new(1.5, colors.text));
        }
        if response.clicked() {
            camera.view(tip.view, fit);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip.view.description());
    }
}

fn empty_state(ui: &mut egui::Ui, rect: Rect, empty: &Empty) -> bool {
    let colors = theme::colors(ui);
    let painter = ui.painter_at(rect);
    let c = rect.center();
    // A backdrop keeps the text readable over the plate grid.
    let title_w = painter.layout_no_wrap(empty.title.to_owned(), theme::bold(21.0), colors.text).size().x;
    let hint_w = painter.layout_no_wrap(empty.hint.to_owned(), theme::regular(14.5), colors.text).size().x;
    let backdrop = Rect::from_center_size(c - vec2(0.0, 6.0), vec2(title_w.max(hint_w) + 72.0, 248.0));
    painter.rect(
        backdrop,
        16,
        colors.surface.gamma_multiply(0.96),
        Stroke::new(1.0, colors.border),
        StrokeKind::Inside,
    );
    theme::icon_badge(ui, c - vec2(0.0, 86.0), 34.0, Icon::Open);
    painter.text(c - vec2(0.0, 26.0), Align2::CENTER_CENTER, empty.title, theme::bold(21.0), colors.text);
    painter.text(c + vec2(0.0, 6.0), Align2::CENTER_CENTER, empty.hint, theme::regular(14.5), colors.text_dim);
    let button = Rect::from_center_size(c + vec2(0.0, 60.0), vec2(210.0, 44.0));
    ui.put(button, Button::primary(empty.button).icon(Icon::Open).height(44.0).width(210.0)).clicked()
}
