//! Main menu shown when the app starts without files.

mod illustration;

use std::path::Path;

use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Align2, Color32, Frame, Key, Layout, Modifiers, Rect, Response, RichText, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, pos2, vec2,
};

use super::{HoyluApp, Screen, file_name, preferences};
use crate::theme::{self, Button, Icon};

const HEADER_HEIGHT: f32 = 64.0;
const CARD_HEIGHT: f32 = 232.0;
const RECENT_ROW: f32 = 68.0;
const RECENT_SHOWN: usize = 6;

impl HoyluApp {
    pub(super) fn home_screen(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let colors = theme::colors(ui);
        let mut go = None;
        let mut open_recent = None;
        let mut forget = false;
        if self.preferences.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            go = Some(Screen::Viewer);
        }

        // Start on the first menu frame. Returning from a workspace skips the intro.
        let now = ui.input(|i| i.time);
        let elapsed = (now - *self.home_started.get_or_insert(now)) as f32;
        let intro = if self.settings.animate_home && self.screenshot.is_none() {
            (elapsed / 0.48).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if intro < 1.0 {
            ctx.request_repaint();
        }
        egui::CentralPanel::default().frame(Frame::new().fill(colors.bg)).show(ui, |ui| {
            let full = ui.max_rect();
            let width = (full.width() - 64.0).clamp(320.0, 880.0);
            let main_h = HEADER_HEIGHT + 32.0 + CARD_HEIGHT;
            let recent_header = 28.0 + 30.0 + 10.0;
            // Keep the last row clear of the version even at minimum window height.
            let room = full.height() - main_h - recent_header - 96.0;
            let limit =
                if self.settings.show_recent { (2 * (room / RECENT_ROW) as usize).min(RECENT_SHOWN) } else { 0 };
            let recent: Vec<_> = self.settings.recent.iter().filter(|p| p.is_file()).take(limit).collect();
            let recent_h =
                if recent.is_empty() { 0.0 } else { recent_header + recent.len().div_ceil(2) as f32 * RECENT_ROW };
            let content_h = main_h + recent_h;
            let top = ((full.height() - content_h) * 0.42).max(24.0);
            let offset = 14.0 * (1.0 - intro).powi(3);
            let origin = pos2(full.center().x - width / 2.0, full.top() + top + offset);
            let column = Rect::from_min_size(origin, vec2(width, content_h));
            let mut ui = ui.new_child(UiBuilder::new().max_rect(column).layout(Layout::top_down(Align::Min)));
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_opacity(1.0 - (1.0 - intro).powi(4));

            if header(&mut ui) {
                self.preferences = Some(preferences::Page::General);
            }
            ui.add_space(32.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 20.0;
                let w = (width - 20.0) / 2.0;
                if menu_card(ui, w, Screen::Viewer, self.viewer.models.len(), intro).clicked() {
                    go = Some(Screen::Viewer);
                }
                if menu_card(ui, w, Screen::Arrange, self.arrange.ws.models.len(), intro).clicked() {
                    go = Some(Screen::Arrange);
                }
            });

            if !recent.is_empty() {
                ui.add_space(28.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Son açılanlar").font(theme::bold(16.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        forget = ui.add(Button::ghost("Listeyi temizle").icon(Icon::Trash).small()).clicked();
                    });
                });
                ui.add_space(10.0);
                for pair in recent.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 20.0;
                        for &path in pair {
                            if recent_file(ui, (width - 20.0) / 2.0, path).clicked() {
                                open_recent = Some(path.clone());
                            }
                        }
                    });
                    ui.add_space(10.0);
                }
            }
        });

        let version = concat!(env!("PRODUCT_NAME"), " ", env!("CARGO_PKG_VERSION"));
        let bottom = ui.max_rect().center_bottom() - vec2(0.0, 16.0);
        ui.painter().text(bottom, Align2::CENTER_BOTTOM, version, theme::regular(12.5), colors.text_faint);

        if self.preferences.is_some() {
            return;
        }
        if forget {
            self.settings.recent.clear();
        }
        if let Some(path) = open_recent {
            self.screen = Screen::Viewer;
            self.open(Screen::Viewer, [path], &ctx);
        } else if let Some(screen) = go {
            self.enter(screen, &ctx);
        }
    }
}

fn header(ui: &mut Ui) -> bool {
    let colors = theme::colors(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_HEIGHT), Sense::hover());
    // Three print layers with the H cut into the top face.
    let at = |x, y| rect.min + vec2(x, y);
    let painter = ui.painter();
    for (y, ink) in [(37.0, colors.accent_text), (25.0, colors.accent), (13.0, Color32::from_rgb(26, 173, 190))] {
        for (x, shade) in [(2.0, ink), (62.0, ink.lerp_to_gamma(Color32::BLACK, 0.16))] {
            painter.add(egui::Shape::convex_polygon(
                vec![at(x, y), at(32.0, y + 15.0), at(32.0, y + 23.0), at(x, y + 8.0)],
                shade,
                Stroke::NONE,
            ));
        }
    }
    painter.add(egui::Shape::convex_polygon(
        vec![at(2.0, 13.0), at(32.0, -2.0), at(62.0, 13.0), at(32.0, 28.0)],
        Color32::from_rgb(26, 173, 190),
        Stroke::NONE,
    ));
    for (a, b) in [(at(18.0, 13.0), at(32.0, 6.0)), (at(32.0, 20.0), at(46.0, 13.0)), (at(25.0, 9.5), at(39.0, 16.5))] {
        painter.line_segment([a, b], Stroke::new(3.0, Color32::WHITE));
    }

    let mut title = LayoutJob::default();
    let name = env!("PRODUCT_NAME");
    let brand = name.trim_end_matches("PP");
    title.append(brand, 0.0, TextFormat::simple(theme::bold(34.0), colors.text));
    title.append(&name[brand.len()..], 0.0, TextFormat::simple(theme::bold(34.0), colors.accent_text));
    let mut labels = ui.new_child(
        UiBuilder::new().max_rect(Rect::from_min_size(rect.min + vec2(80.0, 1.0), vec2(240.0, HEADER_HEIGHT))),
    );
    labels.label(title);
    labels.label(RichText::new("Print Preparation").size(16.0).color(colors.text_dim));

    let settings = Rect::from_center_size(rect.right_center() - vec2(58.0, 0.0), vec2(116.0, 38.0));
    ui.place(settings, Button::new("Ayarlar").icon(Icon::Settings).width(116.0).height(38.0)).clicked()
}

fn menu_card(ui: &mut Ui, width: f32, screen: Screen, count: usize, intro: f32) -> Response {
    let colors = theme::colors(ui);
    let (icon, accent, title, text, footer) = match screen {
        Screen::Viewer => (
            Icon::Cube,
            colors.accent_text,
            "Model hazırlama",
            "STL modelindeki açık kenarları, delikleri ve ters yüzleri bulun. Tek tıkla onarın ve baskı için destekleyin.",
            if count > 0 { "Modele devam et".to_owned() } else { "STL dosyası seç".to_owned() },
        ),
        Screen::Arrange => (
            Icon::Plates,
            colors.teal,
            "Tabla dizimi",
            "Parça adetlerini belirleyin. Modelleri otomatik olarak tek tablaya dizin ve STL olarak kaydedin.",
            if count > 0 { format!("{count} parça ile devam et") } else { "Parçaları seç".to_owned() },
        ),
        Screen::Home => unreachable!(),
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, CARD_HEIGHT), Sense::click());
    let hover = ui.ctx().animate_bool(response.id, response.hovered() || response.has_focus());
    let painter = ui.painter();
    let shadow = egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(10) };
    painter.add(shadow.as_shape(rect, 16));
    let stroke = Stroke::new(1.0 + 0.5 * hover, colors.border.lerp_to_gamma(accent, hover));
    painter.rect(rect, 16, colors.surface, stroke, StrokeKind::Inside);
    let start = rect.min + vec2(26.0, 24.0);
    let badge = Rect::from_min_size(start, vec2(46.0, 46.0));
    painter.rect_filled(badge, 13, accent.gamma_multiply(0.11));
    theme::paint_icon(painter, icon, Rect::from_center_size(badge.center(), vec2(25.0, 25.0)), accent);
    illustration::paint(painter, rect.right_top() + vec2(-95.0, 60.0), screen, accent, intro, hover);

    painter.text(start + vec2(0.0, 63.0), Align2::LEFT_TOP, title, theme::bold(21.0), colors.text);
    let galley = painter.layout(text.to_owned(), theme::regular(14.5), colors.text_dim, width - 52.0);
    painter.galley(start + vec2(0.0, 96.0), galley, colors.text_dim);
    let pos = pos2(start.x, rect.bottom() - 34.0);
    let label = painter.text(pos, Align2::LEFT_CENTER, footer, theme::bold(14.5), accent);
    let arrow = Rect::from_center_size(label.right_center() + vec2(16.0 + hover * 4.0, 0.0), vec2(16.0, 16.0));
    theme::paint_icon(painter, Icon::ArrowRight, arrow, accent);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn recent_file(ui: &mut Ui, width: f32, path: &Path) -> Response {
    let colors = theme::colors(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(width, RECENT_ROW - 10.0), Sense::click());
    let painter = ui.painter();
    let active = response.hovered() || response.has_focus();
    let border = if active { colors.accent_text } else { colors.border };
    let fill = if active { colors.surface_hover } else { colors.surface };
    painter.rect(rect, 12, fill, Stroke::new(1.0, border), StrokeKind::Inside);

    let badge = Rect::from_center_size(rect.left_center() + vec2(34.0, 0.0), vec2(40.0, 30.0));
    painter.rect_filled(badge, 7, colors.accent.gamma_multiply(0.10));
    painter.text(badge.center(), Align2::CENTER_CENTER, "STL", theme::bold(12.0), colors.accent_text);
    let name = file_name(path);
    let folder = path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
    let text_w = width - 108.0;
    let title = elided(painter, &name, theme::bold(14.5), colors.text, text_w);
    let subtitle = elided(painter, &folder, theme::regular(12.5), colors.text_faint, text_w);
    painter.galley(rect.min + vec2(67.0, 10.0), title, colors.text);
    painter.galley(rect.min + vec2(67.0, 31.0), subtitle, colors.text_faint);
    if active {
        let arrow = Rect::from_center_size(rect.right_center() - vec2(23.0, 0.0), vec2(16.0, 16.0));
        theme::paint_icon(painter, Icon::ArrowRight, arrow, colors.accent_text);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(path.display().to_string())
}

/// One line of text, cut with "…" to fit `width`.
fn elided(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(10.0));
    painter.layout_job(job)
}
