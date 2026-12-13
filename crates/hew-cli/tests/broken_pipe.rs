//! A closed stdout (`hew-cli dispatch ... | head -1`) silences `hew-cli`;
//! it neither cuts work short nor hides a failure. A command that succeeds
//! exits quietly, status 0. Every spec spawns the binary
//! (`CARGO_BIN_EXE_hew-cli`).
//!
//! Most specs hand the child a pipe whose read end is closed BEFORE the
//! child starts, so its first write fails with no race. The mid-stream spec
//! reads one line and then closes, with far more output still to come than
//! a pipe can buffer.
//!
//! The live specs point the CHILD's `HEW_RUNTIME_DIR` at a scratch folder
//! holding one fake instance, so they never reach a running app and never
//! touch this process's environment.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// How long a child may take to exit once its stdout is gone.
const EXIT_WITHIN: Duration = Duration::from_secs(60);

fn scratch_dir(tag: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "hew-cli-pipe-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn command(args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hew-cli"));
    cmd.args(args)
        .env_remove("HEW_LIBRARY_DIR")
        .env_remove("GITHUB_TOKEN")
        .stderr(Stdio::piped());
    cmd
}

/// A stdout nobody will ever read: the read end is already closed.
fn closed_pipe() -> Stdio {
    let (reader, writer) = std::io::pipe().expect("make a pipe");
    drop(reader);
    writer.into()
}

/// Waits for `child`, killing it and failing if it does not exit. Returns
/// its status and everything it wrote to stderr.
fn finish(mut child: Child, what: &str) -> (ExitStatus, String) {
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let drain = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let deadline = Instant::now() + EXIT_WITHIN;
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait for hew-cli") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let err = drain.join().unwrap_or_default();
            panic!("{what}: still running {EXIT_WITHIN:?} after its stdout closed; stderr: {err}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    (status, drain.join().expect("stderr drained"))
}

fn assert_quiet_success(what: &str, status: ExitStatus, stderr: &str) {
    assert!(
        !stderr.contains("panicked"),
        "{what}: panicked on a closed stdout ({status:?}): {stderr}"
    );
    assert_eq!(
        status.code(),
        Some(0),
        "{what}: a closed stdout must exit 0; stderr: {stderr}"
    );
    let lower = stderr.to_lowercase();
    assert!(
        !lower.contains("broken pipe") && !lower.contains("pipe is being closed"),
        "{what}: must say nothing about the closed pipe: {stderr}"
    );
}

/// Runs `args` with no stdin and an already closed stdout.
fn assert_quiet_with_closed_stdout(args: &[&str]) {
    let what = format!("hew-cli {}", args.join(" "));
    let child = command(args)
        .stdin(Stdio::null())
        .stdout(closed_pipe())
        .spawn()
        .expect("hew-cli runs");
    let (status, stderr) = finish(child, &what);
    assert_quiet_success(&what, status, &stderr);
}

fn write_script(dir: &Path, frames: &[Value]) -> PathBuf {
    let path = dir.join("script.jsonl");
    let text: String = frames.iter().map(|f| f.to_string() + "\n").collect();
    std::fs::write(&path, text).unwrap();
    path
}

fn frame(id: usize, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn hello() -> Value {
    frame(1, "hew.meta.hello", json!({ "protocol": 1 }))
}

// ------------------------------------------------------------------- run

#[test]
fn run_exits_quietly_when_stdout_is_closed() {
    let dir = scratch_dir("run");
    let script = write_script(
        &dir,
        &[
            hello(),
            frame(2, "hew.doc.new", json!({})),
            frame(3, "hew.query.scene", json!({})),
        ],
    );
    assert_quiet_with_closed_stdout(&["run", script.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `hew-cli run script | head -1`.
#[test]
fn run_exits_quietly_when_the_reader_leaves_after_one_line() {
    let dir = scratch_dir("run-head");
    let mut frames = vec![hello()];
    // Each capabilities reply is many kilobytes: far past any pipe buffer.
    frames.extend((2..=42).map(|id| frame(id, "hew.meta.capabilities", json!({}))));
    let script = write_script(&dir, &frames);
    let mut child = command(&["run", script.to_str().unwrap()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("hew-cli runs");
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).expect("the first reply");
    assert!(first.contains("\"id\":1"), "{first}");
    drop(reader);
    let (status, stderr) = finish(child, "run | head -1");
    assert_quiet_success("run | head -1", status, &stderr);
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------ work is never cut short

/// Runs `args` with an already closed stdout, expecting status 1, and
/// returns what it said on stderr.
fn fails_with_closed_stdout(args: &[&str]) -> String {
    let what = format!("hew-cli {}", args.join(" "));
    let child = command(args)
        .stdin(Stdio::null())
        .stdout(closed_pipe())
        .spawn()
        .expect("hew-cli runs");
    let (status, stderr) = finish(child, &what);
    assert_eq!(status.code(), Some(1), "{what}: stderr: {stderr}");
    assert!(!stderr.contains("panicked"), "{what}: {stderr}");
    stderr
}

/// Runs `args`, reads one line of stdout, and leaves.
fn reader_leaves_after_one_line(args: &[&str]) -> (ExitStatus, String) {
    let mut child = command(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("hew-cli runs");
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).expect("the first reply");
    assert!(first.contains("\"id\":1"), "{first}");
    drop(reader);
    finish(child, "head -1")
}

/// hello, a new document, then far more output than a pipe can buffer.
fn long_script() -> Vec<Value> {
    let mut frames = vec![hello(), frame(2, "hew.doc.new", json!({}))];
    frames.extend((3..=43).map(|id| frame(id, "hew.meta.capabilities", json!({}))));
    frames
}

fn make_model(dir: &Path) -> PathBuf {
    let model = dir.join("model.hew");
    let script = write_script(dir, &[hello(), frame(2, "hew.doc.new", json!({}))]);
    let made = command(&[
        "run",
        script.to_str().unwrap(),
        "--out",
        model.to_str().unwrap(),
    ])
    .output()
    .expect("hew-cli runs");
    assert!(made.status.success(), "{made:?}");
    model
}

#[test]
fn run_out_writes_the_file_when_stdout_is_closed() {
    let dir = scratch_dir("run-out");
    let script = write_script(&dir, &[hello(), frame(2, "hew.doc.new", json!({}))]);
    let out = dir.join("out.hew");
    assert_quiet_with_closed_stdout(&[
        "run",
        script.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(std::fs::metadata(&out).expect("--out was written").len() > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn run_out_writes_the_file_when_the_reader_leaves() {
    let dir = scratch_dir("run-out-head");
    let script = write_script(&dir, &long_script());
    let out = dir.join("out.hew");
    let (status, stderr) = reader_leaves_after_one_line(&[
        "run",
        script.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_quiet_success("run --out | head -1", status, &stderr);
    assert!(std::fs::metadata(&out).expect("--out was written").len() > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_file_saves_when_stdout_is_closed() {
    let dir = scratch_dir("dispatch-save");
    let model = make_model(&dir);
    let before = std::fs::read(&model).unwrap();
    assert_quiet_with_closed_stdout(&[
        "dispatch",
        "hew.doc.transact",
        r#"{"commands":[{"method":"hew.tag.create","params":{"path":["zz"]}}]}"#,
        "--file",
        model.to_str().unwrap(),
    ]);
    assert_ne!(std::fs::read(&model).unwrap(), before, "not saved");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_dispatch_still_fails_when_stdout_is_closed() {
    let dir = scratch_dir("dispatch-refused");
    let model = make_model(&dir);
    let stderr =
        fails_with_closed_stdout(&["dispatch", "hew.nope", "--file", model.to_str().unwrap()]);
    assert!(stderr.contains("\"error\""), "{stderr}");
    assert!(stderr.contains("unknown method"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A frame refused long after the reader left is still reported.
#[test]
fn a_later_refusal_still_fails_the_run_when_the_reader_leaves() {
    let dir = scratch_dir("run-refused-head");
    let mut frames = long_script();
    frames.push(frame(44, "hew.nope", json!({})));
    let script = write_script(&dir, &frames);
    let out = dir.join("out.hew");
    let (status, stderr) = reader_leaves_after_one_line(&[
        "run",
        script.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(status.code(), Some(1), "stderr: {stderr}");
    assert!(stderr.contains("unknown method"), "{stderr}");
    assert!(!out.exists(), "a failed script saves nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

// --------------------------------------------- the other one-shot printers

#[test]
fn dispatch_exits_quietly_when_stdout_is_closed() {
    let dir = scratch_dir("dispatch");
    let model = dir.join("empty.hew");
    let script = write_script(&dir, &[hello(), frame(2, "hew.doc.new", json!({}))]);
    let made = command(&[
        "run",
        script.to_str().unwrap(),
        "--out",
        model.to_str().unwrap(),
    ])
    .output()
    .expect("hew-cli runs");
    assert!(made.status.success(), "{made:?}");
    assert_quiet_with_closed_stdout(&[
        "dispatch",
        "hew.query.scene",
        "--file",
        model.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn help_and_version_exit_quietly_when_stdout_is_closed() {
    for args in [
        &["--help"][..],
        &["--version"],
        &["run", "--help"],
        &["library", "--help"],
        &["catalog", "--help"],
    ] {
        assert_quiet_with_closed_stdout(args);
    }
}

#[test]
fn library_index_exits_quietly_when_stdout_is_closed() {
    let dir = scratch_dir("library-index");
    assert_quiet_with_closed_stdout(&["library", "index", dir.to_str().unwrap(), "--name", "T"]);
    assert_quiet_with_closed_stdout(&["library", "index", dir.to_str().unwrap(), "--check"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// --------------------------------------------------------------- catalog

/// A reference that is refused offline, so `check` has one failure line to
/// print: with no reader it goes to stderr, and the status stays 1.
#[test]
fn catalog_check_still_fails_when_stdout_is_closed() {
    let stderr = fails_with_closed_stdout(&["catalog", "check", "--", "-h"]);
    assert!(stderr.contains("reference: "), "{stderr}");
}

#[test]
fn catalog_build_exits_quietly_when_stdout_is_closed() {
    let dir = scratch_dir("catalog-build");
    let checkout = dir.join("checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    for file in ["library.json", "plugins.json", "removed.json"] {
        std::fs::write(checkout.join(file), "[]\n").unwrap();
    }
    let out = dir.join("out");
    let mut args = vec![
        "catalog",
        "build",
        checkout.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ];
    // A preview build starts a plugin list only when told to.
    if cfg!(hew_preview) {
        args.push("--first-plugin-list");
    }
    assert_quiet_with_closed_stdout(&args);
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------------------- mcp

/// stdin stays OPEN until the child has exited, so the exit can only come
/// from the failed write, never from end of input.
#[test]
fn mcp_exits_quietly_when_stdout_is_closed() {
    let mut child = command(&["mcp"])
        .stdin(Stdio::piped())
        .stdout(closed_pipe())
        .spawn()
        .expect("hew-cli runs");
    let mut stdin: ChildStdin = child.stdin.take().unwrap();
    writeln!(stdin, "{}", frame(1, "initialize", json!({}))).expect("send initialize");
    stdin.flush().unwrap();
    let (status, stderr) = finish(child, "mcp");
    drop(stdin);
    assert_quiet_success("mcp", status, &stderr);
}

// ------------------------------------------------------------------ live

#[cfg(unix)]
mod live {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// One fake app, and the scratch runtime folder that names it.
    struct FakeApp {
        runtime: PathBuf,
        socket: PathBuf,
        server: Option<std::thread::JoinHandle<()>>,
    }

    impl FakeApp {
        /// Answers hello, then every frame with `result(method)`, writing
        /// one notification after the `hew.event.subscribe` reply. It never
        /// hangs up first: only the client ending the session ends it.
        fn start(tag: &str, result: fn(&str) -> Value) -> FakeApp {
            let runtime = scratch_dir(tag);
            std::fs::create_dir_all(runtime.join("hew")).unwrap();
            // Directly under /tmp: AF_UNIX paths are length-capped.
            let socket =
                PathBuf::from("/tmp").join(format!("hew-pipe-{tag}-{}.sock", std::process::id()));
            let _ = std::fs::remove_file(&socket);
            let listener = UnixListener::bind(&socket).expect("bind the fake app");
            std::fs::write(
                runtime
                    .join("hew")
                    .join(format!("instance-{}.json", std::process::id())),
                json!({ "socket": socket.to_str().unwrap(), "token": "t",
                        "pid": std::process::id(), "version": "1.3.0" })
                .to_string(),
            )
            .unwrap();
            let server = std::thread::spawn(move || {
                let (stream, _) = listener.accept().expect("accept");
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut writer = stream;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let frame: Value = serde_json::from_str(line.trim_end()).unwrap();
                    let method = frame["method"].as_str().unwrap_or("");
                    let reply = if method == "hew.meta.hello" {
                        json!({ "protocol": 1, "app": { "name": "hew", "version": "1.3.0" },
                                "profile": "app", "encoding": "json", "documents": [] })
                    } else {
                        result(method)
                    };
                    let reply = json!({ "jsonrpc": "2.0", "id": frame["id"], "result": reply });
                    if writeln!(writer, "{reply}").is_err() {
                        return;
                    }
                    if method == "hew.event.subscribe" {
                        let event = json!({ "jsonrpc": "2.0",
                            "method": "hew.event.document_changed",
                            "params": { "kind": "commit" } });
                        let _ = writeln!(writer, "{event}");
                    }
                }
            });
            FakeApp {
                runtime,
                socket,
                server: Some(server),
            }
        }

        /// Runs `args` against this app with an already closed stdout and
        /// asserts the quiet exit.
        fn assert_quiet(mut self, args: &[&str]) {
            let pid = std::process::id().to_string();
            let mut args = args.to_vec();
            args.extend(["--live", "--instance", &pid]);
            let what = format!("hew-cli {}", args.join(" "));
            let child = command(&args)
                .env("HEW_RUNTIME_DIR", &self.runtime)
                .stdin(Stdio::null())
                .stdout(closed_pipe())
                .spawn()
                .expect("hew-cli runs");
            let (status, stderr) = finish(child, &what);
            assert_quiet_success(&what, status, &stderr);
            self.server
                .take()
                .unwrap()
                .join()
                .expect("the fake app finishes");
        }
    }

    impl Drop for FakeApp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.socket);
            let _ = std::fs::remove_dir_all(&self.runtime);
        }
    }

    #[test]
    fn events_exits_quietly_when_stdout_is_closed() {
        FakeApp::start("events", |_| json!({})).assert_quiet(&["events"]);
    }

    #[test]
    fn documents_exits_quietly_when_stdout_is_closed() {
        FakeApp::start(
            "documents",
            |_| json!({ "documents": [{ "id": "doc_1", "title": "Untitled" }] }),
        )
        .assert_quiet(&["documents"]);
    }

    #[test]
    fn live_run_exits_quietly_when_stdout_is_closed() {
        let dir = scratch_dir("live-run-script");
        let script = write_script(&dir, &[hello(), frame(2, "hew.query.scene", json!({}))]);
        FakeApp::start("live-run", |_| json!({})).assert_quiet(&["run", script.to_str().unwrap()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_dispatch_exits_quietly_when_stdout_is_closed() {
        FakeApp::start("live-dispatch", |_| json!({}))
            .assert_quiet(&["dispatch", "hew.query.scene"]);
    }

    #[cfg(hew_preview)]
    fn plugin_answers(method: &str) -> Value {
        match method {
            "hew.plugin.list" => {
                json!({ "plugins": [], "developer_mode": true, "request_waiting": true })
            }
            _ => json!({ "status": "awaiting_user" }),
        }
    }

    #[cfg(hew_preview)]
    #[test]
    fn plugin_list_exits_quietly_when_stdout_is_closed() {
        FakeApp::start("plugin-list", plugin_answers).assert_quiet(&["plugin", "list"]);
    }

    /// The watch loop: the request stays waiting, so only the closed stdout
    /// can end it.
    #[cfg(hew_preview)]
    #[test]
    fn plugin_dev_exits_quietly_when_stdout_is_closed() {
        let dir = scratch_dir("plugin-folder");
        FakeApp::start("plugin-dev", plugin_answers).assert_quiet(&[
            "plugin",
            "dev",
            dir.to_str().unwrap(),
        ]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
