include!("../../scripts/windows_resource.rs");

fn main() {
    embed_windows_resource("hoylu-app.exe", "Hoylu", FileKind::Program);
}
