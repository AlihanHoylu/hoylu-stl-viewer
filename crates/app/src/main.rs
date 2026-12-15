// No console window next to the app on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod camera;
mod scene;

use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result {
    // Files passed on the command line, e.g. from Explorer's "Open with".
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let screenshot = std::env::var_os("HOYLU_SCREENSHOT").map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Hoylu")
            .with_inner_size([1280.0, 800.0])
            .with_drag_and_drop(true),
        multisampling: scene::MSAA_SAMPLES as u16,
        depth_buffer: scene::DEPTH_BITS,
        ..Default::default()
    };
    eframe::run_native("Hoylu", options, Box::new(move |cc| Ok(Box::new(app::HoyluApp::new(cc, files, screenshot)?))))
}
