include!("../../scripts/windows_resource.rs");

fn main() {
    embed_windows_resource("hoylu.exe", "Hoylu komut satırı", FileKind::Program);
}
