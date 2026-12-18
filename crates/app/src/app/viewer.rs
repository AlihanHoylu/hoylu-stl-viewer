//! "Model hazırlama": open one model, see its defects, repair it, support it
//! for printing and save it. Opening another file replaces it.

use std::sync::Arc;

use eframe::egui::{self, Align, Key, Layout, Modifiers, RichText};
use glam::{Mat4, Vec3};
use mesh_core::{analyze, stl};
use mesh_repair::Outcome;

use super::viewport::{self, Empty, Scene};
use super::{
    FLIPPED_EDGE, HoyluApp, Model, NON_MANIFOLD_EDGE, OPEN_EDGE, Screen, color32, file_name, group, preferences,
    side_panel, top_bar,
};
use crate::scene::{Draw, DrawKind, ModelId, SceneResources};
use crate::theme::{self, Button, Icon};

/// Holes listed per model; the rest are summarised.
const MAX_LISTED_HOLES: usize = 100;

enum Action {
    Focus(Vec3, f32),
    Repair(ModelId),
    Save(ModelId),
    SendToPlate(ModelId),
    Remove(ModelId),
}

impl HoyluApp {
    pub(super) fn viewer_screen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut open = self.preferences.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O));
        let has_model = !self.viewer.models.is_empty();
        let fit = self.viewer_fit();
        let home = top_bar(ui, "viewer-top", "Model hazırlama", |ui| {
            let hint = if has_model { "Açık modelin yerine başka bir STL aç" } else { "STL dosyası aç" };
            open |= ui.add(Button::new("STL aç").icon(Icon::Open)).on_hover_text(hint).clicked();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::ghost("Ayarlar").icon(Icon::Settings)).clicked() {
                    self.preferences = Some(preferences::Page::View);
                }
                if has_model {
                    let hint = if self.hide_model_panel { "Model panelini göster" } else { "Model panelini gizle" };
                    let toggle = Button::ghost("").icon(Icon::Panel).selected(self.hide_model_panel);
                    if ui.add(toggle).on_hover_text(hint).clicked() {
                        self.hide_model_panel = !self.hide_model_panel;
                    }
                    super::vertical_line(ui);
                    viewport::fit_button(ui, &mut self.viewer.camera, fit);
                }
            });
        });
        let mut actions = Vec::new();
        if !self.viewer.loading.is_empty() || !self.errors.is_empty() {
            self.hide_model_panel = false;
        }
        if !self.hide_model_panel && (!self.viewer.is_empty() || !self.errors.is_empty()) {
            side_panel(ui, "viewer-model", |ui| self.viewer_panel(ui, &mut actions));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let scene = self.viewer_scene();
            let empty = self.viewer.is_empty().then_some(Empty {
                title: "STL dosyasını buraya sürükleyin",
                hint: "HoyluPP açık kenarları ve delikleri işaretler, tek tıkla onarır ve baskı için destekler",
                button: "STL aç",
            });
            let shown = viewport::show(ui, "viewer-view", &mut self.viewer.camera, scene, empty, &self.settings);
            open |= shown.open;
        });

        for action in actions {
            match action {
                Action::Focus(point, size) => self.viewer.camera.focus(point, size),
                Action::Repair(id) => self.start_repair(id, &ctx),
                Action::Save(id) => self.save(id),
                Action::SendToPlate(id) => self.send_to_plate(id),
                Action::Remove(id) => self.remove(Screen::Viewer, id),
            }
        }
        if open {
            self.pick_files(Screen::Viewer, &ctx);
        }
        if home {
            self.screen = Screen::Home;
        }
    }

    pub(super) fn viewer_fit(&self) -> mesh_core::Aabb {
        if let Some(supported) = self.supported_bounds() {
            return supported;
        }
        let models = self.viewer.bounds();
        if models.is_empty() { self.plate_bounds() } else { models }
    }

    fn viewer_scene(&self) -> Scene {
        let mut draws = Vec::new();
        if self.settings.show_plate {
            draws.push(Draw { kind: DrawKind::Plate, transform: Mat4::IDENTITY, color: [1.0; 4] });
        }
        // With supports shown, the model stands where it will print, on them.
        let supports = self.shown_supports();
        let place = supports.map_or(Mat4::IDENTITY, |s| s.transform);
        for m in self.viewer.models.iter().filter(|m| m.visible) {
            draws.push(Draw { kind: DrawKind::Mesh(m.id), transform: place, color: m.color });
            if self.settings.show_defects {
                draws.push(Draw { kind: DrawKind::Defects(m.id), transform: place, color: m.color });
            }
        }
        if let Some(s) = supports {
            draws.push(Draw {
                kind: DrawKind::Mesh(s.mesh_id),
                transform: Mat4::IDENTITY,
                color: super::support_panel::SUPPORT_COLOR,
            });
        }
        let models = self.supported_bounds().unwrap_or_else(|| self.viewer.bounds());
        Scene { draws, bounds: models.union(self.plate_bounds()), fit: self.viewer_fit() }
    }

    fn viewer_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui);
        self.errors_ui(ui);
        for path in &self.viewer.loading {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(18.0).color(colors.accent));
                    ui.label(RichText::new(file_name(path)).strong());
                    ui.label(RichText::new("yükleniyor…").color(colors.text_dim));
                });
            });
        }
        for model in &mut self.viewer.models {
            model_card(ui, model, actions, &mut self.settings.show_defects);
        }
        self.support_ui(ui);
    }

    fn start_repair(&mut self, id: ModelId, ctx: &egui::Context) {
        let Some(model) = self.viewer.models.iter_mut().find(|m| m.id == id) else { return };
        model.repairing = true;
        let (mesh, tx, ctx) = (Arc::clone(&model.mesh), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let (mesh, summary) = mesh_repair::repair(&mesh, &mesh_repair::Options::default());
            let report = analyze(&mesh);
            let _ = tx.send(super::Message::Repaired { id, mesh, report, summary });
            ctx.request_repaint();
        });
    }

    fn save(&mut self, id: ModelId) {
        let Some(model) = self.viewer.models.iter().find(|m| m.id == id) else { return };
        let stem = model.path.file_stem().map_or_else(|| "model".into(), |s| s.to_string_lossy().into_owned());
        let name = if model.generation > 0 { format!("{stem}-onarilmis.stl") } else { format!("{stem}.stl") };
        let mut dialog = rfd::FileDialog::new().add_filter("STL", &["stl"]).set_file_name(name);
        if let Some(dir) = model.path.parent() {
            dialog = dialog.set_directory(dir);
        }
        let Some(target) = dialog.save_file() else { return };
        let written = std::fs::File::create(&target)
            .and_then(|f| stl::write_binary(std::io::BufWriter::new(f), model.mesh.iter_triangles()));
        if let Err(e) = written {
            self.errors.push(format!("{}: {e}", target.display()));
        }
    }

    /// Adds the model, as it is now (repaired or not), to the plate layout screen.
    fn send_to_plate(&mut self, id: ModelId) {
        let Some(source) = self.viewer.models.iter().find(|m| m.id == id) else { return };
        let (mesh, report, generation) = (Arc::clone(&source.mesh), source.report.clone(), source.generation);
        let (name, path) = (source.name.clone(), source.path.clone());
        let existing = self.arrange.ws.models.iter().position(|m| m.origin.is_some_and(|(o, _)| o == id));
        match existing {
            Some(i) if self.arrange.ws.models[i].origin == Some((id, generation)) => {}
            Some(i) => {
                let part = &mut self.arrange.ws.models[i];
                SceneResources::upload_mesh(&self.gpu, part.id, &mesh, &[]);
                part.mesh = mesh;
                part.report = report;
                part.generation += 1;
                part.origin = Some((id, generation));
            }
            None => {
                let part_id = self.new_id();
                SceneResources::upload_mesh(&self.gpu, part_id, &mesh, &[]);
                self.arrange.ws.models.push(Model {
                    id: part_id,
                    name,
                    path,
                    mesh,
                    report,
                    visible: true,
                    color: super::PALETTE[part_id as usize % super::PALETTE.len()],
                    load_time: Default::default(),
                    repairing: false,
                    repaired: None,
                    generation: 0,
                    count: 1,
                    share: 50.0,
                    origin: Some((id, generation)),
                });
            }
        }
        self.screen = Screen::Arrange;
        self.fit(Screen::Arrange);
    }
}

fn model_card(ui: &mut egui::Ui, model: &mut Model, actions: &mut Vec<Action>, show_defects: &mut bool) {
    let colors = theme::colors(ui);
    let r = &model.report;
    theme::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let icon = if model.visible { Icon::Eye } else { Icon::EyeOff };
            let hint = if model.visible { "Modeli gizle" } else { "Modeli göster" };
            if ui.add(Button::ghost("").icon(icon).small()).on_hover_text(hint).clicked() {
                model.visible = !model.visible;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::danger("").icon(Icon::Close).small()).on_hover_text("Modeli kapat").clicked() {
                    actions.push(Action::Remove(model.id));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let name = RichText::new(&model.name).font(theme::bold(16.0));
                    ui.add(egui::Label::new(name).truncate()).on_hover_text(format!(
                        "{}\nYükleme: {} ms",
                        model.path.display(),
                        model.load_time.as_millis()
                    ));
                });
            });
        });
        ui.separator();
        let size = r.bounds.size();
        ui.label(RichText::new(format!("{:.2} × {:.2} × {:.2} mm", size.x, size.y, size.z)).font(theme::bold(15.0)))
            .on_hover_text("Genişlik × derinlik × yükseklik");
        ui.label(
            RichText::new(format!("{} üçgen   ·   {} kabuk", group(r.triangles), group(r.shells.len())))
                .color(colors.text_dim),
        )
        .on_hover_text("Model, destekler ve taban ayrı kabuklar oluşturabilir. Kabuk sayısı hata sayısı değildir.");
    });

    ui.add_space(4.0);
    theme::section(ui, "Baskı kontrolü");
    theme::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let outcome = model.repaired.as_ref().map(|s| s.outcome(r));
        let (color, status) = match outcome {
            Some(Outcome::Unresolved) => (colors.danger, "Otomatik onarım yapılamadı"),
            Some(Outcome::Partial) => (colors.warning, "Kısmen onarıldı"),
            Some(Outcome::Repaired) => (colors.success, "Onarıldı, baskıya hazır"),
            Some(Outcome::AlreadyReady) => (colors.success, "Onarım gerekmiyor"),
            None if r.is_print_ready() => (colors.success, "Baskıya hazır"),
            None => (colors.danger, "Onarım gerekli"),
        };
        theme::pill(ui, color, status);

        issues_ui(ui, model);
        if !r.open_edges.is_empty() || !r.non_manifold_edges.is_empty() || !r.flipped_edges.is_empty() {
            theme::switch(ui, show_defects, "Hatalı kenarları göster");
        }

        if model.repairing {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(18.0).color(colors.accent));
                ui.label("Onarılıyor…");
            });
        } else if matches!(outcome, None | Some(Outcome::Partial)) && !r.is_print_ready() {
            let repair = Button::primary("Onar").icon(Icon::Repair).wide().height(40.0);
            let hint = "Çatlakları diker, ters yüzleri düzeltir ve delikleri kapatır. Sonra modeli yeniden denetler.";
            if ui.add(repair).on_hover_text(hint).clicked() {
                actions.push(Action::Repair(model.id));
            }
        }
        if let Some(s) = &model.repaired {
            repair_summary_ui(ui, model.id, s);
        }
        holes_ui(ui, model, actions);
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
        let save = Button::new("Kaydet…").icon(Icon::Save).width(w);
        if ui.add_enabled(!model.repairing, save).on_hover_text("STL olarak kaydet").clicked() {
            actions.push(Action::Save(model.id));
        }
        let send = Button::new("Tablaya gönder").icon(Icon::Plates).width(w);
        let hint = "Modeli bu hâliyle Tabla dizimi ekranına ekler";
        if ui.add_enabled(!model.repairing, send).on_hover_text(hint).clicked() {
            actions.push(Action::SendToPlate(model.id));
        }
    });
}

fn issues_ui(ui: &mut egui::Ui, model: &Model) {
    let colors = theme::colors(ui);
    let r = &model.report;
    let rows = [
        (r.open_edges.len(), color32(OPEN_EDGE), "Açık kenar", "Bir yüzün sınırında açık kalan kenarlar."),
        (
            r.non_manifold_edges.len(),
            color32(NON_MANIFOLD_EDGE),
            "Çoklu kenar",
            "Üç veya daha fazla yüzün paylaştığı kenarlar.",
        ),
        (
            r.flipped_edges.len(),
            color32(FLIPPED_EDGE),
            "Ters yönlü kenar",
            "Komşu yüzlerin aynı yönde kullandığı kenarlar.",
        ),
        (r.inverted_shells(), color32(OPEN_EDGE), "Ters kabuk", "Yüzleri içe bakan kabuklar."),
        (r.degenerate_triangles.len(), colors.warning, "Sıfır alanlı üçgen", "Uyarı · Alanı olmayan üçgenler."),
        (r.duplicate_triangles.len(), colors.warning, "Çift üçgen", "Uyarı · Aynı konumda tekrarlanan üçgenler."),
    ];
    if rows.iter().all(|(n, ..)| *n == 0) {
        return;
    }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.spacing_mut().interact_size.y = 24.0;
        for (n, color, text, hint) in rows.into_iter().filter(|(n, ..)| *n > 0) {
            ui.horizontal(|ui| {
                theme::dot_label(ui, color, text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(group(n)).font(theme::bold(14.0)));
                });
            })
            .response
            .on_hover_text(hint);
        }
    });
    if !r.non_manifold_edges.is_empty() && model.repaired.is_some() {
        ui.label(
            RichText::new(
                "Turuncu kenarları modelleme programında kontrol edin. Bu kenarlar delik olmasa da sorun oluşturabilir.",
            )
            .small()
            .color(colors.text_dim),
        );
    }
}

fn repair_summary_ui(ui: &mut egui::Ui, id: ModelId, s: &mesh_repair::Summary) {
    let colors = theme::colors(ui);
    if !s.changed() && s.holes_left == 0 {
        return;
    }
    let lines = [
        ("Silinen bozuk/çift üçgen", s.removed_triangles),
        ("Birleştirilen köşe", s.stitched_vertices),
        ("Yönü düzeltilen üçgen", s.flipped_triangles),
        ("Kapatılan delik", s.holes_filled),
        ("Ayrılan dört yüzlü kenar", s.separated_edges),
        ("Yeniden üçgenlenen ince yüz", s.retriangulated),
        ("Eklenen üçgen", s.added_triangles),
        ("Düzeltilen ters kabuk", s.inverted_shells_fixed),
        ("Kapatılamayan sınır", s.holes_left),
    ];
    egui::CollapsingHeader::new("Son onarımda yapılanlar").id_salt(("repair", id)).show(ui, |ui| {
        egui::Grid::new(("repair-grid", id)).num_columns(2).spacing([18.0, 4.0]).show(ui, |ui| {
            for (label, n) in lines.into_iter().filter(|(_, n)| *n > 0) {
                ui.label(RichText::new(label).color(colors.text_dim));
                ui.label(group(n));
                ui.end_row();
            }
        });
    });
}

fn holes_ui(ui: &mut egui::Ui, model: &Model, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui);
    let holes = &model.report.holes;
    if holes.is_empty() {
        return;
    }
    egui::CollapsingHeader::new(format!("Delikler ({})", group(holes.len()))).id_salt(("holes", model.id)).show(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (i, hole) in holes.iter().take(MAX_LISTED_HOLES).enumerate() {
                ui.horizontal(|ui| {
                    let focus = Button::ghost("Odakla").icon(Icon::Target).small();
                    if ui.add(focus).on_hover_text("Kamerayı bu deliğe çevir").clicked() {
                        actions.push(Action::Focus(hole.center, hole.perimeter / std::f32::consts::PI));
                    }
                    ui.label(
                        RichText::new(format!(
                            "#{} · {} kenar · çevre {:.2} mm",
                            i + 1,
                            hole.vertices.len(),
                            hole.perimeter
                        ))
                        .color(colors.text_dim),
                    );
                });
            }
            if holes.len() > MAX_LISTED_HOLES {
                ui.label(
                    RichText::new(format!("… ve {} delik daha", group(holes.len() - MAX_LISTED_HOLES)))
                        .color(colors.text_dim),
                );
            }
        },
    );
}
