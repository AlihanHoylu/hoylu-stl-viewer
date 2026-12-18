include!("../../scripts/windows_resource.rs");

fn main() {
    embed_windows_resource("hoylu_thumbnailer.dll", "Hoylu STL küçük resim eklentisi", FileKind::Library);
}
