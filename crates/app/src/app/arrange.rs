//! "Tabla dizimi": copies per part (or each part's share of one full plate),
//! layout settings, the resulting plate in the view, a warning for copies that
//! do not fit, and the plate as one STL.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, Align, Align2, Key, Layout, Modifiers, Pos2, Rect, RichText};
use glam::{Mat4, Vec2, Vec3, Vec4};
use mesh_core::{Aabb, Mesh, stl};

use super::viewport::{self, Empty, Scene};
use super::{HoyluApp, Message, Model, Screen, Workspace, file_name, side_panel, status_bar, top_bar};
use crate::scene::{Draw, DrawKind, ModelId};
use crate::theme::{self, Button, Icon};

/// Space between plates drawn side by side, mm.
const PLATE_SPACING: f32 = 30.0;

#[derive(Default)]
pub struct State {
    /// Parts to lay out; separate from the models on the viewing screen.
    pub ws: Workspace,
    pub result: Option<Arranged>,
    pub running: bool,
    /// Lay out as soon as the files given on the command line are loaded.
    pub auto_start: bool,
    /// Files written by the last export.
    pub saved: Vec<PathBuf>,
}

pub struct Arranged {
    layout: nesting::Layout,
    /// Model of each part index in `layout`.
    parts: Vec<ModelId>,
    key: LayoutKey,
}

/// Everything a layout depends on; a different key means the layout is stale.
#[derive(Clone, PartialEq)]
struct LayoutKey {
    fill: bool,
    /// Model, copies or share (as bits), and mesh generation.
    models: Vec<(ModelId, u32, u32)>,
    plate: [f32; 3],
    gap: f32,
    margin: f32,
    rotations: u32,
}

enum Action {
    Remove(ModelId),
    Add,
    Arrange,
    Save,
}

impl HoyluApp {
    fn arrange_key(&self) -> LayoutKey {
        let s = &self.settings;
        let n = self.arrange.ws.models.len();
        let amount = |m: &Model| if s.fill_plate { share(m, n).to_bits() } else { m.count as u32 };
        LayoutKey {
            fill: s.fill_plate,
            models: self
                .arrange
                .ws
                .models
                .iter()
                .filter(|m| wanted(m, s.fill_plate, n))
                .map(|m| (m.id, amount(m), m.generation))
                .collect(),
            plate: s.plate_mm,
            gap: s.gap_mm,
            margin: s.margin_mm,
            rotations: s.rotation_steps,
        }
    }

    fn is_stale(&self) -> bool {
        self.arrange.result.as_ref().is_some_and(|r| r.key != self.arrange_key())
    }

    pub(super) fn start_arrange(&mut self, ctx: &egui::Context) {
        let key = self.arrange_key();
        let fill = self.settings.fill_plate;
        let n = self.arrange.ws.models.len();
        let parts: Vec<(ModelId, Arc<Mesh>, usize, f32)> = self
            .arrange
            .ws
            .models
            .iter()
            .filter(|m| wanted(m, fill, n))
            .map(|m| (m.id, Arc::clone(&m.mesh), m.count, share(m, n)))
            .collect();
        if parts.is_empty() {
            return;
        }
        let s = &self.settings;
        let settings = nesting::Settings {
            plate: Vec2::new(s.plate_mm[0], s.plate_mm[1]),
            max_height: s.plate_mm[2],
            gap: s.gap_mm,
            margin: s.margin_mm,
            rotations: s.rotation_steps,
            ..Default::default()
        };
        self.arrange.running = true;
        self.arrange.saved.clear();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let layout = if fill {
                let meshes: Vec<&Mesh> = parts.iter().map(|p| p.1.as_ref()).collect();
                let shares: Vec<f32> = parts.iter().map(|p| p.3).collect();
                nesting::fill(&meshes, &shares, &settings)
            } else {
                let inputs: Vec<nesting::Part> =
                    parts.iter().map(|(_, m, c, _)| nesting::Part { mesh: m, count: *c }).collect();
                nesting::arrange(&inputs, &settings)
            };
            let parts = parts.iter().map(|p| p.0).collect();
            let _ = tx.send(Message::Arranged(Arranged { layout, parts, key }));
            ctx.request_repaint();
        });
    }

    fn plate_count(&self) -> usize {
        self.arrange.result.as_ref().map_or(1, |r| r.layout.plates.len().max(1))
    }

    fn plate_offset(&self, index: usize) -> Vec3 {
        Vec3::new(index as f32 * (self.settings.plate_mm[0] + PLATE_SPACING), 0.0, 0.0)
    }

    /// All plates with their build volumes.
    fn arranged_bounds(&self) -> Aabb {
        let plate = self.plate_bounds();
        Aabb { min: plate.min, max: plate.max + self.plate_offset(self.plate_count() - 1) }
    }

    /// All plates, only as high as the tallest part, so views frame the parts.
    pub(super) fn arranged_fit(&self) -> Aabb {
        let mut bounds = self.arranged_bounds();
        let tallest =
            self.arrange.result.as_ref().map_or(0.0, |r| r.layout.plates.iter().map(|p| p.height).fold(0.0, f32::max));
        bounds.max.z = tallest.max(1.0);
        bounds
    }

    fn arranged_draws(&self) -> Vec<Draw> {
        let mut draws: Vec<Draw> = (0..self.plate_count())
            .map(|k| Draw {
                kind: DrawKind::Plate,
                transform: Mat4::from_translation(self.plate_offset(k)),
                color: [1.0; 4],
            })
            .collect();
        let Some(result) = &self.arrange.result else { return draws };
        for (k, plate) in result.layout.plates.iter().enumerate() {
            let shift = Mat4::from_translation(self.plate_offset(k));
            for p in &plate.placements {
                let Some(model) = self.arrange.ws.models.iter().find(|m| m.id == result.parts[p.part]) else {
                    continue;
                };
                draws.push(Draw {
                    kind: DrawKind::Mesh(model.id),
                    transform: shift * p.transform(),
                    color: model.color,
                });
            }
        }
        draws
    }

    /// Place each label below the projected base, even after orbiting the camera.
    fn plate_labels(&self, ui: &egui::Ui, rect: Rect, view_proj: Mat4) {
        let colors = theme::colors(ui);
        let painter = ui.painter_at(rect);
        let [x, y, _] = self.settings.plate_mm;
        'plates: for k in 0..self.plate_count() {
            let mut base = Rect::NOTHING;
            for dx in [-x * 0.5, x * 0.5] {
                for dy in [-y * 0.5, y * 0.5] {
                    let corner = self.plate_offset(k) + Vec3::new(dx, dy, 0.0);
                    let clip = view_proj * corner.extend(1.0);
                    if clip.w <= 0.0 {
                        continue 'plates;
                    }
                    base.extend_with(to_screen(rect, clip / clip.w));
                }
            }
            let pos = base.center_bottom() + egui::vec2(0.0, 8.0);
            painter.text(pos, Align2::CENTER_TOP, format!("Tabla {}", k + 1), theme::bold(15.0), colors.text_dim);
        }
    }

    pub(super) fn arrange_screen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut actions = Vec::new();
        if self.preferences.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            actions.push(Action::Add);
        }
        let mut clear = false;
        let has_models = !self.arrange.ws.models.is_empty();
        let fit = self.arranged_fit();
        let home = top_bar(ui, "arrange-top", "Tabla dizimi", |ui| {
            if ui.add(Button::new("Parça ekle").icon(Icon::Plus)).on_hover_text("STL dosyası ekle (Ctrl+O)").clicked()
            {
                actions.push(Action::Add);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::ghost("Ayarlar").icon(Icon::Settings)).clicked() {
                    self.preferences = Some(super::preferences::Page::Plate);
                }
                if has_models {
                    super::vertical_line(ui);
                    viewport::fit_button(ui, &mut self.arrange.ws.camera, fit);
                    clear = ui.add(Button::danger("Tümünü kaldır").icon(Icon::Trash)).clicked();
                }
            });
        });
        let copies: usize = self.arrange.ws.models.iter().map(|m| m.count).sum();
        let kinds = self.arrange.ws.models.len();
        let status = if self.settings.fill_plate {
            format!("{kinds} çeşit · tabla doldurma")
        } else {
            format!("{kinds} çeşit · {copies} parça")
        };
        status_bar(ui, "arrange-status", &status);
        side_panel(ui, "arrange-panel", |ui| self.arrange_panel(ui, &mut actions));
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let scene =
                Scene { draws: self.arranged_draws(), bounds: self.arranged_bounds(), fit: self.arranged_fit() };
            let empty = self.arrange.ws.is_empty().then_some(Empty {
                title: "Dizilecek parçaları buraya sürükleyin",
                hint: "Adetleri ve tabla ölçüsünü soldaki panelden ayarlayın",
                button: "Parça ekle",
            });
            let shown = viewport::show(ui, "arrange-view", &mut self.arrange.ws.camera, scene, empty, &self.settings);
            if shown.open {
                actions.push(Action::Add);
            }
            if !self.arrange.ws.is_empty() {
                self.plate_labels(ui, shown.rect, shown.view_proj);
            }
        });

        for action in actions {
            match action {
                Action::Remove(id) => self.remove(Screen::Arrange, id),
                Action::Add => self.pick_files(Screen::Arrange, &ctx),
                Action::Arrange => self.start_arrange(&ctx),
                Action::Save => self.save_plates(),
            }
        }
        if clear {
            self.remove_all(Screen::Arrange);
            self.arrange.result = None;
        }
        if home {
            self.screen = Screen::Home;
        }
    }

    fn arrange_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui);
        self.errors_ui(ui);
        theme::section(ui, "Yöntem");
        theme::card(ui).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let w = (ui.available_width() - 4.0) / 2.0;
                let fill = &mut self.settings.fill_plate;
                let hint = "Her parçadan istediğiniz adedi tek tablaya yerleştirir; sığmayan adet olursa uyarır.";
                if ui.add(Button::ghost("Adet ile").width(w).selected(!*fill)).on_hover_text(hint).clicked() {
                    *fill = false;
                }
                let hint = "Tek tablayı alabildiği kadar doldurur. Her parçanın tablada kaplayacağı alan payını \
                            yüzde olarak verirsiniz, ör. %50 ve %50.";
                if ui.add(Button::ghost("Tablayı doldur").width(w).selected(*fill)).on_hover_text(hint).clicked() {
                    *fill = true;
                }
            });
        });

        ui.add_space(6.0);
        theme::section(ui, "Parçalar");
        let fill = self.settings.fill_plate;
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if self.arrange.ws.is_empty() {
                ui.label(RichText::new("Henüz parça yok.").color(colors.text_dim));
            }
            for path in &self.arrange.ws.loading {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(18.0).color(colors.accent));
                    ui.label(file_name(path));
                });
            }
            let count = self.arrange.ws.models.len();
            for (i, m) in self.arrange.ws.models.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let (color, hint) = if m.report.is_print_ready() {
                        (colors.success, "Baskıya hazır")
                    } else {
                        (colors.warning, "Bu parçada hata var. Model hazırlama ekranında kontrol edip onarabilirsiniz.")
                    };
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 18.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, color);
                    ui.interact(dot.expand(4.0), ui.scope_id().with(("health", m.id)), egui::Sense::hover())
                        .on_hover_text(hint);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(Button::danger("").icon(Icon::Close).small()).on_hover_text("Kaldır").clicked() {
                            actions.push(Action::Remove(m.id));
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(&m.name).strong()).truncate())
                                .on_hover_text(m.path.display().to_string());
                        });
                    });
                });
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    if fill && count == 1 {
                        ui.label(RichText::new("Tablanın tamamı").color(colors.text_dim)).on_hover_text(
                            "Tek parça tablayı tek başına doldurur. Başka parça eklerseniz her birine pay verirsiniz.",
                        );
                    } else if fill {
                        ui.label(RichText::new("Pay").color(colors.text_dim)).on_hover_text(
                            "Bu parçanın tablada kaplayacağı alanın yüzdesi. 0 parçayı dışarıda bırakır.",
                        );
                        ui.add_sized(
                            [84.0, 28.0],
                            egui::DragValue::new(&mut m.share)
                                .range(0.0..=100.0)
                                .speed(0.5)
                                .max_decimals(1)
                                .prefix("%"),
                        );
                    } else {
                        ui.label(RichText::new("Adet").color(colors.text_dim));
                        theme::stepper(ui, &mut m.count, 999);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.1} mm yükseklik", m.report.bounds.size().z))
                                .color(colors.text_dim),
                        );
                    });
                });
                if i + 1 < count {
                    ui.separator();
                }
            }
            let total: f32 = self.arrange.ws.models.iter().map(|m| m.share).sum();
            if fill && count > 1 && (total - 100.0).abs() > 0.05 {
                let text = if total > 0.0 {
                    format!("Payların toplamı %{total:.0}; aralarındaki oran korunur.")
                } else {
                    "En az bir parçaya pay verin.".into()
                };
                ui.label(RichText::new(text).small().color(colors.text_dim));
            }
            if ui.add(Button::new("Parça ekle").icon(Icon::Plus).wide()).clicked() {
                actions.push(Action::Add);
            }
        });

        ui.add_space(6.0);
        theme::section(ui, "Tabla ve yerleşim");
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            plate_settings(ui, &mut self.settings);
        });

        ui.add_space(6.0);
        let copies: usize = self.arrange.ws.models.iter().map(|m| m.count).sum();
        let n = self.arrange.ws.models.len();
        let any = self.arrange.ws.models.iter().any(|m| wanted(m, fill, n));
        if self.arrange.running {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(20.0).color(colors.accent));
                    ui.label(RichText::new("Diziliyor…").strong());
                });
            });
        } else {
            let ready = any && self.arrange.ws.loading.is_empty();
            let label = if fill { "Tablayı doldur".to_owned() } else { format!("Diz ({copies} parça)") };
            let button = Button::primary(&label).icon(Icon::Plates).wide().height(46.0);
            if ui.add_enabled(ready, button).clicked() {
                actions.push(Action::Arrange);
            }
        }

        self.result_ui(ui, actions);
    }

    fn result_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui);
        let stale = self.is_stale();
        let Some(result) = &self.arrange.result else { return };
        ui.add_space(6.0);
        theme::section(ui, "Sonuç");
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if stale {
                theme::pill(ui, colors.warning, "Ayarlar değişti, yeniden dizin");
            }
            let layout = &result.layout;
            let placed = layout.counts(0, result.parts.len());
            let name = |part: usize| {
                self.arrange.ws.models.iter().find(|m| m.id == result.parts[part]).map_or("?", |m| &m.name)
            };
            ui.horizontal(|ui| {
                let total: usize = placed.iter().sum();
                ui.label(RichText::new(format!("{total} parça yerleşti")).font(theme::bold(20.0)));
                if let Some(plate) = layout.plates.first() {
                    ui.label(RichText::new(format!("en yüksek {:.1} mm", plate.height)).color(colors.text_dim));
                }
            });
            for &part in &layout.too_large {
                theme::dot_label(
                    ui,
                    colors.danger,
                    RichText::new(format!("Tablaya sığmıyor: {}", name(part))).color(colors.danger),
                );
            }
            let short: Vec<usize> = (0..layout.unplaced.len())
                .filter(|&i| layout.unplaced[i] > 0 && !layout.too_large.contains(&i))
                .collect();
            for &part in &short {
                let asked = placed[part] + layout.unplaced[part];
                let text = format!(
                    "{}: {asked} adetten {} tanesi sığdı, {} adet sığmadı",
                    name(part),
                    placed[part],
                    layout.unplaced[part]
                );
                theme::dot_label(ui, colors.warning, RichText::new(text).color(colors.warning));
            }
            if !short.is_empty() {
                ui.label(
                    RichText::new(
                        "İstenen adetler tek tablaya sığmıyor. Adetleri azaltın ya da tabla ölçüsünü, boşluğu veya \
                         döndürmeyi değiştirin.",
                    )
                    .small()
                    .color(colors.text_dim),
                );
            }
            if result.key.fill {
                self.shares_ui(ui, result);
            }
            let enabled = !stale && !result.layout.plates.is_empty();
            let save = Button::primary("Tablayı STL olarak kaydet…").icon(Icon::Save).wide().height(42.0);
            let hint = "Tablayı tek bir STL dosyasına yazar (tabla.stl).";
            if ui.add_enabled(enabled, save).on_hover_text(hint).clicked() {
                actions.push(Action::Save);
            }
            if !self.arrange.saved.is_empty() {
                ui.label(RichText::new("Kaydedildi").small().color(colors.success));
                for path in &self.arrange.saved {
                    ui.label(RichText::new(path.display().to_string()).small().color(colors.text_dim));
                }
            }
        });
    }

    /// Copies of each part on the filled plate and the share of area they take.
    fn shares_ui(&self, ui: &mut egui::Ui, result: &Arranged) {
        let colors = theme::colors(ui);
        let layout = &result.layout;
        let counts = layout.counts(0, result.parts.len());
        let area = |i: usize| counts[i] as f32 * layout.areas.get(i).copied().unwrap_or(0.0);
        let total: f32 = (0..counts.len()).map(area).sum();
        egui::Grid::new("shares").num_columns(3).spacing([16.0, 4.0]).show(ui, |ui| {
            for (i, id) in result.parts.iter().enumerate() {
                let name = self.arrange.ws.models.iter().find(|m| m.id == *id).map_or("?", |m| &m.name);
                ui.add(egui::Label::new(RichText::new(name).strong()).truncate());
                ui.label(format!("{} adet", counts[i]));
                let share = if total > 0.0 { area(i) / total * 100.0 } else { 0.0 };
                ui.label(RichText::new(format!("%{share:.0} alan")).color(colors.text_dim));
                ui.end_row();
            }
        });
    }

    /// The plate as one binary STL, in plate coordinates, so a slicer that
    /// centres the file still keeps every part where the layout put it.
    fn save_plates(&mut self) {
        let Some(result) = &self.arrange.result else { return };
        let Some(plate) = result.layout.plates.first() else { return };
        let models = &self.arrange.ws.models;
        let mut dialog = rfd::FileDialog::new().add_filter("STL", &["stl"]).set_file_name("tabla.stl");
        if let Some(dir) = models.first().and_then(|m| m.path.parent()) {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else { return };
        let meshes: Option<Vec<&Mesh>> =
            result.parts.iter().map(|id| models.iter().find(|m| m.id == *id).map(|m| m.mesh.as_ref())).collect();
        let Some(meshes) = meshes else {
            self.errors.push("Dizimdeki bir parça kaldırılmış; yeniden dizin.".into());
            return;
        };
        let triangles = nesting::plate_triangles(&meshes, plate);
        let written =
            std::fs::File::create(&path).and_then(|f| stl::write_binary(std::io::BufWriter::new(f), triangles));
        match written {
            Ok(()) => self.arrange.saved = vec![path],
            Err(e) => self.errors.push(format!("{}: {e}", path.display())),
        }
    }
}

/// A part's share of the filled plate out of `parts` parts; a part on its own fills all of it.
fn share(m: &Model, parts: usize) -> f32 {
    if parts == 1 { 100.0 } else { m.share }
}

/// Whether a part takes part in the layout: copies to place, or a share of the plate.
fn wanted(m: &Model, fill: bool, parts: usize) -> bool {
    if fill { share(m, parts) > 0.0 } else { m.count > 0 }
}

pub(super) fn plate_settings(ui: &mut egui::Ui, s: &mut super::Settings) {
    let colors = theme::colors(ui);
    egui::Grid::new("arrange-settings").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
        let key = |ui: &mut egui::Ui, text: &str| ui.label(RichText::new(text).color(colors.text_dim));
        for (label, value) in ["Genişlik (X)", "Derinlik (Y)", "Yükseklik (Z)"].iter().zip(&mut s.plate_mm) {
            key(ui, label);
            ui.add_sized([110.0, 28.0], mm(value, 10.0..=1000.0, 0.5));
            ui.end_row();
        }
        key(ui, "Parça arası boşluk").on_hover_text("Parçalar arasında yatay düzlemde bırakılan en az mesafe.");
        ui.add_sized([110.0, 28.0], mm(&mut s.gap_mm, 0.0..=50.0, 0.1));
        ui.end_row();
        key(ui, "Kenar payı").on_hover_text("Parçalarla tabla kenarı arasındaki en az mesafe.");
        ui.add_sized([110.0, 28.0], mm(&mut s.margin_mm, 0.0..=50.0, 0.1));
        ui.end_row();
        key(ui, "Döndürme").on_hover_text(
            "Parçalar yalnızca dikey eksen etrafında döndürülür. Serbest seçeneğinde HoyluPP her parça için \
                     en uygun açıyı 5°'lik adımlarla kendisi seçer; dizim biraz daha uzun sürer.",
        );
        let label = |steps: u32| match steps {
            1 => "Döndürme yok",
            8 => "45° adımlarla",
            nesting::FREE_ROTATION => "Serbest (her açı)",
            _ => "90° adımlarla",
        };
        egui::ComboBox::from_id_salt("rotation").width(170.0).selected_text(label(s.rotation_steps)).show_ui(
            ui,
            |ui| {
                for steps in [1, 4, 8, nesting::FREE_ROTATION] {
                    ui.selectable_value(&mut s.rotation_steps, steps, label(steps));
                }
            },
        );
        ui.end_row();
    });
}

fn mm(value: &mut f32, range: std::ops::RangeInclusive<f32>, speed: f32) -> egui::DragValue<'_> {
    egui::DragValue::new(value).range(range).speed(speed).max_decimals(2).suffix(" mm")
}

fn to_screen(rect: Rect, ndc: Vec4) -> Pos2 {
    Pos2::new(rect.left() + (ndc.x + 1.0) * 0.5 * rect.width(), rect.top() + (1.0 - ndc.y) * 0.5 * rect.height())
}
