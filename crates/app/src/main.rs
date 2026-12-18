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
    let mut viewport = egui::ViewportBuilder::default()
        // Preserve settings and recent files from earlier versions.
        .with_app_id("Hoylu")
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([960.0, 620.0])
        .with_drag_and_drop(true);
    if let Some(icon) = icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        multisampling: scene::MSAA_SAMPLES as u16,
        depth_buffer: scene::DEPTH_BITS,
        ..Default::default()
    };
    eframe::run_native(
        env!("PRODUCT_NAME"),
        options,
        Box::new(move |cc| Ok(Box::new(app::HoyluApp::new(cc, files, screen, screenshot)?))),
    )
}

/// The window and taskbar icon, drawn by scripts/make-icon.py.
fn icon() -> Option<egui::IconData> {
    let png = include_bytes!("../../../assets/hoylu.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut rgba).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    rgba.truncate(info.buffer_size());
    Some(egui::IconData { rgba, width: info.width, height: info.height })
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

#[cfg(test)]
mod tests {
    #[test]
    fn window_icon_decodes() {
        let icon = super::icon().expect("assets/hoylu.png must be 8-bit RGBA");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}
