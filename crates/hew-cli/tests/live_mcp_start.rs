//! `hew-cli mcp --live` startup against a desktop instance that fails part
//! way through it: a connection that is dead by the end of startup must end
//! the process with the reason, never answer `initialize` and then fail
//! every tool call.
//!
//! Drives the real binary over real stdio, with a fake instance on a Unix
//! socket in a private `HEW_RUNTIME_DIR`.
#![cfg(unix)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const PROMPT: Duration = Duration::from_secs(20);

struct Running {
    child: Child,
    dir: PathBuf,
    socket: PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// What the fake instance does with one startup request.
#[derive(Clone, Copy)]
enum Answer {
    /// A success reply.
    Ok,
    /// What the desktop does when its window stays silent: an internal
    /// fault, then the connection closes.
    TimedOut,
    /// The connection closes with nothing written.
    Closes,
    /// An error reply with this code; the connection stays.
    Refuses(i64),
}

/// A fake instance that answers one connection's requests as `script` says,
/// in order (past its end, success), with `hew-cli mcp --live` connected to
/// it.
fn start(tag: &str, script: &'static [Answer]) -> Running {
    let dir = std::env::temp_dir().join(format!("hew-mcp-start-{tag}-{}", std::process::id()));
    let socket = PathBuf::from(format!(
        "/tmp/hew-mcp-start-{tag}-{}.sock",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&socket);
    std::fs::create_dir_all(dir.join("hew")).unwrap();
    let listener = UnixListener::bind(&socket).unwrap();
    // The test process is alive for as long as the discovery entry matters.
    let pid = std::process::id();
    std::fs::write(
        dir.join("hew").join(format!("instance-{pid}.json")),
        json!({ "socket": socket, "token": "t", "pid": pid, "version": "0.0.0" }).to_string(),
    )
    .unwrap();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        for count in 0.. {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let frame: Value = serde_json::from_str(line.trim_end()).unwrap();
            let method = frame["method"].as_str().unwrap_or("");
            let error = |code: i64| {
                json!({ "jsonrpc": "2.0", "id": frame["id"],
                        "error": { "code": code, "message": "the fake app says no" } })
            };
            match script.get(count).copied().unwrap_or(Answer::Ok) {
                Answer::Ok => {
                    let result = if method == "hew.meta.hello" {
                        json!({ "protocol": 1, "app": { "name": "hew", "version": "0.0.0" },
                                "profile": "app", "encoding": "json", "documents": [] })
                    } else {
                        json!({})
                    };
                    let reply = json!({ "jsonrpc": "2.0", "id": frame["id"], "result": result });
                    writeln!(writer, "{reply}").unwrap();
                }
                Answer::TimedOut => {
                    writeln!(writer, "{}", error(-32003)).unwrap();
                    let _ = writer.shutdown(std::net::Shutdown::Both);
                    return;
                }
                Answer::Closes => {
                    let _ = writer.shutdown(std::net::Shutdown::Both);
                    return;
                }
                Answer::Refuses(code) => writeln!(writer, "{}", error(code)).unwrap(),
            }
        }
    });
    let child = Command::new(
        std::env::var_os("CARGO_BIN_EXE_hew-cli").expect("run the tests through cargo"),
    )
    .args(["mcp", "--live"])
    .env("HEW_RUNTIME_DIR", &dir)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    Running { child, dir, socket }
}

/// Sends `initialize` and returns the reply line, or `None` once stdout
/// closed without one.
fn initialize(running: &mut Running) -> Option<Value> {
    let mut stdin = running.child.stdin.take().unwrap();
    let stdout = running.child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = BufReader::new(stdout).read_line(&mut line).unwrap_or(0);
        let _ = tx.send((read > 0).then(|| serde_json::from_str::<Value>(&line).unwrap()));
    });
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2024-11-05", "capabilities": {},
                        "clientInfo": { "name": "t", "version": "0" } } });
    // The process may already be gone, which is a closed pipe here.
    let _ = writeln!(stdin, "{message}");
    let reply = rx
        .recv_timeout(PROMPT)
        .unwrap_or_else(|_| panic!("neither a reply nor an exit within {PROMPT:?}"));
    running.child.stdin = Some(stdin);
    reply
}

/// Startup fails: no `initialize` reply, a failing exit status, and the
/// reason on stderr.
fn startup_fails(tag: &str, script: &'static [Answer], reason: &str) {
    let mut running = start(tag, script);
    let reply = initialize(&mut running);
    assert!(
        reply.is_none(),
        "initialize was answered on a dead connection: {reply:?}"
    );
    let status = running.child.wait().unwrap();
    assert!(!status.success(), "{status}");
    let mut stderr = String::new();
    running
        .child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert!(stderr.contains(reason), "{stderr}");
}

/// Startup succeeds: `initialize` is answered with a result.
fn startup_succeeds(tag: &str, script: &'static [Answer]) {
    let mut running = start(tag, script);
    let reply = initialize(&mut running).expect("an initialize reply");
    assert!(reply.get("result").is_some(), "{reply}");
}

use Answer::{Closes, Ok as Answers, Refuses, TimedOut};

#[test]
fn a_timed_out_capabilities_call_ends_the_startup() {
    startup_fails(
        "caps-timeout",
        &[Answers, Answers, TimedOut],
        "the fake app says no",
    );
}

#[test]
fn a_connection_closed_at_capabilities_ends_the_startup() {
    startup_fails(
        "caps-closed",
        &[Answers, Answers, Closes],
        "the connection closed",
    );
}

#[test]
fn a_timed_out_subscribe_call_ends_the_startup() {
    startup_fails(
        "sub-timeout",
        &[Answers, Answers, Answers, TimedOut],
        "the fake app says no",
    );
}

#[test]
fn a_connection_closed_at_subscribe_ends_the_startup() {
    startup_fails(
        "sub-closed",
        &[Answers, Answers, Answers, Closes],
        "the connection closed",
    );
}

/// An app that refuses either call on a live connection (one too old to
/// know events, say) is still served, with the protocol 1 registry.
#[test]
fn a_refused_capabilities_call_leaves_the_server_running() {
    startup_succeeds("caps-refused", &[Answers, Answers, Refuses(-32601)]);
}

#[test]
fn a_refused_subscribe_call_leaves_the_server_running() {
    startup_succeeds("sub-refused", &[Answers, Answers, Answers, Refuses(-32601)]);
}
