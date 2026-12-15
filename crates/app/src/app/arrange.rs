//! "Tabla dizimi" mode: copies per model, layout settings, the resulting
//! plates side by side in the view, and one STL per plate.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect};
use glam::{Mat4, Vec2, Vec3, Vec4};
use mesh_core::{Aabb, Mesh, stl};

use super::{HoyluApp, Message, file_name};
use crate::scene::{Draw, DrawKind, ModelId};

/// Space between plates drawn side by side, mm.
const PLATE_SPACING: f32 = 30.0;

#[derive(Default)]
pub struct State {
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
    key: Key,
}

/// Everything a layout depends on; a different key means the layout is stale.
#[derive(Clone, PartialEq)]
struct Key {
    models: Vec<(ModelId, usize, u32)>,
    plate: [f32; 3],
    gap: f32,
    margin: f32,
    rotations: u32,
}

impl HoyluApp {
    fn arrange_key(&self) -> Key {
        let s = &self.settings;
        Key {
            models: self.models.iter().filter(|m| m.count > 0).map(|m| (m.id, m.count, m.generation)).collect(),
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
        let parts: Vec<(ModelId, Arc<Mesh>, usize)> =
            self.models.iter().filter(|m| m.count > 0).map(|m| (m.id, Arc::clone(&m.mesh), m.count)).collect();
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
            let inputs: Vec<nesting::Part> =
                parts.iter().map(|(_, m, c)| nesting::Part { mesh: m, count: *c }).collect();
            let layout = nesting::arrange(&inputs, &settings);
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

    pub(super) fn arranged_bounds(&self) -> Aabb {
        if self.mode != super::Mode::Arrange {
            return Aabb::EMPTY;
        }
        let plate = self.plate_bounds();
        Aabb { min: plate.min, max: plate.max + self.plate_offset(self.plate_count() - 1) }
    }

    pub(super) fn arranged_draws(&self) -> Vec<Draw> {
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
                let Some(model) = self.models.iter().find(|m| m.id == result.parts[p.part]) else { continue };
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
    pub(super) fn plate_labels(&self, painter: &egui::Painter, rect: Rect, view_proj: Mat4, color: Color32) {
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
            let pos = base.center_bottom() + egui::vec2(0.0, 6.0);
            painter.text(pos, Align2::CENTER_TOP, format!("Tabla {}", k + 1), FontId::proportional(15.0), color);
        }
    }

    pub(super) fn arrange_panel(&mut self, ui: &mut egui::Ui) {
        let mut start = false;
        let mut save = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Tabla dizimi");
            if self.models.is_empty() && self.loading.is_empty() {
                ui.weak("“STL Aç” ile ya da dosyaları sürükleyip bırakarak model ekleyin.");
            }
            for path in &self.loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(file_name(path));
                });
            }
            if !self.models.is_empty() {
                egui::Grid::new("copies").num_columns(3).striped(true).show(ui, |ui| {
                    ui.strong("Model");
                    ui.strong("Adet");
                    ui.strong("Yükseklik");
                    ui.end_row();
                    for m in &mut self.models {
                        ui.label(&m.name);
                        ui.add(egui::DragValue::new(&mut m.count).range(0..=999));
                        ui.label(format!("{:.1} mm", m.report.bounds.size().z));
                        ui.end_row();
                    }
                });
            }

            ui.separator();
            ui.heading("Ayarlar");
            let s = &mut self.settings;
            egui::Grid::new("arrange-settings").num_columns(2).show(ui, |ui| {
                ui.label("Tabla X × Y × Z (mm)");
                ui.horizontal(|ui| {
                    for value in &mut s.plate_mm {
                        ui.add(egui::DragValue::new(value).range(10.0..=1000.0).speed(0.5).max_decimals(2));
                    }
                });
                ui.end_row();
                ui.label("Parça arası boşluk (mm)");
                ui.add(egui::DragValue::new(&mut s.gap_mm).range(0.0..=50.0).speed(0.1).max_decimals(2));
                ui.end_row();
                ui.label("Kenar payı (mm)");
                ui.add(egui::DragValue::new(&mut s.margin_mm).range(0.0..=50.0).speed(0.1).max_decimals(2));
                ui.end_row();
                ui.label("Döndürme");
                let label = |steps: u32| match steps {
                    1 => "Yok",
                    8 => "45° adımlarla",
                    _ => "90° adımlarla",
                };
                egui::ComboBox::from_id_salt("rotation").selected_text(label(s.rotation_steps)).show_ui(ui, |ui| {
                    for steps in [1, 4, 8] {
                        ui.selectable_value(&mut s.rotation_steps, steps, label(steps));
                    }
                });
                ui.end_row();
            });

            ui.separator();
            let copies: usize = self.models.iter().map(|m| m.count).sum();
            ui.horizontal(|ui| {
                if self.arrange.running {
                    ui.spinner();
                    ui.label("Diziliyor…");
                } else if ui.add_enabled(copies > 0 && self.loading.is_empty(), egui::Button::new("Diz")).clicked() {
                    start = true;
                }
                ui.weak(format!("{copies} parça"));
            });

            let stale = self.is_stale();
            if let Some(result) = &self.arrange.result {
                if stale {
                    ui.colored_label(Color32::from_rgb(230, 180, 60), "Ayarlar veya adetler değişti; yeniden dizin.");
                }
                for &part in &result.layout.too_large {
                    let name = self.models.iter().find(|m| m.id == result.parts[part]).map_or("?", |m| &m.name);
                    ui.colored_label(Color32::LIGHT_RED, format!("Tablaya sığmıyor: {name}"));
                }
                ui.label(format!("{} tabla", result.layout.plates.len()));
                for (k, plate) in result.layout.plates.iter().enumerate() {
                    ui.label(format!(
                        "Tabla {}: {} parça · en yüksek {:.1} mm",
                        k + 1,
                        plate.placements.len(),
                        plate.height
                    ));
                }
                let enabled = !stale && !result.layout.plates.is_empty();
                if ui.add_enabled(enabled, egui::Button::new("Tablaları STL olarak kaydet…")).clicked() {
                    save = true;
                }
                for path in &self.arrange.saved {
                    ui.weak(path.display().to_string());
                }
            }

            if !self.errors.is_empty() {
                ui.separator();
                for error in &self.errors {
                    ui.colored_label(Color32::LIGHT_RED, error);
                }
            }
        });
        if start {
            let ctx = ui.ctx().clone();
            self.start_arrange(&ctx);
        }
        if save {
            self.save_plates();
        }
    }

    /// One binary STL per plate, in plate coordinates, so a slicer that centres
    /// the file still keeps every part where the layout put it.
    fn save_plates(&mut self) {
        let Some(result) = &self.arrange.result else { return };
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = self.models.first().and_then(|m| m.path.parent()) {
            dialog = dialog.set_directory(dir);
        }
        let Some(dir) = dialog.pick_folder() else { return };
        let meshes: Option<Vec<&Mesh>> =
            result.parts.iter().map(|id| self.models.iter().find(|m| m.id == *id).map(|m| m.mesh.as_ref())).collect();
        let Some(meshes) = meshes else {
            self.errors.push("Dizimdeki bir model kaldırılmış; yeniden dizin.".into());
            return;
        };
        let mut saved = Vec::new();
        for (k, plate) in result.layout.plates.iter().enumerate() {
            let path = unique_path(&dir, &format!("tabla-{}", k + 1));
            let triangles = nesting::plate_triangles(&meshes, plate);
            let written = std::fs::File::create(&path)
                .and_then(|f| stl::write_binary(std::io::BufWriter::new(f), triangles.into_iter()));
            match written {
                Ok(()) => saved.push(path),
                Err(e) => self.errors.push(format!("{}: {e}", path.display())),
            }
        }
        self.arrange.saved = saved;
    }
}

fn to_screen(rect: Rect, ndc: Vec4) -> Pos2 {
    Pos2::new(rect.left() + (ndc.x + 1.0) * 0.5 * rect.width(), rect.top() + (1.0 - ndc.y) * 0.5 * rect.height())
}

/// `dir/stem.stl`, or `stem-2.stl`, `stem-3.stl`… if that file exists already.
fn unique_path(dir: &Path, stem: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.stl"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| dir.join(format!("{stem}-{n}.stl"))).find(|p| !p.exists()).unwrap()
}
