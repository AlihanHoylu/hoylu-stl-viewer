//! `hoylu arrange`: plate layout from the command line, written as one STL.

use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use mesh_core::glam::Vec2;
use mesh_core::{Mesh, stl};

#[derive(clap::Args)]
pub struct Args {
    /// STL dosyaları; adet için sonuna `:adet` ekleyin (ör. parca.stl:3).
    /// `--fill` ile sondaki sayı alan payıdır (ör. a.stl:50 b.stl:50).
    #[arg(required = true)]
    files: Vec<String>,
    /// Tabla ölçüsü, X×Y mm (ör. 218x123).
    #[arg(long, default_value = "200x125", value_parser = parse_plate)]
    plate: Vec2,
    /// Parçalar arası en az boşluk (mm).
    #[arg(long, default_value_t = 2.0)]
    gap: f32,
    /// Tabla kenarına en az mesafe (mm).
    #[arg(long, default_value_t = 2.0)]
    margin: f32,
    /// Döndürme adımı: 1 (yok), 4 (90°), 8 (45°) veya 72 (serbest, 5°).
    #[arg(long, default_value_t = 4)]
    rotations: u32,
    /// Tek tablayı alabildiği kadar doldur; dosyaların payları alanı böler.
    #[arg(long)]
    fill: bool,
    /// Tabla STL'sinin (tabla.stl) yazılacağı klasör.
    #[arg(long, short, default_value = ".")]
    out: PathBuf,
}

pub fn run(args: &Args) -> Result<()> {
    let mut names = Vec::new();
    let mut meshes = Vec::new();
    let mut counts = Vec::new();
    for spec in &args.files {
        let (path, count) = split_count(spec);
        let soup = stl::read_file(&path).with_context(|| format!("{} okunamadı", path.display()))?;
        names.push(path.display().to_string());
        meshes.push(Mesh::from_triangles(&soup));
        counts.push(count);
    }
    let parts: Vec<nesting::Part> =
        meshes.iter().zip(&counts).map(|(mesh, &count)| nesting::Part { mesh, count }).collect();
    let settings = nesting::Settings {
        plate: args.plate,
        gap: args.gap,
        margin: args.margin,
        rotations: args.rotations,
        ..Default::default()
    };

    let start = Instant::now();
    let layout = if args.fill {
        let refs: Vec<&Mesh> = meshes.iter().collect();
        let shares: Vec<f32> = counts.iter().map(|&c| c as f32).collect();
        nesting::fill(&refs, &shares, &settings)
    } else {
        nesting::arrange(&parts, &settings)
    };
    let placed = layout.counts(0, names.len());
    let total: usize = placed.iter().sum();
    println!("{total} parça tablaya yerleşti ({} ms)", start.elapsed().as_millis());
    if args.fill {
        for (name, n) in names.iter().zip(&placed) {
            println!("  {name}: {n} adet");
        }
    }
    for &part in &layout.too_large {
        eprintln!("Uyarı: {} tablaya sığmıyor.", names[part]);
    }
    for (part, &left) in layout.unplaced.iter().enumerate() {
        if left > 0 && !layout.too_large.contains(&part) {
            eprintln!(
                "Uyarı: {}: {} adetten {} tanesi tablaya sığdı, {left} adet dışarıda kaldı.",
                names[part], counts[part], placed[part]
            );
        }
    }

    let Some(plate) = layout.plates.first() else {
        eprintln!("Tablaya hiçbir parça yerleşmedi; dosya yazılmadı.");
        return Ok(());
    };
    std::fs::create_dir_all(&args.out)?;
    let refs: Vec<&Mesh> = meshes.iter().collect();
    let path = args.out.join("tabla.stl");
    let file = File::create(&path).with_context(|| format!("{} yazılamadı", path.display()))?;
    stl::write_binary(BufWriter::new(file), nesting::plate_triangles(&refs, plate))?;
    println!("  En yüksek parça {:.1} mm → {}", plate.height, path.display());
    Ok(())
}

/// `parca.stl:3` → (parca.stl, 3). A drive letter (`C:\…`) is not a count.
fn split_count(spec: &str) -> (PathBuf, usize) {
    if let Some((path, n)) = spec.rsplit_once(':')
        && !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
    {
        return (path.into(), n.parse().unwrap_or(1));
    }
    (spec.into(), 1)
}

fn parse_plate(s: &str) -> Result<Vec2, String> {
    let (x, y) = s.split_once(['x', 'X', '×']).ok_or("X×Y biçiminde yazın, ör. 218x123")?;
    let parse = |v: &str| v.trim().replace(',', ".").parse::<f32>().map_err(|e| e.to_string());
    Ok(Vec2::new(parse(x)?, parse(y)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_drive_letters() {
        assert_eq!(split_count("a.stl:3"), ("a.stl".into(), 3));
        assert_eq!(split_count("a.stl"), ("a.stl".into(), 1));
        assert_eq!(split_count(r"C:\parca.stl"), (r"C:\parca.stl".into(), 1));
        assert_eq!(split_count(r"C:\parca.stl:2"), (r"C:\parca.stl".into(), 2));
    }

    #[test]
    fn plate_sizes() {
        assert_eq!(parse_plate("218x123").unwrap(), Vec2::new(218.0, 123.0));
        assert_eq!(parse_plate("218,88×122,88").unwrap(), Vec2::new(218.88, 122.88));
        assert!(parse_plate("218").is_err());
    }
}
