//! Main menu shown when the app starts without files.

use std::path::PathBuf;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Align2, Frame, Key, Layout, Modifiers, Rect, Response, RichText, Sense, Stroke, StrokeKind, UiBuilder,
    pos2, vec2,
};

use super::{HoyluApp, Screen, file_name};
use crate::theme::{self, Button, Icon};

const CARD_HEIGHT: f32 = 236.0;
const RECENT_ROW: f32 = 50.0;
const RECENT_SHOWN: usize = 6;

impl HoyluApp {
    pub(super) fn home_screen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut go = None;
        let mut open_recent = None;
        let mut forget = false;
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            go = Some(Screen::Viewer);
        }
        egui::CentralPanel::default().frame(Frame::new().fill(theme::BG)).show(ui, |ui| {
            let full = ui.max_rect();
            // As many recent files as fit above the version line.
            let room = full.height() - (96.0 + 36.0 + CARD_HEIGHT + 56.0 + 2.0 * 32.0 + 40.0);
            let rows = ((room / RECENT_ROW).floor().max(0.0) as usize).min(RECENT_SHOWN);
            let recent: Vec<PathBuf> =
                self.settings.recent.iter().filter(|p| p.is_file()).take(rows).cloned().collect();
            let width = (full.width() - 64.0).clamp(320.0, 860.0);
            let recent_h = if recent.is_empty() { 0.0 } else { 56.0 + recent.len() as f32 * RECENT_ROW };
            let content_h = 96.0 + 36.0 + CARD_HEIGHT + recent_h;
            let top = ((full.height() - content_h) * 0.42).max(32.0);
            let column = Rect::from_min_size(pos2(full.center().x - width / 2.0, full.top() + top), vec2(width, content_h));
            let mut ui = ui.new_child(UiBuilder::new().max_rect(column).layout(Layout::top_down(Align::Min)));

            header(&mut ui);
            ui.add_space(36.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let w = (width - 16.0) / 2.0;
                let viewer = self.viewer.models.len();
                let footer = if viewer > 0 { format!("{viewer} model açık, devam et") } else { "STL dosyası seç".into() };
                let text = "STL dosyasını açın; açık kenarları, delikleri ve ters yüzleri görün, tek tıkla onarıp kaydedin.";
                if menu_card(ui, w, Icon::Cube, "Görüntüle ve onar", text, &footer).clicked() {
                    go = Some(Screen::Viewer);
                }
                let parts = self.arrange.ws.models.len();
                let footer = if parts > 0 { format!("{parts} parça hazır, devam et") } else { "Parçaları seç".into() };
                let text = "Parçaları adetleriyle, birbirine değmeden tablalara dizin ve her tablayı ayrı STL olarak kaydedin.";
                if menu_card(ui, w, Icon::Plates, "Tabla dizimi", text, &footer).clicked() {
                    go = Some(Screen::Arrange);
                }
            });

            if !recent.is_empty() {
                ui.add_space(28.0);
                ui.horizontal(|ui| {
                    theme::section(ui, "Son açılanlar");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        forget = ui.add(Button::ghost("Listeyi temizle").small()).clicked();
                    });
                });
                for path in &recent {
                    if recent_row(&mut ui, width, path).clicked() {
                        open_recent = Some(path.clone());
                    }
                }
            }
        });
        let painter = ui.painter();
        let version = format!("Hoylu {} · GPL-3.0 · açık kaynak", env!("CARGO_PKG_VERSION"));
        let bottom = ui.max_rect().center_bottom() - vec2(0.0, 16.0);
        painter.text(bottom, Align2::CENTER_BOTTOM, version, theme::regular(12.5), theme::TEXT_FAINT);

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

fn header(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 18.0;
        let (logo, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(logo, 16, theme::ACCENT);
        theme::paint_icon(
            painter,
            Icon::Cube,
            Rect::from_center_size(logo.center(), vec2(34.0, 34.0)),
            egui::Color32::WHITE,
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new("Hoylu").font(theme::bold(34.0)));
            ui.label(
                RichText::new("Reçine baskı için STL görüntüleme, onarım ve tabla dizimi")
                    .size(16.0)
                    .color(theme::TEXT_DIM),
            );
        });
    });
}

fn menu_card(ui: &mut egui::Ui, width: f32, icon: Icon, title: &str, text: &str, footer: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, CARD_HEIGHT), Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    let (fill, stroke) = if hovered {
        (theme::SURFACE_HOVER, Stroke::new(1.5, theme::ACCENT))
    } else {
        (theme::SURFACE, Stroke::new(1.0, theme::BORDER))
    };
    painter.rect(rect, 14, fill, stroke, StrokeKind::Inside);
    let pad = 26.0;
    let left = rect.left() + pad;
    theme::icon_badge(painter, pos2(left + 28.0, rect.top() + pad + 28.0), 28.0, icon);
    painter.text(pos2(left, rect.top() + pad + 76.0), Align2::LEFT_TOP, title, theme::bold(21.0), theme::TEXT);
    let galley = painter.layout(text.to_owned(), theme::regular(14.5), theme::TEXT_DIM, width - 2.0 * pad);
    painter.galley(pos2(left, rect.top() + pad + 110.0), galley, theme::TEXT_DIM);
    let y = rect.bottom() - pad - 8.0;
    let galley = painter.layout_no_wrap(footer.to_owned(), theme::bold(14.5), theme::ACCENT_TEXT);
    let footer_w = galley.size().x;
    painter.galley(pos2(left, y - galley.size().y / 2.0), galley, theme::ACCENT_TEXT);
    let arrow =
        Rect::from_center_size(pos2(left + footer_w + 16.0 + if hovered { 4.0 } else { 0.0 }, y), vec2(15.0, 15.0));
    theme::paint_icon(painter, Icon::ArrowRight, arrow, theme::ACCENT_TEXT);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn recent_row(ui: &mut egui::Ui, width: f32, path: &std::path::Path) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, RECENT_ROW - 4.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 10, theme::SURFACE);
    }
    let icon = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), vec2(20.0, 20.0));
    theme::paint_icon(painter, Icon::Cube, icon, if response.hovered() { theme::ACCENT_TEXT } else { theme::TEXT_DIM });
    let text_left = rect.left() + 52.0;
    let text_w = rect.right() - text_left - 110.0;
    let name = elided(painter, &file_name(path), theme::bold(14.5), theme::TEXT, text_w);
    painter.galley(pos2(text_left, rect.top() + 5.0), name, theme::TEXT);
    let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
    let folder = elided(painter, &folder, theme::regular(12.5), theme::TEXT_FAINT, text_w);
    painter.galley(pos2(text_left, rect.top() + 25.0), folder, theme::TEXT_FAINT);
    if response.hovered() {
        let pos = pos2(rect.right() - 16.0, rect.center().y);
        painter.text(pos, Align2::RIGHT_CENTER, "Görüntüle", theme::bold(14.0), theme::ACCENT_TEXT);
    }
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
