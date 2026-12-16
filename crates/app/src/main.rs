// No console window next to the app on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod camera;
mod scene;
mod theme;

use std::path::{Path, PathBuf};

use eframe::egui;

fn main() -> eframe::Result {
    // Files or folders from the command line, e.g. Explorer's "Open with" or
    // "Send to". Files open for viewing and repair; `--arrange` opens the plate
    // layout screen and lays them out. Without either, the main menu shows.
    let mut arrange = false;
    let mut files = Vec::new();
    for arg in std::env::args_os().skip(1) {
        if arg == "--arrange" {
            arrange = true;
        } else {
            let path = PathBuf::from(arg);
            if path.is_dir() { files.extend(stl_files_in(&path)) } else { files.push(path) }
        }
    }
    let screen = if arrange {
        app::Screen::Arrange
    } else if files.is_empty() {
        app::Screen::Home
    } else {
        app::Screen::Viewer
    };
    let screenshot = std::env::var_os("HOYLU_SCREENSHOT").map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Hoylu")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([960.0, 620.0])
            .with_drag_and_drop(true),
        multisampling: scene::MSAA_SAMPLES as u16,
        depth_buffer: scene::DEPTH_BITS,
        ..Default::default()
    };
    eframe::run_native(
        "Hoylu",
        options,
        Box::new(move |cc| Ok(Box::new(app::HoyluApp::new(cc, files, screen, screenshot)?))),
    )
}

fn stl_files_in(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("stl")))
        .collect();
    files.sort();
    files
}
