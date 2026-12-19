//! Exercise the same line-oriented transport used by desktop AI clients.
use mesh_core::{glam::Vec3, primitives::cuboid, stl};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

struct Client {
    server: Child,
    input: BufReader<ChildStdout>,
    dir: PathBuf,
}

impl Client {
    fn new(form: bool) -> Self {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("hoylu-mcp-test-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let root = dir.join("models");
        fs::create_dir(&root).unwrap();
        let cube = cuboid(Vec3::ZERO, Vec3::splat(3.));
        stl::write_binary(&mut File::create(root.join("küp.stl")).unwrap(), cube.iter_triangles()).unwrap();
        fs::copy(root.join("küp.stl"), dir.join("outside.stl")).unwrap();
        let mut server = Command::new(env!("CARGO_BIN_EXE_hoylu"))
            .args(["mcp", "--root"])
            .arg(root)
            .env("HOME", &dir)
            .env("XDG_DATA_HOME", &dir)
            .env("APPDATA", &dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = BufReader::new(server.stdout.take().unwrap());
        let mut client = Self { server, input, dir };
        let caps = if form { json!({"elicitation":{"form":{}}}) } else { json!({}) };
        client.send(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":caps}}));
        assert_eq!(client.read()["result"]["serverInfo"]["name"], "hoylu");
        client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        client
    }

    fn send(&mut self, msg: Value) {
        writeln!(self.server.stdin.as_mut().unwrap(), "{msg}").unwrap();
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.input.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, name: &str, args: Value) {
        self.send(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":name,"arguments":args}}));
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        drop(self.server.stdin.take());
        let _ = self.server.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn prepares_and_reopens_plate_without_a_form() {
    let mut c = Client::new(false);
    c.send(json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}));
    assert_eq!(c.read()["result"]["tools"].as_array().unwrap().len(), 6);
    c.call("hoylu_inspect", json!({"path":"../outside.stl"}));
    assert_eq!(c.read()["result"]["isError"], true);
    c.call("hoylu_prepare_plate", json!({"models":[{"path":"küp.stl"}]}));
    let msg = c.read();
    let result = &msg["result"]["structuredContent"];
    assert_eq!(result["plate_source"], "profile", "{msg}");
    assert_eq!(result["total_placed"], 1);
    assert!(result["models"][0]["orientation"]["screened"].as_u64().unwrap() > 100);
    for key in ["plate_stl", "preview_png", "report"] {
        assert!(Path::new(result[key].as_str().unwrap()).is_file());
    }
    c.call("hoylu_inspect", json!({"path":result["plate_stl"]}));
    assert_eq!(c.read()["result"]["structuredContent"]["print_ready"], true);
    let root = c.dir.join("models");
    assert_eq!(fs::read(root.join("küp.stl")).unwrap(), fs::read(c.dir.join("outside.stl")).unwrap());
}

#[test]
fn form_can_override_skip_or_cancel_and_partial_batches_are_flagged() {
    let mut c = Client::new(true);
    for action in ["cancel", "accept", "decline"] {
        c.call("hoylu_arrange", json!({"models":[{"path":"küp.stl","count":2}]}));
        let form = c.read();
        assert_eq!(form["method"], "elicitation/create");
        let mut response = json!({"action":action});
        if action == "accept" {
            response["content"] = json!({"x":8,"y":8});
        }
        c.send(json!({"jsonrpc":"2.0","id":form["id"],"result":response}));
        let msg = c.read();
        let result = &msg["result"]["structuredContent"];
        match action {
            "cancel" => assert_eq!(msg["result"]["isError"], true),
            "accept" => {
                assert_eq!(result["plate_source"], "form", "{msg}");
                assert_eq!(result["total_placed"], 1);
                assert_eq!(result["status"], "preview_only");
            }
            _ => {
                assert_eq!(result["plate_source"], "profile");
                assert_eq!(result["total_placed"], 2);
            }
        }
    }
    c.call("hoylu_arrange", json!({"models":[{"path":"küp.stl"}],"plate_mm":[15,15,10],"fill":true}));
    let msg = c.read();
    assert!(msg["result"]["structuredContent"]["total_placed"].as_u64().unwrap() > 1);
}
