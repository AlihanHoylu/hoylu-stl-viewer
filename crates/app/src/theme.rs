//! Look of the app: fonts, colours, spacing and the few widgets egui lacks
//! (large buttons with drawn icons, cards, status pills, switches).
//!
//! Icons are drawn as lines rather than taken from a font, so they look the
//! same on every machine whatever fonts it has.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin, Painter, Pos2, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, Vec2, Widget, WidgetInfo, pos2, vec2,
};

pub const BG: Color32 = Color32::from_rgb(18, 20, 25);
pub const PANEL: Color32 = Color32::from_rgb(25, 28, 34);
pub const SURFACE: Color32 = Color32::from_rgb(33, 37, 45);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(42, 47, 58);
pub const SURFACE_ACTIVE: Color32 = Color32::from_rgb(52, 58, 71);
pub const BORDER: Color32 = Color32::from_rgb(45, 50, 61);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(68, 76, 93);
pub const TEXT: Color32 = Color32::from_rgb(232, 235, 241);
pub const TEXT_DIM: Color32 = Color32::from_rgb(152, 160, 176);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(108, 115, 131);
pub const ACCENT: Color32 = Color32::from_rgb(64, 128, 245);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(92, 150, 255);
pub const ACCENT_PRESSED: Color32 = Color32::from_rgb(48, 106, 214);
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(130, 175, 255);
pub const SUCCESS: Color32 = Color32::from_rgb(72, 194, 128);
pub const WARNING: Color32 = Color32::from_rgb(234, 182, 82);
pub const DANGER: Color32 = Color32::from_rgb(242, 102, 112);

/// Font family of headings and emphasised text.
const BOLD: &str = "bold";

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Fonts, spacing and colours for the whole app.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.all_styles_mut(style);
    ctx.set_theme(egui::Theme::Dark);
}

/// The system UI font (Segoe UI on Windows), with egui's own font as fallback.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut proportional = Vec::new();
    let mut emphasised = Vec::new();
    let add = |fonts: &mut FontDefinitions, name: &str, files: &[&str]| {
        let data = font_dirs().iter().flat_map(|dir| files.iter().map(move |f| dir.join(f))).find_map(|path| {
            let bytes = std::fs::read(path).ok()?;
            Some(FontData::from_owned(bytes))
        });
        data.map(|data| {
            fonts.font_data.insert(name.to_owned(), Arc::new(data));
            name.to_owned()
        })
    };
    let ui = add(&mut fonts, "ui", &["segoeui.ttf", "Arial.ttf"]);
    let ui_bold = add(&mut fonts, "ui-bold", &["seguisb.ttf", "segoeuib.ttf", "Arial Bold.ttf"]);
    let symbols = add(&mut fonts, "ui-symbols", &["seguisym.ttf"]);
    proportional.extend(ui.clone());
    emphasised.extend(ui_bold.or(ui));
    for list in [&mut proportional, &mut emphasised] {
        list.extend(symbols.clone());
        list.extend(fallback.iter().cloned());
    }
    fonts.families.insert(FontFamily::Proportional, proportional);
    fonts.families.insert(FontFamily::Name(BOLD.into()), emphasised);
    fonts
}

fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(windows) = std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot")) {
        dirs.push(PathBuf::from(windows).join("Fonts"));
    }
    if cfg!(target_os = "macos") {
        dirs.push(PathBuf::from("/System/Library/Fonts/Supplemental"));
    }
    dirs
}

fn style(style: &mut egui::Style) {
    style.text_styles = [
        (TextStyle::Small, regular(12.5)),
        (TextStyle::Body, regular(14.5)),
        (TextStyle::Button, regular(14.5)),
        (TextStyle::Heading, bold(19.0)),
        (TextStyle::Monospace, FontId::monospace(13.0)),
    ]
    .into();

    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 8.0);
    s.button_padding = vec2(12.0, 6.0);
    s.interact_size = vec2(44.0, 30.0);
    s.window_margin = Margin::same(12);
    s.menu_margin = Margin::same(6);
    s.indent = 18.0;
    s.combo_width = 150.0;
    s.icon_width = 18.0;
    s.icon_width_inner = 10.0;
    s.icon_spacing = 8.0;
    s.tooltip_width = 340.0;

    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = SURFACE;
    v.window_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = BG;
    v.faint_bg_color = Color32::from_rgb(29, 32, 39);
    v.hyperlink_color = ACCENT_TEXT;
    v.warn_fg_color = WARNING;
    v.error_fg_color = DANGER;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.6);
    v.selection.stroke = Stroke::new(1.5, TEXT);
    let w = &mut v.widgets;
    for (state, fill) in [
        (&mut w.inactive, SURFACE),
        (&mut w.hovered, SURFACE_HOVER),
        (&mut w.active, SURFACE_ACTIVE),
        (&mut w.open, SURFACE_HOVER),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.corner_radius = CornerRadius::same(7);
        state.bg_stroke = Stroke::new(1.0, BORDER);
    }
    w.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.hovered.fg_stroke = Stroke::new(1.5, TEXT);
    w.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.corner_radius = CornerRadius::same(7);
    style.visuals = v;
}

/// A rounded panel that groups related things.
pub fn card() -> Frame {
    Frame::new().fill(SURFACE).stroke(Stroke::new(1.0, BORDER)).corner_radius(10).inner_margin(Margin::same(14))
}

/// Floating frame over the 3D view.
pub fn overlay() -> Frame {
    Frame::new()
        .fill(Color32::from_rgba_unmultiplied(25, 28, 34, 235))
        .stroke(Stroke::new(1.0, BORDER_STRONG))
        .corner_radius(10)
        .inner_margin(Margin::same(4))
}

/// Small, dim title above a group of controls.
pub fn section(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(bold(13.0)).color(TEXT_DIM));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The main action of a screen or card.
    Primary,
    Secondary,
    /// No frame until hovered; for toolbars.
    Ghost,
    /// Ghost button that turns red on hover, for removing things.
    Danger,
}

/// Button with an optional drawn icon, sized for a mouse rather than a stylus.
pub struct Button<'a> {
    text: &'a str,
    icon: Option<Icon>,
    kind: Kind,
    selected: bool,
    width: Option<f32>,
    height: f32,
}

impl<'a> Button<'a> {
    pub fn new(text: &'a str) -> Self {
        Button { text, icon: None, kind: Kind::Secondary, selected: false, width: None, height: 36.0 }
    }

    pub fn primary(text: &'a str) -> Self {
        Button { kind: Kind::Primary, ..Button::new(text) }
    }

    pub fn ghost(text: &'a str) -> Self {
        Button { kind: Kind::Ghost, ..Button::new(text) }
    }

    pub fn danger(text: &'a str) -> Self {
        Button { kind: Kind::Danger, ..Button::new(text) }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Fixed width; `f32::INFINITY` fills the available width.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn wide(self) -> Self {
        self.width(f32::INFINITY)
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// Compact button for toolbars and lists.
    pub fn small(self) -> Self {
        self.height(30.0)
    }
}

impl Widget for Button<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let font = TextStyle::Button.resolve(ui.style());
        let galley = ui.painter().layout_no_wrap(self.text.to_owned(), font, Color32::PLACEHOLDER);
        let icon_size = if self.height < 34.0 { 16.0 } else { 18.0 };
        let icon_w = if self.icon.is_some() { icon_size } else { 0.0 };
        let gap = if self.icon.is_some() && !self.text.is_empty() { 8.0 } else { 0.0 };
        let padding = if self.text.is_empty() { (self.height - icon_w) / 2.0 } else { 14.0 };
        let content = icon_w + gap + galley.size().x;
        let natural = content + padding * 2.0;
        let width = match self.width {
            Some(w) if w.is_infinite() => ui.available_width().max(natural),
            Some(w) => w,
            None => natural,
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, self.height), Sense::click());
        response.widget_info(|| WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), self.selected, self.text));

        if ui.is_rect_visible(rect) {
            let hovered = response.hovered();
            let pressed = response.is_pointer_button_down_on();
            let (fill, stroke, color) = match (self.kind, self.selected) {
                (_, true) => (if hovered { ACCENT_HOVER } else { ACCENT }, Stroke::NONE, Color32::WHITE),
                (Kind::Primary, _) => {
                    let fill = if pressed {
                        ACCENT_PRESSED
                    } else if hovered {
                        ACCENT_HOVER
                    } else {
                        ACCENT
                    };
                    (fill, Stroke::NONE, Color32::WHITE)
                }
                (Kind::Secondary, _) => {
                    let fill = if pressed {
                        SURFACE_ACTIVE
                    } else if hovered {
                        SURFACE_HOVER
                    } else {
                        SURFACE
                    };
                    (fill, Stroke::new(1.0, if hovered { BORDER_STRONG } else { BORDER }), TEXT)
                }
                (Kind::Ghost, _) => {
                    let fill = if pressed {
                        SURFACE_ACTIVE
                    } else if hovered {
                        SURFACE_HOVER
                    } else {
                        Color32::TRANSPARENT
                    };
                    (fill, Stroke::NONE, if hovered { TEXT } else { TEXT_DIM })
                }
                (Kind::Danger, _) => {
                    let fill = if hovered { DANGER.gamma_multiply(0.18) } else { Color32::TRANSPARENT };
                    (fill, Stroke::NONE, if hovered { DANGER } else { TEXT_DIM })
                }
            };
            let painter = ui.painter();
            painter.rect(rect, 8, fill, stroke, StrokeKind::Inside);
            let mut x = rect.center().x - content / 2.0;
            if let Some(icon) = self.icon {
                let icon_rect = Rect::from_center_size(pos2(x + icon_w / 2.0, rect.center().y), Vec2::splat(icon_w));
                paint_icon(painter, icon, icon_rect, color);
                x += icon_w + gap;
            }
            let y = rect.center().y - galley.size().y / 2.0;
            painter.galley(pos2(x, y), galley, color);
        }
        if ui.is_enabled() { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
    }
}

/// Rounded label with a coloured dot, for a model's state.
pub fn pill(ui: &mut Ui, color: Color32, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), bold(13.5), color);
    let size = vec2(galley.size().x + 32.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 13, color.gamma_multiply(0.16));
    painter.circle_filled(pos2(rect.left() + 13.0, rect.center().y), 4.0, color);
    painter.galley(pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0), galley, color);
    response
}

/// Coloured dot in front of a line of text.
pub fn dot_label(ui: &mut Ui, color: Color32, text: impl Into<egui::WidgetText>) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, _) = ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, color);
        ui.label(text)
    })
    .inner
}

/// On/off switch with a label on its right.
pub fn switch(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), regular(14.5), TEXT);
    let track = vec2(36.0, 20.0);
    let size = vec2(track.x + 10.0 + galley.size().x, 28.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, text));
    let t = ui.ctx().animate_bool(response.id, *on);
    let painter = ui.painter();
    let track_rect = Rect::from_min_size(pos2(rect.left(), rect.center().y - track.y / 2.0), track);
    let off = if response.hovered() { SURFACE_ACTIVE } else { SURFACE_HOVER };
    painter.rect_filled(track_rect, 10, lerp_color(off, ACCENT, t));
    let knob_x = egui::lerp(track_rect.left() + 10.0..=track_rect.right() - 10.0, t);
    painter.circle_filled(pos2(knob_x, track_rect.center().y), 7.0, Color32::WHITE);
    painter.galley(pos2(track_rect.right() + 10.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// Number with − and + buttons, for copy counts.
pub fn stepper(ui: &mut Ui, value: &mut usize, max: usize) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let minus = ui.add_enabled(*value > 0, Button::ghost("").icon(Icon::Minus).height(28.0));
        if minus.clicked() {
            *value -= 1;
        }
        let mut response = ui.add_sized(
            vec2(40.0, 28.0),
            egui::DragValue::new(value).range(0..=max).speed(0.1).update_while_editing(false),
        );
        let plus = ui.add_enabled(*value < max, Button::ghost("").icon(Icon::Plus).height(28.0));
        if plus.clicked() {
            *value += 1;
        }
        if minus.clicked() || plus.clicked() {
            response.mark_changed();
        }
        response
    })
    .inner
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Home,
    Open,
    Save,
    Plus,
    Minus,
    Close,
    Repair,
    Fit,
    Plates,
    Cube,
    Eye,
    EyeOff,
    ArrowRight,
    Target,
    Trash,
}

/// Draws `icon` in `rect` with lines of `color`.
pub fn paint_icon(painter: &Painter, icon: Icon, rect: Rect, color: Color32) {
    let s = rect.width();
    let stroke = Stroke::new((s / 11.0).clamp(1.4, 3.5), color);
    let p = |x: f32, y: f32| pos2(rect.left() + x * s, rect.top() + y * rect.height());
    let line = |points: &[(f32, f32)]| {
        painter.add(Shape::line(points.iter().map(|&(x, y)| p(x, y)).collect(), stroke));
    };
    let closed = |points: &[(f32, f32)]| {
        painter.add(Shape::closed_line(points.iter().map(|&(x, y)| p(x, y)).collect(), stroke));
    };
    match icon {
        Icon::Home => {
            line(&[(0.08, 0.5), (0.5, 0.12), (0.92, 0.5)]);
            line(&[(0.22, 0.4), (0.22, 0.88), (0.78, 0.88), (0.78, 0.4)]);
            line(&[(0.42, 0.88), (0.42, 0.62), (0.58, 0.62), (0.58, 0.88)]);
        }
        Icon::Open => {
            closed(&[(0.08, 0.2), (0.38, 0.2), (0.48, 0.32), (0.92, 0.32), (0.92, 0.84), (0.08, 0.84)]);
            line(&[(0.08, 0.44), (0.92, 0.44)]);
        }
        Icon::Save => {
            line(&[(0.5, 0.1), (0.5, 0.62)]);
            line(&[(0.28, 0.42), (0.5, 0.64), (0.72, 0.42)]);
            line(&[(0.12, 0.66), (0.12, 0.88), (0.88, 0.88), (0.88, 0.66)]);
        }
        Icon::Plus => {
            line(&[(0.5, 0.18), (0.5, 0.82)]);
            line(&[(0.18, 0.5), (0.82, 0.5)]);
        }
        Icon::Minus => line(&[(0.18, 0.5), (0.82, 0.5)]),
        Icon::Close => {
            line(&[(0.24, 0.24), (0.76, 0.76)]);
            line(&[(0.76, 0.24), (0.24, 0.76)]);
        }
        Icon::Repair => {
            // Magic wand: automatic repair.
            line(&[(0.14, 0.86), (0.6, 0.4)]);
            line(&[(0.74, 0.08), (0.74, 0.4)]);
            line(&[(0.58, 0.24), (0.9, 0.24)]);
            line(&[(0.3, 0.12), (0.3, 0.3)]);
            line(&[(0.21, 0.21), (0.39, 0.21)]);
        }
        Icon::Fit => {
            for (cx, cy) in [(0.12, 0.12), (0.88, 0.12), (0.88, 0.88), (0.12, 0.88)] {
                let dx = if cx < 0.5 { 0.26 } else { -0.26 };
                let dy = if cy < 0.5 { 0.26 } else { -0.26 };
                line(&[(cx + dx, cy), (cx, cy), (cx, cy + dy)]);
            }
        }
        Icon::Plates => {
            for (x, y) in [(0.1, 0.1), (0.56, 0.1), (0.1, 0.56), (0.56, 0.56)] {
                let r = Rect::from_min_size(p(x, y), vec2(0.34 * s, 0.34 * s));
                painter.rect_stroke(r, (s * 0.06) as u8, stroke, StrokeKind::Middle);
            }
        }
        Icon::Cube => {
            closed(&[(0.5, 0.08), (0.88, 0.29), (0.88, 0.71), (0.5, 0.92), (0.12, 0.71), (0.12, 0.29)]);
            line(&[(0.12, 0.29), (0.5, 0.5), (0.88, 0.29)]);
            line(&[(0.5, 0.5), (0.5, 0.92)]);
        }
        Icon::Eye | Icon::EyeOff => {
            let n = 14;
            let upper: Vec<(f32, f32)> = (0..=n)
                .map(|i| {
                    let t = i as f32 / n as f32;
                    (0.06 + 0.88 * t, 0.5 - 0.3 * (t * std::f32::consts::PI).sin())
                })
                .collect();
            let mut outline = upper.clone();
            outline.extend(upper.iter().rev().skip(1).take(n - 1).map(|&(x, y)| (x, 1.0 - y)));
            closed(&outline);
            painter.circle_stroke(p(0.5, 0.5), 0.13 * s, stroke);
            if icon == Icon::EyeOff {
                line(&[(0.14, 0.86), (0.86, 0.14)]);
            }
        }
        Icon::ArrowRight => {
            line(&[(0.14, 0.5), (0.86, 0.5)]);
            line(&[(0.58, 0.22), (0.86, 0.5), (0.58, 0.78)]);
        }
        Icon::Target => {
            painter.circle_stroke(p(0.5, 0.5), 0.28 * s, stroke);
            for (a, b) in [
                ((0.5, 0.04), (0.5, 0.22)),
                ((0.5, 0.78), (0.5, 0.96)),
                ((0.04, 0.5), (0.22, 0.5)),
                ((0.78, 0.5), (0.96, 0.5)),
            ] {
                line(&[a, b]);
            }
        }
        Icon::Trash => {
            line(&[(0.12, 0.24), (0.88, 0.24)]);
            line(&[(0.38, 0.24), (0.38, 0.1), (0.62, 0.1), (0.62, 0.24)]);
            line(&[(0.2, 0.24), (0.26, 0.9), (0.74, 0.9), (0.8, 0.24)]);
        }
    }
}

/// Icon in a tinted circle, for menu cards and empty states.
pub fn icon_badge(painter: &Painter, center: Pos2, radius: f32, icon: Icon) {
    painter.circle_filled(center, radius, ACCENT.gamma_multiply(0.16));
    let size = radius * 1.05;
    paint_icon(painter, icon, Rect::from_center_size(center, Vec2::splat(size)), ACCENT_TEXT);
}
