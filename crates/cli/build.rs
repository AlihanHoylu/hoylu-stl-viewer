include!("../../scripts/windows_resource.rs");

fn main() {
    embed_windows_resource("hoylu.exe", &format!("{PRODUCT} komut satırı"), FileKind::Program);
}
