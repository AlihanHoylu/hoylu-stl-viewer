//! Supports on the "Model hazırlama" screen: choose a print orientation,
//! generate supports in the background, see them in the 3D view, save the
//! supported model or send it to plate layout. The engine is the `support`
//! crate; this is only its panel.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use glam::Mat4;
use mesh_core::{Mesh, analyze, stl};
use support::{
    Generated, Profile,
    orientation::{self, SearchReport},
};

use super::{HoyluApp, Message, Model, Screen};
use crate::scene::{ModelId, SceneResources};
use crate::theme::{self, Button, Icon};

/// The profile the app starts with, until printer and resin profiles are chosen.
const STARTING_PROFILE: &str = include_str!("../../../../profiles/yuzuk-baslangic.json");
/// Colour of the supports in the 3D view.
pub(super) const SUPPORT_COLOR: [f32; 4] = [0.86, 0.62, 0.38, 1.0];

struct Job {
    model: ModelId,
    cancel: Arc<AtomicBool>,
    percent: Option<Arc<AtomicUsize>>,
}

enum Mode {
    Manual,
    Search,
    Alternative([f32; 2]),
}

pub(super) struct State {
    profile: Result<Profile, String>,
    /// Where the profile came from, for the panel.
    profile_source: String,
    /// Print orientation: degrees about X, then about Y.
    rotate: [f32; 2],
    /// Model whose supports are being generated.
    running: Option<Job>,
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

impl State {
    pub(super) fn cancel_for(&self, id: ModelId) {
        if let Some(job) = self.running.as_ref().filter(|job| job.model == id) {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn eligibility(&self, model: &Model) -> Result<bool, String> {
        let profile = self.profile.as_ref().map_err(Clone::clone)?;
        support::check_model(&model.report, profile).map_err(|e| e.to_string())?;
        Ok(support::retry_without_duplicates(&model.report))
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
    search: Option<SearchReport>,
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
    search: Option<SearchReport>,
    elapsed: Duration,
}

impl HoyluApp {
    /// Supports to draw for the viewer's model, if they match it as it is now.
    pub(super) fn shown_supports(&self) -> Option<&Done> {
        let state = &self.supports;
        let done = state.done.as_ref()?;
        let model = self.viewer.models.first()?;
        (state.show && done.model == model.id && done.generation == model.generation && done.rotate == state.rotate)
            .then_some(done)
    }

    /// Bounds of the model in print position with its supports.
    pub(super) fn supported_bounds(&self) -> Option<mesh_core::Aabb> {
        let done = self.shown_supports()?;
        Some(done.prepared.bounds().union(done.generated.supports.bounds()))
    }

    pub(super) fn support_ui(&mut self, ui: &mut egui::Ui, eligibility: Result<bool, String>) {
        let Some(model) = self.viewer.models.first() else { return };
        let colors = theme::colors(ui);
        let (id, generation) = (model.id, model.generation);
        let mut start = None;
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
            let active = state.running.as_ref().filter(|job| job.model == id);
            pick_profile = ui
                .add_enabled(active.is_none(), Button::ghost("Profil seç…").icon(Icon::Open).small())
                .on_hover_text("Destek ölçülerini ve kurallarını içeren JSON profil dosyası")
                .clicked();

            ui.horizontal(|ui| {
                ui.label(RichText::new("Baskı yönü").color(colors.text_dim)).on_hover_text(
                    "Modeli önce X, sonra Y ekseninde döndürür. 0° modeli dosyadaki hâliyle basar. Tabla dizimi \
                     modeli yalnızca dik eksende çevirir.",
                );
                for (axis, value) in ["X", "Y"].into_iter().zip(&mut state.rotate) {
                    ui.add_enabled(
                        active.is_none(),
                        egui::DragValue::new(value)
                            .range(-180.0..=180.0)
                            .speed(1.0)
                            .prefix(format!("{axis} "))
                            .suffix("°"),
                    );
                }
            });

            if let Some(job) = active {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(18.0).color(colors.accent));
                    if job.cancel.load(Ordering::Relaxed) {
                        ui.label("Durduruluyor…");
                    } else if let Some(percent) = &job.percent {
                        ui.label(format!("Yön aranıyor · %{}", percent.load(Ordering::Relaxed)));
                        if ui.add(Button::ghost("İptal").small()).clicked() {
                            job.cancel.store(true, Ordering::Relaxed);
                        }
                    } else {
                        ui.label("Destekleniyor…");
                    }
                });
                return;
            } else {
                if model.repairing {
                    ui.label(RichText::new("Onarımın tamamlanmasını bekleyin.").small());
                } else if state.profile.is_ok() {
                    match &eligibility {
                        Err(reason) => {
                            ui.label(RichText::new(reason).small().color(colors.warning));
                        }
                        Ok(true) => {
                            ui.label(
                                RichText::new("Çift yüzler bir kopyada ayıklanıp model yeniden kontrol edilecek.")
                                    .small(),
                            );
                        }
                        Ok(false) if model.report.unbalanced_edges > 0 => {
                            ui.label(
                                RichText::new(
                                    "Turuncu kenarlarda kesitler eksik çıkabilir. Destekleri önizleyebilirsiniz.",
                                )
                                .small()
                                .color(colors.warning),
                            );
                        }
                        Ok(false) => {}
                    }
                }
                let enabled = eligibility.is_ok() && !model.repairing;
                let auto = Button::primary("Otomatik yön bul ve destekle").icon(Icon::Target).wide().height(40.0);
                if ui
                    .add_enabled(enabled, auto)
                    .on_hover_text("Farklı açılarda destek üretir, katmanları doğrular ve en iyi sonucu gösterir.")
                    .clicked()
                {
                    start = Some(Mode::Search);
                }
                let manual = Button::new("Destekle").icon(Icon::Plus).wide().height(34.0);
                if ui.add_enabled(enabled, manual).on_hover_text("Yukarıdaki X ve Y açılarıyla destekle").clicked()
                {
                    start = Some(Mode::Manual);
                }
            }

            let Some(done) = state.done.as_ref().filter(|d| d.model == id && d.generation == generation) else {
                return;
            };
            if done.rotate != state.rotate {
                theme::pill(ui, colors.warning, "Baskı yönü değişti, yeniden destekleyin");
                return;
            }
            if let Some(report) = &done.search {
                if !report.ranked[0].validated {
                    ui.label(
                        RichText::new("Hiçbir yön doğrulamadan geçmedi. Sonuç yalnızca önizlemedir.")
                            .small()
                            .color(colors.warning),
                    );
                }
                ui.label(
                    RichText::new(format!(
                        "{} yön tarandı · {} sonuç karşılaştırıldı",
                        report.screened,
                        report.ranked.len()
                    ))
                    .small()
                    .color(colors.text_dim),
                );
                if let Some(selected) = report.ranked.iter().find(|c| c.rotate_deg == done.rotate) {
                    ui.label(
                        RichText::new(
                            format!(
                                "En büyük kesit {:.1} mm² · Yükseklik {:.1} mm",
                                selected.peak_area_mm2, selected.height_mm
                            )
                            .replace('.', ","),
                        )
                        .small(),
                    );
                }
                egui::CollapsingHeader::new("En iyi 3 yön").id_salt(("orientation", id)).show(ui, |ui| {
                    for (i, c) in report.ranked.iter().take(3).enumerate() {
                        let [x, y] = c.rotate_deg;
                        let label = format!("{}.  X {x}°   Y {y}°   ·   {} destek", i + 1, c.supports);
                        let selected = done.rotate == c.rotate_deg;
                        if ui
                            .add_enabled(
                                !model.repairing,
                                Button::ghost(&label).selected(selected).left_aligned().wide().small(),
                            )
                            .clicked()
                            && !selected
                        {
                            start = Some(Mode::Alternative(c.rotate_deg));
                        }
                        let status = if c.validated {
                            "Doğrulandı".into()
                        } else {
                            format!("{} havada · {} eksik", c.floating, c.unreached)
                        };
                        ui.label(
                            RichText::new(format!("{status}  ·  {:.1} mm² kesit", c.peak_area_mm2).replace('.', ","))
                                .small()
                                .color(if c.validated { colors.success } else { colors.warning }),
                        );
                    }
                });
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
            if g.placement.analysis.unbalanced_edges > 0 {
                ui.label(
                    RichText::new("Kesitler doğrulanamadı. Baskıdan önce turuncu kenarları kontrol edin.")
                        .small()
                        .color(colors.warning),
                );
            }
            if v.ok {
                theme::pill(ui, colors.success, "Son doğrulama tamam: havada başlayan bölge yok");
            } else if v.unreached > 0 || !v.floating.is_empty() {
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
        if let (Some(mode), Ok(deduplicate)) = (start, eligibility) {
            self.start_supports(ui.ctx(), deduplicate, mode);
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
                if let Some(old) = self.supports.done.take() {
                    SceneResources::remove_mesh(&self.gpu, old.mesh_id);
                }
                self.supports.profile = Ok(p);
                self.supports.profile_source = path.display().to_string();
            }
            Err(e) => self.errors.push(e.to_string()),
        }
    }

    fn start_supports(&mut self, ctx: &egui::Context, deduplicate: bool, mode: Mode) {
        let (Some(model), Ok(profile)) = (self.viewer.models.first(), &self.supports.profile) else { return };
        let (id, generation) = (model.id, model.generation);
        let (mut mesh, mut profile, tx, ctx) = (Arc::clone(&model.mesh), profile.clone(), self.tx.clone(), ctx.clone());
        let mut rotate = self.supports.rotate;
        let mut search = None;
        let percent = matches!(mode, Mode::Search).then(|| Arc::new(AtomicUsize::new(0)));
        if let Mode::Alternative(angle) = mode {
            rotate = angle;
            search = self.supports.done.as_ref().and_then(|d| d.search.clone());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.supports.running = Some(Job { model: id, cancel: cancel.clone(), percent: percent.clone() });
        // Both the active printer and the user's configured plate constrain the search.
        for (limit, actual) in profile.printer.plate_mm.iter_mut().zip(self.settings.plate_mm) {
            *limit = limit.min(actual);
        }
        std::thread::spawn(move || {
            let start = Instant::now();
            if deduplicate {
                support::remove_repeated_faces(Arc::make_mut(&mut mesh));
            }
            let result = if let Some(percent) = percent {
                orientation::search(&mesh, &profile, rotate, |done, total| {
                    percent.store(done * 100 / total, Ordering::Relaxed);
                    ctx.request_repaint();
                    !cancel.load(Ordering::Relaxed)
                })
                .map(|winner| {
                    rotate = winner.report.ranked[0].rotate_deg;
                    search = Some(winner.report);
                    (winner.model, winner.transform, winner.generated)
                })
            } else {
                let (prepared, transform) = support::prepare(&mesh, rotate[0], rotate[1], profile.supports.elevation);
                support::generate(&prepared, &profile).map(|g| (prepared, transform, g))
            }
            .map_err(|e| e.to_string());
            let finished = Finished { model: id, generation, rotate, result, search, elapsed: start.elapsed() };
            let _ = tx.send(Message::Supported(Box::new(finished)));
            ctx.request_repaint();
        });
    }

    pub(super) fn support_finished(&mut self, f: Finished) {
        let Some(job) = self.supports.running.take_if(|job| job.model == f.model) else {
            return;
        };
        if job.cancel.load(Ordering::Relaxed) {
            return;
        }
        // The model may have been closed or replaced meanwhile.
        if !self.viewer.models.iter().any(|m| m.id == f.model && m.generation == f.generation) {
            return;
        }
        let (prepared, transform, generated) = match f.result {
            Ok(r) => r,
            Err(e) => {
                self.errors.push(e);
                return;
            }
        };
        let mut sent = None;
        if let Some(old) = self.supports.done.take() {
            if old.model == f.model {
                sent = old.sent;
            }
            SceneResources::remove_mesh(&self.gpu, old.mesh_id);
        }
        let mesh_id = self.new_id();
        SceneResources::upload_mesh(&self.gpu, mesh_id, &generated.supports, &[]);
        self.supports.rotate = f.rotate;
        self.supports.done = Some(Done {
            model: f.model,
            generation: f.generation,
            rotate: f.rotate,
            transform,
            prepared: Arc::new(prepared),
            generated,
            search: f.search,
            mesh_id,
            elapsed: f.elapsed,
            sent,
        });
        self.supports.show = true;
        self.fit(Screen::Viewer);
    }

    fn supported_mesh(&self) -> Option<(Mesh, String, PathBuf)> {
        let done = self.supports.done.as_ref()?;
        let model = self.viewer.models.iter().find(|m| m.id == done.model && m.generation == done.generation)?;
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
