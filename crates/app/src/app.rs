//! The app has three screens: the main menu, "Model hazırlama" (view, check,
//! repair and support one model) and "Tabla dizimi" (lay parts out on
//! plates). The two work screens keep their own models and camera.

mod arrange;
mod connections;
mod home;
mod preferences;
mod support_panel;
mod viewer;
mod viewport;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use eframe::egui::{self, Frame, Margin, RichText, Stroke, vec2};
use eframe::egui_wgpu;
use glam::Vec3;
use mesh_core::{Aabb, Mesh, Report, analyze, stl};
use serde::{Deserialize, Serialize};

use crate::camera::OrbitCamera;
use crate::scene::{LineVertex, ModelId, SceneResources};
use crate::theme::{self, Button, Icon};

const PALETTE: [[f32; 4]; 4] =
    [[0.55, 0.62, 0.72, 1.0], [0.78, 0.68, 0.52, 1.0], [0.55, 0.72, 0.60, 1.0], [0.68, 0.60, 0.78, 1.0]];
const OPEN_EDGE: [f32; 4] = [1.0, 0.15, 0.15, 1.0];
const REMAINING_HOLE: [f32; 4] = [1.0, 0.8, 0.05, 1.0];
const NON_MANIFOLD_EDGE: [f32; 4] = [1.0, 0.6, 0.0, 1.0];
const FLIPPED_EDGE: [f32; 4] = [0.85, 0.3, 0.95, 1.0];
/// Files listed under "Son açılanlar" on the main menu.
const MAX_RECENT: usize = 8;

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    theme: egui::ThemePreference,
    animate_home: bool,
    show_recent: bool,
    show_axes: bool,
    orthographic: bool,
    /// Build volume X, Y, Z in mm, centred on the origin.
    plate_mm: [f32; 3],
    show_plate: bool,
    show_defects: bool,
    /// Minimum distance between parts when arranging, mm.
    gap_mm: f32,
    /// Minimum distance from parts to the plate edge, mm.
    margin_mm: f32,
    /// Rotation steps around Z when arranging: 1, 4 (90°), 8 (45°) or
    /// `nesting::FREE_ROTATION`.
    rotation_steps: u32,
    /// Fill one plate by shares instead of placing set copy counts.
    fill_plate: bool,
    /// Files opened for viewing, newest first.
    recent: Vec<PathBuf>,
    mcp_root: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: egui::ThemePreference::Light,
            animate_home: true,
            show_recent: true,
            show_axes: true,
            orthographic: false,
            plate_mm: [200.0, 125.0, 200.0],
            show_plate: true,
            show_defects: true,
            gap_mm: 2.0,
            margin_mm: 2.0,
            rotation_steps: 4,
            fill_plate: false,
            recent: Vec::new(),
            mcp_root: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Home,
    Viewer,
    Arrange,
}

impl Screen {
    fn title(self) -> &'static str {
        match self {
            Screen::Home => env!("PRODUCT_NAME"),
            Screen::Viewer => concat!(env!("PRODUCT_NAME"), " · Model hazırlama"),
            Screen::Arrange => concat!(env!("PRODUCT_NAME"), " · Tabla dizimi"),
        }
    }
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
    /// Share of the plate's area when filling a plate, percent.
    share: f32,
    /// Viewer model and its generation this plate part was sent from.
    origin: Option<(ModelId, u32)>,
}

struct RepairSnapshot {
    id: ModelId,
    mesh: Arc<Mesh>,
    report: Report,
    summary: Option<mesh_repair::Summary>,
}

/// Models and camera of one work screen.
#[derive(Default)]
struct Workspace {
    models: Vec<Model>,
    loading: Vec<PathBuf>,
    camera: OrbitCamera,
    undo: Option<RepairSnapshot>,
}

impl Workspace {
    fn is_empty(&self) -> bool {
        self.models.is_empty() && self.loading.is_empty()
    }

    fn bounds(&self) -> Aabb {
        self.models.iter().filter(|m| m.visible).fold(Aabb::EMPTY, |b, m| b.union(m.report.bounds))
    }
}

/// Results of background work.
enum Message {
    Loaded { screen: Screen, path: PathBuf, result: Result<(Mesh, Report), String>, elapsed: Duration },
    RepairFailed { id: ModelId, reason: String },
    Repaired { id: ModelId, mesh: Mesh, report: Report, summary: mesh_repair::Summary },
    Arranged(arrange::Arranged),
    Supported(Box<support_panel::Finished>),
}

pub struct HoyluApp {
    settings: Settings,
    preferences: Option<preferences::Page>,
    connections: Option<connections::Panel>,
    hide_model_panel: bool,
    home_started: Option<f64>,
    screen: Screen,
    /// Screen whose name is in the window title.
    titled: Option<Screen>,
    viewer: Workspace,
    arrange: arrange::State,
    /// Supports of the viewer's model.
    supports: support_panel::State,
    next_id: ModelId,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    errors: Vec<String>,
    gpu: egui_wgpu::RenderState,
    uploaded_plate: Option<[f32; 3]>,
    screenshot: Option<Screenshot>,
}

/// Saves one frame to a PNG once loading has settled, then quits
/// (`HOYLU_SCREENSHOT=out.png`); used to check rendering without a screen recorder.
struct Screenshot {
    path: PathBuf,
    settled_frames: u32,
}

impl HoyluApp {
    /// Opens `files` on `screen`; plate layout starts as soon as they are loaded.
    pub fn new(
        cc: &eframe::CreationContext,
        files: Vec<PathBuf>,
        screen: Screen,
        screenshot: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let gpu = cc.wgpu_render_state.clone().context("wgpu başlatılamadı")?;
        SceneResources::install(&gpu);
        let settings: Settings = cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_default();
        theme::install(&cc.egui_ctx, settings.theme);
        let (tx, rx) = channel();
        let mut app = HoyluApp {
            settings,
            preferences: None,
            connections: None,
            hide_model_panel: false,
            home_started: None,
            screen,
            titled: None,
            viewer: Workspace::default(),
            arrange: arrange::State {
                auto_start: screen == Screen::Arrange && !files.is_empty(),
                ..Default::default()
            },
            supports: Default::default(),
            next_id: 0,
            tx,
            rx,
            errors: Vec::new(),
            gpu,
            uploaded_plate: None,
            screenshot: screenshot.map(|path| Screenshot { path, settled_frames: 0 }),
        };
        app.viewer.camera.ortho = app.settings.orthographic;
        app.arrange.ws.camera.ortho = app.settings.orthographic;
        app.fit(Screen::Viewer);
        app.fit(Screen::Arrange);
        app.viewer.camera.finish();
        app.arrange.ws.camera.finish();
        app.open(screen, files, &cc.egui_ctx);
        Ok(app)
    }

    fn workspace(&mut self, screen: Screen) -> &mut Workspace {
        match screen {
            Screen::Home | Screen::Viewer => &mut self.viewer,
            Screen::Arrange => &mut self.arrange.ws,
        }
    }

    /// Reads, welds and analyses each file on its own thread. The viewing
    /// screen holds one model: the first file replaces it once loaded.
    fn open(&mut self, screen: Screen, paths: impl IntoIterator<Item = PathBuf>, ctx: &egui::Context) {
        let screen = if screen == Screen::Home { Screen::Viewer } else { screen };
        let mut paths: Vec<PathBuf> = paths.into_iter().collect();
        if screen == Screen::Viewer && !paths.is_empty() {
            if paths.len() > 1 {
                self.errors.push(format!(
                    "Model hazırlama ekranında tek dosya açılır; {} açıldı. Birden fazla dosya için Tabla dizimini \
                     kullanın.",
                    file_name(&paths[0])
                ));
            }
            paths.truncate(1);
            // A file still loading for this screen is superseded.
            self.viewer.loading.clear();
        }
        for path in paths {
            let ws = self.workspace(screen);
            if ws.loading.contains(&path) {
                continue;
            }
            ws.loading.push(path.clone());
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let start = Instant::now();
                let result = stl::read_file(&path).map_err(|e| e.to_string()).map(|soup| {
                    let mesh = Mesh::from_triangles(&soup);
                    let report = analyze(&mesh);
                    (mesh, report)
                });
                let _ = tx.send(Message::Loaded { screen, path, result, elapsed: start.elapsed() });
                ctx.request_repaint();
            });
        }
    }

    /// Resume an existing workspace or wait for a file selection before switching.
    fn enter(&mut self, screen: Screen, ctx: &egui::Context) {
        if screen != Screen::Home && self.workspace(screen).is_empty() {
            self.pick_files(screen, ctx);
        } else {
            self.screen = screen;
        }
    }

    fn pick_files(&mut self, screen: Screen, ctx: &egui::Context) {
        let dialog = rfd::FileDialog::new().add_filter("STL", &["stl", "STL"]);
        let files = if screen == Screen::Arrange { dialog.pick_files() } else { dialog.pick_file().map(|f| vec![f]) };
        if let Some(files) = files.filter(|files| !files.is_empty()) {
            self.screen = screen;
            self.open(screen, files, ctx);
        }
    }

    fn new_id(&mut self) -> ModelId {
        self.next_id += 1;
        self.next_id - 1
    }

    fn receive(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Loaded { screen, path, result, elapsed } => {
                    let ws = self.workspace(screen);
                    if !ws.loading.contains(&path) {
                        // Superseded by a newer file, or removed meanwhile.
                        continue;
                    }
                    ws.loading.retain(|p| p != &path);
                    if screen == Screen::Viewer && result.is_ok() {
                        self.remove_all(Screen::Viewer);
                    }
                    match result {
                        Ok((mesh, report)) => {
                            let id = self.new_id();
                            // Plate layouts never show defects.
                            let defects =
                                if screen == Screen::Viewer { defect_lines(&mesh, &report, false) } else { Vec::new() };
                            SceneResources::upload_mesh(&self.gpu, id, &mesh, &defects);
                            if screen == Screen::Viewer {
                                self.remember(&path);
                            }
                            self.workspace(screen).models.push(Model {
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
                                share: 50.0,
                                origin: None,
                            });
                            self.fit(screen);
                        }
                        Err(e) => self.errors.push(format!("{}: {e}", file_name(&path))),
                    }
                }
                Message::RepairFailed { id, reason } => {
                    if let Some(model) = self.viewer.models.iter_mut().find(|m| m.id == id) {
                        model.repairing = false;
                        self.errors.push(reason);
                    }
                }
                Message::Repaired { id, mesh, report, summary } => {
                    let Some(model) = self.viewer.models.iter_mut().find(|m| m.id == id) else { continue };
                    if summary.changed() {
                        self.viewer.undo = Some(RepairSnapshot {
                            id,
                            mesh: std::mem::replace(&mut model.mesh, Arc::new(mesh)),
                            report: std::mem::replace(&mut model.report, report),
                            summary: model.repaired.take(),
                        });
                        model.generation += 1;
                    }
                    model.repairing = false;
                    let refit = summary.added_files > 0 || summary.discarded_shells > 0;
                    model.repaired = Some(summary);
                    SceneResources::upload_mesh(
                        &self.gpu,
                        id,
                        &model.mesh,
                        &defect_lines(&model.mesh, &model.report, true),
                    );
                    if refit {
                        self.fit(Screen::Viewer);
                    }
                }
                Message::Arranged(arranged) => {
                    self.arrange.running = false;
                    self.arrange.result = Some(arranged);
                    self.fit(Screen::Arrange);
                }
                Message::Supported(finished) => self.support_finished(*finished),
            }
        }
    }

    fn remember(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let recent = &mut self.settings.recent;
        recent.retain(|p| p != &path);
        recent.insert(0, path);
        recent.truncate(MAX_RECENT);
    }

    fn remove(&mut self, screen: Screen, id: ModelId) {
        self.supports.cancel_for(id);
        SceneResources::remove_mesh(&self.gpu, id);
        let ws = self.workspace(screen);
        ws.models.retain(|m| m.id != id);
        if ws.undo.as_ref().is_some_and(|u| u.id == id) {
            ws.undo = None;
        }
    }

    fn remove_all(&mut self, screen: Screen) {
        let ids: Vec<ModelId> = self.workspace(screen).models.iter().map(|m| m.id).collect();
        for id in ids {
            self.remove(screen, id);
        }
    }

    fn plate_bounds(&self) -> Aabb {
        let [x, y, z] = self.settings.plate_mm;
        Aabb { min: Vec3::new(-x / 2.0, -y / 2.0, 0.0), max: Vec3::new(x / 2.0, y / 2.0, z) }
    }

    fn fit(&mut self, screen: Screen) {
        match screen {
            Screen::Home | Screen::Viewer => {
                let bounds = self.viewer_fit();
                self.viewer.camera.fit(bounds);
            }
            Screen::Arrange => {
                let bounds = self.arranged_fit();
                self.arrange.ws.camera.fit(bounds);
            }
        }
    }

    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let busy = !self.viewer.loading.is_empty()
            || !self.arrange.ws.loading.is_empty()
            || self.arrange.running
            || self.arrange.auto_start
            || self.viewer.camera.is_animating()
            || self.arrange.ws.camera.is_animating();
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

    /// Errors from loading and saving, with a button to dismiss them.
    fn errors_ui(&mut self, ui: &mut egui::Ui) {
        let colors = theme::colors(ui);
        if self.errors.is_empty() {
            return;
        }
        let mut clear = false;
        Frame::new()
            .fill(colors.danger.gamma_multiply(0.12))
            .stroke(Stroke::new(1.0, colors.danger.gamma_multiply(0.5)))
            .corner_radius(10)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for error in &self.errors {
                    ui.label(RichText::new(error).color(colors.danger));
                }
                clear = ui.add(Button::ghost("Kapat").icon(Icon::Close).small()).clicked();
            });
        if clear {
            self.errors.clear();
        }
        ui.add_space(4.0);
    }
}

impl eframe::App for HoyluApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.preferences.is_none() && !ctx.egui_wants_keyboard_input() {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma)) {
                self.preferences = Some(preferences::Page::General);
            } else if self.screen != Screen::Home
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::P))
            {
                self.settings.orthographic = !self.settings.orthographic;
            }
        }
        self.viewer.camera.ortho = self.settings.orthographic;
        self.arrange.ws.camera.ortho = self.settings.orthographic;
        self.receive();
        if self.arrange.auto_start && self.arrange.ws.loading.is_empty() {
            self.arrange.auto_start = false;
            self.start_arrange(&ctx);
        }
        let dropped: Vec<PathBuf> =
            ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| is_stl(p)).collect());
        if self.preferences.is_none() && !dropped.is_empty() {
            if self.screen == Screen::Home {
                // One file is for viewing; several are parts to lay out.
                self.screen = if dropped.len() > 1 { Screen::Arrange } else { Screen::Viewer };
            }
            self.open(self.screen, dropped, &ctx);
        }
        if self.uploaded_plate != Some(self.settings.plate_mm) {
            SceneResources::set_plate(&self.gpu, &plate_lines(self.settings.plate_mm));
            self.uploaded_plate = Some(self.settings.plate_mm);
        }

        match self.screen {
            Screen::Home => self.home_screen(ui),
            Screen::Viewer => self.viewer_screen(ui),
            Screen::Arrange => self.arrange_screen(ui),
        }
        if let Some(page) = &mut self.preferences
            && preferences::show(&ctx, &mut self.settings, page, &mut self.connections)
        {
            self.preferences = None;
            self.connections = None;
        }
        if self.titled != Some(self.screen) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.screen.title().into()));
            self.titled = Some(self.screen);
        }
        self.take_screenshot(&ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.settings);
    }
}

/// Bar across the top of a work screen: back to the menu, the screen's name, then `add`.
fn top_bar(ui: &mut egui::Ui, id: &str, title: &str, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let colors = theme::colors(ui);
    let mut home = false;
    egui::Panel::top(id).frame(Frame::new().fill(colors.panel).inner_margin(Margin::symmetric(12, 8))).show(ui, |ui| {
        ui.horizontal(|ui| {
            home = ui.add(Button::ghost("Ana menü").icon(Icon::Home)).on_hover_text("Ana menüye dön").clicked();
            vertical_line(ui);
            ui.label(RichText::new(title).font(theme::bold(17.0)));
            ui.add_space(12.0);
            add(ui);
        });
    });
    home
}

fn vertical_line(ui: &mut egui::Ui) {
    let colors = theme::colors(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(13.0, 24.0), egui::Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, colors.border_strong));
}

fn status_bar(ui: &mut egui::Ui, id: &str, right: &str) {
    let colors = theme::colors(ui);
    egui::Panel::bottom(id).frame(Frame::new().fill(colors.bg).inner_margin(Margin::symmetric(12, 6))).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(viewport::HINT).small().color(colors.text_faint));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(right).small().color(colors.text_dim));
            });
        });
    });
}

/// Left panel of a work screen.
fn side_panel(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    let colors = theme::colors(ui);
    egui::Panel::left(id)
        .resizable(true)
        .default_size(if id == "viewer-model" { 334.0 } else { 372.0 })
        .size_range(300.0..=620.0)
        .frame(Frame::new().fill(colors.panel).inner_margin(Margin::same(14)))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                add(ui);
            });
        });
}

fn defect_lines(mesh: &Mesh, report: &Report, repaired: bool) -> Vec<LineVertex> {
    let mut lines = Vec::new();
    for (edges, color) in [
        (&report.open_edges, if repaired { REMAINING_HOLE } else { OPEN_EDGE }),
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
    const GRID: [f32; 4] = [0.5, 0.53, 0.6, 0.3];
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

fn color32([r, g, b, _]: [f32; 4]) -> egui::Color32 {
    egui::Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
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
