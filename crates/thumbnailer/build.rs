include!("../../scripts/windows_resource.rs");

fn main() {
    embed_windows_resource("hoylu_thumbnailer.dll", &format!("{PRODUCT} STL küçük resim eklentisi"), FileKind::Library);
}
