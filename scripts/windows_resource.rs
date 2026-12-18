// Shared by the build scripts of hoylu-app.exe, hoylu.exe and the thumbnail DLL
// (pulled in with `include!`). Embeds Windows version information, and the
// icon for programs, so Explorer, Task Manager and Windows security prompts
// show what the file is instead of a nameless binary.

const PRODUCT: &str = "HoyluPP";
const PUBLISHER: &str = "Hoylu";
const COPYRIGHT: &str = "GPL-3.0-or-later, github.com/AlihanHoylu/hoylu-stl-viewer";
const COMMENTS: &str = "Reçine baskı için STL görüntüleme, onarım ve tabla dizimi";

// Each build script uses only one of the two.
#[allow(dead_code)]
enum FileKind {
    Program,
    Library,
}

/// `file_name` is the built file, such as hoylu.exe; the description is what
/// Task Manager and the file's properties show.
fn embed_windows_resource(file_name: &str, description: &str, kind: FileKind) {
    println!("cargo:rustc-env=PRODUCT_NAME={PRODUCT}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../scripts/windows_resource.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest_dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = manifest_dir.join("../../assets/hoylu.ico");
    println!("cargo:rerun-if-changed={}", icon.display());

    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let mut numbers: Vec<u16> = version.split(['.', '-']).take(3).map(|p| p.parse().unwrap_or(0)).collect();
    numbers.resize(4, 0);
    let numeric = numbers.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
    let internal = file_name.rsplit_once('.').map_or(file_name, |(stem, _)| stem);

    // Plain numbers instead of winver.h names, so no Windows SDK headers are
    // needed: VOS_NT_WINDOWS32 = 0x40004, VFT_APP = 1, VFT_DLL = 2.
    let (file_type, icon_line) = match kind {
        FileKind::Program => (1, format!("1 ICON \"{}\"\n", icon.display().to_string().replace('\\', "/"))),
        FileKind::Library => (2, String::new()),
    };
    let rc = format!(
        r#"#pragma code_page(65001)
{icon_line}1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEFLAGSMASK 0x3F
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE {file_type}
FILESUBTYPE 0x0
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "041F04B0"
        BEGIN
            VALUE "CompanyName", "{PUBLISHER}"
            VALUE "FileDescription", "{description}"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "{internal}"
            VALUE "LegalCopyright", "{COPYRIGHT}"
            VALUE "OriginalFilename", "{file_name}"
            VALUE "ProductName", "{PRODUCT}"
            VALUE "ProductVersion", "{version}"
            VALUE "Comments", "{COMMENTS}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x41F, 1200
    END
END
"#
    );
    // Not named after the file: for the DLL the resource is linked as
    // windows_resource.lib, which must not clash with the DLL's own import library.
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("windows_resource.rc");
    std::fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_required().unwrap();
}
