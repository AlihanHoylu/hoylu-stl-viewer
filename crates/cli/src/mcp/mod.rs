//! MCP over stdio. Keep stdout exclusively for newline-delimited JSON-RPC.
mod job;

use std::{
    collections::VecDeque,
    io::{self, BufRead, Write},
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use job::{ContextPaths, Job, Request};
use serde_json::{Value, json};

#[derive(clap::Args)]
pub struct Args {
    /// Model ve profil klasörü.
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// Yeni iş klasörlerinin oluşturulacağı yer (varsayılan HoyluPP-Ciktilar).
    #[arg(long)]
    output: Option<PathBuf>,
}

const INSTRUCTIONS: &str = "Hoylu'da supportla / destekle komutunda ham STL için doğrudan hoylu_prepare_plate kullan. Dosya adı belirsizse hoylu_find_models ile bul, birden fazla eşleşirse kullanıcıya seçtir. Ölçü verilmediyse desteklenen istemcilerde araç tabla ölçülerini bir kez sorar. Form yoksa mümkünse sohbette sor, yanıt yoksa kayıtlı ölçülerle devam et. Modelin gerçek ölçülerini koru. Sadece açıkça istenirse ölçekle veya tablayı doldur. Zaten destekli STL için hoylu_arrange kullan. STL, PNG ve rapor yollarını, yerleşen adedi ve uyarıları bildir. preview_only çıktısını baskı için önerme. STL dilimleme gerektirir.";

fn tool(name: &str, description: &str, read: bool, properties: Value, required: &[&str]) -> Value {
    json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,
        "required":required,"additionalProperties":false},
        "annotations":{"readOnlyHint":read,"destructiveHint":false,"idempotentHint":read,"openWorldHint":false}})
}

fn tools() -> Vec<Value> {
    let path = json!({"type":"string","description":"İzinli klasördeki STL yolu","minLength":1});
    let profile = json!({"type":"string","description":"İsteğe bağlı Hoylu destek profili JSON yolu"});
    let mut list = vec![
        tool(
            "hoylu_settings",
            "Kayıtlı tabla ölçülerini, boşlukları, klasörleri ve kalibrasyon durumunu oku.",
            true,
            json!({"profile":profile}),
            &[],
        ),
        tool(
            "hoylu_find_models",
            "STL dosyalarını adında geçen metinle bul. İlk 100 eşleşmeyi getir.",
            true,
            json!({"query":{"type":"string"}}),
            &[],
        ),
        tool(
            "hoylu_inspect",
            "STL boyutlarını, kabuk ve geometri sorunlarını incele.",
            true,
            json!({"path":path}),
            &["path"],
        ),
        tool(
            "hoylu_autofix",
            "Yalnızca AutoFix uygula, onarılmış STL ve rapor kaydet.",
            false,
            json!({"path":path}),
            &["path"],
        ),
    ];
    for (name, desc) in [
        (
            "hoylu_prepare_plate",
            "Ham STL'leri onar, baskı yönünü otomatik seç, destekle, doğrula ve tek tablaya diz. STL, PNG ve rapor üret. Ölçüler yoksa form veya kayıtlı tabla kullanılır.",
        ),
        ("hoylu_arrange", "Zaten desteklenmiş STL'leri yeniden desteklemeden tek tablaya diz. STL, PNG ve rapor üret."),
    ] {
        let mut part = json!({"path":path,"count":{"type":"integer","minimum":1,"maximum":1000,"description":"Varsayılan bir adet. fill ile kullanma."}});
        if name == "hoylu_prepare_plate" {
            part["width_mm"] = json!({"type":"number","exclusiveMinimum":0,"description":"Yalnızca istenirse orijinal X genişliğini mm olarak ayarla, oranları koru. Yüzük çapı değildir."});
        }
        list.push(tool(name,desc,false,json!({
            "models":{"type":"array","minItems":1,"maxItems":32,"items":{"type":"object","properties":part,"required":["path"],"additionalProperties":false}},
            "profile":profile,
            "plate_mm":{"type":"array","items":{"type":"number","exclusiveMinimum":0,"maximum":2000},"minItems":2,"maxItems":3,"description":"Tabla X, Y ve isteğe bağlı maksimum Z (mm)"},
            "gap_mm":{"type":"number","minimum":0,"description":"Parça aralığı (mm)"},
            "margin_mm":{"type":"number","minimum":0,"description":"Tabla kenar payı (mm)"},
            "fill":{"type":"boolean","description":"Yalnız istenirse tablayı doldur. Adet belirtme."},
            "ask_dimensions":{"type":"boolean","description":"Ölçüler eksikse sor. Daha önce sorulduysa veya kayıtlı ölçüler istendiyse false gönder."}
        }),&["models"]));
    }
    list
}

fn send(message: Value) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &message)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

fn answer(id: &Value, result: Value) -> Result<()> {
    send(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
fn error(id: &Value, code: i32, message: &str) -> Result<()> {
    send(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
}

struct Session {
    input: Receiver<Value>,
    deferred: VecDeque<Value>,
    form: bool,
    serial: u64,
    initialized: bool,
}

impl Session {
    // Keep jobs serial to bound memory. Handle pings and cancellation between stages.
    fn during_call(&mut self, msg: Value, id: &Value) -> Result<()> {
        match msg["method"].as_str() {
            Some("notifications/cancelled") if msg["params"]["requestId"] == *id => bail!("İşlem iptal edildi."),
            Some("ping") if msg.get("id").is_some() => answer(&msg["id"], json!({}))?,
            Some(_) => self.deferred.push_back(msg),
            None => {} // Late response to a timed-out form.
        }
        Ok(())
    }

    fn dimensions(&mut self, id: &Value, job: &mut Job) -> Result<()> {
        self.serial += 1;
        let form_id = format!("hoylu-dims-{}", self.serial);
        let [x, y, z] = job.settings.plate_mm;
        let number = |title: &str, v: f32| json!({"type":"number","title":title,"minimum":0.01,"maximum":2000,"default":(f64::from(v)*1000.).round()/1000.});
        send(json!({"jsonrpc":"2.0","id":form_id,"method":"elicitation/create","params":{
            "message":format!("Tabla ölçüleri kaç mm? Boş bırakırsan veya 20 saniye yanıt vermezsen {x} × {y} × {z} mm kullanılacak. Model boyutu korunur."),
            "requestedSchema":{"type":"object","properties":{"x":number("Genişlik (mm)",x),"y":number("Derinlik (mm)",y),"z":number("Yükseklik (mm)",z)}}}}))?;
        let end = Instant::now() + Duration::from_secs(20);
        while let Some(remaining) = end.checked_duration_since(Instant::now()) {
            let msg = match self.input.recv_timeout(remaining) {
                Ok(msg) => msg,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(_) => bail!("İstemci bağlantısı kapandı."),
            };
            if msg["id"] != form_id || msg.get("method").is_some() {
                self.during_call(msg, id)?;
                continue;
            }
            match msg["result"]["action"].as_str() {
                Some("accept") => {
                    for (i, key) in ["x", "y", "z"].iter().enumerate() {
                        if let Some(v) = msg["result"]["content"].get(*key) {
                            job.settings.plate_mm[i] = v.as_f64().context("Ölçü sayı olmalı.")? as f32;
                            job.source = "form";
                        }
                    }
                }
                Some("cancel") => bail!("İşlem iptal edildi."),
                Some("decline") => (),
                _ if msg["error"]["code"] == -32601 => (),
                _ => bail!("Ölçü formu yanıtı geçersiz. Kayıtlı ayarlar için ask_dimensions=false kullanın."),
            }
            return Ok(());
        }
        send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{
            "requestId":form_id,"reason":"Kayıtlı tabla ölçüleriyle devam ediliyor."}}))
    }

    fn call(&mut self, paths: &ContextPaths, id: &Value, params: &Value) -> Result<Value> {
        let name = params["name"].as_str().context("Araç adı gerekli.")?;
        let schema = tools().into_iter().find(|t| t["name"] == name).context("Bilinmeyen araç.")?;
        let args = params.get("arguments").cloned().unwrap_or(json!({}));
        for key in args.as_object().context("Araç parametreleri nesne olmalı.")?.keys() {
            ensure!(schema["inputSchema"]["properties"].get(key).is_some(), "Geçersiz parametre: {key}");
        }
        if matches!(name, "hoylu_prepare_plate" | "hoylu_arrange") {
            ensure!(
                args["models"].as_array().is_some_and(|a| (1..=32).contains(&a.len())),
                "1 ile 32 arasında model gerekli."
            );
        }
        let request: Request = serde_json::from_value(args)?;
        let mut job = Job::new(paths, request)?;
        if self.form && job.ask() && matches!(name, "hoylu_prepare_plate" | "hoylu_arrange") {
            self.dimensions(id, &mut job)?;
        }
        let token = &params["_meta"]["progressToken"];
        let mut last = -1.;
        job.run(name, paths, |percent, label| {
            while let Ok(msg) = self.input.try_recv() {
                if self.during_call(msg, id).is_err() {
                    return false;
                }
            }
            if (token.is_string() || token.is_number()) && percent > last {
                last = percent;
                return send(json!({"jsonrpc":"2.0","method":"notifications/progress","params":{
                    "progressToken":token,"progress":percent,"total":100,"message":label}}))
                .is_ok();
            }
            true
        })
    }

    fn run(&mut self, paths: &ContextPaths) -> Result<()> {
        while let Some(msg) = self.deferred.pop_front().or_else(|| self.input.recv().ok()) {
            let id = &msg["id"];
            if msg["jsonrpc"] != "2.0" || !msg.is_object() {
                error(&Value::Null, -32600, "Invalid Request")?;
                continue;
            }
            if msg.get("id").is_none() || msg.get("method").is_none() {
                continue;
            }
            let params = &msg["params"];
            match msg["method"].as_str() {
                Some("ping") => answer(id, json!({}))?,
                Some("initialize") => {
                    let version = params["protocolVersion"]
                        .as_str()
                        .filter(|v| matches!(*v, "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25"))
                        .unwrap_or("2025-11-25");
                    let elicitation = &params["capabilities"]["elicitation"];
                    self.form =
                        version >= "2025-06-18" && (elicitation == &json!({}) || elicitation["form"].is_object());
                    self.initialized = true;
                    answer(
                        id,
                        json!({"protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},
                        "serverInfo":{"name":"hoylu","version":env!("CARGO_PKG_VERSION")},"instructions":INSTRUCTIONS}),
                    )?
                }
                _ if !self.initialized => error(id, -32002, "Not initialized")?,
                Some("tools/list") => answer(id, json!({"tools":tools()}))?,
                Some("tools/call") => {
                    let result =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.call(paths, id, params)))
                            .unwrap_or_else(|_| Err(anyhow::anyhow!("Model işlenemedi. STL ve profili kontrol edin.")));
                    match result {
                        Ok(value) => answer(
                            id,
                            json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":value,"isError":false}),
                        )?,
                        Err(err) => {
                            answer(id, json!({"content":[{"type":"text","text":format!("{err:#}")}],"isError":true}))?
                        }
                    }
                }
                _ => error(id, -32601, "Method not found")?,
            }
        }
        Ok(())
    }
}

pub fn serve(args: Args) -> Result<()> {
    let paths = ContextPaths::new(&args.root, args.output.as_deref())?;
    let (tx, input) = mpsc::sync_channel(64);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(msg) => {
                    if tx.send(msg).is_err() {
                        break;
                    }
                }
                Err(_) => {
                    if error(&Value::Null, -32700, "Parse error").is_err() {
                        break;
                    }
                }
            }
        }
    });
    Session { input, deferred: VecDeque::new(), form: false, serial: 0, initialized: false }.run(&paths)
}
