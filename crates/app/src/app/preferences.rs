use eframe::egui::{
    self, Align, Align2, Color32, Layout, Rect, RichText, Sense, Stroke, StrokeKind, ThemePreference, Ui, vec2,
};

use crate::app::{Settings, connections};
use crate::theme::{self, Button, Icon};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    General,
    View,
    Plate,
    Connections,
    Shortcuts,
}

/// Changes are live. Closing the dialog keeps the current preferences.
pub(super) fn show(
    ctx: &egui::Context,
    settings: &mut Settings,
    page: &mut Page,
    connections: &mut Option<connections::Panel>,
) -> bool {
    let frame = egui::Frame::window(&ctx.global_style()).inner_margin(22).corner_radius(18);
    let modal = egui::Modal::new(egui::Id::unique("preferences")).frame(frame).show(ctx, |ui| {
        ui.set_width(624.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Ayarlar").font(theme::bold(22.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::ghost("").icon(Icon::Close).small()).on_hover_text("Kapat (Esc)").clicked() {
                    ui.close();
                }
            });
        });
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(vec2(624.0, 320.0), Layout::left_to_right(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            ui.vertical(|ui| {
                ui.set_width(160.0);
                ui.set_min_height(320.0);
                for (tab, label, icon) in [
                    (Page::General, "Genel", Icon::Settings),
                    (Page::View, "3B görünüm", Icon::Cube),
                    (Page::Plate, "Baskı tablası", Icon::Plates),
                    (Page::Connections, "Bağlantılar", Icon::Link),
                    (Page::Shortcuts, "Kısayollar", Icon::Keyboard),
                ] {
                    if ui.add(Button::ghost(label).icon(icon).selected(*page == tab).wide().left_aligned()).clicked() {
                        *page = tab;
                    }
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(410.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                match page {
                    Page::General => general(ui, settings),
                    Page::View => view(ui, settings),
                    Page::Plate => {
                        theme::section(ui, "Tabla ölçüleri ve yerleşim");
                        super::arrange::plate_settings(ui, settings);
                        ui.add_space(6.0);
                        hint(ui, "Tabla ölçüleri her iki ekranda da kullanılır. Yerleşim ayarlarını değiştirirseniz parçaları yeniden dizin.");
                    }
                    Page::Connections => {
                        let panel = connections.get_or_insert_with(|| connections::Panel::new(settings.mcp_root.as_ref()));
                        panel.show(ui, &mut settings.mcp_root);
                    }
                    Page::Shortcuts => shortcuts(ui),
                }
            });
        });
        ui.separator();
        ui.horizontal(|ui| {
            if *page == Page::Connections {
                hint(ui, "Bağlantılar yalnızca bu bilgisayarda geçerlidir.");
            } else {
                hint(ui, "Değişiklikler otomatik kaydedilir.");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::primary("Tamam").width(100.0)).clicked() {
                    ui.close();
                }
            });
        });
    });
    modal.should_close()
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(theme::colors(ui).text_dim));
}

fn general(ui: &mut Ui, settings: &mut Settings) {
    theme::section(ui, "Tema");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for (choice, name) in
            [(ThemePreference::Light, "Açık"), (ThemePreference::Dark, "Koyu"), (ThemePreference::System, "Sistem")]
        {
            if preview(ui, choice, name, settings.theme == choice).clicked() {
                settings.theme = choice;
                ui.ctx().set_theme(choice);
            }
        }
    });
    ui.add_space(12.0);
    ui.separator();
    theme::section(ui, "Ana menü");
    theme::switch(ui, &mut settings.animate_home, "Açılış animasyonu");
    theme::switch(ui, &mut settings.show_recent, "Son açılan dosyaları göster");
}

fn view(ui: &mut Ui, settings: &mut Settings) {
    theme::section(ui, "Kamera");
    ui.horizontal(|ui| {
        for (ortho, label) in [(false, "Perspektif"), (true, "Ortografik")] {
            if ui.add(Button::new(label).width(201.0).selected(settings.orthographic == ortho)).clicked() {
                settings.orthographic = ortho;
            }
        }
    });
    hint(ui, "Ortografik görünümde uzaktaki parçalar küçülmez. P tuşuyla iki görünüm arasında geçiş yapabilirsiniz.");
    theme::switch(ui, &mut settings.show_axes, "Eksen göstergesini göster");
    ui.separator();
    theme::section(ui, "Model hazırlama");
    theme::switch(ui, &mut settings.show_plate, "Baskı tablasını göster");
    theme::switch(ui, &mut settings.show_defects, "Hatalı kenarları göster");
    hint(ui, "Kırmızı yüzeyler modelin içini gösterir. Bu bölgelerde delik veya ters yüz olabilir.");
}

fn shortcuts(ui: &mut Ui) {
    theme::section(ui, "Fare ve klavye");
    let command = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };
    egui::Grid::new("shortcut-list").spacing([20.0, 4.0]).show(ui, |ui| {
        ui.spacing_mut().interact_size.y = 24.0;
        for (key, action) in [
            (format!("{command} + O"), "Dosya aç veya parça ekle"),
            (format!("{command} + ,"), "Ayarları aç"),
            ("1 – 7".into(), "3B, üst, ön, sağ, sol, arka, alt"),
            ("F veya çift tık".into(), "Tümünü sığdır"),
            ("P".into(), "Perspektif veya ortografik"),
            ("Sol tuşla sürükle".into(), "Döndür"),
            ("Sağ veya orta tuşla sürükle".into(), "Kaydır"),
            ("Tekerlek".into(), "Yakınlaştır veya uzaklaştır"),
        ] {
            ui.label(RichText::new(key).font(theme::bold(13.5)).color(theme::colors(ui).accent_text));
            ui.label(action);
            ui.end_row();
        }
    });
}

fn preview(ui: &mut Ui, choice: ThemePreference, name: &str, selected: bool) -> egui::Response {
    let colors = theme::colors(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(130.0, 100.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, name));
    let painter = ui.painter();
    let active = selected || response.hovered() || response.has_focus();
    let border = if active { colors.accent_text } else { colors.border };
    let fill = if selected { colors.accent.gamma_multiply(0.07) } else { Color32::TRANSPARENT };
    painter.rect(rect, 10, fill, Stroke::new(if selected { 2.0 } else { 1.0 }, border), StrokeKind::Inside);

    // A miniature of the menu. System shows both appearances side by side.
    let area = Rect::from_min_size(rect.min + vec2(9.0, 9.0), vec2(112.0, 54.0));
    for dark in [false, true] {
        let mut clip = area;
        match choice {
            ThemePreference::Light if dark => continue,
            ThemePreference::Dark if !dark => continue,
            ThemePreference::System if dark => clip.min.x = area.center().x,
            ThemePreference::System => clip.max.x = area.center().x,
            _ => {}
        }
        let palette = if dark { &theme::DARK } else { &theme::LIGHT };
        let p = painter.with_clip_rect(clip);
        p.rect_filled(area, 6, palette.bg);
        p.rect_filled(Rect::from_min_size(area.min + vec2(8.0, 7.0), vec2(10.0, 10.0)), 3, palette.accent);
        p.rect_filled(Rect::from_min_size(area.min + vec2(22.0, 10.0), vec2(29.0, 4.0)), 2, palette.text_dim);
        for x in [8.0, 59.0] {
            let card = Rect::from_min_size(area.min + vec2(x, 23.0), vec2(45.0, 24.0));
            p.rect(card, 4, palette.surface, Stroke::new(1.0, palette.border), StrokeKind::Inside);
            p.rect_filled(Rect::from_min_size(card.min + vec2(5.0, 6.0), vec2(18.0, 3.0)), 1, palette.text_dim);
        }
    }
    let color = if selected { colors.accent_text } else { colors.text };
    painter.text(rect.center_bottom() - vec2(0.0, 19.0), Align2::CENTER_CENTER, name, theme::bold(14.0), color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Pos2, RawInput, Shape, Theme};

    /// Exercise the actual labels and click targets without a GPU or desktop session.
    fn click(ctx: &egui::Context, settings: &mut Settings, page: &mut Page, label: &str) -> bool {
        let mut closed = false;
        let mut connections = None;
        let mut frame = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960.0, 620.0))),
                system_theme: Some(Theme::Dark),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |_| closed = show(ctx, settings, page, &mut connections));
            output.textures_delta.clear();
            output.shapes
        };
        // Let the centered modal size and position itself before hit testing.
        frame(vec![]);
        let shapes = frame(vec![]);
        let pos = shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing control: {label}"));
        for pressed in [true, false] {
            frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]);
        }
        closed
    }

    #[test]
    fn preferences_apply_immediately_and_close_on_done() {
        let ctx = egui::Context::default();
        let mut settings = Settings::default();
        let mut page = Page::General;
        theme::install(&ctx, settings.theme);
        assert_eq!(ctx.theme(), Theme::Light);
        assert!(!click(&ctx, &mut settings, &mut page, "Koyu"));
        assert_eq!(settings.theme, ThemePreference::Dark);
        assert_eq!(ctx.theme(), Theme::Dark);
        assert!(!click(&ctx, &mut settings, &mut page, "Açık"));
        assert_eq!(ctx.theme(), Theme::Light);
        assert!(!click(&ctx, &mut settings, &mut page, "Sistem"));
        assert_eq!(settings.theme, ThemePreference::System);
        assert_eq!(ctx.theme(), Theme::Dark);
        assert!(!click(&ctx, &mut settings, &mut page, "Açılış animasyonu"));
        assert!(!settings.animate_home);
        for label in [
            "3B görünüm",
            "Ortografik",
            "Baskı tablasını göster",
            "Hatalı kenarları göster",
            "Eksen göstergesini göster",
        ] {
            assert!(!click(&ctx, &mut settings, &mut page, label));
        }
        assert!(settings.orthographic);
        assert!(!settings.show_plate && !settings.show_defects && !settings.show_axes);
        assert!(!click(&ctx, &mut settings, &mut page, "Baskı tablası"));
        assert!(page == Page::Plate);
        assert!(!click(&ctx, &mut settings, &mut page, "Bağlantılar"));
        assert!(page == Page::Connections);
        assert!(!click(&ctx, &mut settings, &mut page, "Kısayollar"));
        assert!(page == Page::Shortcuts);
        assert!(click(&ctx, &mut settings, &mut page, "Tamam"));
    }

    #[test]
    fn old_settings_gain_defaults_and_new_choices_round_trip() {
        struct Store(Option<String>);
        impl eframe::Storage for Store {
            fn get_string(&self, _: &str) -> Option<String> {
                self.0.clone()
            }
            fn set_string(&mut self, _: &str, value: String) {
                self.0 = Some(value);
            }
            fn remove_string(&mut self, _: &str) {
                self.0 = None;
            }
            fn flush(&mut self) {}
        }
        let mut store = Store(Some(r#"(gap_mm: 3.5, recent: ["part.stl"])"#.into()));
        let mut settings: Settings = eframe::get_value(&store, eframe::APP_KEY).unwrap();
        assert_eq!(settings.theme, ThemePreference::Light);
        assert!(settings.animate_home);
        settings.theme = ThemePreference::Dark;
        settings.animate_home = false;
        eframe::set_value(&mut store, eframe::APP_KEY, &settings);
        let restored: Settings = eframe::get_value(&store, eframe::APP_KEY).unwrap();
        assert_eq!(restored.theme, ThemePreference::Dark);
        assert!(!restored.animate_home);
        assert_eq!(restored.gap_mm, 3.5);
        assert_eq!(restored.recent, settings.recent);
    }
}
