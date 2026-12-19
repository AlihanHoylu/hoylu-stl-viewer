//! Local, single-plate preparation. Each call writes a new job directory.
//! No shell commands, network requests, printer control or input overwrites.
use anyhow::{Context, Result, bail, ensure};
use mesh_core::{Mesh, analyze, glam::Vec2, stl};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use support::Profile;

const STARTER: &str = include_str!("../../../../profiles/yuzuk-baslangic.json");

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Settings {
    pub plate_mm: [f32; 3],
    pub gap_mm: f32,
    pub margin_mm: f32,
    pub rotation_steps: u32,
}

fn saved_settings() -> Option<Settings> {
    #[cfg(target_os = "macos")]
    let base = std::env::home_dir()?.join("Library/Application Support/Hoylu");
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var_os("APPDATA")?).join("Hoylu/data");
    #[cfg(not(any(target_os = "macos", windows)))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|d| d.join(".local/share")))?
        .join("hoylu");
    let raw = fs::read_to_string(base.join("app.ron")).ok()?;
    let map: HashMap<String, String> = ron::from_str(&raw).ok()?;
    ron::from_str(map.get("app")?).ok()
}

#[derive(Clone)]
pub struct ContextPaths {
    pub root: PathBuf,
    output: PathBuf,
}

impl ContextPaths {
    pub fn new(root: &Path, out: Option<&Path>) -> Result<Self> {
        let root = root.canonicalize().context("Model klasörü bulunamadı")?;
        ensure!(root.is_dir(), "Model kökü klasör olmalı.");
        let output = out.map(PathBuf::from).unwrap_or_else(|| root.join("HoyluPP-Ciktilar"));
        fs::create_dir_all(&output)?;
        let output = output.canonicalize()?;
        ensure!(output.is_dir() && (out.is_some() || output.starts_with(&root)), "Çıktı klasörü geçersiz.");
        Ok(Self { root, output })
    }

    fn file(&self, input: &Path, extension: &str) -> Result<PathBuf> {
        let path = self.root.join(input).canonicalize().context("Dosya bulunamadı")?;
        ensure!(
            (path.starts_with(&self.root) || path.starts_with(&self.output))
                && path.extension().is_some_and(|s| s.eq_ignore_ascii_case(extension))
                && path.is_file(),
            "Yalnızca izin verilen klasörlerdeki .{extension} dosyaları açılabilir."
        );
        Ok(path)
    }

    fn directory(&self) -> Result<PathBuf> {
        let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros();
        let dir = self.output.join(format!("hoylu-{time}-{}", std::process::id()));
        ensure!(self.output.canonicalize()? == self.output, "Çıktı klasörü değişmiş.");
        fs::create_dir(&dir)?;
        Ok(dir)
    }

    fn find(&self, query: &str) -> Result<Value> {
        let q = query.to_lowercase();
        let mut paths = Vec::new();
        let mut pending = vec![self.root.clone()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(dir)?.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                if name.starts_with('.') || name == "target" || path == self.output {
                    continue;
                }
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    pending.push(path);
                } else if kind.is_file() && name.to_lowercase().ends_with(".stl") && name.to_lowercase().contains(&q) {
                    paths.push(path.strip_prefix(&self.root)?.to_owned());
                }
            }
        }
        paths.sort();
        let total = paths.len();
        paths.truncate(100);
        Ok(json!({"root":self.root,"total":total,"paths":paths}))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    path: PathBuf,
    count: Option<usize>,
    /// Uniform scale is opt-in; X is measured in original model coordinates.
    width_mm: Option<f32>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    query: String,
    path: Option<PathBuf>,
    models: Vec<Part>,
    profile: Option<PathBuf>,
    pub plate_mm: Option<Vec<f32>>,
    gap_mm: Option<f32>,
    margin_mm: Option<f32>,
    fill: bool,
    pub ask_dimensions: Option<bool>,
}

fn load(path: &Path) -> Result<Mesh> {
    ensure!(fs::metadata(path)?.len() <= 512 * 1024 * 1024, "STL dosyası 512 MB sınırını aşıyor.");
    let triangles = stl::read_file(path)?;
    ensure!(
        !triangles.is_empty() && triangles.iter().flatten().all(|v| v.is_finite()),
        "STL boş ya da geçersiz koordinat içeriyor."
    );
    Ok(Mesh::from_triangles(&triangles))
}

fn save_mesh(path: &Path, triangles: impl ExactSizeIterator<Item = mesh_core::Triangle>) -> Result<()> {
    let temp = path.with_extension("stl.part");
    let mut stream = BufWriter::new(File::create_new(&temp)?);
    stl::write_binary(&mut stream, triangles)?;
    stream.flush()?;
    drop(stream);
    fs::rename(temp, path)?;
    Ok(())
}

fn save_report(dir: &Path, mut report: Value) -> Result<Value> {
    let path = dir.join("report.json");
    report["report"] = json!(path);
    let temp = path.with_extension("json.part");
    let mut stream = BufWriter::new(File::create_new(&temp)?);
    serde_json::to_writer_pretty(&mut stream, &report)?;
    stream.flush()?;
    drop(stream);
    fs::rename(temp, path)?;
    Ok(report)
}

fn fix(mesh: &Mesh) -> (Mesh, Value) {
    let before = analyze(mesh);
    let (out, s) = mesh_repair::autofix(mesh, &Default::default());
    let after = analyze(&out);
    let summary = json!({"shells_before":before.shells.len(),"shells_after":after.shells.len(),
        "holes_filled":s.holes_filled,"holes_left":after.holes.len(),"discarded_shells":s.discarded_shells,
        "removed_triangles":s.removed_triangles,"open_edges":after.open_edges.len(),"non_manifold_edges":after.non_manifold_edges.len(),
        "print_ready":after.is_print_ready()});
    (out, summary)
}

pub struct Job {
    pub settings: Settings,
    pub source: &'static str,
    profile: Profile,
    request: Request,
}

impl Job {
    pub fn new(paths: &ContextPaths, request: Request) -> Result<Self> {
        let profile = match &request.profile {
            Some(path) => {
                let file = paths.file(path, "json")?;
                ensure!(fs::metadata(&file)?.len() <= 1_048_576, "Profil dosyası çok büyük.");
                Profile::load(&file)?
            }
            None => Profile::from_json(STARTER)?,
        };
        let (mut settings, mut source) = match saved_settings() {
            Some(settings) => (settings, "desktop"),
            None => (
                Settings { plate_mm: profile.printer.plate_mm, gap_mm: 2., margin_mm: 2., rotation_steps: 4 },
                "profile",
            ),
        };
        if let Some(plate) = &request.plate_mm {
            ensure!((2..=3).contains(&plate.len()), "Tabla için X, Y ve isteğe bağlı Z girin.");
            settings.plate_mm[..plate.len()].copy_from_slice(plate);
            source = "request";
        }
        if let Some(gap) = request.gap_mm {
            settings.gap_mm = gap;
        }
        if let Some(margin) = request.margin_mm {
            settings.margin_mm = margin;
        }
        Ok(Self { settings, source, profile, request })
    }

    pub fn ask(&self) -> bool {
        self.request.plate_mm.is_none() && self.request.ask_dimensions.unwrap_or(true)
    }

    pub fn run(
        mut self,
        name: &str,
        paths: &ContextPaths,
        mut progress: impl FnMut(f64, &str) -> bool,
    ) -> Result<Value> {
        let req = &self.request;
        match name {
            "hoylu_settings" => {
                return Ok(json!({"root":paths.root,"output":paths.output,"settings":self.settings,
                "source":self.source,"profile":self.profile.name,"calibrated":self.profile.provenance.calibrated,
                "pixel_um":self.profile.printer.pixel_um,"layer_um":self.profile.printer.layer_um}));
            }
            "hoylu_find_models" => return paths.find(&req.query),
            "hoylu_inspect" | "hoylu_autofix" => {
                let path = paths.file(req.path.as_deref().context("STL yolu gerekli")?, "stl")?;
                let mesh = load(&path)?;
                if name == "hoylu_inspect" {
                    return Ok(crate::report_json(&path, &analyze(&mesh)));
                }
                let (fixed, summary) = fix(&mesh);
                let dir = paths.directory()?;
                let file = dir.join("onarilmis.stl");
                save_mesh(&file, fixed.iter_triangles())?;
                return save_report(&dir, json!({"input":path,"file":file,"repair":summary}));
            }
            "hoylu_prepare_plate" | "hoylu_arrange" => {}
            _ => bail!("Bilinmeyen araç."),
        }
        let auto = name == "hoylu_prepare_plate";
        let s = &self.settings;
        let [x, y, z] = s.plate_mm;
        ensure!(
            s.plate_mm.iter().all(|d| d.is_finite() && *d > 0. && *d <= 2000.)
                && s.gap_mm >= 0.
                && s.gap_mm <= x.min(y)
                && s.margin_mm >= 0.
                && 2. * s.margin_mm < x.min(y)
                && matches!(s.rotation_steps, 1 | 4 | 8 | 72),
            "Tabla ölçüleri veya boşluklar geçersiz."
        );
        let settings = nesting::Settings {
            plate: Vec2::new(x, y),
            max_height: z,
            gap: s.gap_mm,
            margin: s.margin_mm,
            rotations: s.rotation_steps,
            ..Default::default()
        };
        let profile = &mut self.profile;
        profile.printer.plate_mm = [x - 2. * s.margin_mm, y - 2. * s.margin_mm, z];
        ensure!(
            profile.printer.pixel_um.iter().all(|&p| p >= 1.)
                && profile.printer.layer_um >= 1.
                && profile.supports.segments <= 256,
            "Profil çözünürlüğü geçersiz."
        );
        let n = req.models.len();
        ensure!((1..=32).contains(&n), "1 ile 32 arasında model gerekli.");
        let mut files = Vec::new();
        let mut counts = Vec::new();
        for part in &req.models {
            let count = part.count.unwrap_or(1);
            ensure!(
                (1..=1000).contains(&count) && (!req.fill || part.count.is_none()),
                "Adet 1–1000 arasında olmalı. Doldurma modunda adet vermeyin."
            );
            ensure!(auto || part.width_mm.is_none(), "Desteklenmiş model ölçeklenemez.");
            counts.push(count);
            files.push(paths.file(&part.path, "stl")?);
        }
        let dir = paths.directory()?;
        let mut meshes = Vec::new();
        let mut reports = Vec::new();
        let mut warnings = Vec::new();
        let mut passed = true;
        if !profile.provenance.calibrated {
            warnings.push("Profil kalibre edilmedi. Fiziksel baskı doğrulanmadı.".to_owned());
        }
        for (i, (part, path)) in req.models.iter().zip(&files).enumerate() {
            ensure!(progress(85. * i as f64 / n as f64, "STL okunuyor"), "İşlem iptal edildi.");
            let mut mesh = load(path)?;
            let original = mesh.bounds().size();
            if let Some(width) = part.width_mm {
                ensure!(width.is_finite() && width > 0. && original.x > 0., "Hedef genişlik geçersiz.");
                let center = mesh.bounds().center();
                for p in &mut mesh.positions {
                    *p = center + (*p - center) * (width / original.x);
                }
            }
            // Bound per-layer working memory even for a malformed scale or custom profile.
            let d = mesh.bounds().size().length();
            let [px, py] = profile.analysis_pitch();
            ensure!(
                d.is_finite() && d > 0. && d * d / (px * py) <= 20_000_000. && d / profile.layer_mm() <= 20_000.,
                "Model boyutu veya çözünürlük katman kontrolü için uygun değil. Birimi ve profili kontrol edin."
            );
            let mut report =
                json!({"input":path,"original_mm":original.to_array(),"size_mm":mesh.bounds().size().to_array()});
            if auto {
                ensure!(progress(85. * i as f64 / n as f64, "AutoFix"), "İşlem iptal edildi.");
                let (fixed, summary) = fix(&mesh);
                drop(mesh);
                let repaired = dir.join(format!("{:02}-onarilmis.stl", i + 1));
                save_mesh(&repaired, fixed.iter_triangles())?;
                report["repair"] = summary;
                report["repaired"] = json!(repaired);
                let result = support::orientation::search(&fixed, profile, [0., 0.], |done, total| {
                    progress(85. * (i as f64 + done as f64 / total as f64) / n as f64, "Yön ve destek kontrolü")
                })
                .with_context(|| {
                    format!(
                        "{} için otomatik destek üretilemedi. Onarım çıktısı {}",
                        path.display(),
                        repaired.display()
                    )
                })?;
                let winner = &result.report.ranked[0];
                if !winner.validated {
                    passed = false;
                    warnings.push(format!(
                        "Model {} için hiçbir yön doğrulanmadı. {} bölge havada, {} nokta eksik.",
                        i + 1,
                        winner.floating,
                        winner.unreached
                    ));
                }
                report["orientation"] = json!({"screened":result.report.screened,"compared":result.report.ranked.len(),
                    "selected":winner,"top":result.report.ranked.iter().take(3).collect::<Vec<_>>()});
                mesh = result.generated.combined(&result.model);
                let supported = dir.join(format!("{:02}-destekli.stl", i + 1));
                save_mesh(&supported, mesh.iter_triangles())?;
                report["supported"] = json!(supported);
            }
            reports.push(report);
            meshes.push(mesh);
        }
        ensure!(progress(86., "Tabla diziliyor"), "İşlem iptal edildi.");
        let refs: Vec<_> = meshes.iter().collect();
        let mut layout = if req.fill {
            nesting::fill(&refs, &vec![1.; n], &settings)
        } else {
            let parts: Vec<_> = refs.iter().zip(&counts).map(|(mesh, &count)| nesting::Part { mesh, count }).collect();
            nesting::arrange(&parts, &settings)
        };
        let placed = layout.counts(0, n);
        ensure!(placed.iter().sum::<usize>() > 0, "Tablaya hiçbir parça sığmadı. Ara dosyalar {}", dir.display());
        let plate = &mut layout.plates[0];
        if let [only] = plate.placements.as_mut_slice() {
            // A single print belongs at the centre, away from the plate edges.
            let rotation = mesh_core::glam::Mat4::from_rotation_z(only.angle);
            let mut lo = Vec2::splat(f32::INFINITY);
            let mut hi = Vec2::splat(f32::NEG_INFINITY);
            for &point in &refs[only.part].positions {
                let xy = rotation.transform_point3(point).truncate();
                lo = lo.min(xy);
                hi = hi.max(xy);
            }
            only.offset = (-(lo + hi) * 0.5).extend(only.offset.z);
        }
        if !layout.too_large.is_empty() || layout.unplaced.iter().any(|&k| k > 0) || placed.contains(&0) {
            passed = false;
            warnings.push("Tüm modeller veya adetler tek tablaya sığmadı. Yerleşen adetleri kontrol edin.".into());
        }
        for (i, r) in reports.iter_mut().enumerate() {
            r["placed"] = json!(placed[i]);
            if !req.fill {
                r["requested"] = json!(counts[i]);
            }
        }
        let triangles = nesting::plate_triangles(&refs, plate);
        ensure!(triangles.len() <= 60_000_000, "Tabla 60 milyon üçgeni aşıyor. Daha az adet seçin.");
        // Re-index the exact exported coordinates per copy. Moving or rotating a part
        // can change which printer pixels overlap the preceding layer.
        let mut floating = 0;
        let mut bad_geometry = 0;
        let mut contacts = 0;
        for (i, placement) in plate.placements.iter().enumerate() {
            ensure!(
                progress(87. + 10. * i as f64 / plate.placements.len() as f64, "Son konumda katman kontrolü"),
                "İşlem iptal edildi."
            );
            let transform = placement.transform();
            let mesh = Mesh::from_triangles(
                &refs[placement.part]
                    .iter_triangles()
                    .map(|t| t.map(|v| transform.transform_point3(v)))
                    .collect::<Vec<_>>(),
            );
            let check = analyze(&mesh);
            contacts += check.non_manifold_edges.len();
            if support::check_model(&check, profile).is_err() || check.unbalanced_edges > 0 {
                bad_geometry += 1;
            } else {
                floating += support::floating_regions(&mesh, profile);
            }
        }
        if bad_geometry > 0 || floating > 0 {
            passed = false;
            warnings.push(format!(
                "Son yerleşimde {bad_geometry} parçada geometri hatası, {floating} havada kalan bölge var."
            ));
        }
        if contacts > 0 {
            warnings.push(format!(
                "Son yerleşimde {contacts} kenarı ikiden fazla yüz paylaşıyor. Dilimleme önizlemesini kontrol edin."
            ));
        }
        ensure!(progress(98., "Tabla dışa aktarılıyor"), "İşlem iptal edildi.");
        let file = dir.join(if passed { "tabla.stl" } else { "tabla-onizleme.stl" });
        save_mesh(&file, triangles)?;
        let preview = dir.join("tabla.png");
        crate::write_png(&preview, &raster::render_stl(File::open(&file)?, 768)?)?;
        let result = json!({"status":if passed {"arranged"} else {"preview_only"},"plate_stl":file,"preview_png":preview,
            "checks_passed":passed,"final_check":{"floating":floating,"geometry_errors":bad_geometry,"non_manifold_edges":contacts},"requires_slicing":true,"settings":s,"plate_source":self.source,
            "profile":profile.name,"calibrated":profile.provenance.calibrated,"layer_um":profile.printer.layer_um,
            "height_mm":plate.height,"total_placed":plate.placements.len(),"fill":req.fill,"models":reports,"warnings":warnings});
        let result = save_report(&dir, result)?;
        progress(100., "Tamamlandı");
        Ok(result)
    }
}
