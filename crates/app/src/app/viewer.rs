//! "Model hazırlama": open one model, see its defects, repair it, support it
//! for printing and save it. Opening another file replaces it.

use std::path::PathBuf;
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

enum Repair {
    Auto,
    Add(Vec<PathBuf>),
    Fill(usize),
}

enum Action {
    Focus(Vec3, f32),
    Repair(ModelId, Repair),
    PickParts(ModelId),
    UndoRepair,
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
                Action::Focus(point, size) => {
                    self.settings.show_defects = true;
                    self.supports.show = false;
                    self.viewer.camera.focus(point, size);
                }
                Action::Repair(id, op) => self.start_repair(id, op, &ctx),
                Action::PickParts(id) => {
                    let mut dialog = rfd::FileDialog::new().add_filter("STL", &["stl"]);
                    if let Some(dir) = self.viewer.models.first().and_then(|m| m.path.parent()) {
                        dialog = dialog.set_directory(dir);
                    }
                    if let Some(paths) = dialog.pick_files().filter(|p| !p.is_empty()) {
                        self.start_repair(id, Repair::Add(paths), &ctx);
                    }
                }
                Action::UndoRepair => self.undo_repair(),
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
        if let Some(model) = self.viewer.models.first_mut() {
            let eligibility = self.supports.eligibility(model);
            let can_undo = self.viewer.undo.as_ref().is_some_and(|u| u.id == model.id);
            model_card(ui, model, actions, &mut self.settings.show_defects, eligibility.is_ok(), can_undo);
            self.support_ui(ui, eligibility);
        }
    }

    fn undo_repair(&mut self) {
        let Some(old) = self.viewer.undo.take() else { return };
        let Some(model) = self.viewer.models.iter_mut().find(|m| m.id == old.id) else { return };
        self.supports.cancel_for(model.id);
        model.mesh = old.mesh;
        model.report = old.report;
        model.repaired = old.summary;
        model.generation += 1;
        let lines = super::defect_lines(&model.mesh, &model.report, model.repaired.is_some());
        SceneResources::upload_mesh(&self.gpu, model.id, &model.mesh, &lines);
        self.fit(Screen::Viewer);
    }

    fn start_repair(&mut self, id: ModelId, op: Repair, ctx: &egui::Context) {
        let Some(model) = self.viewer.models.iter_mut().find(|m| m.id == id) else { return };
        if model.repairing {
            return;
        }
        self.supports.cancel_for(model.id);
        model.repairing = true;
        let (mesh, tx, ctx) = (Arc::clone(&model.mesh), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let options = mesh_repair::Options::default();
            let result = match op {
                Repair::Fill(index) => mesh_repair::fill_hole(&mesh, index).map_err(str::to_owned),
                Repair::Auto => Ok(mesh_repair::autofix(&mesh, &options)),
                Repair::Add(paths) => add_parts(&mesh, &paths, &options),
            };
            let message = match result {
                Ok((mesh, summary)) => {
                    let report = analyze(&mesh);
                    super::Message::Repaired { id, mesh, report, summary }
                }
                Err(reason) => super::Message::RepairFailed { id, reason },
            };
            let _ = tx.send(message);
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

/// Rhino exports retain a common origin. Import all or none and do not
/// arrange, scale or centre individual parts before the union.
fn add_parts(
    mesh: &mesh_core::Mesh,
    paths: &[PathBuf],
    options: &mesh_repair::Options,
) -> Result<(mesh_core::Mesh, mesh_repair::Summary), String> {
    let mut soup: Vec<_> = mesh.iter_triangles().collect();
    for path in paths {
        let part = stl::read_file(path).map_err(|e| format!("{} okunamadı ({e})", file_name(path)))?;
        if part.is_empty() || part.iter().flatten().any(|v| !v.is_finite()) {
            return Err(format!("{} geçerli bir model içermiyor.", file_name(path)));
        }
        soup.extend(part);
    }
    let merged = mesh_core::Mesh::from_triangles(&soup);
    drop(soup);
    let (result, mut summary) = mesh_repair::autofix(&merged, options);
    summary.added_files = paths.len();
    Ok((result, summary))
}

fn model_card(
    ui: &mut egui::Ui,
    model: &mut Model,
    actions: &mut Vec<Action>,
    show_defects: &mut bool,
    can_support: bool,
    can_undo: bool,
) {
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
            Some(_) if !r.holes.is_empty() => (colors.warning, "Açık sınırlar kaldı"),
            _ if can_support
                && (!r.is_print_ready() || !r.degenerate_triangles.is_empty() || !r.duplicate_triangles.is_empty()) =>
            {
                (colors.warning, "Uyarılar var · Destekleme açık")
            }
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
        } else if !r.is_print_ready()
            || r.shells.len() > 1
            || !r.degenerate_triangles.is_empty()
            || !r.duplicate_triangles.is_empty()
        {
            let repair = Button::primary("Onar · AutoFix").icon(Icon::Repair).wide().height(40.0);
            let hint = "Kesişen katıları birleştirir, artık yüzleri temizler ve delikleri kapatır.";
            if ui.add(repair).on_hover_text(hint).clicked() {
                actions.push(Action::Repair(model.id, Repair::Auto));
            }
        }
        if !model.repairing
            && ui
                .add(Button::ghost("STL ekle ve birleştir…").icon(Icon::Plus).small())
                .on_hover_text(
                    "Aynı Rhino sahnesinden çıkan STL dosyalarını kendi konumlarında ekler ve AutoFix uygular.",
                )
                .clicked()
        {
            actions.push(Action::PickParts(model.id));
        }
        if let Some(s) = &model.repaired {
            if s.joined_shells > 0 {
                ui.label(RichText::new(format!("Birleşme sonrası {} kabuk kaldı.", r.shells.len())).small());
            }
            if s.discarded_shells > 0 {
                ui.label(RichText::new(format!("{} artık kabuk temizlendi.", s.discarded_shells)).small());
            }
            if r.shells.len() > 1 && (s.union_skipped > 0 || s.added_files > 0 || s.joined_shells == 0) {
                ui.label(RichText::new("Birleşmeyen gövdeler ayrı korundu.").small().color(colors.text_dim));
            }
            repair_summary_ui(ui, model.id, s);
        }
        if can_undo && !model.repairing && ui.add(Button::ghost("Son işlemi geri al").small()).clicked() {
            actions.push(Action::UndoRepair);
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
        (
            r.open_edges.len(),
            color32(if model.repaired.is_some() { super::REMAINING_HOLE } else { OPEN_EDGE }),
            "Açık kenar",
            "Bir yüzün sınırında açık kalan kenarlar.",
        ),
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
    if !s.changed() && s.holes_left == 0 && s.union_skipped == 0 {
        return;
    }
    let lines = [
        ("Eklenen STL", s.added_files),
        ("Silinen bozuk/çift üçgen", s.removed_triangles),
        ("Silinen artık kabuk", s.discarded_shells),
        ("Birleşmeyle azalan kabuk", s.joined_shells),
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
    egui::CollapsingHeader::new(format!("Delikler ({})", group(holes.len())))
        .id_salt(("holes", model.id, model.generation, model.repaired.is_some()))
        .default_open(model.repaired.is_some())
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let height = 28.0;
            egui::ScrollArea::vertical().max_height(180.0).id_salt(("hole-list", model.id)).show_rows(
                ui,
                height,
                holes.len(),
                |ui, rows| {
                    for i in rows {
                        let hole = &holes[i];
                        ui.horizontal(|ui| {
                            ui.set_height(height);
                            let label = format!("#{}", i + 1);
                            let focus = Button::ghost(&label).icon(Icon::Target).small();
                            if ui.add(focus).on_hover_text("Bu açıklığa odaklan").clicked() {
                                actions.push(Action::Focus(hole.center, hole.perimeter / std::f32::consts::PI));
                            }
                            ui.label(RichText::new(format!("{:.2} mm", hole.perimeter)).small().color(colors.text_dim))
                                .on_hover_text(format!("{} kenar · sınır çevresi", hole.vertices.len()));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if hole.closed && hole.vertices.len() >= 3 {
                                    if ui
                                        .add_enabled(!model.repairing, Button::new("Deliği kapat").small())
                                        .on_hover_text("Fill Hole · Yalnızca bu açıklığı kapat")
                                        .clicked()
                                    {
                                        actions.push(Action::Repair(model.id, Repair::Fill(i)));
                                    }
                                } else {
                                    ui.label(RichText::new("Açık zincir").small().color(colors.warning))
                                        .on_hover_text("Sınır uçları birleşmeden delik kapatılamaz.");
                                }
                            });
                        });
                    }
                },
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use mesh_core::primitives::cuboid;

    #[test]
    fn additional_stl_keeps_its_position_and_is_unioned() {
        let base = cuboid(Vec3::ZERO, Vec3::ONE);
        let extra = cuboid(0.5 * Vec3::X, Vec3::ONE + 0.5 * Vec3::X);
        let path = std::env::temp_dir().join(format!("hoylu-join-{}.stl", std::process::id()));
        let file = std::fs::File::create_new(&path).unwrap();
        stl::write_binary(file, extra.iter_triangles()).unwrap();
        let result = add_parts(&base, std::slice::from_ref(&path), &mesh_repair::Options::default());
        std::fs::remove_file(&path).unwrap();
        let (merged, s) = result.unwrap();
        assert_eq!(s.added_files, 1);
        let report = analyze(&merged);
        assert!(report.is_print_ready());
        assert_eq!(report.shells.len(), 1);
        assert_eq!(report.bounds.size().x, 1.5);
        assert_eq!(base.bounds().size().x, 1.0);
        assert!(add_parts(&base, &[path], &mesh_repair::Options::default()).is_err());
    }
}
