//! `hoylu update`: installs the newest GitHub release over this one.
//!
//! Uses the `curl` that ships with Windows 10 and 11, so the program needs no
//! HTTP or TLS code of its own.

use std::process::{Command, Output};
use std::time::Duration;

use anyhow::{Context, Result};

const REPO: &str = "AlihanHoylu/hoylu-stl-viewer";

pub fn run() -> Result<()> {
    let current = env!("CARGO_PKG_VERSION");
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = curl(&["-fsSL", "-H", "Accept: application/vnd.github+json", &url])?;
    let release: serde_json::Value = serde_json::from_slice(&body).context("Sürüm bilgisi okunamadı")?;
    let tag = release["tag_name"].as_str().context("Sürüm bilgisi okunamadı")?;
    let latest = tag.trim_start_matches('v');
    if version(latest) <= version(current) {
        println!("{} güncel (v{current}).", env!("PRODUCT_NAME"));
        return Ok(());
    }
    println!("Yeni sürüm {tag} (kurulu: v{current}).");
    install(tag)
}

#[cfg(windows)]
fn install(tag: &str) -> Result<()> {
    let setup = std::env::temp_dir().join("hoylu-setup.exe");
    let url = format!("https://github.com/{REPO}/releases/download/{tag}/hoylu-setup.exe");
    println!("İndiriliyor…");
    let mut download = Command::new("curl");
    download.args(["-fL", "--progress-bar", "-o"]).arg(&setup).arg(&url);
    retried(|| download.status().map(|status| Output { status, stdout: Vec::new(), stderr: Vec::new() }))
        .context("İndirme başarısız")?;
    println!("Kuruluyor…");
    // The installer renames running program files aside, so this process can stay open.
    let status = Command::new(&setup).arg("/S").status().context("Kurulum başlatılamadı")?;
    anyhow::ensure!(status.success(), "Kurulum başarısız (kod {:?})", status.code());
    let _ = std::fs::remove_file(&setup);
    println!("Güncellendi: {tag}");
    Ok(())
}

#[cfg(not(windows))]
fn install(_tag: &str) -> Result<()> {
    anyhow::bail!("Kurulum yalnızca Windows'ta yapılır; geliştirme makinesinde `git pull` kullanın.")
}

fn curl(args: &[&str]) -> Result<Vec<u8>> {
    let mut command = Command::new("curl");
    command.args(args);
    Ok(retried(|| command.output()).context("GitHub'a ulaşılamadı")?.stdout)
}

/// Runs a curl command up to three times; connections to GitHub sometimes drop mid-handshake.
fn retried(mut run: impl FnMut() -> std::io::Result<Output>) -> Result<Output> {
    let mut error = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        let out = run().context("curl çalıştırılamadı")?;
        if out.status.success() {
            return Ok(out);
        }
        error = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    }
    anyhow::bail!("{error}")
}

/// "1.2.3" → (1, 2, 3); missing or non-numeric parts count as 0.
fn version(v: &str) -> (u64, u64, u64) {
    let mut parts = v.split('.').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn versions_compare_numerically() {
        assert!(version("0.10.0") > version("0.9.3"));
        assert!(version("1.0") > version("0.99.99"));
        assert_eq!(version("0.2.0"), (0, 2, 0));
    }
}
