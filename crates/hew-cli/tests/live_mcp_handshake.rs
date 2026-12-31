//! `hew-cli mcp --live` startup against a desktop instance that is slow or
//! silent: the MCP handshake and the tool catalog are the client's own
//! business and must not wait on the app (clients give up on `initialize`
//! after about a minute).
//!
//! Drives the real binary over real stdio, with a fake instance on a Unix
//! socket in a private `HEW_RUNTIME_DIR`.
#![cfg(unix)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const PROMPT: Duration = Duration::from_secs(10);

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

/// A fake instance that answers the first `answered` frames and then reads
/// on without ever replying, with `hew-cli mcp --live` connected to it.
/// Every method it receives is sent on the returned channel.
fn start(tag: &str, answered: usize) -> (Running, mpsc::Receiver<String>) {
    start_with(tag, answered, Duration::ZERO, false)
}

/// [`start`], where the instance first sleeps `hello_delay` before it
/// answers `hello`, and with `die_instead` closes the connection then
/// rather than answering.
fn start_with(
    tag: &str,
    answered: usize,
    hello_delay: Duration,
    die_instead: bool,
) -> (Running, mpsc::Receiver<String>) {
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
    let (seen_tx, seen_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut count = 0;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let frame: Value = serde_json::from_str(line.trim_end()).unwrap();
            let method = frame["method"].as_str().unwrap_or("").to_string();
            let _ = seen_tx.send(method.clone());
            if count == 0 && !hello_delay.is_zero() {
                std::thread::sleep(hello_delay);
                if die_instead {
                    return;
                }
            }
            if count < answered {
                let result = if method == "hew.meta.hello" {
                    json!({ "protocol": 1, "app": { "name": "hew", "version": "0.0.0" },
                            "profile": "app", "encoding": "json", "documents": [] })
                } else {
                    json!({})
                };
                let reply = json!({ "jsonrpc": "2.0", "id": frame["id"], "result": result });
                writeln!(writer, "{reply}").unwrap();
            }
            count += 1;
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
    (Running { child, dir, socket }, seen_rx)
}

fn handshake_is_prompt(tag: &str, answered: usize) {
    let (mut running, seen) = start(tag, answered);
    let mut stdin = running.child.stdin.take().unwrap();
    let stdout = running.child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(serde_json::from_str::<Value>(&line).unwrap());
        }
    });
    for message in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "protocolVersion": "2024-11-05", "capabilities": {},
                            "clientInfo": { "name": "t", "version": "0" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    ] {
        writeln!(stdin, "{message}").unwrap();
    }
    for id in [1, 2] {
        let Ok(reply) = rx.recv_timeout(PROMPT) else {
            let frames: Vec<String> = seen.try_iter().collect();
            panic!("no reply to MCP request {id} within {PROMPT:?}; the app received {frames:?}");
        };
        assert_eq!(reply["id"], id, "{reply}");
        let result = &reply["result"];
        if id == 1 {
            assert_eq!(result["protocolVersion"], "2024-11-05", "{reply}");
            assert_eq!(result["serverInfo"]["name"], "hew-cli", "{reply}");
            assert!(result["instructions"].as_str().is_some(), "{reply}");
        } else {
            let names: Vec<&str> = result["tools"]
                .as_array()
                .unwrap_or_else(|| panic!("tools is not an array: {reply}"))
                .iter()
                .filter_map(|t| t["name"].as_str())
                .collect();
            for tool in ["hew_describe_scene", "hew_query", "hew_transact"] {
                assert!(names.contains(&tool), "{tool} missing from {names:?}");
            }
        }
    }
}

fn handshake_messages() -> [Value; 3] {
    [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "protocolVersion": "2024-11-05", "capabilities": {},
                            "clientInfo": { "name": "t", "version": "0" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    ]
}

fn stdout_frames(running: &mut Running) -> mpsc::Receiver<Value> {
    let stdout = running.child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(serde_json::from_str::<Value>(&line).unwrap());
        }
    });
    rx
}

/// A client that listed tools while the session was still being built got
/// the protocol-1 catalog; it must be told when the full one is ready.
#[test]
fn a_catalog_listed_early_is_followed_by_list_changed() {
    let (mut running, _seen) = start_with("changed", usize::MAX, Duration::from_secs(3), false);
    let mut stdin = running.child.stdin.take().unwrap();
    let rx = stdout_frames(&mut running);
    for message in handshake_messages() {
        writeln!(stdin, "{message}").unwrap();
    }
    let init = rx.recv_timeout(PROMPT).expect("initialize reply");
    assert_eq!(
        init["result"]["capabilities"]["tools"]["listChanged"], true,
        "{init}"
    );
    let list = rx.recv_timeout(PROMPT).expect("tools/list reply");
    assert_eq!(list["id"], 2, "{list}");
    let note = rx
        .recv_timeout(PROMPT)
        .expect("a list_changed notification");
    assert_eq!(note["method"], "notifications/tools/list_changed", "{note}");
    assert!(note.get("id").is_none(), "{note}");
}

/// A session that dies after the handshake grace, with the client then
/// closing stdin, still ends the process with its reason.
#[test]
fn a_session_dying_after_the_grace_fails_the_process() {
    let (mut running, _seen) = start_with("late-death", 0, Duration::from_secs(3), true);
    let mut stdin = running.child.stdin.take().unwrap();
    let rx = stdout_frames(&mut running);
    for message in handshake_messages() {
        writeln!(stdin, "{message}").unwrap();
    }
    for _ in 0..2 {
        rx.recv_timeout(PROMPT).expect("early reply");
    }
    drop(stdin);
    let status = running.child.wait().unwrap();
    let mut stderr = String::new();
    std::io::Read::read_to_string(&mut running.child.stderr.take().unwrap(), &mut stderr).unwrap();
    assert_eq!(status.code(), Some(1), "stderr: {stderr}");
    assert!(stderr.contains("hew-cli mcp --live"), "stderr: {stderr}");
}

/// A `tools/list` with no id is a notification: it gets no reply and must
/// not hold up the requests behind it.
#[test]
fn an_id_less_early_request_does_not_stall() {
    let (mut running, _seen) = start("idless", 0);
    let mut stdin = running.child.stdin.take().unwrap();
    let rx = stdout_frames(&mut running);
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "method": "tools/list" })
    )
    .unwrap();
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/list" })
    )
    .unwrap();
    let reply = rx
        .recv_timeout(PROMPT)
        .expect("reply to the request with an id");
    assert_eq!(reply["id"], 7, "{reply}");
}

#[test]
fn the_handshake_does_not_wait_for_a_silent_hello() {
    handshake_is_prompt("hello", 0);
}

#[test]
fn the_handshake_does_not_wait_for_a_silent_attach() {
    handshake_is_prompt("attach", 1);
}

#[test]
fn the_handshake_does_not_wait_for_silent_capabilities() {
    handshake_is_prompt("capabilities", 2);
}

#[test]
fn the_handshake_does_not_wait_for_a_silent_subscribe() {
    handshake_is_prompt("subscribe", 3);
}
