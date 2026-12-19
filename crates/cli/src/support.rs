//! `hoylu support …`: the jewellery support engine from the command line.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use mesh_core::{Mesh, stl};
use support::{ModelAnalysis, Profile, RegionKind, SurfaceClass};

#[derive(clap::Subcommand)]
pub enum Command {
    /// Modeli baskı yönünde analiz eder: adacıklar, yarımadalar, çıkıntılar, yüzük yüzeyleri.
    Analyze(Args),
    /// Destekleri üretir ve model.stl, supports.stl, supported.stl, report.json olarak kaydeder.
    Generate {
        #[command(flatten)]
        args: Args,
        /// Baskı yönünü otomatik seçer. Girilen X/Y açılarını da aday olarak dener.
        #[arg(long)]
        auto_orient: bool,
        /// Dosyaların yazılacağı klasör.
        #[arg(long, short, default_value = ".")]
        out: PathBuf,
    },
}

#[derive(clap::Args)]
pub struct Args {
    input: PathBuf,
    /// Destek profili (JSON), ör. profiles/yuzuk-baslangic.json.
    #[arg(long)]
    profile: PathBuf,
    /// Baskı yönü: önce X ekseninde döndürme (derece).
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    rotate_x: f32,
    /// Sonra Y ekseninde döndürme (derece).
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    rotate_y: f32,
    /// Tüm analizin yazılacağı JSON dosyası.
    #[arg(long)]
    report: Option<PathBuf>,
}

pub fn run(command: &Command) -> Result<()> {
    match command {
        Command::Analyze(args) => analyze(args),
        Command::Generate { args, out, auto_orient } => generate(args, out, *auto_orient),
    }
}

fn load(args: &Args) -> Result<(Profile, Mesh, u128)> {
    let profile = Profile::load(&args.profile)?;
    let start = Instant::now();
    let soup = stl::read_file(&args.input).with_context(|| format!("{} okunamadı", args.input.display()))?;
    let mut mesh = Mesh::from_triangles(&soup);
    let read_ms = start.elapsed().as_millis();
    if support::retry_without_duplicates(&mesh_core::analyze(&mesh)) {
        support::remove_repeated_faces(&mut mesh);
    }
    Ok((profile, mesh, read_ms))
}

fn generate(args: &Args, out: &std::path::Path, auto_orient: bool) -> Result<()> {
    let (profile, mesh, read_ms) = load(args)?;
    let initial = [args.rotate_x, args.rotate_y];
    let (model, g, rotate, search) = if auto_orient {
        let result = support::orientation::search(&mesh, &profile, initial, |_, _| true)
            .with_context(|| format!("{} için yön seçilemedi", args.input.display()))?;
        let best = &result.report.ranked[0];
        let [x, y] = best.rotate_deg;
        println!(
            "Otomatik yön X {x}° · Y {y}° · {} yön tarandı · {} sonuç karşılaştırıldı · en büyük kesit {} mm²",
            result.report.screened,
            result.report.ranked.len(),
            num(best.peak_area_mm2, 1)
        );
        if !best.validated {
            eprintln!("Uyarı: Hiçbir aday doğrulamadan geçmedi. En iyi sonuç yalnızca önizlemedir.");
        }
        (result.model, result.generated, [x, y], Some(result.report))
    } else {
        let (prepared, _) = support::prepare(&mesh, initial[0], initial[1], profile.supports.elevation);
        let g = support::generate(&prepared, &profile)
            .with_context(|| format!("{} desteklenemedi", args.input.display()))?;
        (prepared, g, initial, None)
    };
    print_summary(args, &profile, &g.placement.analysis, read_ms);
    let v = &g.validation;
    let tilted = g.struts.iter().filter(|s| s.tilt_deg > 0.0).count();
    let bent = g.struts.iter().filter(|s| s.bend.is_some()).count();
    println!(
        "Destek: {} ({} eğik, {} kırık gövdeli), {} aday arasından; yaklaşık {} mm³ destek, model {} mm³; raft {} mm²",
        g.struts.len(),
        tilted,
        bent,
        g.placement.candidates.len(),
        num(v.support_volume_mm3 as f32, 1),
        num(v.model_volume_mm3 as f32, 1),
        num(v.raft_area_mm2, 0)
    );
    if !g.unroutable.is_empty() {
        println!("Gövde yolu bulunamayan {} aday yerine başkaları seçildi.", g.unroutable.len());
    }
    if v.unreached > 0 {
        eprintln!(
            "Uyarı: {} destek ihtiyacı karşılanamadı (yasak yüzey ya da gövdenin inemediği yer). Raporda: unreached.",
            v.unreached
        );
    }
    for f in v.floating.iter().take(5) {
        eprintln!(
            "Uyarı: {} mm yükseklikte ({}, {}) havada başlayan {} mm² bölge",
            num(f.z, 2),
            num(f.centroid[0], 2),
            num(f.centroid[1], 2),
            num(f.area_mm2, 3)
        );
    }
    if v.floating.len() > 5 {
        eprintln!("Uyarı: toplam {} havada başlayan bölge.", v.floating.len());
    }
    println!(
        "Son doğrulama: {}",
        if v.ok { "tamam, havada başlayan bölge yok" } else { "SORUNLU, yukarıdaki uyarılara bakın" }
    );

    std::fs::create_dir_all(out)?;
    let write = |name: &str, mesh: &Mesh| -> Result<std::path::PathBuf> {
        let path = out.join(name);
        let file = std::fs::File::create(&path).with_context(|| format!("{} yazılamadı", path.display()))?;
        stl::write_binary(std::io::BufWriter::new(file), mesh.iter_triangles())?;
        Ok(path)
    };
    write("model.stl", &model)?;
    write("supports.stl", &g.supports)?;
    let combined = write("supported.stl", &g.combined(&model))?;
    let report = args.report.clone().unwrap_or_else(|| out.join("report.json"));
    let json = serde_json::json!({
        "input": args.input.display().to_string(),
        "rotate_deg": rotate,
        "orientation": search,
        "profile": &profile,
        "result": &g,
    });
    std::fs::write(&report, serde_json::to_string_pretty(&json)?)
        .with_context(|| format!("{} yazılamadı", report.display()))?;
    println!("Kaydedildi → {} (ve model.stl, supports.stl) · Rapor → {}", combined.display(), report.display());
    Ok(())
}

fn analyze(args: &Args) -> Result<()> {
    let (profile, mesh, read_ms) = load(args)?;
    let (prepared, _) = support::prepare(&mesh, args.rotate_x, args.rotate_y, profile.supports.elevation);
    let analysis = match support::analyze(&prepared, &profile) {
        Ok(a) => a,
        Err(e) => bail!("{}: {e}", args.input.display()),
    };
    print_summary(args, &profile, &analysis, read_ms);
    if let Some(path) = &args.report {
        let json = serde_json::json!({
            "input": args.input.display().to_string(),
            "rotate_deg": [args.rotate_x, args.rotate_y],
            "profile": &profile,
            "analysis": &analysis,
        });
        std::fs::write(path, serde_json::to_string_pretty(&json)?)
            .with_context(|| format!("{} yazılamadı", path.display()))?;
        println!("Rapor → {}", path.display());
    }
    Ok(())
}

fn print_summary(args: &Args, profile: &Profile, a: &ModelAnalysis, read_ms: u128) {
    if a.unbalanced_edges > 0 {
        eprintln!(
            "Uyarı: {} dengesiz çoklu kenar var. Kesitler eksik çıkabilir, baskıdan önce kontrol edin.",
            a.unbalanced_edges
        );
    }
    let [lo, hi] = a.bounds;
    let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let l = &a.layers;
    println!("{}: {} üçgen, {}", args.input.display(), a.triangles, mm3(size));
    let calibrated =
        if profile.provenance.calibrated { "kalibre edildi" } else { "KALİBRE EDİLMEDİ, yalnızca deneme için" };
    println!("Profil: {} ({calibrated})", profile.name);
    println!(
        "Katman: {} × {} µm, analiz pikseli {} × {} µm ({} × {}), model tabladan {} mm yukarıda",
        l.heights.len(),
        num(l.layer_mm * 1000.0, 0),
        num(l.pitch[0] * 1000.0, 1),
        num(l.pitch[1] * 1000.0, 1),
        l.width,
        l.height,
        num(profile.supports.elevation, 1)
    );
    match &a.features.ring {
        Some(r) => println!(
            "Yüzük: eksen ({}, {}, {}), iç çap {} mm, bant dış çapı {} mm, {}",
            num(r.axis[0], 2),
            num(r.axis[1], 2),
            num(r.axis[2], 2),
            num(2.0 * r.inner_radius, 2),
            num(2.0 * r.band_radius, 2),
            if r.head_sectors.is_empty() {
                "baş yok".to_owned()
            } else {
                format!("baş {} dilimde", r.head_sectors.len())
            }
        ),
        None => println!("Yüzük olarak tanınmadı; genel yüzey kuralları kullanılacak."),
    }
    let kinds = |rs: &[support::Region]| {
        let count = |k| rs.iter().filter(|r| r.kind == k).count();
        format!(
            "{} küçük, {} ince, {} kalın",
            count(RegionKind::Small),
            count(RegionKind::Thin),
            count(RegionKind::Thick)
        )
    };
    let samples = |rs: &[support::Region]| rs.iter().map(|r| r.samples.len()).sum::<usize>();
    let absorbed = l.islands.iter().filter(|i| i.absorbed_at.is_some()).count();
    let needed: Vec<support::Region> = l.unabsorbed().cloned().collect();
    println!(
        "Adacık: {} ({}); {} tanesi birkaç katmanda gövdeye kaynıyor, destek gerektirmiyor; kalanlar {} destek noktası istiyor",
        l.islands.len(),
        kinds(&l.islands),
        absorbed,
        samples(&needed)
    );
    println!(
        "Yarımada (önceki katmandan {} mm'den fazla taşan): {} ({}), {} nokta",
        num(profile.resin.self_support_mm, 1),
        l.peninsulas.len(),
        kinds(&l.peninsulas),
        samples(&l.peninsulas)
    );
    println!("Çıkıntı kenarı örnekleri: {}", l.rim.len());
    println!("Yerel minimum: {}", a.features.local_minima.len());
    println!(
        "Aşağı bakan alan ({}°'den dik): {} mm² · ince duvar (< {} mm): {} mm²",
        num(profile.analysis.critical_angle_deg, 0),
        num(a.features.overhang_area_mm2, 1),
        num(profile.surfaces.thin.below_mm, 2),
        num(a.features.thin_area_mm2, 1)
    );
    if a.features.ring.is_some() {
        let name = |c: SurfaceClass| match c {
            SurfaceClass::RingInner => "iç",
            SurfaceClass::RingOuter => "dış",
            SurfaceClass::RingSide => "yan",
            SurfaceClass::RingHead => "baş",
            SurfaceClass::Generic => "genel",
        };
        let parts: Vec<String> =
            a.features.class_area_mm2.iter().map(|(c, area)| format!("{} {} mm²", name(*c), num(*area, 0))).collect();
        println!("Yüzey: {}", parts.join(", "));
    }
    let t = &a.timings;
    println!(
        "Süre: okuma {read_ms} ms, kontrol {} ms, dizin {} ms, katmanlar {} ms, yüzey {} ms, yerleşim {} ms",
        num(t.check_ms as f32, 0),
        num(t.index_ms as f32, 0),
        num(t.layers_ms as f32, 0),
        num(t.features_ms as f32, 0),
        num(t.placement_ms as f32, 0)
    );
}

/// Turkish decimal comma.
fn num(v: f32, decimals: usize) -> String {
    // Adding zero turns a negative zero (an empty float sum) into zero.
    format!("{:.decimals$}", v + 0.0).replace('.', ",")
}

fn mm3(s: [f32; 3]) -> String {
    format!("{} × {} × {} mm", num(s[0], 2), num(s[1], 2), num(s[2], 2))
}
