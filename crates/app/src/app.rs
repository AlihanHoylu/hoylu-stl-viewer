mod arrange;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use eframe::egui::{self, Align2, Color32, FontId, RichText, Stroke, StrokeKind};
use eframe::egui_wgpu;
use glam::{Mat4, Vec2, Vec3};
use mesh_core::{Aabb, Mesh, Report, analyze, stl};
use mesh_repair::Outcome;
use serde::{Deserialize, Serialize};

use crate::camera::OrbitCamera;
use crate::scene::{Draw, DrawKind, LineVertex, ModelId, SceneCallback, SceneResources};

const PALETTE: [[f32; 4]; 4] =
    [[0.55, 0.62, 0.72, 1.0], [0.78, 0.68, 0.52, 1.0], [0.55, 0.72, 0.60, 1.0], [0.68, 0.60, 0.78, 1.0]];
const OPEN_EDGE: [f32; 4] = [1.0, 0.15, 0.15, 1.0];
const NON_MANIFOLD_EDGE: [f32; 4] = [1.0, 0.6, 0.0, 1.0];
const FLIPPED_EDGE: [f32; 4] = [0.85, 0.3, 0.95, 1.0];
/// Holes listed per model; the rest are summarised.
const MAX_LISTED_HOLES: usize = 100;

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    /// Build volume X, Y, Z in mm, centred on the origin.
    plate_mm: [f32; 3],
    show_plate: bool,
    show_defects: bool,
    /// Minimum distance between parts when arranging, mm.
    gap_mm: f32,
    /// Minimum distance from parts to the plate edge, mm.
    margin_mm: f32,
    /// Rotation steps around Z when arranging: 1, 4 (90°) or 8 (45°).
    rotation_steps: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            plate_mm: [200.0, 125.0, 200.0],
            show_plate: true,
            show_defects: true,
            gap_mm: 2.0,
            margin_mm: 2.0,
            rotation_steps: 4,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    View,
    Arrange,
}

struct Model {
    id: ModelId,
    name: String,
    path: PathBuf,
    mesh: Arc<Mesh>,
    report: Report,
    visible: bool,
    color: [f32; 4],
    load_time: Duration,
    repairing: bool,
    /// Most recent attempt, including one that could not fix the model.
    repaired: Option<mesh_repair::Summary>,
    /// Bumped whenever the mesh changes, so stale plate layouts are noticed.
    generation: u32,
    /// Copies to place when arranging.
    count: usize,
}

/// Results of background work.
enum Message {
    Loaded { path: PathBuf, result: Result<(Mesh, Report), String>, elapsed: Duration },
    Repaired { id: ModelId, mesh: Mesh, report: Report, summary: mesh_repair::Summary },
    Arranged(arrange::Arranged),
}

enum Action {
    Focus(Vec3, f32),
    Repair(ModelId),
    Save(ModelId),
}

pub struct HoyluApp {
    settings: Settings,
    camera: OrbitCamera,
    models: Vec<Model>,
    next_id: ModelId,
    loading: Vec<PathBuf>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    errors: Vec<String>,
    gpu: egui_wgpu::RenderState,
    uploaded_plate: Option<[f32; 3]>,
    screenshot: Option<Screenshot>,
    mode: Mode,
    arrange: arrange::State,
}

/// Saves one frame to a PNG once loading has settled, then quits
/// (`HOYLU_SCREENSHOT=out.png`); used to check rendering without a screen recorder.
struct Screenshot {
    path: PathBuf,
    settled_frames: u32,
}

impl HoyluApp {
    /// `arrange` starts in plate layout mode and lays out `files` once they are loaded.
    pub fn new(
        cc: &eframe::CreationContext,
        files: Vec<PathBuf>,
        arrange: bool,
        screenshot: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let gpu = cc.wgpu_render_state.clone().context("wgpu başlatılamadı")?;
        SceneResources::install(&gpu);
        let (tx, rx) = channel();
        let mut app = HoyluApp {
            settings: cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_default(),
            camera: OrbitCamera::default(),
            models: Vec::new(),
            next_id: 0,
            loading: Vec::new(),
            tx,
            rx,
            errors: Vec::new(),
            gpu,
            uploaded_plate: None,
            screenshot: screenshot.map(|path| Screenshot { path, settled_frames: 0 }),
            mode: if arrange { Mode::Arrange } else { Mode::View },
            arrange: arrange::State { auto_start: arrange && !files.is_empty(), ..Default::default() },
        };
        app.fit_view();
        app.open(files, &cc.egui_ctx);
        Ok(app)
    }

    /// Reads, welds and analyses each file on its own thread.
    fn open(&mut self, paths: impl IntoIterator<Item = PathBuf>, ctx: &egui::Context) {
        for path in paths {
            if self.loading.contains(&path) {
                continue;
            }
            self.loading.push(path.clone());
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let start = Instant::now();
                let result = stl::read_file(&path).map_err(|e| e.to_string()).map(|soup| {
                    let mesh = Mesh::from_triangles(&soup);
                    let report = analyze(&mesh);
                    (mesh, report)
                });
                let _ = tx.send(Message::Loaded { path, result, elapsed: start.elapsed() });
                ctx.request_repaint();
            });
        }
    }

    fn receive(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Loaded { path, result, elapsed } => {
                    self.loading.retain(|p| p != &path);
                    match result {
                        Ok((mesh, report)) => {
                            let id = self.next_id;
                            self.next_id += 1;
                            SceneResources::upload_mesh(&self.gpu, id, &mesh, &defect_lines(&mesh, &report));
                            self.models.push(Model {
                                id,
                                name: file_name(&path),
                                path,
                                mesh: Arc::new(mesh),
                                report,
                                visible: true,
                                color: PALETTE[id as usize % PALETTE.len()],
                                load_time: elapsed,
                                repairing: false,
                                repaired: None,
                                generation: 0,
                                count: 1,
                            });
                            self.fit_view();
                        }
                        Err(e) => self.errors.push(format!("{}: {e}", file_name(&path))),
                    }
                }
                Message::Repaired { id, mesh, report, summary } => {
                    // The model may have been removed while it was being repaired.
                    let Some(model) = self.models.iter_mut().find(|m| m.id == id) else { continue };
                    if summary.changed() {
                        SceneResources::upload_mesh(&self.gpu, id, &mesh, &defect_lines(&mesh, &report));
                        model.mesh = Arc::new(mesh);
                        model.report = report;
                        model.generation += 1;
                    }
                    model.repairing = false;
                    model.repaired = Some(summary);
                }
                Message::Arranged(arranged) => {
                    self.arrange.running = false;
                    self.arrange.result = Some(arranged);
                    self.fit_view();
                }
            }
        }
    }

    fn start_repair(&mut self, id: ModelId, ctx: &egui::Context) {
        let Some(model) = self.models.iter_mut().find(|m| m.id == id) else { return };
        model.repairing = true;
        let (mesh, tx, ctx) = (Arc::clone(&model.mesh), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let (mesh, summary) = mesh_repair::repair(&mesh, &mesh_repair::Options::default());
            let report = analyze(&mesh);
            let _ = tx.send(Message::Repaired { id, mesh, report, summary });
            ctx.request_repaint();
        });
    }

    fn save(&mut self, id: ModelId) {
        let Some(model) = self.models.iter().find(|m| m.id == id) else { return };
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

    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let busy = !self.loading.is_empty() || self.arrange.running || self.arrange.auto_start;
        let Some(shot) = &mut self.screenshot else { return };
        shot.settled_frames = if busy { 0 } else { shot.settled_frames + 1 };
        ctx.request_repaint();
        if shot.settled_frames == 10 {
            let (path, ctx2) = (shot.path.clone(), ctx.clone());
            ctx.request_screenshot(move |image| {
                if let Err(e) = save_png(&path, &image) {
                    eprintln!("{}: {e}", path.display());
                }
                ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                ctx2.request_repaint();
            });
        }
    }

    fn remove(&mut self, id: ModelId) {
        SceneResources::remove_mesh(&self.gpu, id);
        self.models.retain(|m| m.id != id);
    }

    fn plate_bounds(&self) -> Aabb {
        let [x, y, z] = self.settings.plate_mm;
        Aabb { min: Vec3::new(-x / 2.0, -y / 2.0, 0.0), max: Vec3::new(x / 2.0, y / 2.0, z) }
    }

    fn models_bounds(&self) -> Aabb {
        self.models.iter().filter(|m| m.visible).fold(Aabb::EMPTY, |b, m| b.union(m.report.bounds))
    }

    fn fit_view(&mut self) {
        if self.mode == Mode::Arrange {
            self.camera.fit(self.arranged_bounds());
            return;
        }
        let models = self.models_bounds();
        self.camera.fit(if models.is_empty() { self.plate_bounds() } else { models });
    }

    fn draws(&self) -> Vec<Draw> {
        if self.mode == Mode::Arrange {
            return self.arranged_draws();
        }
        let mut draws = Vec::new();
        if self.settings.show_plate {
            draws.push(Draw { kind: DrawKind::Plate, transform: Mat4::IDENTITY, color: [1.0; 4] });
        }
        for m in self.models.iter().filter(|m| m.visible) {
            draws.push(Draw { kind: DrawKind::Mesh(m.id), transform: Mat4::IDENTITY, color: m.color });
            if self.settings.show_defects {
                draws.push(Draw { kind: DrawKind::Defects(m.id), transform: Mat4::IDENTITY, color: m.color });
            }
        }
        draws
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let before = self.mode;
            ui.selectable_value(&mut self.mode, Mode::View, "Görüntüle");
            ui.selectable_value(&mut self.mode, Mode::Arrange, "Tabla dizimi");
            if self.mode != before {
                self.fit_view();
            }
            ui.separator();
            if ui.button("📂 STL Aç…").clicked()
                && let Some(files) = rfd::FileDialog::new().add_filter("STL", &["stl", "STL"]).pick_files()
            {
                let ctx = ui.ctx().clone();
                self.open(files, &ctx);
            }
            if ui.button("Sığdır").clicked() {
                self.fit_view();
            }
            if ui.add_enabled(!self.models.is_empty(), egui::Button::new("Tümünü kaldır")).clicked() {
                for id in self.models.iter().map(|m| m.id).collect::<Vec<_>>() {
                    self.remove(id);
                }
            }
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.weak("Sol tık: döndür · Sağ/orta tık: kaydır · Tekerlek: yakınlaştır · Çift tık: sığdır");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let triangles: usize = self.models.iter().map(|m| m.report.triangles).sum();
                ui.weak(format!("{} model · {} üçgen", self.models.len(), group(triangles)));
            });
        });
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        if self.mode == Mode::Arrange {
            self.arrange_panel(ui);
            return;
        }
        let mut remove = None;
        let mut actions = Vec::new();
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Modeller");
            if self.models.is_empty() && self.loading.is_empty() {
                ui.weak("Henüz model yok.");
            }
            for path in &self.loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(file_name(path));
                });
            }
            for model in &mut self.models {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.checkbox(&mut model.visible, "");
                    ui.strong(&model.name);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("✖").on_hover_text("Kaldır").clicked() {
                            remove = Some(model.id);
                        }
                    });
                });
                report_ui(ui, model, &mut actions);
            }
            if !self.errors.is_empty() {
                ui.separator();
                for error in &self.errors {
                    ui.colored_label(Color32::LIGHT_RED, error);
                }
                if ui.small_button("Hataları temizle").clicked() {
                    self.errors.clear();
                }
            }

            ui.separator();
            ui.heading("Görünüm");
            ui.checkbox(&mut self.settings.show_defects, "Hatalı kenarları göster");
            ui.checkbox(&mut self.settings.show_plate, "Tablayı göster");

            ui.separator();
            ui.heading("Tabla (mm)");
            ui.horizontal(|ui| {
                for (label, value) in ["X", "Y", "Z"].iter().zip(&mut self.settings.plate_mm) {
                    ui.label(*label);
                    ui.add(egui::DragValue::new(value).range(10.0..=1000.0).speed(0.5).max_decimals(2));
                }
            });
        });
        if let Some(id) = remove {
            self.remove(id);
        }
        for action in actions {
            match action {
                Action::Focus(point, size) => self.camera.focus(point, size),
                Action::Repair(id) => {
                    let ctx = ui.ctx().clone();
                    self.start_repair(id, &ctx);
                }
                Action::Save(id) => self.save(id),
            }
        }
    }

    fn viewport(&mut self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let drag = Vec2::new(response.drag_delta().x, response.drag_delta().y);
        if response.dragged_by(egui::PointerButton::Primary) {
            self.camera.rotate(drag);
        }
        if response.dragged_by(egui::PointerButton::Secondary) || response.dragged_by(egui::PointerButton::Middle) {
            self.camera.pan(drag, rect.height());
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.camera.zoom(scroll);
            }
        }
        if response.double_clicked() {
            self.fit_view();
        }

        let painter = ui.painter_at(rect);
        let dark = ui.visuals().dark_mode;
        painter.rect_filled(
            rect,
            0.0,
            if dark { Color32::from_rgb(30, 32, 36) } else { Color32::from_rgb(222, 226, 231) },
        );

        let scene = self.models_bounds().union(self.plate_bounds()).union(self.arranged_bounds());
        let view_proj = self.camera.view_proj(rect.aspect_ratio(), scene.size().length() * 0.5);
        let callback =
            SceneCallback { view_proj, eye: self.camera.eye(), light: self.camera.light(), draws: self.draws() };
        painter.add(egui_wgpu::Callback::new_paint_callback(rect, callback));
        if self.mode == Mode::Arrange {
            self.plate_labels(&painter, rect, view_proj, ui.visuals().strong_text_color());
        }

        if self.models.is_empty() && self.loading.is_empty() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "STL dosyalarını buraya sürükleyin\nya da “STL Aç” düğmesini kullanın",
                FontId::proportional(18.0),
                ui.visuals().weak_text_color(),
            );
        }
        if ui.input(|i| !i.raw.hovered_files.is_empty()) {
            painter.rect_stroke(
                rect.shrink(6.0),
                8.0,
                Stroke::new(2.0, ui.visuals().selection.bg_fill),
                StrokeKind::Inside,
            );
        }
    }
}

impl eframe::App for HoyluApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.receive();
        if self.arrange.auto_start && self.loading.is_empty() {
            self.arrange.auto_start = false;
            let ctx = ui.ctx().clone();
            self.start_arrange(&ctx);
        }
        let dropped: Vec<PathBuf> =
            ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| is_stl(p)).collect());
        if !dropped.is_empty() {
            let ctx = ui.ctx().clone();
            self.open(dropped, &ctx);
        }
        if self.uploaded_plate != Some(self.settings.plate_mm) {
            SceneResources::set_plate(&self.gpu, &plate_lines(self.settings.plate_mm));
            self.uploaded_plate = Some(self.settings.plate_mm);
        }

        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("models").resizable(true).default_size(320.0).show(ui, |ui| self.side_panel(ui));
        egui::CentralPanel::no_frame().show(ui, |ui| self.viewport(ui));
        self.take_screenshot(ui.ctx());
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.settings);
    }
}

fn report_ui(ui: &mut egui::Ui, model: &Model, actions: &mut Vec<Action>) {
    let r = &model.report;
    let size = r.bounds.size();
    egui::Grid::new(("stats", model.id)).num_columns(2).show(ui, |ui| {
        ui.label("Üçgen").on_hover_text("Modelin yüzeyini oluşturan üçgenlerin toplam sayısı.");
        ui.label(group(r.triangles));
        ui.end_row();
        ui.label("Kabuk")
            .on_hover_text("Model, destekler ve taban ayrı kabuklar oluşturabilir. Bu sayı hata sayısını göstermez.");
        ui.label(group(r.shells.len()));
        ui.end_row();
        ui.label("Ölçü");
        ui.label(format!("{:.2} × {:.2} × {:.2} mm", size.x, size.y, size.z));
        ui.end_row();
        ui.label("Yükleme");
        ui.label(format!("{} ms", model.load_time.as_millis()));
        ui.end_row();
    });

    let outcome = model.repaired.as_ref().map(|s| s.outcome(r));
    let ready = Color32::from_rgb(80, 190, 110);
    let (color, status) = match outcome {
        Some(Outcome::Unresolved) => (Color32::LIGHT_RED, "Otomatik onarım yapılamadı. Sorunlar devam ediyor."),
        Some(Outcome::Partial) => (Color32::LIGHT_RED, "Kısmen onarıldı. Sorunlar devam ediyor."),
        Some(Outcome::Repaired) => (ready, "✔ Onarıldı, baskıya hazır"),
        Some(Outcome::AlreadyReady) => (ready, "✔ Onarım gerekmiyor"),
        None if r.is_print_ready() => (ready, "✔ Baskıya hazır"),
        None => (Color32::LIGHT_RED, "✖ Onarım gerekli"),
    };
    ui.colored_label(color, status);
    ui.horizontal(|ui| {
        if model.repairing {
            ui.spinner();
            ui.label("Onarılıyor…");
        } else if matches!(outcome, None | Some(Outcome::Partial)) && !r.is_print_ready() && ui.button("Onar").clicked()
        {
            actions.push(Action::Repair(model.id));
        }
        if ui.add_enabled(!model.repairing, egui::Button::new("STL olarak kaydet…")).clicked() {
            actions.push(Action::Save(model.id));
        }
    });
    if let Some(s) = &model.repaired {
        repair_summary_ui(ui, s);
    }
    let issue = |ui: &mut egui::Ui, count: usize, text: &str, color: [f32; 4]| {
        if count > 0 {
            let [r, g, b, _] = color.map(|c| (c * 255.0) as u8);
            ui.label(RichText::new(format!("● {text}: {}", group(count))).color(Color32::from_rgb(r, g, b)));
        }
    };
    issue(ui, r.open_edges.len(), &format!("Açık kenar ({} delik)", group(r.holes.len())), OPEN_EDGE);
    issue(ui, r.non_manifold_edges.len(), "Üç veya daha fazla yüzün paylaştığı kenar", NON_MANIFOLD_EDGE);
    if !r.non_manifold_edges.is_empty() && model.repaired.is_some() {
        ui.label(
            "Turuncu kenarları modelleme programında kontrol edin. Bu kenarlar delik olmasa da sorun oluşturabilir.",
        );
    }
    issue(ui, r.flipped_edges.len(), "Yönü ters komşu kenar", FLIPPED_EDGE);
    issue(ui, r.inverted_shells(), "Ters dönmüş kabuk", OPEN_EDGE);
    let warn = [0.95, 0.8, 0.3, 1.0];
    issue(ui, r.degenerate_triangles.len(), "Sıfır alanlı üçgen (uyarı)", warn);
    issue(ui, r.duplicate_triangles.len(), "Çift üçgen (uyarı)", warn);

    if !r.holes.is_empty() {
        egui::CollapsingHeader::new(format!("Delikler ({})", group(r.holes.len()))).id_salt(("holes", model.id)).show(
            ui,
            |ui| {
                for (i, hole) in r.holes.iter().take(MAX_LISTED_HOLES).enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("Odakla").clicked() {
                            actions.push(Action::Focus(hole.center, hole.perimeter / std::f32::consts::PI));
                        }
                        ui.label(format!(
                            "#{} · {} kenar · çevre {:.2} mm",
                            i + 1,
                            hole.vertices.len(),
                            hole.perimeter
                        ));
                    });
                }
                if r.holes.len() > MAX_LISTED_HOLES {
                    ui.weak(format!("… ve {} delik daha", group(r.holes.len() - MAX_LISTED_HOLES)));
                }
            },
        );
    }
}

fn repair_summary_ui(ui: &mut egui::Ui, s: &mesh_repair::Summary) {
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
    ui.weak("Son onarım denemesi");
    for (label, n) in lines.into_iter().filter(|(_, n)| *n > 0) {
        ui.weak(format!("  {label}: {}", group(n)));
    }
}

fn defect_lines(mesh: &Mesh, report: &Report) -> Vec<LineVertex> {
    let mut lines = Vec::new();
    for (edges, color) in [
        (&report.open_edges, OPEN_EDGE),
        (&report.non_manifold_edges, NON_MANIFOLD_EDGE),
        (&report.flipped_edges, FLIPPED_EDGE),
    ] {
        for &[a, b] in edges {
            lines.push(LineVertex::new(mesh.positions[a as usize], color));
            lines.push(LineVertex::new(mesh.positions[b as usize], color));
        }
    }
    lines
}

/// Build plate grid (10 mm) and the outline of the build volume.
fn plate_lines([x, y, z]: [f32; 3]) -> Vec<LineVertex> {
    const GRID: [f32; 4] = [0.5, 0.52, 0.58, 0.35];
    const EDGE: [f32; 4] = [0.3, 0.6, 0.95, 0.9];
    const VOLUME: [f32; 4] = [0.3, 0.6, 0.95, 0.25];
    let (hx, hy) = (x / 2.0, y / 2.0);
    let mut v = Vec::new();
    let mut line = |a: Vec3, b: Vec3, color| {
        v.push(LineVertex::new(a, color));
        v.push(LineVertex::new(b, color));
    };
    let mut gx = (-hx / 10.0).ceil() * 10.0;
    while gx <= hx {
        line(Vec3::new(gx, -hy, 0.0), Vec3::new(gx, hy, 0.0), GRID);
        gx += 10.0;
    }
    let mut gy = (-hy / 10.0).ceil() * 10.0;
    while gy <= hy {
        line(Vec3::new(-hx, gy, 0.0), Vec3::new(hx, gy, 0.0), GRID);
        gy += 10.0;
    }
    let corners = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)];
    for i in 0..4 {
        let (ax, ay) = corners[i];
        let (bx, by) = corners[(i + 1) % 4];
        line(Vec3::new(ax, ay, 0.0), Vec3::new(bx, by, 0.0), EDGE);
        line(Vec3::new(ax, ay, z), Vec3::new(bx, by, z), VOLUME);
        line(Vec3::new(ax, ay, 0.0), Vec3::new(ax, ay, z), VOLUME);
    }
    v
}

fn save_png(path: &Path, image: &egui::ColorImage) -> anyhow::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, image.width() as u32, image.height() as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(image.as_raw())?;
    Ok(())
}

fn is_stl(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("stl"))
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// 1234567 → "1.234.567"
fn group(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    out
}
