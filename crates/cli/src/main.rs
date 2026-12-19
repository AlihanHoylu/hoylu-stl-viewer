use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use mesh_core::{Mesh, Report, analyze, stl};
use mesh_repair::Outcome;

mod arrange;
mod mcp;
#[cfg(windows)]
mod shell;
mod support;
mod update;
#[cfg(windows)]
mod winpath;

/// `hoylu` alone opens the app; `hoylu model.stl` opens it with files.
#[derive(Parser)]
#[command(name = "hoylu", version, about = concat!(env!("PRODUCT_NAME"), " · Reçine baskı için STL görüntüleme, onarım ve tabla dizimi"))]
#[command(args_conflicts_with_subcommands = true)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Uygulamada açılacak STL dosyaları.
    files: Vec<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Yerel AI istemcileri için stdio MCP sunucusunu çalıştırır.
    Mcp(mcp::Args),
    /// Açık kenarları, delikleri ve diğer mesh hatalarını raporlar.
    Analyze {
        files: Vec<PathBuf>,
        /// Makine tarafından okunacak JSON çıktısı.
        #[arg(long)]
        json: bool,
    },
    /// Modeli onarır (çatlak dikme, yön düzeltme, delik kapatma) ve binary STL olarak kaydeder.
    Repair {
        input: PathBuf,
        output: PathBuf,
        /// Birleştirilecek açık kenar köşeleri arasındaki en büyük mesafe (mm). 0 kapatır.
        #[arg(long, default_value_t = 0.01)]
        tolerance: f32,
        /// Delikleri kapatma.
        #[arg(long)]
        no_fill: bool,
    },
    /// Parçaları tek tablaya dizer ve tablayı STL olarak kaydeder; sığmayan adetler için uyarır.
    Arrange(arrange::Args),
    /// Kuyumculuk destek motoru (geliştirme aşamasında).
    #[command(subcommand)]
    Support(support::Command),
    /// Yeni sürüm varsa indirip kurar.
    Update,
    /// Dosya simgesinde görünecek önizlemeyi PNG olarak kaydeder.
    Thumb {
        input: PathBuf,
        output: PathBuf,
        #[arg(long, default_value_t = 256)]
        size: u32,
    },
    /// (Windows) Kayıtlı simge eklentisini Explorer'ın yaptığı gibi çağırıp PNG kaydeder.
    #[cfg(windows)]
    ShellThumb {
        input: PathBuf,
        output: PathBuf,
        #[arg(long, default_value_t = 256)]
        size: u32,
    },
    /// (Kurulum için) Klasörü kullanıcının PATH'ine ekler.
    #[cfg(windows)]
    #[command(hide = true)]
    PathAdd { dir: PathBuf },
    /// (Kaldırma için) Klasörü kullanıcının PATH'inden çıkarır.
    #[cfg(windows)]
    #[command(hide = true)]
    PathRemove { dir: PathBuf },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let Some(command) = cli.command else { return open_app(&cli.files) };
    match command {
        Command::Mcp(args) => mcp::serve(args)?,
        Command::Analyze { files, json } => {
            for path in &files {
                analyze_file(path, json)?;
            }
        }
        Command::Repair { input, output, tolerance, no_fill } => {
            let options = mesh_repair::Options { stitch_tolerance: tolerance, fill_holes: !no_fill };
            repair_file(&input, &output, &options)?;
        }
        Command::Arrange(args) => arrange::run(&args)?,
        Command::Support(command) => support::run(&command)?,
        Command::Update => update::run()?,
        Command::Thumb { input, output, size } => {
            let start = Instant::now();
            let file = File::open(&input).with_context(|| format!("{} açılamadı", input.display()))?;
            let image = raster::render_stl(file, size)?;
            write_png(&output, &image)?;
            println!("{} → {} ({} ms)", input.display(), output.display(), start.elapsed().as_millis());
        }
        #[cfg(windows)]
        Command::ShellThumb { input, output, size } => {
            let image = shell::thumbnail(&input, size)?;
            write_png(&output, &image)?;
            println!("{} → {} (Explorer eklentisi üzerinden)", input.display(), output.display());
        }
        #[cfg(windows)]
        Command::PathAdd { dir } => winpath::add(&dir)?,
        #[cfg(windows)]
        Command::PathRemove { dir } => winpath::remove(&dir)?,
    }
    Ok(())
}

/// Starts the desktop app installed next to this program.
fn open_app(files: &[PathBuf]) -> Result<()> {
    let name = if cfg!(windows) { "hoylu-app.exe" } else { "hoylu-app" };
    let app = std::env::current_exe()?.with_file_name(name);
    std::process::Command::new(&app).args(files).spawn().with_context(|| format!("{} başlatılamadı", app.display()))?;
    Ok(())
}

fn analyze_file(path: &Path, json: bool) -> Result<()> {
    let start = Instant::now();
    let soup = stl::read_file(path).with_context(|| format!("{} okunamadı", path.display()))?;
    let read_ms = start.elapsed().as_millis();
    let start = Instant::now();
    let mesh = Mesh::from_triangles(&soup);
    let report = analyze(&mesh);
    let analyze_ms = start.elapsed().as_millis();

    if json {
        println!("{}", serde_json::to_string_pretty(&report_json(path, &report))?);
    } else {
        print_report(path, &report);
        println!("  (okuma {read_ms} ms, analiz {analyze_ms} ms)\n");
    }
    Ok(())
}

fn repair_file(input: &Path, output: &Path, options: &mesh_repair::Options) -> Result<()> {
    let soup = stl::read_file(input).with_context(|| format!("{} okunamadı", input.display()))?;
    let mesh = Mesh::from_triangles(&soup);
    let before = analyze(&mesh);
    println!("Önce: {}", if before.is_print_ready() { "baskıya hazır" } else { "onarım gerekli" });

    let start = Instant::now();
    let (fixed, summary) = mesh_repair::autofix(&mesh, options);
    let repair_ms = start.elapsed().as_millis();
    let after = analyze(&fixed);
    print_summary(&summary, &after);

    let file = File::create(output).with_context(|| format!("{} yazılamadı", output.display()))?;
    stl::write_binary(BufWriter::new(file), fixed.iter_triangles())?;
    println!();
    print_report(output, &after);
    println!("  (onarım {repair_ms} ms)");
    Ok(())
}

fn print_summary(s: &mesh_repair::Summary, after: &Report) {
    match s.outcome(after) {
        Outcome::AlreadyReady => println!("Onarım gerekmiyor."),
        Outcome::Repaired => println!("Onarım tamamlandı."),
        Outcome::Partial => println!("Kısmen onarıldı. Sorunlar devam ediyor."),
        Outcome::Unresolved => println!("Otomatik onarım yapılamadı. Sorunlar devam ediyor."),
    }
    if !after.non_manifold_edges.is_empty() {
        println!("  Üç veya daha fazla yüzün paylaştığı kenarları modelleme programında kontrol edin.");
    }
    let line = |label: &str, n: usize| {
        if n > 0 {
            println!("  {label}: {}", group(n));
        }
    };
    line("Silinen bozuk/çift üçgen", s.removed_triangles);
    line("Silinen artık kabuk", s.discarded_shells);
    line("Birleşmeyle azalan kabuk", s.joined_shells);
    line("Ayrı tutulan kabuk grubu", s.union_skipped);
    line("Birleştirilen köşe (çatlak)", s.stitched_vertices);
    line("Yönü düzeltilen üçgen", s.flipped_triangles);
    line("Kapatılan delik", s.holes_filled);
    line("Ayrılan dört yüzlü kenar", s.separated_edges);
    line("Yeniden üçgenlenen ince yüz", s.retriangulated);
    line("Eklenen üçgen", s.added_triangles);
    line("Düzeltilen ters kabuk", s.inverted_shells_fixed);
    line("Kapatılamayan sınır", s.holes_left);
}

fn report_json(path: &Path, r: &Report) -> serde_json::Value {
    let size = r.bounds.size();
    serde_json::json!({
        "file": path.display().to_string(),
        "triangles": r.triangles,
        "vertices": r.vertices,
        "shells": r.shells.len(),
        "size_mm": [size.x, size.y, size.z],
        "open_edges": r.open_edges.len(),
        "holes": r.holes.len(),
        "non_manifold_edges": r.non_manifold_edges.len(),
        "flipped_edges": r.flipped_edges.len(),
        "inverted_shells": r.inverted_shells(),
        "degenerate_triangles": r.degenerate_triangles.len(),
        "duplicate_triangles": r.duplicate_triangles.len(),
        "print_ready": r.is_print_ready(),
    })
}

pub(crate) fn print_report(path: &Path, r: &Report) {
    let size = r.bounds.size();
    println!("{}", path.display());
    println!("  Üçgen: {}   Köşe: {}   Kabuk: {}", group(r.triangles), group(r.vertices), group(r.shells.len()));
    println!("  Ölçü: {:.2} x {:.2} x {:.2} mm", size.x, size.y, size.z);
    println!("  Açık kenar: {}   Delik: {}", group(r.open_edges.len()), group(r.holes.len()));
    for (i, hole) in r.holes.iter().take(5).enumerate() {
        let c = hole.center;
        println!(
            "    Delik {}: {} kenar, çevre {:.2} mm, merkez ({:.1}, {:.1}, {:.1}){}",
            i + 1,
            hole.vertices.len(),
            hole.perimeter,
            c.x,
            c.y,
            c.z,
            if hole.closed { "" } else { ", kapanmayan sınır" }
        );
    }
    if r.holes.len() > 5 {
        println!("    … ve {} delik daha", group(r.holes.len() - 5));
    }
    println!("  Manifold olmayan kenar: {}", group(r.non_manifold_edges.len()));
    println!("  Yönü ters komşu kenar: {}", group(r.flipped_edges.len()));
    println!("  Ters dönmüş kabuk: {}", group(r.inverted_shells()));
    println!(
        "  Sıfır alanlı üçgen: {}   Çift üçgen: {}",
        group(r.degenerate_triangles.len()),
        group(r.duplicate_triangles.len())
    );
    println!("  Durum: {}", if r.is_print_ready() { "baskıya hazır" } else { "onarım gerekli" });
}

/// 1234567 → "1.234.567"
pub(crate) fn group(n: usize) -> String {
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

fn write_png(path: &Path, image: &raster::Image) -> Result<()> {
    let file = File::create(path).with_context(|| format!("{} yazılamadı", path.display()))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&image.rgba)?;
    Ok(())
}
