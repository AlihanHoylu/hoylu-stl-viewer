//! Local MCP registration. Only touch the requested client's Hoylu entry.
use std::{
    env, fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use toml_edit::{DocumentMut, Item, Table, value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Client {
    Claude,
    Codex,
}

const CLAUDE_FILE: &str = "claude_desktop_config.json";
const CONFLICT: &str = "“hoylu” adı başka bir sunucuya ait. Kayıt değiştirilmedi.";

#[cfg(any(windows, test))]
fn claude_windows(roaming: &Path, local: &Path) -> PathBuf {
    // Newer MSIX builds use Claude-Data, older ones use package virtualization.
    let mut folders = Vec::new();
    for family in ["Claude_pzs8sxrjxfjjc", "AnthropicPBC.Claude_fnn82j28hfe8t"] {
        folders.push(local.join("Claude-Data").join(family.to_ascii_lowercase()));
        folders.push(local.join("Packages").join(family).join("LocalCache/Roaming/Claude"));
    }
    let classic = roaming.join("Claude");
    folders
        .iter()
        .find(|p| p.join(CLAUDE_FILE).is_file())
        .or_else(|| folders.iter().find(|p| p.is_dir()))
        .unwrap_or(&classic)
        .join(CLAUDE_FILE)
}

impl Client {
    pub(super) fn path(self) -> Result<PathBuf> {
        match self {
            Self::Codex => {
                let home = env::var_os("CODEX_HOME")
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .or_else(|| dirs::home_dir().map(|p| p.join(".codex")))
                    .context("Codex klasörü bulunamadı.")?;
                ensure!(home.is_absolute(), "CODEX_HOME tam bir klasör yolu olmalı.");
                Ok(home.join("config.toml"))
            }
            Self::Claude => {
                #[cfg(windows)]
                let path = claude_windows(
                    &dirs::data_dir().context("AppData bulunamadı.")?,
                    &dirs::data_local_dir().context("LocalAppData bulunamadı.")?,
                );
                #[cfg(not(windows))]
                let path = dirs::config_dir().context("Ayar klasörü bulunamadı.")?.join("Claude").join(CLAUDE_FILE);
                Ok(path)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Binding {
    pub command: PathBuf,
    pub root: PathBuf,
    pub enabled: bool,
}

impl Binding {
    pub(super) fn local(root: PathBuf) -> Result<Self> {
        let exe = env::current_exe()?;
        #[cfg(unix)]
        let exe = exe.canonicalize()?;
        let command = exe.with_file_name(format!("hoylu{}", env::consts::EXE_SUFFIX));
        Ok(Self { command, root, enabled: true })
    }

    fn parse(command: Option<&str>, args: Vec<Option<&str>>, enabled: bool) -> Result<Self> {
        let command = PathBuf::from(command.context(CONFLICT)?);
        ensure!(
            command
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("hoylu") || n.eq_ignore_ascii_case("hoylu.exe")),
            CONFLICT
        );
        let [Some("mcp"), Some("--root"), Some(root)] = args.as_slice() else {
            bail!("Özel Hoylu MCP parametreleri korunuyor. İstemci ayarlarını kontrol edin.")
        };
        Ok(Self { command, root: PathBuf::from(root), enabled })
    }

    fn args(&self) -> Result<[&str; 3]> {
        Ok(["mcp", "--root", self.root.to_str().context("Model klasörünün adı okunamadı.")?])
    }

    /// Probe our own bundled executable, never a command read from another app.
    pub(super) fn probe(&self) -> Result<()> {
        ensure!(self.command.is_file(), "Hoylu komut dosyası eksik. HoyluPP’yi yeniden kurun.");
        ensure!(self.root.is_absolute(), "Geçerli bir model klasörü seçin.");
        fs::create_dir_all(&self.root).context("Model klasörü oluşturulamadı.")?;
        let mut cmd = Command::new(&self.command);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = cmd
            .args(self.args()?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Hoylu MCP başlatılamadı.")?;
        let mut pipe = child.stdin.take().context("MCP giriş kanalı açılamadı.")?;
        let messages = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25",
                "capabilities":{},"clientInfo":{"name":"HoyluPP","version":env!("CARGO_PKG_VERSION")}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        ];
        let sent = messages.iter().try_for_each(|m| writeln!(pipe, "{m}"));
        drop(pipe);
        let output = child.wait_with_output()?;
        let ok =
            output.stdout.split(|&b| b == b'\n').filter_map(|line| serde_json::from_slice::<Value>(line).ok()).any(
                |response| {
                    response["id"] == 2
                        && response["result"]["tools"]
                            .as_array()
                            .is_some_and(|tools| tools.iter().any(|t| t["name"] == "hoylu_prepare_plate"))
                },
            );
        ensure!(
            sent.is_ok() && output.status.success() && ok,
            "Hoylu MCP yanıt vermedi. Sürümü ve klasör yazma iznini kontrol edin."
        );
        Ok(())
    }
}

enum Config {
    Claude(Value),
    Codex(DocumentMut),
}

impl Config {
    fn parse(client: Client, raw: &str) -> Result<Self> {
        let text = raw.trim_start_matches('\u{feff}');
        match client {
            Client::Claude => {
                let doc = if text.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str(text).ok().context("Claude ayarları geçerli JSON değil.")?
                };
                ensure!(
                    doc.is_object() && doc.get("mcpServers").is_none_or(Value::is_object),
                    "Claude MCP ayarları geçersiz."
                );
                Ok(Self::Claude(doc))
            }
            Client::Codex => {
                let doc = text.parse::<DocumentMut>().ok().context("Codex ayarları geçerli TOML değil.")?;
                ensure!(doc.get("mcp_servers").is_none_or(Item::is_table_like), "Codex MCP ayarları geçersiz.");
                Ok(Self::Codex(doc))
            }
        }
    }

    fn current(&self) -> Result<Option<Binding>> {
        match self {
            Self::Claude(doc) => {
                let Some(entry) = doc["mcpServers"].get("hoylu") else { return Ok(None) };
                let args = entry["args"].as_array().context(CONFLICT)?;
                Binding::parse(
                    entry["command"].as_str(),
                    args.iter().map(Value::as_str).collect(),
                    entry["disabled"] != true,
                )
                .map(Some)
            }
            Self::Codex(doc) => {
                let Some(entry) = doc.get("mcp_servers").and_then(|v| v.get("hoylu")) else { return Ok(None) };
                let args = entry.get("args").and_then(Item::as_array).context(CONFLICT)?;
                Binding::parse(
                    entry.get("command").and_then(Item::as_str),
                    args.iter().map(|s| s.as_str()).collect(),
                    entry.get("enabled").and_then(Item::as_bool).unwrap_or(true),
                )
                .map(Some)
            }
        }
    }

    fn change(mut self, next: Option<&Binding>) -> Result<String> {
        match &mut self {
            Self::Claude(doc) => {
                let servers =
                    doc.as_object_mut().unwrap().entry("mcpServers").or_insert(json!({})).as_object_mut().unwrap();
                if let Some(b) = next {
                    let entry = servers.entry("hoylu").or_insert(json!({}));
                    entry["command"] = json!(b.command.to_str().context("Hoylu yolu okunamadı.")?);
                    entry["args"] = json!(b.args()?);
                    if entry.get("disabled").is_some() {
                        entry["disabled"] = json!(false);
                    }
                } else {
                    servers.remove("hoylu");
                }
                Ok(serde_json::to_string_pretty(doc)? + "\n")
            }
            Self::Codex(doc) => {
                if !doc.contains_key("mcp_servers") {
                    let mut servers = Table::new();
                    servers.set_implicit(true);
                    doc["mcp_servers"] = Item::Table(servers);
                }
                let servers = doc["mcp_servers"].as_table_like_mut().context("Codex MCP ayarları geçersiz.")?;
                if let Some(b) = next {
                    let entry = servers
                        .entry("hoylu")
                        .or_insert(Item::Table(Table::new()))
                        .as_table_like_mut()
                        .context(CONFLICT)?;
                    entry.insert("command", value(b.command.to_str().context("Hoylu yolu okunamadı.")?));
                    entry.insert("args", value(b.args()?.into_iter().collect::<toml_edit::Array>()));
                    if entry.contains_key("enabled") {
                        entry.insert("enabled", value(true));
                    }
                } else {
                    servers.remove("hoylu");
                }
                Ok(doc.to_string())
            }
        }
    }
}

fn read(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(_) => bail!("İstemcinin ayar dosyası okunamadı."),
    }
}

pub(super) fn status(client: Client, path: &Path) -> Result<Option<Binding>> {
    Config::parse(client, &read(path)?)?.current()
}

pub(super) fn update(client: Client, path: &Path, expected: Option<&Binding>, next: Option<&Binding>) -> Result<()> {
    let parent = path.parent().context("Ayar klasörü bulunamadı.")?;
    let original = read(path)?;
    let config = Config::parse(client, &original)?;
    ensure!(config.current()?.as_ref() == expected, "Kayıt değişmiş. Ayarları yeniden açın.");
    if expected == next {
        return Ok(());
    }
    let text = config.change(next)?;
    ensure!(Config::parse(client, &text)?.current()?.as_ref() == next, "Bağlantı kaydı doğrulanamadı.");
    fs::create_dir_all(parent).context("Ayar klasörü oluşturulamadı.")?;
    let mut file = tempfile::NamedTempFile::new_in(parent).context("Ayar klasörüne yazılamadı.")?;
    if let Ok(meta) = fs::symlink_metadata(path) {
        ensure!(meta.is_file() && !meta.permissions().readonly(), "Ayar dosyası salt okunur veya bir bağlantı.");
        file.as_file().set_permissions(meta.permissions())?;
    }
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    ensure!(read(path)? == original, "Ayar dosyası değişti. Tekrar deneyin.");
    file.persist(path).context("Ayar kaydedilemedi. İstemciyi kapatıp tekrar deneyin.")?;
    ensure!(status(client, path)?.as_ref() == next, "İstemci kaydı doğrulanamadı.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(dir: &Path) -> Binding {
        Binding { command: dir.join("Hoylu PP/hoylu.exe"), root: dir.join("Küpe modelleri"), enabled: true }
    }

    #[test]
    fn register_update_disconnect_preserves_other_servers_and_settings() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let binding = sample(temp.path());
        let next = Binding { root: temp.path().join("Yeni işler"), ..binding.clone() };
        for (client, initial) in [
            (Client::Claude, r#"{"preferences":{"language":"tr"},"mcpServers":{"other":{"command":"test"}}}"#),
            (Client::Codex, "# keep me\nmodel = 'test'\n[mcp_servers.other]\ncommand = 'test'\n"),
        ] {
            let file = temp.path().join(format!("{client:?}"));
            fs::write(&file, initial)?;
            update(client, &file, None, Some(&binding))?;
            assert_eq!(status(client, &file)?, Some(binding.clone()));
            update(client, &file, Some(&binding), Some(&next))?;
            assert_eq!(status(client, &file)?, Some(next.clone()));
            assert!(update(client, &file, Some(&binding), None).is_err());
            update(client, &file, Some(&next), None)?;
            assert_eq!(status(client, &file)?, None);
            let after = read(&file)?;
            match client {
                Client::Claude => {
                    assert_eq!(serde_json::from_str::<Value>(initial)?, serde_json::from_str::<Value>(&after)?)
                }
                Client::Codex => assert_eq!(initial, after),
            }
        }
        Ok(())
    }

    #[test]
    fn new_config_and_invalid_or_unrelated_entries() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("config");
        for (client, bad) in [
            (Client::Claude, "{bad json"),
            (Client::Claude, r#"{"mcpServers":{"hoylu":{"command":"other","args":[]}}}"#),
            (Client::Codex, "[bad"),
            (Client::Codex, "[mcp_servers.hoylu]\nurl='https://example.com'"),
        ] {
            fs::write(&file, bad)?;
            assert!(update(client, &file, None, Some(&sample(temp.path()))).is_err());
            assert_eq!(read(&file)?, bad);
        }
        for client in [Client::Claude, Client::Codex] {
            let file = temp.path().join(format!("{client:?}/config"));
            let b = sample(temp.path());
            update(client, &file, None, Some(&b))?;
            assert_eq!(status(client, &file)?, Some(b));
        }
        Ok(())
    }

    #[test]
    fn claude_windows_install_locations() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let local = dir.path().join("Local");
        let roaming = dir.path().join("Roaming");
        let classic = roaming.join("Claude");
        let package = local.join("Packages/Claude_pzs8sxrjxfjjc/LocalCache/Roaming/Claude");
        let data = local.join("Claude-Data/claude_pzs8sxrjxfjjc");
        for path in [classic, package, data] {
            fs::create_dir_all(&path)?;
            fs::write(path.join(CLAUDE_FILE), "{}")?;
            assert_eq!(claude_windows(&roaming, &local), path.join(CLAUDE_FILE));
        }
        Ok(())
    }
}
