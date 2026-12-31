//! Shared support for the `audit2_cli_*` specs: an isolated `hew-cli` child
//! process (its own HOME, runtime and Library folders) and a fake desktop app
//! that runs the real API dispatcher over a host with no filesystem, as the
//! app's live host does.
#![allow(dead_code)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static SEQ: AtomicU32 = AtomicU32::new(0);
const TOKEN: &str = "audit2-token";

/// A fresh, private directory tree for one test.
pub struct Sandbox {
    pub root: PathBuf,
    pub library: PathBuf,
    pub runtime: PathBuf,
}

impl Sandbox {
    pub fn new(tag: &str) -> Sandbox {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        // Short, because a unix socket path has a small limit.
        let root = PathBuf::from(format!("/tmp/a2c-{}-{n}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let library = root.join("lib");
        let runtime = root.join("run");
        for d in [
            &library,
            &runtime.join("hew"),
            &root.join("home"),
            &root.join("tmp"),
        ] {
            std::fs::create_dir_all(d).unwrap();
        }
        Sandbox {
            root,
            library,
            runtime,
        }
    }

    /// Points `cmd` at this sandbox only.
    pub fn isolate(&self, cmd: &mut Command) {
        cmd.env("HOME", self.root.join("home"))
            .env("HEW_RUNTIME_DIR", &self.runtime)
            .env("HEW_LIBRARY_DIR", &self.library)
            .env("TMPDIR", self.root.join("tmp"))
            .env_remove("XDG_RUNTIME_DIR")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env_remove("HEW_APP")
            .current_dir(&self.root);
    }

    pub fn cli(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(
            std::env::var_os("CARGO_BIN_EXE_hew-cli").expect("run the tests through cargo"),
        );
        cmd.args(args);
        self.isolate(&mut cmd);
        cmd.output().expect("run hew-cli")
    }

    pub fn dispatch_live(&self, method: &str, params: Value) -> Output {
        self.cli(&["dispatch", method, &params.to_string(), "--live"])
    }

    pub fn dispatch_file(&self, file: &Path, method: &str, params: Value) -> Output {
        self.cli(&[
            "dispatch",
            method,
            &params.to_string(),
            "--file",
            file.to_str().unwrap(),
        ])
    }

    /// Publishes a discovery entry naming `socket`, owned by `pid`.
    pub fn publish(&self, pid: u32, socket: &Path) {
        std::fs::write(
            self.runtime
                .join("hew")
                .join(format!("instance-{pid}.json")),
            serde_json::to_vec(&json!({
                "socket": socket.to_str().unwrap(), "token": TOKEN,
                "pid": pid, "version": "0.5.0",
            }))
            .unwrap(),
        )
        .unwrap();
    }

    /// Every file under the Library folder.
    pub fn library_files(&self) -> Vec<PathBuf> {
        fn walk(d: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    walk(&e.path(), out);
                } else {
                    out.push(e.path());
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.library, &mut out);
        out
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

pub fn describe(o: &Output) -> String {
    format!(
        "status {:?}\nstdout: {}\nstderr: {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

/// Waits up to `limit` for `child` to exit; kills it and answers `false`
/// otherwise.
pub fn finishes_within(child: &mut Child, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

/// A `.hew` Library item with the given identity.
pub fn item_bytes(id: &str, name: &str, category: &str) -> Vec<u8> {
    let mut doc = kernel::Document::new();
    for (k, v) in [("id", id), ("name", name), ("category", category)] {
        doc.attr_set(
            kernel::AttrTarget::Document,
            "hew.library",
            k,
            kernel::AttrValue::Text(v.to_string()),
        )
        .unwrap();
    }
    doc.save()
}

pub fn draw_and_extrude() -> Vec<Value> {
    vec![
        json!({ "method": "hew.sketch.draw_rect", "as": "rect", "params": {
            "plane": { "ground": true },
            "corner_a": [0.0, 0.0, 0.0], "corner_b": [1.0, 1.0, 0.0] } }),
        json!({ "method": "hew.solid.extrude", "as": "box", "params": {
            "region": { "$ref": "rect#/region_id" }, "distance": 0.5 } }),
    ]
}

// ------------------------------------------------------------ the fake app

/// What a live host can do without a filesystem (`crates/wasm-api`'s).
struct NoFsHost;

impl api::Host for NoFsHost {
    fn new_document(&mut self, doc: &mut kernel::Document) -> Result<(), api::Refusal> {
        *doc = kernel::Document::new();
        Ok(())
    }

    fn export_document(
        &mut self,
        doc: &kernel::Document,
        format: &str,
        path: Option<&str>,
        _segments_per_turn: u32,
        _units: Option<&str>,
        _selection: Option<&[api::locate::RenderRoot]>,
        _cages: bool,
    ) -> Result<api::host::ExportOutcome, api::Refusal> {
        if path.is_some() {
            return Err(api::Refusal::api(
                "host_capability_missing",
                "The app cannot write a file for this client.",
            ));
        }
        let failed = |e: String| api::Refusal::api("export_failed", &e);
        let mut out = api::host::ExportOutcome::default();
        if let Some(target) = skp_export::target_from_name(format) {
            let x = skp_export::export_in(doc, target, skp_export::WriteEnv::system(), None)
                .map_err(|e| failed(e.to_string()))?;
            out.simplified = x.simplified;
            out.writer_notes = x.writer_notes;
            out.bytes = Some(x.bytes);
        } else {
            out.bytes = Some(
                mesh_export::export(doc, format, 0, true, false)
                    .map_err(|e| failed(format!("{e:?}")))?,
            );
        }
        Ok(out)
    }

    fn library_write(
        &mut self,
        _target: api::host::LibraryWriteTarget,
        _bytes: &[u8],
    ) -> Result<api::host::LibraryWriteResult, api::Refusal> {
        Ok(api::host::LibraryWriteResult {
            path: "(no filesystem on the live desktop connection)".to_string(),
            content_hash: "0".repeat(64),
        })
    }
}

/// What a scripted frame does instead of reaching the dispatcher.
pub enum Action {
    /// Send this reply (its `id` is filled in from the request).
    Reply(Value),
    /// The same, then close the connection.
    ReplyThenClose(Value),
    /// Send nothing now; the reply goes out, under this request's id, just
    /// before the answer to the next scripted frame.
    Hold(Value),
}

type Script = Box<dyn FnMut(&Value) -> Option<Action> + Send>;

pub struct FakeApp {
    pub socket: PathBuf,
    pub seen: Arc<Mutex<Vec<Value>>>,
}

/// Starts a fake app in `sandbox` and publishes it under this process's pid.
pub fn fake_app(
    sandbox: &Sandbox,
    document: kernel::Document,
    script: impl FnMut(&Value) -> Option<Action> + Send + 'static,
) -> FakeApp {
    let socket = sandbox.root.join("app.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    sandbox.publish(std::process::id(), &socket);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let bytes = document.save();
    std::thread::spawn(move || {
        let mut script: Script = Box::new(script);
        let grant = api::Grant::core();
        let registry = api::Registry::protocol_1();
        let mut doc = kernel::Document::new();
        let mut host = NoFsHost;
        let mut seeded = false;
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let mut conn = api::Connection::new(grant.clone(), "audit2-fake");
            for (method, params) in [
                ("hew.meta.hello", json!({ "protocol": 1 })),
                ("hew.doc.new", json!({})),
            ] {
                let keep = seeded.then(|| doc.save());
                run(
                    &mut conn,
                    &registry,
                    &mut doc,
                    &mut host,
                    json!({
                    "jsonrpc": "2.0", "id": "seed", "method": method, "params": params }),
                );
                if method == "hew.doc.new" {
                    doc = kernel::Document::load(keep.as_deref().unwrap_or(&bytes)).unwrap();
                    seeded = true;
                }
            }
            serve(
                stream,
                &mut conn,
                &registry,
                &mut doc,
                &mut host,
                &mut script,
                &log,
            );
        }
    });
    FakeApp { socket, seen }
}

fn run(
    conn: &mut api::Connection,
    registry: &api::Registry,
    doc: &mut kernel::Document,
    host: &mut NoFsHost,
    frame: Value,
) -> Value {
    let request: api::Request = serde_json::from_value(frame).unwrap();
    match conn.dispatch(registry, doc, host, request) {
        api::DispatchOutcome::Reply(r) | api::DispatchOutcome::DryRun(r) => {
            serde_json::to_value(&r).unwrap()
        }
        _ => json!({}),
    }
}

fn serve(
    stream: UnixStream,
    conn: &mut api::Connection,
    registry: &api::Registry,
    doc: &mut kernel::Document,
    host: &mut NoFsHost,
    script: &mut Script,
    log: &Mutex<Vec<Value>>,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let mut held: Option<Value> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let frame: Value = serde_json::from_str(line.trim_end()).unwrap();
        log.lock().unwrap().push(frame.clone());
        let id = frame["id"].clone();
        let with_id = |mut v: Value| {
            v["jsonrpc"] = json!("2.0");
            v["id"] = id.clone();
            v
        };
        let mut close = false;
        let reply = match script(&frame) {
            Some(Action::Reply(v)) => with_id(v),
            Some(Action::ReplyThenClose(v)) => {
                close = true;
                with_id(v)
            }
            Some(Action::Hold(v)) => {
                held = Some(with_id(v));
                continue;
            }
            None => match frame["method"].as_str().unwrap_or("") {
                "hew.meta.hello" => with_id(json!({ "result": {
                    "protocol": 1, "app": { "name": "hew", "version": "0.5.0" },
                    "profile": "app", "encoding": "json", "documents": [] } })),
                "hew.doc.attach" => with_id(json!({ "result": { "document": { "id": "doc_1",
                        "title": "Untitled", "attached": true } } })),
                "hew.event.subscribe" => with_id(json!({ "result": {} })),
                "hew.meta.documents" => with_id(json!({ "result": { "documents": [{ "id": "doc_1",
                        "title": "Untitled", "attached": true }] } })),
                _ => run(conn, registry, doc, host, frame.clone()),
            },
        };
        if let Some(late) = held.take()
            && writeln!(writer, "{late}").is_err()
        {
            return;
        }
        if writeln!(writer, "{reply}").is_err() || close {
            return;
        }
    }
}

// ------------------------------------------------------------ MCP client

pub struct Mcp {
    child: Child,
    out: BufReader<std::process::ChildStdout>,
    next: u64,
}

impl Mcp {
    pub fn start(sandbox: &Sandbox) -> Mcp {
        let mut cmd = Command::new(
            std::env::var_os("CARGO_BIN_EXE_hew-cli").expect("run the tests through cargo"),
        );
        cmd.args(["mcp", "--live"]);
        sandbox.isolate(&mut cmd);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp {
            child,
            out,
            next: 0,
        };
        mcp.request(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": { "name": "audit2", "version": "1" } }),
        );
        mcp
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let line = json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params });
        writeln!(self.child.stdin.as_mut().unwrap(), "{line}").unwrap();
        let mut reply = String::new();
        self.out.read_line(&mut reply).unwrap();
        serde_json::from_str(&reply).unwrap_or(Value::Null)
    }

    pub fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.request(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        )
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
