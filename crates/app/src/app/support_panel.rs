//! Supports on the "Model hazırlama" screen: choose a print orientation,
//! generate supports in the background, see them in the 3D view, save the
//! supported model or send it to plate layout. The engine is the `support`
//! crate; this is only its panel.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use glam::Mat4;
use mesh_core::{Mesh, analyze, stl};
use support::{Generated, Profile};

use super::{HoyluApp, Message, Model, Screen};
use crate::scene::{ModelId, SceneResources};
use crate::theme::{self, Button, Icon};

/// The profile the app starts with, until printer and resin profiles are chosen.
const STARTING_PROFILE: &str = include_str!("../../../../profiles/yuzuk-baslangic.json");
/// Colour of the supports in the 3D view.
pub(super) const SUPPORT_COLOR: [f32; 4] = [0.86, 0.62, 0.38, 1.0];

pub(super) struct State {
    profile: Result<Profile, String>,
    /// Where the profile came from, for the panel.
    profile_source: String,
    /// Print orientation: degrees about X, then about Y.
    rotate: [f32; 2],
    /// Model whose supports are being generated.
    running: Option<ModelId>,
    done: Option<Done>,
    pub(super) show: bool,
}

impl Default for State {
    fn default() -> Self {
        State {
            profile: Profile::from_json(STARTING_PROFILE).map_err(|e| e.to_string()),
            profile_source: "yerleşik başlangıç profili".into(),
            rotate: [0.0, 0.0],
            running: None,
            done: None,
            show: true,
        }
    }
}

/// Supports for one model as it was when they were generated.
pub(super) struct Done {
    model: ModelId,
    generation: u32,
    rotate: [f32; 2],
    /// Maps the model as loaded to its print position.
    pub(super) transform: Mat4,
    prepared: Arc<Mesh>,
    generated: Generated,
    /// The supports' mesh in the 3D view.
    pub(super) mesh_id: ModelId,
    elapsed: Duration,
    /// Plate part made from it, so sending again replaces it.
    sent: Option<ModelId>,
}

/// Result of a background run, sent back as a message.
pub(super) struct Finished {
    model: ModelId,
    generation: u32,
    rotate: [f32; 2],
    result: Result<(Mesh, Mat4, Generated), String>,
    elapsed: Duration,
}

impl HoyluApp {
    /// Supports to draw for the viewer's model, if they match it as it is now.
    pub(super) fn shown_supports(&self) -> Option<&Done> {
        let state = &self.supports;
        let done = state.done.as_ref()?;
        let model = self.viewer.models.first()?;
        (state.show && done.model == model.id && done.generation == model.generation).then_some(done)
    }

    /// Bounds of the model in print position with its supports.
    pub(super) fn supported_bounds(&self) -> Option<mesh_core::Aabb> {
        let done = self.shown_supports()?;
        Some(done.prepared.bounds().union(done.generated.supports.bounds()))
    }

    pub(super) fn support_ui(&mut self, ui: &mut egui::Ui) {
        let Some(model) = self.viewer.models.first() else { return };
        let colors = theme::colors(ui);
        let (id, generation, ready) = (model.id, model.generation, model.report.is_print_ready());
        let mut start = false;
        let mut pick_profile = false;
        let (mut save, mut send) = (false, false);
        theme::section(ui, "Destekleme");
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let state = &mut self.supports;
            match &state.profile {
                Ok(p) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&p.name).strong()).on_hover_text(&state.profile_source);
                        if !p.provenance.calibrated {
                            theme::pill(ui, colors.warning, "Kalibre edilmedi").on_hover_text(&p.provenance.notes);
                        }
                    });
                }
                Err(e) => {
                    ui.label(RichText::new(e).color(colors.danger));
                }
            }
            pick_profile = ui
                .add(Button::ghost("Profil seç…").icon(Icon::Open).small())
                .on_hover_text("Destek ölçülerini ve kurallarını içeren JSON profil dosyası")
                .clicked();

            ui.horizontal(|ui| {
                ui.label(RichText::new("Baskı yönü").color(colors.text_dim)).on_hover_text(
                    "Modeli önce X, sonra Y ekseninde döndürür. 0° modeli dosyadaki hâliyle basar. Tabla dizimi \
                     modeli yalnızca dik eksende çevirir.",
                );
                for (axis, value) in ["X", "Y"].into_iter().zip(&mut state.rotate) {
                    ui.add(egui::DragValue::new(value).range(-180.0..=180.0).speed(1.0).prefix(format!("{axis} ")).suffix("°"));
                }
            });

            if state.running == Some(id) {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(18.0).color(colors.accent));
                    ui.label("Destekleniyor…");
                });
            } else {
                let button = Button::primary("Destekle").icon(Icon::Plus).wide().height(40.0);
                let hint = if ready {
                    "Adacıkları ve çıkıntıları bulur, desteklerin yerini seçer, gövdeleri modele çarpmadan tablaya indirir."
                } else {
                    "Önce modeli onarın: açık kenarlı modelin içi belirsizdir."
                };
                start = ui.add_enabled(ready && state.profile.is_ok(), button).on_hover_text(hint).clicked();
            }

            let Some(done) = state.done.as_ref().filter(|d| d.model == id) else { return };
            if done.generation != generation || done.rotate != state.rotate {
                theme::pill(ui, colors.warning, "Model ya da baskı yönü değişti, yeniden destekleyin");
            }
            let g = &done.generated;
            let tilted = g.struts.iter().filter(|s| s.tilt_deg > 0.0 || s.bend.is_some()).count();
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} destek", g.struts.len())).font(theme::bold(18.0)));
                ui.label(
                    RichText::new(
                        format!(
                            "{tilted} eğik · ~{:.0} mm³ · {:.1} s",
                            g.validation.support_volume_mm3,
                            done.elapsed.as_secs_f32()
                        )
                        .replace('.', ","),
                    )
                    .color(colors.text_dim),
                );
            });
            let layers = &g.placement.analysis.layers;
            let absorbed = layers.islands.iter().filter(|i| i.absorbed_at.is_some()).count();
            ui.label(
                RichText::new(format!(
                    "{} adacık ({absorbed} tanesi birkaç katmanda gövdeye kaynıyor), {} yarımada",
                    layers.islands.len(),
                    layers.peninsulas.len()
                ))
                .small()
                .color(colors.text_dim),
            );
            let v = &g.validation;
            if v.ok {
                theme::pill(ui, colors.success, "Son doğrulama tamam: havada başlayan bölge yok");
            } else {
                let text = format!("{} nokta desteklenemedi, {} bölge havada başlıyor", v.unreached, v.floating.len());
                theme::pill(ui, colors.warning, &text).on_hover_text(
                    "Çok ince kenarlar ya da gövdenin inemediği yerler. Baskı yönünü değiştirmeyi deneyin.",
                );
            }
            theme::switch(ui, &mut state.show, "Destekleri göster");
            ui.horizontal(|ui| {
                let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                save = ui
                    .add(Button::new("Destekli kaydet…").icon(Icon::Save).width(w))
                    .on_hover_text("Model ve destekleri tek STL olarak kaydeder (dilimleyiciye verilecek dosya)")
                    .clicked();
                send = ui
                    .add(Button::new("Destekli tablaya").icon(Icon::Plates).width(w))
                    .on_hover_text("Modeli destekleriyle birlikte Tabla dizimi ekranına ekler")
                    .clicked();
            });
        });

        if pick_profile {
            self.pick_profile();
        }
        if start {
            self.start_supports(ui.ctx());
        }
        if save {
            self.save_supported();
        }
        if send {
            self.send_supported();
        }
    }

    fn pick_profile(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("Destek profili", &["json"]).pick_file() else { return };
        match Profile::load(&path) {
            Ok(p) => {
                self.supports.profile = Ok(p);
                self.supports.profile_source = path.display().to_string();
            }
            Err(e) => self.errors.push(e.to_string()),
        }
    }

    fn start_supports(&mut self, ctx: &egui::Context) {
        let (Some(model), Ok(profile)) = (self.viewer.models.first(), &self.supports.profile) else { return };
        let (id, generation, rotate) = (model.id, model.generation, self.supports.rotate);
        let (mesh, profile, tx, ctx) = (Arc::clone(&model.mesh), profile.clone(), self.tx.clone(), ctx.clone());
        self.supports.running = Some(id);
        std::thread::spawn(move || {
            let start = Instant::now();
            let (prepared, transform) = support::prepare(&mesh, rotate[0], rotate[1], profile.supports.elevation);
            let result =
                support::generate(&prepared, &profile).map(|g| (prepared, transform, g)).map_err(|e| e.to_string());
            let finished = Finished { model: id, generation, rotate, result, elapsed: start.elapsed() };
            let _ = tx.send(Message::Supported(Box::new(finished)));
            ctx.request_repaint();
        });
    }

    pub(super) fn support_finished(&mut self, f: Finished) {
        if self.supports.running == Some(f.model) {
            self.supports.running = None;
        }
        // The model may have been closed or replaced meanwhile.
        if !self.viewer.models.iter().any(|m| m.id == f.model) {
            return;
        }
        let (prepared, transform, generated) = match f.result {
            Ok(r) => r,
            Err(e) => {
                self.errors.push(e);
                return;
            }
        };
        if let Some(old) = self.supports.done.take() {
            SceneResources::remove_mesh(&self.gpu, old.mesh_id);
        }
        let mesh_id = self.new_id();
        SceneResources::upload_mesh(&self.gpu, mesh_id, &generated.supports, &[]);
        self.supports.done = Some(Done {
            model: f.model,
            generation: f.generation,
            rotate: f.rotate,
            transform,
            prepared: Arc::new(prepared),
            generated,
            mesh_id,
            elapsed: f.elapsed,
            sent: None,
        });
        self.supports.show = true;
        self.fit(Screen::Viewer);
    }

    fn supported_mesh(&self) -> Option<(Mesh, String, PathBuf)> {
        let done = self.supports.done.as_ref()?;
        let model = self.viewer.models.iter().find(|m| m.id == done.model)?;
        Some((done.generated.combined(&done.prepared), model.name.clone(), model.path.clone()))
    }

    fn save_supported(&mut self) {
        let Some((mesh, _, path)) = self.supported_mesh() else { return };
        let stem = path.file_stem().map_or_else(|| "model".into(), |s| s.to_string_lossy().into_owned());
        let mut dialog =
            rfd::FileDialog::new().add_filter("STL", &["stl"]).set_file_name(format!("{stem}-destekli.stl"));
        if let Some(dir) = path.parent() {
            dialog = dialog.set_directory(dir);
        }
        let Some(target) = dialog.save_file() else { return };
        let written = std::fs::File::create(&target)
            .and_then(|f| stl::write_binary(std::io::BufWriter::new(f), mesh.iter_triangles()));
        if let Err(e) = written {
            self.errors.push(format!("{}: {e}", target.display()));
        }
    }

    /// Adds the supported model to plate layout, or replaces the one sent before.
    fn send_supported(&mut self) {
        let Some((mesh, name, path)) = self.supported_mesh() else { return };
        let report = analyze(&mesh);
        let mesh = Arc::new(mesh);
        let previous = self.supports.done.as_ref().and_then(|d| d.sent);
        match previous.and_then(|id| self.arrange.ws.models.iter_mut().find(|m| m.id == id)) {
            Some(part) => {
                SceneResources::upload_mesh(&self.gpu, part.id, &mesh, &[]);
                part.mesh = mesh;
                part.report = report;
                part.generation += 1;
            }
            None => {
                let id = self.new_id();
                SceneResources::upload_mesh(&self.gpu, id, &mesh, &[]);
                self.arrange.ws.models.push(Model {
                    id,
                    name: format!("{name} · destekli"),
                    path,
                    mesh,
                    report,
                    visible: true,
                    color: super::PALETTE[id as usize % super::PALETTE.len()],
                    load_time: Default::default(),
                    repairing: false,
                    repaired: None,
                    generation: 0,
                    count: 1,
                    share: 50.0,
                    origin: None,
                });
                if let Some(done) = &mut self.supports.done {
                    done.sent = Some(id);
                }
            }
        }
        self.screen = Screen::Arrange;
        self.fit(Screen::Arrange);
    }
}
