//! Connection settings are read when this page opens, never on app startup.
mod config;

use crate::theme::{self, Button, Icon};
use anyhow::Result;
use config::{Binding, Client};
use eframe::egui::{self, Align, Layout, RichText, Ui};
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

struct Row {
    client: Client,
    current: Result<Option<Binding>>,
}
impl Row {
    fn load(client: Client) -> Self {
        Self { client, current: client.path().and_then(|path| config::status(client, &path)) }
    }
}

pub(super) struct Panel {
    rows: [Row; 2],
    root: PathBuf,
    pending: Option<(Client, Receiver<Result<()>>)>,
    notice: Option<Result<&'static str>>,
}

impl Panel {
    pub(super) fn new(saved: Option<&PathBuf>) -> Self {
        let rows = [Row::load(Client::Claude), Row::load(Client::Codex)];
        let root = saved
            .cloned()
            .or_else(|| {
                rows.iter().find_map(|row| {
                    let binding = row.current.as_ref().ok()?.as_ref()?;
                    (binding.root.is_absolute() && binding.root.is_dir()).then(|| binding.root.clone())
                })
            })
            .unwrap_or_else(|| dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default().join("HoyluPP"));
        Self { rows, root, pending: None, notice: None }
    }

    fn start(&mut self, ctx: &egui::Context, client: Client, current: Option<Binding>, disconnect: bool) {
        let root = self.root.clone();
        let (tx, rx) = channel();
        self.pending = Some((client, rx));
        self.notice = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = (|| {
                let path = client.path()?;
                let next = if disconnect {
                    None
                } else {
                    let binding = Binding::local(root)?;
                    binding.probe()?;
                    Some(binding)
                };
                config::update(client, &path, current.as_ref(), next.as_ref())
            })();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        let Some((client, rx)) = &self.pending else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Bağlantı işlemi yarıda kaldı.")),
        };
        self.notice = Some(result.map(|_| match client {
            Client::Claude => "Değişikliğin uygulanması için Claude’u tamamen kapatıp yeniden aç.",
            Client::Codex => "Değişikliğin uygulanması için Codex’te yeni bir oturum aç.",
        }));
        self.rows = [Row::load(Client::Claude), Row::load(Client::Codex)];
        self.pending = None;
    }

    pub(super) fn show(&mut self, ui: &mut Ui, saved: &mut Option<PathBuf>) {
        self.poll();
        let colors = theme::colors(ui);
        let busy = self.pending.is_some();
        theme::section(ui, "Yapay zekâ bağlantıları · MCP");
        ui.label("Seçtiğin klasördeki STL’leri sohbetten onar, destekle ve tablaya diz.");
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, Button::new("Klasör seç").icon(Icon::Open).small()).clicked()
                && let Some(root) =
                    rfd::FileDialog::new().set_title("HoyluPP model klasörü").set_directory(&self.root).pick_folder()
            {
                *saved = Some(root.clone());
                self.root = root;
                self.notice = None;
            }
            let text = self.root.display().to_string();
            ui.add(egui::Label::new(RichText::new(&text).small().color(colors.text_dim)).truncate())
                .on_hover_text(text);
        });
        let target = Binding::local(self.root.clone()).ok();
        let mut request = None;
        for row in &self.rows {
            let client = row.client;
            let (name, connect) = match client {
                Client::Claude => ("Claude Desktop", "Claude’a bağlan"),
                Client::Codex => ("Codex", "Codex’e bağlan"),
            };
            let current = row.current.as_ref().ok().and_then(|x| x.as_ref());
            let same = current.is_some() && current == target.as_ref();
            let pending = self.pending.as_ref().is_some_and(|(c, _)| *c == client);
            let (status, color) = if pending {
                ("İşlem sürüyor…", colors.accent_text)
            } else if row.current.is_err() {
                ("Ayarlar okunamadı", colors.danger)
            } else if same {
                ("MCP kaydı etkin", colors.success)
            } else if current.is_some_and(|b| !b.enabled) {
                ("Devre dışı", colors.text_dim)
            } else if current.is_some() {
                ("Farklı bağlantı kayıtlı", colors.warning)
            } else {
                ("Bağlı değil", colors.text_dim)
            };
            theme::card(ui).inner_margin(10).show(ui, |ui| {
                ui.set_width(388.);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.;
                        ui.label(RichText::new(name).font(theme::bold(15.)));
                        let label = ui.label(RichText::new(status).small().color(color));
                        if let Err(e) = &row.current {
                            label.on_hover_text(e.to_string());
                        } else if let Some(b) = current {
                            label.on_hover_text(b.root.display().to_string());
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let button = if same {
                            Button::new("Bağlantıyı kes")
                        } else if current.is_some_and(|b| b.enabled) {
                            Button::primary("Bağlantıyı güncelle")
                        } else {
                            Button::primary(connect)
                        };
                        if ui.add_enabled(!busy, button.width(162.)).clicked() {
                            request = Some((client, current.cloned(), same));
                        }
                    });
                });
            });
        }
        if let Some((client, current, disconnect)) = request {
            let row = self.rows.iter().find(|r| r.client == client).unwrap();
            if let Err(e) = &row.current {
                self.notice = Some(Err(anyhow::anyhow!(e.to_string())));
            } else {
                self.start(ui.ctx(), client, current, disconnect);
            }
        }
        let (text, color) = match &self.notice {
            Some(Ok(s)) => (s.to_string(), colors.success),
            Some(Err(e)) => (e.to_string(), colors.danger),
            None => (
                "Yeni klasörü her uygulama için ayrı onayla. Çıktılar HoyluPP-Ciktilar klasörüne kaydedilir.".into(),
                colors.text_dim,
            ),
        };
        ui.label(RichText::new(text).small().color(color));
    }
}
