//! `--live` (docs/agents/HEW_API.md §11.2, §12): the client side of the local
//! socket transport. `hew-cli` never listens — it discovers a running
//! desktop instance's discovery file, connects, sends the mandatory
//! token-bearing `hew.meta.hello` as the very first wire frame, and from
//! then on forwards whatever envelope the headless (embedded) path would
//! otherwise have dispatched locally.
//!
//! This module owns exactly three things: discovery (finding and
//! validating `<runtime-dir>/hew/instance-*.json`), the newline-delimited
//! JSON-RPC transport (a Unix domain socket on macOS/Linux; a named pipe
//! on Windows — `crates/hew-cli`'s only Windows-specific dependency,
//! `windows-sys`, lives entirely behind this module's `#[cfg(windows)]`
//! transport, target-gated in Cargo.toml so other platforms gain nothing),
//! and `--launch` (spawning a desktop instance and polling for it).

use api::{DispatchOutcome, Grant, Request, RequestId, Response};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a raw socket connect is allowed to take (docs/agents/HEW_API.md §12
/// implies this is a client concern; connecting to a local Unix socket is
/// normally instantaneous, so this mostly guards against a wedged/never-
/// accepting listener).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long one request is allowed to wait for its reply. Above the app's
/// own 60 s per-frame clock, because that clock restarts while a request
/// waits behind running plugin commands (docs/agents/PLUGINS.md
/// "Compounds"): the request waits its turn first, and the app answers a
/// timeout itself when one is due.
const REPLY_TIMEOUT: Duration = Duration::from_secs(120);
/// How long `--launch` waits for the newly spawned instance to appear, and
/// goes on retrying a `hello` that fails.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);
/// The longest a whole `--launch` takes: [`LAUNCH_TIMEOUT`] plus the 60 s
/// the app gives its first window to take a `hello`, so one sent in time is
/// waited for.
const LAUNCH_LIMIT: Duration = Duration::from_secs(90);

/// `--live [--launch] [--instance <pid>]`, parsed once in `main.rs` and
/// threaded through to whichever subcommand needs it.
#[derive(Debug, Clone, Default)]
pub struct LiveOptions {
    pub launch: bool,
    pub instance: Option<u32>,
    /// `--document <ref>`: attach to this open document (id, path, label,
    /// or title — `hew.meta.documents` lists them) instead of the app's
    /// front window.
    pub document: Option<String>,
}

/// One discovery file's contents (docs/agents/HEW_API.md §11.2): the socket path,
/// a per-launch token, the app's pid, and its version — parsed leniently,
/// ignoring unknown fields (§4.1's posture applied to discovery too).
#[derive(Debug, Clone)]
pub struct Instance {
    pub socket: String,
    pub token: String,
    pub pid: u32,
    pub version: String,
    /// The discovery file's own path — kept only so a caller could, in
    /// principle, act on it; discovery itself already deletes stale files
    /// as it finds them.
    pub file: PathBuf,
}

/// Everything that can go wrong finding, launching, or talking to a live
/// instance. Every variant's `Display` is a complete, user-facing
/// explanation — callers just `eprintln!("hew-cli ...: {e}")`.
#[derive(Debug)]
pub enum LiveError {
    Io(String),
    Timeout(String),
    Protocol(String),
    /// The remote's `hello` itself answered an error (bad protocol version,
    /// bad token, etc.) — carries its message.
    HelloRefused(String),
    /// No dependency-free transport exists on this platform yet.
    Unsupported(String),
    /// The connection closed before a reply arrived.
    Closed,
    NoInstances,
    Ambiguous(Vec<Instance>),
    InstanceNotFound(u32),
    LaunchFailed(String),
}

impl std::fmt::Display for LiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LiveError::Io(msg) | LiveError::Timeout(msg) | LiveError::Protocol(msg) => {
                write!(f, "{msg}")
            }
            LiveError::HelloRefused(msg) => write!(f, "the running instance refused hello: {msg}"),
            LiveError::Unsupported(msg) => write!(f, "{msg}"),
            LiveError::Closed => write!(f, "the connection closed before a reply arrived"),
            LiveError::NoInstances => write!(
                f,
                "no running Hew instance was found. Start Hew and try again, or pass --launch to start it automatically."
            ),
            LiveError::Ambiguous(instances) => {
                writeln!(
                    f,
                    "multiple Hew instances are running; pass --instance <pid> to pick one:"
                )?;
                for (i, inst) in instances.iter().enumerate() {
                    let sep = if i + 1 == instances.len() { "" } else { "\n" };
                    write!(f, "  pid {} — version {}{sep}", inst.pid, inst.version)?;
                }
                Ok(())
            }
            LiveError::InstanceNotFound(pid) => {
                write!(f, "no running Hew instance has pid {pid}")
            }
            LiveError::LaunchFailed(msg) => write!(f, "--launch failed: {msg}"),
        }
    }
}

impl LiveError {
    fn io(e: std::io::Error) -> LiveError {
        LiveError::Io(e.to_string())
    }
}

// ------------------------------------------------------------- discovery

/// The runtime directory files live under (docs/agents/HEW_API.md §11.2):
/// `$XDG_RUNTIME_DIR` (falling back to `/tmp`) on Linux, `~/Library/
/// Application Support/Hew/run` on macOS, `%LOCALAPPDATA%\Hew\run` on
/// Windows — or `HEW_RUNTIME_DIR`, an env override honored on every
/// platform as a test/dev hook (never a real deployment path).
pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("HEW_RUNTIME_DIR") {
        return PathBuf::from(dir);
    }
    platform_runtime_dir()
}

#[cfg(target_os = "macos")]
fn platform_runtime_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    home.join("Library/Application Support/Hew/run")
}

#[cfg(target_os = "windows")]
fn platform_runtime_dir() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    local.join("Hew").join("run")
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // §11.2 names only $XDG_RUNTIME_DIR, which is unset on plenty
            // of real Linux logins (ssh without a systemd session). A bare
            // /tmp/hew would be world-writable — any local user could
            // create it first and plant a discovery file pointing at their
            // own socket, and every envelope this client forwards would go
            // to them. The fallback is per-uid, and `owned_by_us` rejects
            // a directory or file that is not ours regardless.
            PathBuf::from(format!("/tmp/hew-run-{}", current_uid()))
        })
}

/// This process's effective uid, without a `libc` dependency: create a
/// probe file in the temp dir and read back the owner the kernel stamped
/// on it. Cached, so the probe happens at most once per process.
#[cfg(unix)]
fn current_uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    use std::sync::OnceLock;
    static UID: OnceLock<u32> = OnceLock::new();
    *UID.get_or_init(|| {
        let mut name = format!("hew-uid-probe-{}", std::process::id());
        for attempt in 0..8 {
            let probe = std::env::temp_dir().join(&name);
            // `create_new`: a file or link already at this guessable name
            // is neither written through nor trusted for its owner.
            match std::fs::File::create_new(&probe) {
                Ok(file) => {
                    let uid = file.metadata().map(|m| m.uid()).unwrap_or(0);
                    let _ = std::fs::remove_file(&probe);
                    return uid;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let nanos = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    name = format!("hew-uid-probe-{}-{attempt}-{nanos}", std::process::id());
                }
                Err(_) => break,
            }
        }
        0
    })
}

/// Whether `path` exists and belongs to this user — the check that makes
/// a discovery entry trustworthy. §11.2's guarantee that no other user on
/// the machine can drive a document rests on the discovery directory and
/// its files being ours; anything else is another user's plant, and the
/// token inside it authenticates us TO THEM, not them to us.
#[cfg(unix)]
fn owned_by_us(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).is_ok_and(|m| m.uid() == current_uid())
}

/// Whether a discovery `socket` field is the strictly local, non-UNC pipe
/// name shape `\\.\pipe\<name>` this transport ever publishes — pure
/// string logic, so (unlike [`is_under_real_local_appdata`]) it is
/// defined unconditionally and its test runs on every platform, not only
/// Windows. Adversarial review found the Windows client trusting the
/// `socket` field verbatim: without this check, a discovery file (planted
/// by another local user, or by anything that can write under this
/// user's own `%LOCALAPPDATA%`) naming `\\attacker-host\pipe\x` would
/// have this client dial a REMOTE machine and hand it every envelope it
/// forwards — `\\.\` is the only host segment this transport's own
/// server (`shells/tauri/src-tauri/src/live.rs`'s `pipe_name`) ever
/// writes, so anything else is rejected outright, no allowlist of
/// "known-safe" remote hosts needed.
#[allow(dead_code)]
fn is_local_pipe_path(socket: &str) -> bool {
    let Some(rest) = socket.strip_prefix(r"\\.\pipe\") else {
        return false;
    };
    // A pipe's name is a single flat component in the pipe filesystem
    // namespace — it has no meaningful `..`/`/`/`\` segments the way a
    // real filesystem path might. Rejecting them outright (rather than
    // relying on the pipe namespace simply not interpreting them) means
    // this check does not depend on that namespace never growing
    // redirection semantics.
    !rest.is_empty() && !rest.contains(['\\', '/', '\0'])
}

/// Windows has no single-syscall uid-style ownership check this client
/// can use without a heavier windows-sys footprint
/// (`GetNamedSecurityInfoW` + SID comparison) than the rest of this
/// transport otherwise needs, so `path` is validated by KIND instead of
/// by a literal ownership query:
///
/// - A pipe name (`\\.\pipe\...`, the only shape the `socket` field ever
///   holds on Windows): [`is_local_pipe_path`] — rejects every UNC form
///   except the strictly local one, defeating a discovery entry that
///   names a remote pipe.
/// - Anything else (the runtime directory or an `instance-*.json` file,
///   both real filesystem paths): [`is_under_real_local_appdata`] —
///   confirms the path, once every symlink/junction in it is resolved,
///   still lies under this process's own `%LOCALAPPDATA%`.
///
/// What this does NOT check, honestly: the discretionary ACL on the
/// runtime directory or its files (unix's actual uid-ownership
/// equivalent) — a `%LOCALAPPDATA%` an administrator has made writable
/// to other users would not be caught here. See this module's residual-
/// gap note and docs/agents/HEW_API.md §11.2 for the same caveat stated for
/// readers of the spec.
#[cfg(windows)]
fn owned_by_us(path: &Path) -> bool {
    let s = path.to_string_lossy();
    if s.starts_with(r"\\") {
        return is_local_pipe_path(&s);
    }
    is_under_real_local_appdata(path)
}

/// Confirms `path`, once symlinks/junctions are resolved, genuinely lies
/// under this process's own `%LOCALAPPDATA%` — see [`owned_by_us`]'s doc
/// comment for what this check does and does not stand in for.
/// `std::fs::canonicalize` on Windows resolves every reparse point along
/// the way (`GetFinalPathNameByHandleW`), so this also defeats a
/// directory anywhere in the chain being a junction/symlink planted to
/// redirect an otherwise plausible-looking path elsewhere. A path that
/// does not exist (or `%LOCALAPPDATA%` itself being unset) cannot be
/// resolved at all and is treated as untrusted rather than assumed safe.
#[cfg(windows)]
fn is_under_real_local_appdata(path: &Path) -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return false;
    };
    let Ok(local_real) = std::fs::canonicalize(&local) else {
        return false;
    };
    let Ok(path_real) = std::fs::canonicalize(path) else {
        return false;
    };
    path_real.starts_with(&local_real)
}

#[cfg(not(any(unix, windows)))]
fn owned_by_us(_path: &Path) -> bool {
    true
}

/// `<runtime-dir>/hew`, the directory discovery files actually live in
/// (docs/agents/HEW_API.md §11.2).
fn instances_dir() -> PathBuf {
    runtime_dir().join("hew")
}

/// Enumerates every `instance-*.json` file under [`instances_dir`],
/// validate-then-use (§11.2): parses leniently, confirms the pid is
/// alive, and — for any file whose pid is dead — deletes it (a single
/// `std::fs::remove_file`, never a directory sweep) before moving on.
/// A missing directory or an unreadable/malformed file is silently
/// skipped, not an error: discovery finding nothing is the normal case
/// when no app is running.
pub fn discover() -> Vec<Instance> {
    discover_in(&instances_dir())
}

/// [`discover`]'s logic against an explicit directory — split out so
/// tests can point it at a fixture directory directly, independent of
/// `HEW_RUNTIME_DIR`/env-var races between parallel tests.
fn discover_in(dir: &Path) -> Vec<Instance> {
    // A discovery directory owned by someone else is not ours to trust —
    // and must not be swept either (deleting inside it is their business,
    // not ours). Treat it as "no instances".
    if !owned_by_us(dir) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !(name.starts_with("instance-") && name.ends_with(".json")) {
            continue;
        }
        if !owned_by_us(&path) {
            // Another user's file inside our directory (possible if the
            // directory's permissions were ever loose): never trusted,
            // never deleted.
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let (Some(socket), Some(token), Some(pid), Some(version)) = (
            value.get("socket").and_then(Value::as_str),
            value.get("token").and_then(Value::as_str),
            value.get("pid").and_then(Value::as_u64),
            value.get("version").and_then(Value::as_str),
        ) else {
            // Missing a required field — not a shape this discovery
            // protocol produces; leave it alone rather than guess.
            continue;
        };
        let pid = pid as u32;
        if !is_pid_alive(pid) {
            // Stale: the process that wrote this file is gone. Delete it
            // AND the socket it named, when that socket sits in this same
            // directory and is ours — otherwise deleting only the JSON
            // orphans the socket file permanently, since nothing else
            // knows the pairing once the entry is gone.
            let sock = Path::new(socket);
            if sock.parent() == Some(dir) && owned_by_us(sock) {
                let _ = std::fs::remove_file(sock);
            }
            let _ = std::fs::remove_file(&path);
            continue;
        }
        // The socket path comes off disk, so it is untrusted input: honor
        // it only when the socket it names is OURS. Path containment would
        // be the cruder version of this check; ownership is the property
        // that actually matters, since connecting to another user's socket
        // is what hands them every envelope this client forwards. Checked
        // AFTER the staleness sweep above, so a dead entry is still
        // cleaned up no matter what its socket field points at.
        if !owned_by_us(Path::new(socket)) {
            continue;
        }
        found.push(Instance {
            socket: socket.to_string(),
            token: token.to_string(),
            pid,
            version: version.to_string(),
            file: path,
        });
    }
    found.sort_by_key(|i| i.pid);
    found
}

#[cfg(unix)]
fn is_pid_alive(pid: u32) -> bool {
    // `kill -0` sends no signal; it just probes whether the pid exists and
    // is ours to signal — the standard std-only liveness check on unix.
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// `OpenProcess` with the narrowest right that still answers liveness
/// (`PROCESS_QUERY_LIMITED_INFORMATION` needs no special privilege, even
/// against a process owned by another user) plus `GetExitCodeProcess`,
/// rather than shelling out to `tasklist` and string-matching its NUL-
/// padded, locale-dependent table output. A pid this process cannot even
/// open (permission denied, or it never existed) is treated as dead — the
/// same "any failure means not alive" posture the unix `kill -0` check
/// takes, so a discovery entry this process cannot positively confirm is
/// never trusted either way.
#[cfg(windows)]
fn is_pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        ok != 0 && exit_code == STILL_ACTIVE as u32
    }
}

/// Picks one instance per `--instance <pid>` (or, absent that, requires
/// there to be exactly one candidate).
fn select(mut instances: Vec<Instance>, want_pid: Option<u32>) -> Result<Instance, LiveError> {
    if let Some(pid) = want_pid {
        return instances
            .into_iter()
            .find(|i| i.pid == pid)
            .ok_or(LiveError::InstanceNotFound(pid));
    }
    if instances.len() > 1 {
        return Err(LiveError::Ambiguous(instances));
    }
    instances.pop().ok_or(LiveError::NoInstances)
}

// -------------------------------------------------------------- transport

/// One line off the wire, sorted: a frame with no `id` member is a
/// server-originated notification (docs/agents/HEW_API.md §4.5), which
/// `send_receive` keeps aside instead of taking it for a reply; anything
/// else is a reply.
fn classify_line(line: &str) -> Result<Result<Response, Value>, LiveError> {
    let value: Value = serde_json::from_str(line.trim_end())
        .map_err(|e| LiveError::Protocol(format!("decoding reply: {e}")))?;
    if value.as_object().is_some_and(|o| !o.contains_key("id")) {
        return Ok(Err(value));
    }
    serde_json::from_value(value)
        .map(Ok)
        .map_err(|e| LiveError::Protocol(format!("decoding reply: {e}")))
}

/// A reply whose id is not the one just sent means the far side
/// desynchronized (a timed-out dispatch whose late answer arrived after we
/// moved on). Accepting it would hand the caller another command's result
/// under its own id, so it is refused instead.
fn check_reply_id(request: &Request, response: &Response) -> Result<(), LiveError> {
    if request.id.is_some() && response.id != request.id {
        return Err(LiveError::Protocol(format!(
            "reply id {:?} does not match request id {:?} — the connection desynchronized",
            response.id, request.id
        )));
    }
    Ok(())
}

/// The requests this connection stopped waiting for. Their replies may
/// still arrive, so they are recognised by id and dropped, and no later
/// request goes out under one of those ids (callers reuse ids).
#[derive(Default)]
struct Abandoned {
    ids: Vec<RequestId>,
    renamed: u64,
}

impl Abandoned {
    /// The request to put on the wire for `request`: itself, or a copy
    /// under a fresh id when its own is still owed a reply.
    fn outgoing<'a>(&mut self, request: &'a Request) -> std::borrow::Cow<'a, Request> {
        match &request.id {
            Some(id) if self.ids.contains(id) => {
                self.renamed += 1;
                let mut renamed = request.clone();
                renamed.id = Some(RequestId::Text(format!("hew-cli-retry-{}", self.renamed)));
                std::borrow::Cow::Owned(renamed)
            }
            _ => std::borrow::Cow::Borrowed(request),
        }
    }

    /// Whether `response` answers a request given up on; it is owed no more.
    fn late(&mut self, response: &Response) -> bool {
        let Some(i) = self
            .ids
            .iter()
            .position(|id| Some(id) == response.id.as_ref())
        else {
            return false;
        };
        self.ids.remove(i);
        true
    }

    fn give_up(&mut self, request: &Request) {
        self.ids.extend(request.id.clone());
    }
}

/// One frame read by `read_frame`, parsed.
fn parse_frame(line: &str) -> Result<Value, LiveError> {
    serde_json::from_str(line.trim_end())
        .map_err(|e| LiveError::Protocol(format!("decoding a frame: {e}")))
}

#[cfg(unix)]
mod transport {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixDatagram, UnixStream};

    pub struct RawConn {
        stream: UnixStream,
        reader: BufReader<UnixStream>,
        /// Notifications read while waiting for a reply, oldest first.
        events: Vec<Value>,
        /// The bytes of a line a timed-out read left unfinished: the next
        /// read continues it rather than starting mid-frame.
        partial: Vec<u8>,
        abandoned: Abandoned,
    }

    impl RawConn {
        pub fn connect(instance: &Instance) -> Result<RawConn, LiveError> {
            let stream = connect_with_timeout(&instance.socket, CONNECT_TIMEOUT)?;
            stream
                .set_read_timeout(Some(REPLY_TIMEOUT))
                .map_err(LiveError::io)?;
            stream
                .set_write_timeout(Some(REPLY_TIMEOUT))
                .map_err(LiveError::io)?;
            let reader_half = stream.try_clone().map_err(LiveError::io)?;
            Ok(RawConn {
                stream,
                reader: BufReader::new(reader_half),
                events: Vec::new(),
                partial: Vec::new(),
                abandoned: Abandoned::default(),
            })
        }

        /// A connection over an already-open stream (tests).
        #[cfg(test)]
        pub(crate) fn from_stream(stream: UnixStream) -> RawConn {
            let reader_half = stream.try_clone().expect("clone the test stream");
            RawConn {
                stream,
                reader: BufReader::new(reader_half),
                events: Vec::new(),
                partial: Vec::new(),
                abandoned: Abandoned::default(),
            }
        }

        /// Takes every notification already readable without waiting
        /// (beyond a millisecond per frame), with those `send_receive` set
        /// aside. Only between requests: any frame read here is a
        /// notification, and one carrying an id (a stray late reply) is
        /// dropped.
        pub fn poll_events(&mut self) -> Vec<Value> {
            let mut events = self.take_events();
            while self.bytes_waiting() {
                let Ok(frame) = self.read_frame(Some(Duration::from_millis(1))) else {
                    break;
                };
                if frame.as_object().is_some_and(|o| !o.contains_key("id")) {
                    events.push(frame);
                }
            }
            events
        }

        /// Whether a read would find bytes (or the end of the stream)
        /// without waiting. A timed read on an idle socket sleeps until the
        /// kernel timer fires, which is a whole scheduler tick; this check
        /// flips the socket non-blocking just long enough to fill the
        /// reader's buffer, so an idle socket costs one failed `recv`.
        /// Bytes already buffered, or a half-read line, count as waiting.
        fn bytes_waiting(&mut self) -> bool {
            if !self.reader.buffer().is_empty() || !self.partial.is_empty() {
                return true;
            }
            if self.stream.set_nonblocking(true).is_err() {
                // Cannot probe: fall back to the timed read.
                return true;
            }
            let ready = match self.reader.fill_buf() {
                Ok(_) => true,
                Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
            };
            if self.stream.set_nonblocking(false).is_err() {
                // A socket stuck non-blocking would turn every later read
                // into a false timeout and cut large writes short. Close it
                // so the next read reports the connection as gone instead.
                let _ = self.stream.shutdown(std::net::Shutdown::Both);
                return true;
            }
            ready
        }

        /// Whether the app has closed its end, asked without waiting.
        pub fn hung_up(&mut self) -> bool {
            if !self.reader.buffer().is_empty() || !self.partial.is_empty() {
                return false;
            }
            if self.stream.set_nonblocking(true).is_err() {
                return false;
            }
            let gone = match self.reader.fill_buf() {
                Ok(bytes) => bytes.is_empty(),
                Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
            };
            if self.stream.set_nonblocking(false).is_err() {
                let _ = self.stream.shutdown(std::net::Shutdown::Both);
                return true;
            }
            gone
        }

        /// Writes one newline-delimited JSON-RPC frame and blocks for its
        /// reply, also one line. Notifications that arrive first are kept
        /// for [`RawConn::take_events`]; the reply clock covers the whole
        /// wait.
        pub fn send_receive(&mut self, request: &Request) -> Result<Response, LiveError> {
            self.send_receive_by(request, Instant::now() + REPLY_TIMEOUT)
        }

        /// [`RawConn::send_receive`] with the reply due by `deadline`.
        pub fn send_receive_by(
            &mut self,
            request: &Request,
            deadline: Instant,
        ) -> Result<Response, LiveError> {
            let outgoing = self.abandoned.outgoing(request);
            let mut line = serde_json::to_string(outgoing.as_ref())
                .map_err(|e| LiveError::Protocol(format!("encoding request: {e}")))?;
            line.push('\n');
            self.stream
                .write_all(line.as_bytes())
                .and_then(|()| self.stream.flush())
                .map_err(write_error)?;

            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    self.abandoned.give_up(&outgoing);
                    return Err(LiveError::Timeout(format!(
                        "waiting for a reply timed out after {REPLY_TIMEOUT:?}"
                    )));
                }
                let line = match self.read_line(Some(remaining)) {
                    Ok(line) => line,
                    Err(e) => {
                        if matches!(e, LiveError::Timeout(_)) {
                            self.abandoned.give_up(&outgoing);
                        }
                        return Err(e);
                    }
                };
                match classify_line(&line)? {
                    Err(event) => self.events.push(event),
                    Ok(mut response) => {
                        if self.abandoned.late(&response) {
                            continue;
                        }
                        check_reply_id(&outgoing, &response)?;
                        response.id.clone_from(&request.id);
                        return Ok(response);
                    }
                }
            }
        }

        /// Reads one line, any frame, waiting at most `timeout` (`None`
        /// waits forever).
        pub fn read_frame(&mut self, timeout: Option<Duration>) -> Result<Value, LiveError> {
            let line = self.read_line(timeout)?;
            parse_frame(&line)
        }

        /// The notifications `send_receive` set aside, oldest first.
        pub fn take_events(&mut self) -> Vec<Value> {
            std::mem::take(&mut self.events)
        }

        /// One whole line. Bytes read before a timeout stay in `partial`
        /// for the next call. A zero timeout waits the shortest time the
        /// socket allows (a zero socket timeout is refused).
        fn read_line(&mut self, timeout: Option<Duration>) -> Result<String, LiveError> {
            let timeout = timeout.map(|t| t.max(Duration::from_micros(1)));
            // macOS refuses to set a timeout on a socket whose peer has
            // closed (EINVAL). Read anyway: a closed peer reads as end of
            // stream, which is the `Closed` answer below.
            match self.stream.set_read_timeout(timeout) {
                Err(e) if e.kind() != std::io::ErrorKind::InvalidInput => {
                    return Err(LiveError::io(e));
                }
                _ => {}
            }
            let read = self.reader.read_until(b'\n', &mut self.partial);
            // Back to the default, so nothing else inherits a forever wait.
            let _ = self.stream.set_read_timeout(Some(REPLY_TIMEOUT));
            read.map_err(|e| {
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) {
                    LiveError::Timeout(format!(
                        "waiting for a reply timed out after {REPLY_TIMEOUT:?}"
                    ))
                } else {
                    LiveError::io(e)
                }
            })?;
            if self.partial.last() != Some(&b'\n') {
                // End of stream, mid-line or not.
                self.partial.clear();
                return Err(LiveError::Closed);
            }
            let line = std::mem::take(&mut self.partial);
            String::from_utf8(line)
                .map_err(|e| LiveError::Protocol(format!("a frame was not valid UTF-8: {e}")))
        }
    }

    /// A failed request write, mapped as the Windows transport maps it: a
    /// write that hit the socket's write timeout is a [`LiveError::Timeout`],
    /// the peer's close is [`LiveError::Closed`], anything else is I/O.
    fn write_error(e: std::io::Error) -> LiveError {
        match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => LiveError::Timeout(
                format!("writing a request timed out after {REPLY_TIMEOUT:?}"),
            ),
            std::io::ErrorKind::BrokenPipe => LiveError::Closed,
            _ => LiveError::io(e),
        }
    }

    /// Whether `socket` is a socket file nothing is bound to any more, as
    /// after a crash. Asked with a datagram socket, which the app's stream
    /// listener turns away (wrong type) without seeing a connection.
    /// Anything that is not a socket, or any other failure, answers no.
    pub fn is_gone(socket: &str) -> bool {
        use std::io::ErrorKind::ConnectionRefused;
        use std::os::unix::fs::FileTypeExt;
        std::fs::metadata(socket).is_ok_and(|m| m.file_type().is_socket())
            && UnixDatagram::unbound()
                .and_then(|probe| probe.connect(socket))
                .is_err_and(|e| e.kind() == ConnectionRefused)
    }

    /// A local Unix domain socket connect is normally instantaneous — no
    /// network handshake — but `std::os::unix::net::UnixStream` has no
    /// `connect_timeout`, so a background thread plus a bounded channel
    /// receive gives the 5s bound the spec calls for without adding a
    /// dependency.
    fn connect_with_timeout(path: &str, timeout: Duration) -> Result<UnixStream, LiveError> {
        let (tx, rx) = std::sync::mpsc::channel();
        let owned_path = path.to_string();
        std::thread::spawn(move || {
            let _ = tx.send(UnixStream::connect(&owned_path));
        });
        match rx.recv_timeout(timeout) {
            Ok(Ok(stream)) => Ok(stream),
            Ok(Err(e)) => Err(LiveError::Io(format!("connecting to {path}: {e}"))),
            Err(_) => Err(LiveError::Timeout(format!(
                "connecting to {path} timed out after {timeout:?}"
            ))),
        }
    }
}

#[cfg(windows)]
mod transport {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_NO_DATA,
        ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY, ERROR_PIPE_NOT_CONNECTED, FALSE, GENERIC_READ,
        GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE, TRUE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile,
        SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
    };
    use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows_sys::Win32::System::Pipes::{PeekNamedPipe, WaitNamedPipeW};
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// How one overlapped operation ended without transferring bytes.
    enum IoEnd {
        /// Its bound ran out; it was cancelled and waited for.
        TimedOut,
        /// The far end closed (`ERROR_BROKEN_PIPE`).
        Closed,
        /// Any other Win32 error.
        Failed(u32),
    }

    /// The pipe, opened overlapped (`FILE_FLAG_OVERLAPPED`), and the one
    /// manual-reset event its operations wait on. Overlapped so that a
    /// read has a real bound: a timed-out read is cancelled with
    /// `CancelIoEx` and waited for, which leaves the handle clean for the
    /// next write, so [`RawConn::poll_events`] can read between requests
    /// the way the unix transport does. The connection is used from one
    /// thread, one operation at a time, and every operation is finished
    /// (or cancelled and finished) before the call that started it
    /// returns, so nothing is ever pending at drop.
    pub struct RawConn {
        handle: HANDLE,
        event: HANDLE,
        /// Bytes already pulled off the pipe but not yet consumed as a
        /// complete line — a named pipe `HANDLE` has no built-in line
        /// buffering the way `BufReader<UnixStream>` gets for free on the
        /// unix transport, so this module provides the same thing by hand.
        /// A timed-out read leaves a partial frame here for the next read.
        leftover: Vec<u8>,
        /// Notifications read while waiting for a reply, oldest first.
        events: Vec<Value>,
        abandoned: Abandoned,
    }

    // SAFETY: `HANDLE` is a raw pointer type only to the compiler; both
    // handles are process-wide kernel objects that any thread may use. The
    // connection has one owner at a time and is never shared (every method
    // takes `&mut self`), so moving it to another thread, as `run_stdio`
    // does to build a live session off the main thread, is sound.
    unsafe impl Send for RawConn {}

    impl Drop for RawConn {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.event);
                CloseHandle(self.handle);
            }
        }
    }

    impl RawConn {
        /// Opens the pipe named by `instance.socket` (the discovery file's
        /// `socket` field doubles as the connect string on every platform —
        /// here it is `\\.\pipe\hew-<pid>`, not a filesystem path). Bounded
        /// by [`CONNECT_TIMEOUT`]: `CreateFileW` fails immediately with
        /// `ERROR_PIPE_BUSY` when every server-side instance is already
        /// serving a client — retried via `WaitNamedPipeW`'s native timeout
        /// until the deadline, the standard Windows named-pipe client
        /// pattern. `ERROR_FILE_NOT_FOUND` (the pipe does not exist, or no
        /// longer does) is NOT retried: unix's equivalent connect against a
        /// missing socket path fails immediately rather than waiting out
        /// the full timeout, and a vanished instance is exactly as
        /// unrecoverable here — stalling [`CONNECT_TIMEOUT`] on it would
        /// only make the caller wait longer to learn what is already known.
        /// `--launch`'s own retry loop (`launch_and_wait`, a layer above
        /// this one) is what actually needs to tolerate a not-yet-existing
        /// pipe during startup, and it already polls `discover()` +
        /// `connect` from scratch rather than looping inside a single
        /// `connect` call.
        ///
        /// The SQOS flags (`SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`)
        /// on `CreateFileW`'s `dwFlagsAndAttributes` cap the impersonation
        /// level the server side (`shells/tauri/src-tauri/src/live.rs`) is
        /// granted over this connecting thread's security context to
        /// "identify" — without them, `CreateFileW` defaults to the more
        /// permissive `SecurityImpersonation` level, letting the pipe
        /// server impersonate this client's full token rather than merely
        /// read its identity.
        pub fn connect(instance: &Instance) -> Result<RawConn, LiveError> {
            let name = wide(&instance.socket);
            let deadline = Instant::now() + CONNECT_TIMEOUT;
            loop {
                let handle = unsafe {
                    CreateFileW(
                        name.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        0,
                        ptr::null_mut(),
                        OPEN_EXISTING,
                        FILE_ATTRIBUTE_NORMAL
                            | FILE_FLAG_OVERLAPPED
                            | SECURITY_SQOS_PRESENT
                            | SECURITY_IDENTIFICATION,
                        ptr::null_mut(),
                    )
                };
                if handle != INVALID_HANDLE_VALUE {
                    // Manual reset: `GetOverlappedResult` waits on it, and
                    // each `ReadFile`/`WriteFile` resets it as it starts.
                    let event = unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) };
                    if event.is_null() {
                        let err = std::io::Error::last_os_error();
                        unsafe { CloseHandle(handle) };
                        return Err(LiveError::io(err));
                    }
                    return Ok(RawConn {
                        handle,
                        event,
                        leftover: Vec::new(),
                        events: Vec::new(),
                        abandoned: Abandoned::default(),
                    });
                }
                let err = unsafe { GetLastError() };
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(LiveError::Timeout(format!(
                        "connecting to {} timed out after {CONNECT_TIMEOUT:?}",
                        instance.socket
                    )));
                }
                if err == ERROR_PIPE_BUSY {
                    let wait_ms = remaining.as_millis().min(u128::from(u32::MAX)) as u32;
                    unsafe { WaitNamedPipeW(name.as_ptr(), wait_ms) };
                    continue;
                }
                // `ERROR_FILE_NOT_FOUND` (and everything else) fails
                // immediately, matching unix's connect against a missing
                // socket path — see this function's doc comment on why a
                // vanished instance is not retried here.
                return Err(LiveError::io(std::io::Error::from_raw_os_error(err as i32)));
            }
        }

        /// Takes every notification already readable without waiting
        /// (beyond a millisecond per frame), with those `send_receive` set
        /// aside. Only between requests: any frame read here is a
        /// notification, and one carrying an id (a stray late reply) is
        /// dropped. The same as the unix transport's.
        pub fn poll_events(&mut self) -> Vec<Value> {
            let mut events = self.take_events();
            while self.bytes_waiting() {
                let Ok(frame) = self.read_frame(Some(Duration::from_millis(1))) else {
                    break;
                };
                if frame.as_object().is_some_and(|o| !o.contains_key("id")) {
                    events.push(frame);
                }
            }
            events
        }

        /// Whether a read would find bytes (or a broken pipe to report)
        /// without waiting. A timed overlapped read on an idle pipe waits
        /// out its timeout on a coarse timer, so the idle case is answered
        /// by `PeekNamedPipe` instead, which never blocks. Bytes already
        /// held, or any failure to peek, count as waiting: the read below
        /// then decides.
        fn bytes_waiting(&mut self) -> bool {
            if !self.leftover.is_empty() {
                return true;
            }
            let mut available: u32 = 0;
            // SAFETY: a valid pipe handle and one valid out pointer; the
            // others are documented as optional.
            let ok = unsafe {
                PeekNamedPipe(
                    self.handle,
                    ptr::null_mut(),
                    0,
                    ptr::null_mut(),
                    &mut available,
                    ptr::null_mut(),
                )
            };
            ok == 0 || available > 0
        }

        /// Whether the app has closed its end, asked without waiting.
        pub fn hung_up(&mut self) -> bool {
            if !self.leftover.is_empty() {
                return false;
            }
            let mut available: u32 = 0;
            // SAFETY: as in `bytes_waiting`.
            let ok = unsafe {
                PeekNamedPipe(
                    self.handle,
                    ptr::null_mut(),
                    0,
                    ptr::null_mut(),
                    &mut available,
                    ptr::null_mut(),
                )
            };
            ok == 0
        }

        /// Writes one newline-delimited JSON-RPC frame and blocks for its
        /// reply, also one line — mirrors the unix transport's
        /// `send_receive` exactly, including reply-id correlation and the
        /// notifications kept aside for [`RawConn::take_events`].
        pub fn send_receive(&mut self, request: &Request) -> Result<Response, LiveError> {
            self.send_receive_by(request, Instant::now() + REPLY_TIMEOUT)
        }

        /// [`RawConn::send_receive`] with the reply due by `deadline`.
        pub fn send_receive_by(
            &mut self,
            request: &Request,
            deadline: Instant,
        ) -> Result<Response, LiveError> {
            let outgoing = self.abandoned.outgoing(request);
            let mut line = serde_json::to_string(outgoing.as_ref())
                .map_err(|e| LiveError::Protocol(format!("encoding request: {e}")))?;
            line.push('\n');
            self.write_all(line.as_bytes())?;

            loop {
                let line = match self.read_line(Some(deadline)) {
                    Ok(line) => line,
                    Err(e) => {
                        if matches!(e, LiveError::Timeout(_)) {
                            self.abandoned.give_up(&outgoing);
                        }
                        return Err(e);
                    }
                };
                match classify_line(&line)? {
                    Err(event) => self.events.push(event),
                    Ok(mut response) => {
                        if self.abandoned.late(&response) {
                            continue;
                        }
                        check_reply_id(&outgoing, &response)?;
                        response.id.clone_from(&request.id);
                        return Ok(response);
                    }
                }
            }
        }

        /// Reads one line, any frame, waiting at most `timeout` (`None`
        /// waits forever).
        pub fn read_frame(&mut self, timeout: Option<Duration>) -> Result<Value, LiveError> {
            let line = self.read_line(timeout.map(|t| Instant::now() + t))?;
            parse_frame(&line)
        }

        /// The notifications `send_receive` set aside, oldest first.
        pub fn take_events(&mut self) -> Vec<Value> {
            std::mem::take(&mut self.events)
        }

        /// Writes all of `buf` in chunks of at most 64 KiB, each bounded by
        /// [`REPLY_TIMEOUT`] (the unix transport's per-write timeout). A
        /// pipe write finishes only once the app has taken its bytes, so
        /// the bound is per chunk: a large request the app is still reading
        /// never trips it.
        fn write_all(&mut self, mut buf: &[u8]) -> Result<(), LiveError> {
            while !buf.is_empty() {
                let len = buf.len().min(64 * 1024) as u32;
                let ptr = buf.as_ptr();
                let n = self
                    .run(Some(REPLY_TIMEOUT), |handle, ov| unsafe {
                        WriteFile(handle, ptr, len, ptr::null_mut(), ov)
                    })
                    .map_err(|end| match end {
                        IoEnd::TimedOut => LiveError::Timeout(format!(
                            "writing a request timed out after {REPLY_TIMEOUT:?}"
                        )),
                        IoEnd::Closed => LiveError::Closed,
                        IoEnd::Failed(err) => {
                            LiveError::io(std::io::Error::from_raw_os_error(err as i32))
                        }
                    })?;
                buf = &buf[n as usize..];
            }
            Ok(())
        }

        /// Reads one newline-delimited frame, bounded by `deadline`
        /// (`None` waits forever). Bytes read before a timeout stay in
        /// `leftover` for the next call. A deadline already past still
        /// takes what the pipe holds right now (a zero wait), as unix's
        /// shortest socket timeout does.
        fn read_line(&mut self, deadline: Option<Instant>) -> Result<String, LiveError> {
            loop {
                if let Some(pos) = self.leftover.iter().position(|&b| b == b'\n') {
                    let mut line: Vec<u8> = self.leftover.drain(..=pos).collect();
                    line.pop(); // the newline itself
                    return String::from_utf8(line).map_err(|e| {
                        LiveError::Protocol(format!("a frame was not valid UTF-8: {e}"))
                    });
                }
                let timeout = deadline.map(|d| d.saturating_duration_since(Instant::now()));
                let mut buf = [0u8; 4096];
                let len = buf.len() as u32;
                let ptr = buf.as_mut_ptr();
                match self.run(timeout, |handle, ov| unsafe {
                    ReadFile(handle, ptr, len, ptr::null_mut(), ov)
                }) {
                    Ok(0) | Err(IoEnd::Closed) => return Err(LiveError::Closed),
                    Ok(n) => self.leftover.extend_from_slice(&buf[..n as usize]),
                    Err(IoEnd::TimedOut) => {
                        return Err(LiveError::Timeout(format!(
                            "waiting for a reply timed out after {REPLY_TIMEOUT:?}"
                        )));
                    }
                    Err(IoEnd::Failed(err)) => {
                        return Err(LiveError::io(std::io::Error::from_raw_os_error(err as i32)));
                    }
                }
            }
        }

        /// Starts one overlapped operation through `start` and waits for it,
        /// at most `timeout` (`None` waits as long as it takes): the bytes
        /// it transferred, or how it ended. A timed-out operation is
        /// cancelled and then waited for, so when this returns the kernel
        /// no longer touches the `OVERLAPPED` (on this frame) or the
        /// caller's buffer; bytes that arrived before the cancel landed
        /// are kept, not lost.
        fn run(
            &mut self,
            timeout: Option<Duration>,
            start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
        ) -> Result<u32, IoEnd> {
            // SAFETY: OVERLAPPED is plain data; all-zero is its documented
            // initial state.
            let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
            ov.hEvent = self.event;
            // TRUE: the operation already finished, nothing to wait for or
            // cancel. Only a pending operation waits on the event, so
            // correctness never rests on how a synchronous completion
            // signals it; `GetOverlappedResult` below then reads the
            // finished status straight from `ov`.
            let pending = if start(self.handle, &mut ov) == 0 {
                let err = unsafe { GetLastError() };
                if err != ERROR_IO_PENDING {
                    return Err(end_of(err));
                }
                true
            } else {
                false
            };
            let mut timed_out = false;
            if let (Some(timeout), true) = (timeout, pending) {
                // Rounded up, so a sub-millisecond remainder still waits.
                let ms = timeout
                    .as_nanos()
                    .div_ceil(1_000_000)
                    .min(u128::from(u32::MAX - 1)) as u32;
                if unsafe { WaitForSingleObject(self.event, ms) } != WAIT_OBJECT_0 {
                    unsafe { CancelIoEx(self.handle, &ov) };
                    timed_out = true;
                }
            }
            let mut n: u32 = 0;
            if unsafe { GetOverlappedResult(self.handle, &ov, &mut n, TRUE) } != 0 {
                return Ok(n);
            }
            let err = unsafe { GetLastError() };
            if timed_out && err == ERROR_OPERATION_ABORTED {
                return Err(IoEnd::TimedOut);
            }
            Err(end_of(err))
        }
    }

    /// The app ending the connection, however it surfaces: its handle
    /// closed (`ERROR_BROKEN_PIPE`), its `DisconnectNamedPipe` (which a
    /// read or write after it meets as `ERROR_PIPE_NOT_CONNECTED`), or a
    /// write into a pipe that is closing (`ERROR_NO_DATA`). Each is the end
    /// of the stream, as unix's EOF and EPIPE are, not an I/O failure.
    fn end_of(err: u32) -> IoEnd {
        match err {
            ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED | ERROR_NO_DATA => IoEnd::Closed,
            _ => IoEnd::Failed(err),
        }
    }

    /// A connection over an already-open overlapped pipe handle (tests).
    #[cfg(test)]
    pub(crate) fn from_handle(handle: HANDLE) -> RawConn {
        let event = unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) };
        assert!(!event.is_null(), "CreateEventW");
        RawConn {
            handle,
            event,
            leftover: Vec::new(),
            events: Vec::new(),
            abandoned: Abandoned::default(),
        }
    }

    /// Whether no pipe of that name exists any more, as after a crash. A
    /// busy pipe, or any other failure, answers no.
    pub fn is_gone(socket: &str) -> bool {
        let name = wide(socket);
        // SAFETY: a NUL-terminated wide string that outlives the call.
        let ok = unsafe { WaitNamedPipeW(name.as_ptr(), 1) };
        ok == 0 && unsafe { GetLastError() } == ERROR_FILE_NOT_FOUND
    }
}

/// No transport exists for anything other than unix or Windows — a clear,
/// typed refusal rather than a compile failure on some exotic target.
#[cfg(not(any(unix, windows)))]
mod transport {
    use super::*;

    pub struct RawConn;

    pub fn is_gone(_socket: &str) -> bool {
        false
    }

    impl RawConn {
        pub fn connect(_instance: &Instance) -> Result<RawConn, LiveError> {
            Err(LiveError::Unsupported(
                "live mode has no transport on this platform".to_string(),
            ))
        }

        pub fn send_receive(&mut self, _request: &Request) -> Result<Response, LiveError> {
            unreachable!("RawConn::connect always errors before a RawConn exists on this platform")
        }

        pub fn send_receive_by(
            &mut self,
            _request: &Request,
            _deadline: Instant,
        ) -> Result<Response, LiveError> {
            unreachable!("RawConn::connect always errors before a RawConn exists on this platform")
        }

        pub fn read_frame(&mut self, _timeout: Option<Duration>) -> Result<Value, LiveError> {
            unreachable!("RawConn::connect always errors before a RawConn exists on this platform")
        }

        pub fn take_events(&mut self) -> Vec<Value> {
            Vec::new()
        }

        pub fn poll_events(&mut self) -> Vec<Value> {
            Vec::new()
        }

        pub fn hung_up(&mut self) -> bool {
            false
        }
    }
}

// ---------------------------------------------------------------- session

/// A connected, hello'd live connection — the token handshake is already
/// behind it, so every subsequent [`LiveSession::dispatch`] call is a
/// plain forward.
pub struct LiveSession {
    conn: transport::RawConn,
    pub instance: Instance,
    /// The remote's `hew.meta.hello` reply, verbatim (docs/agents/HEW_API.md
    /// §4.2's app profile, protocol, documents, ...).
    pub hello_response: Response,
    /// Set once a request could not be carried: the connection is gone.
    broken: bool,
}

/// The grant a `hew.meta.hello` result reports (see
/// [`LiveSession::granted_grant`]).
pub fn grant_from_hello(result: Option<&Value>) -> Grant {
    match result
        .and_then(|r| r.get("profile"))
        .and_then(Value::as_str)
    {
        Some("core") => Grant::core(),
        Some("plugin") => result
            .and_then(|r| r.get("grant"))
            .and_then(|g| serde_json::from_value(g.clone()).ok())
            .unwrap_or_else(Grant::core),
        _ => Grant::app(),
    }
}

impl LiveSession {
    /// Connects to `instance` and performs the mandatory first-frame
    /// handshake (§11.2): `hello_request` must itself be a
    /// `hew.meta.hello` request — the discovery token is injected into its
    /// `params.token`, every other param preserved — and is sent as the
    /// very first frame on the wire. Fails typed if the remote's hello
    /// itself answers an error.
    pub fn handshake(instance: Instance, hello_request: Request) -> Result<LiveSession, LiveError> {
        LiveSession::handshake_by(instance, hello_request, None)
    }

    /// [`LiveSession::handshake`] for a `--launch` that began `launch.0`
    /// and may take `launch.1` in all, when `launch` is given: the reply is
    /// waited for until then in place of the usual reply clock, and a reply
    /// that is not in by then fails the launch.
    fn handshake_by(
        instance: Instance,
        mut hello_request: Request,
        launch: Option<(Instant, Duration)>,
    ) -> Result<LiveSession, LiveError> {
        if hello_request.method != "hew.meta.hello" {
            return Err(LiveError::Protocol(
                "the first live frame must be hew.meta.hello".to_string(),
            ));
        }
        let mut conn = transport::RawConn::connect(&instance)?;

        let mut params = hello_request.params.take().unwrap_or_else(|| json!({}));
        match &mut params {
            Value::Object(map) => {
                map.insert("token".to_string(), Value::String(instance.token.clone()));
            }
            _ => {
                params = json!({ "token": instance.token });
            }
        }
        hello_request.params = Some(params);

        let hello_response = match launch {
            None => conn.send_receive(&hello_request)?,
            Some((start, limit)) => conn
                .send_receive_by(&hello_request, start + limit)
                .map_err(|e| match e {
                    LiveError::Timeout(_) if start.elapsed() >= limit => {
                        LiveError::LaunchFailed(format!(
                            "timed out waiting for the launched instance to answer hello ({limit:?})"
                        ))
                    }
                    e => e,
                })?,
        };
        if let Some(err) = &hello_response.error {
            return Err(LiveError::HelloRefused(format!(
                "{} (code {})",
                err.message, err.code
            )));
        }
        Ok(LiveSession {
            conn,
            instance,
            hello_response,
            broken: false,
        })
    }

    /// Whether this connection is gone: a request failed on it, or the app
    /// has closed it since.
    pub(crate) fn is_closed(&mut self) -> bool {
        self.broken || self.conn.hung_up()
    }

    /// The grant the remote gave this connection (docs/agents/HEW_API.md
    /// §10, §12: live connections are always `app`-granted by the
    /// application), read back from the hello reply rather than assumed, so
    /// a remote answering something else is still reflected honestly.
    /// `"plugin"` reads the `grant` member and falls back to `core` when it
    /// is absent or malformed; any other profile reads as `app`, as before.
    pub fn granted_grant(&self) -> Grant {
        grant_from_hello(self.hello_response.result.as_ref())
    }

    /// The notifications (docs/agents/HEW_API.md §4.5) that arrived while
    /// this session waited for replies, oldest first; they are not handed
    /// out twice.
    pub fn take_events(&mut self) -> Vec<Value> {
        self.conn.take_events()
    }

    /// Reads the next frame off the connection, whatever it is, waiting at
    /// most `timeout` (`None` waits forever). `LiveError::Closed` when the
    /// app closes the connection.
    pub fn read_frame(&mut self, timeout: Option<Duration>) -> Result<Value, LiveError> {
        self.conn.read_frame(timeout)
    }

    /// Every notification that has arrived and is readable now, including
    /// those set aside while waiting for replies, oldest first; waits for
    /// nothing else. Call it between requests only.
    pub fn poll_events(&mut self) -> Vec<Value> {
        self.conn.poll_events()
    }

    /// Forwards one envelope to the remote and returns its reply, mirroring
    /// [`api::Connection::dispatch`]'s shape exactly: a notification (no
    /// `id`) is dropped unexecuted without ever touching the wire — §4.1's
    /// "no mutation ever rides a fire-and-forget frame" applies identically
    /// to a live connection.
    pub fn dispatch(&mut self, mut request: Request) -> Result<DispatchOutcome, LiveError> {
        if request.id.is_none() {
            return Ok(DispatchOutcome::Dropped);
        }
        // The one place every live request passes: a production build does
        // not carry a Preview command to the app, so it never reaches one.
        if let Some(refused) = refuse_preview_command(&request) {
            return Ok(DispatchOutcome::Reply(refused));
        }
        absolutize_open_path(&mut request);
        // Headless, `hew.library.save` records the opened file as the item's
        // source document; the app's host cannot know its document's file,
        // so supply it from the document list.
        if let Some(params) = request.params.as_ref()
            && crate::live_library::lacks_source_doc(&request.method, params)
            && let Some(path) = self.document_path(request.document.as_deref())
        {
            let params = request.params.take().unwrap_or_default();
            request.params = Some(crate::live_library::with_source_doc(
                &request.method,
                params,
                &path,
            ));
        }
        // A file read here that fails is refused as the app would refuse
        // it, naming the command's index within a transaction.
        for (attach, method) in [
            (
                attach_import_inputs as fn(&mut Request) -> Result<(), (usize, api::Refusal)>,
                "hew.doc.import",
            ),
            (attach_texture_inputs, "hew.material.create"),
            (attach_definition_inputs, DEFINITION_IMPORT),
        ] {
            if let Err((index, refusal)) = attach(&mut request) {
                let response = Response::err_with(
                    request.id.clone(),
                    api::codes::REFUSED,
                    "refused",
                    refusal.into_data(index, method),
                );
                return Ok(DispatchOutcome::Reply(response));
            }
        }
        if let Some(answer) = self.supply_library(&mut request) {
            return Ok(DispatchOutcome::Reply(answer?));
        }
        let response = match self.conn.send_receive(&request) {
            Ok(response) => response,
            Err(e) => {
                self.broken |= matches!(e, LiveError::Closed | LiveError::Io(_));
                return Err(e);
            }
        };
        if is_unrendered_by_live_host(&request.method, &response)
            && let Some(rendered) = self.render_client_side(&request)
        {
            return Ok(DispatchOutcome::Reply(rendered));
        }
        Ok(DispatchOutcome::Reply(response))
    }

    /// Puts into `request` what the app, which has no filesystem, needs of
    /// the Library on this side (docs/agents/HEW_API.md §12.1): the item a
    /// `save` replaces, and the items `status` and `update` read. `Some` is
    /// the answer to give instead of sending it.
    fn supply_library(&mut self, request: &mut Request) -> Option<Result<Response, LiveError>> {
        let params = request.params.clone().unwrap_or_else(|| json!({}));
        let id = request.id.clone();
        let answer = |mut response: Box<Response>| {
            response.id.clone_from(&id);
            Some(Ok(*response))
        };
        let params = match crate::live_library::with_replace_entries(&request.method, params) {
            Ok(params) => params,
            Err(response) => return answer(response),
        };
        if !crate::live_library::wants_items(&request.method, &params) {
            if request.params.is_some() {
                request.params = Some(params);
            }
            return None;
        }
        // The app says which items the document's definitions name.
        let probe = Request {
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Text("live-library-links".to_string())),
            method: "hew.library.status".to_string(),
            params: Some(json!({ "items": [] })),
            document: request.document.clone(),
        };
        let response = match self.conn.send_receive(&probe) {
            Ok(response) => response,
            Err(e) => {
                self.broken |= matches!(e, LiveError::Closed | LiveError::Io(_));
                return Some(Err(e));
            }
        };
        if response.error.is_some() {
            return answer(Box::new(response));
        }
        let links = response.result.unwrap_or(Value::Null);
        match crate::live_library::with_items(&request.method, params, &links) {
            Ok(params) => {
                request.params = Some(params);
                None
            }
            Err(response) => answer(response),
        }
    }

    /// The file the addressed document (`document`, else the attached one)
    /// was last opened from or saved to, per `hew.meta.documents`.
    fn document_path(&mut self, document: Option<&str>) -> Option<String> {
        let list = Request {
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Text("live-source-doc".to_string())),
            method: "hew.meta.documents".to_string(),
            params: Some(json!({})),
            document: None,
        };
        let response = self.conn.send_receive(&list).ok()?;
        let documents = response.result?.get("documents")?.as_array()?.clone();
        let entry = match document {
            Some(reference) => api::resolve_document(&documents, reference).ok()?.clone(),
            None => documents
                .iter()
                .find(|d| d.get("attached").and_then(Value::as_bool) == Some(true))?
                .clone(),
        };
        entry.get("path")?.as_str().map(str::to_string)
    }

    /// Answers a render command the running app cannot (its viewport is
    /// not wired to the API host yet) by fetching the addressed document's
    /// bytes with `hew.doc.save` and rendering them HERE, through the same
    /// headless renderer `hew-cli` uses with `--file` — so an agent can
    /// SEE a document it is editing, including one in a background window.
    /// The render is from the camera the request names (or the standard
    /// iso view), not from wherever the user's live camera happens to be.
    /// `None` — leaving the app's own refusal as the answer — if any step
    /// fails.
    fn render_client_side(&mut self, request: &Request) -> Option<Response> {
        let save = Request {
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Text("live-render-save".to_string())),
            method: "hew.doc.save".to_string(),
            // Bytes only: a bare save would re-save the user's own file.
            params: Some(json!({ "return_bytes": true })),
            document: request.document.clone(),
        };
        let saved = self.conn.send_receive(&save).ok()?;
        let b64 = saved.result?.get("bytes_base64")?.as_str()?.to_string();
        let bytes = crate::run::decode_base64(&b64)?;
        let mut doc = kernel::Document::load(&bytes).ok()?;
        let source = self.document_path(request.document.as_deref());
        let mut host = crate::host::CliHost::with_working_path(source.map(PathBuf::from));
        let mut conn = api::Connection::new(Grant::core(), "hew-cli:live-render");
        let registry = api::Registry::protocol_1();
        let local = |method: &str, params: Value, id: &str| Request {
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Text(id.to_string())),
            method: method.to_string(),
            params: Some(params),
            document: None,
        };
        for (method, params) in [
            ("hew.meta.hello", json!({ "protocol": 1 })),
            ("hew.doc.attach", json!({})),
        ] {
            conn.dispatch(
                &registry,
                &mut doc,
                &mut host,
                local(method, params, "live-render-setup"),
            );
        }
        let mut forwarded = request.clone();
        forwarded.document = None;
        match conn.dispatch(&registry, &mut doc, &mut host, forwarded) {
            DispatchOutcome::Reply(response) | DispatchOutcome::DryRun(response) => Some(response),
            // This registry holds no plugin commands to forward.
            DispatchOutcome::Dropped | DispatchOutcome::Forward(_) => None,
        }
    }
}

/// The refusal a production build gives, before sending anything, for a
/// request that names a Preview command (one the registry in
/// `preview-features.json` marks), as the request's own `method` or as a
/// command of a `hew.doc.transact`: `preview_only`, the answer the
/// headless path gives. A name the registry does not know is not refused
/// here: a newer app may serve it. A preview build refuses nothing here.
fn refuse_preview_command(request: &Request) -> Option<Response> {
    let refused = |index: usize, method: &str, refusal: api::Refusal| {
        Response::err_with(
            request.id.clone(),
            api::codes::REFUSED,
            "refused",
            refusal.into_data(index, method),
        )
    };
    if let Err(refusal) = api::preview::command_allowed(&request.method) {
        return Some(refused(0, &request.method, refusal));
    }
    if request.method == "hew.doc.transact"
        && let Some(commands) = request
            .params
            .as_ref()
            .and_then(|p| p.get("commands"))
            .and_then(Value::as_array)
    {
        for (index, command) in commands.iter().enumerate() {
            let method = command.get("method").and_then(Value::as_str).unwrap_or("");
            if let Err(refusal) = api::preview::command_allowed(method) {
                return Some(refused(index, method, refusal));
            }
        }
    }
    None
}

/// `hew.doc.import {path}` against a live app: the app has no filesystem, so
/// read the file — and, for COLLADA, the textures beside it — HERE and send
/// them in the request (`bytes_base64`, `images`), for the bare command and
/// for the one-command transaction MCP sends. A request that already
/// carries `bytes_base64` is left alone. A file that cannot be read is
/// refused `load_failed`, exactly as the headless host would.
fn attach_import_inputs(request: &mut Request) -> Result<(), (usize, api::Refusal)> {
    fn attach(params: &mut Value) -> Result<(), api::Refusal> {
        if params.get("bytes_base64").is_some() {
            return Ok(());
        }
        let Some(path) = params
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return Ok(()); // the app's own params check reports the missing path
        };
        let (bytes, images) = crate::host::read_import_inputs(&path)?;
        params["bytes_base64"] = Value::String(api::commands::doc::encode_base64(&bytes));
        if !images.is_empty() {
            params["images"] = images_json(images);
        }
        Ok(())
    }
    match request.method.as_str() {
        "hew.doc.import" => match request.params.as_mut() {
            Some(params) => attach(params).map_err(|r| (0, r)),
            None => Ok(()),
        },
        "hew.doc.transact" => {
            let Some(commands) = request
                .params
                .as_mut()
                .and_then(|p| p.get_mut("commands"))
                .and_then(Value::as_array_mut)
            else {
                return Ok(());
            };
            for (index, command) in commands.iter_mut().enumerate() {
                if command.get("method").and_then(Value::as_str) == Some("hew.doc.import")
                    && let Some(params) = command.get_mut("params")
                {
                    attach(params).map_err(|r| (index, r))?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// The definition import's method name.
const DEFINITION_IMPORT: &str = "hew.component.import_definition";

/// `hew.component.import_definition {path}` against a live app: read the file
/// (and a COLLADA file's pictures) HERE and send `bytes_base64` and `images`
/// in place of `path`, for the bare command and for each command inside a
/// transaction. A request the app will refuse without the file is left as
/// the caller wrote it: a rehearsal, one that also carries `bytes_base64` or
/// `images` (`null` is absent, as the app reads it), or one that names a
/// format no definition is made from. A transaction is held to the
/// envelope's cap here, inline bytes included, so nothing past it is read on
/// or sent.
fn attach_definition_inputs(request: &mut Request) -> Result<(), (usize, api::Refusal)> {
    fn attach(params: &mut Value) -> Result<(), api::Refusal> {
        let Some(map) = params.as_object_mut() else {
            return Ok(());
        };
        let given = |key: &str| map.get(key).is_some_and(|v| !v.is_null());
        if given("bytes_base64") || given("images") {
            return Ok(());
        }
        let readable = map
            .get("format")
            .and_then(Value::as_str)
            .is_some_and(|format| {
                ["hew", "skp", "glb", "gltf", "stl", "dae"]
                    .contains(&format.to_ascii_lowercase().as_str())
            });
        let Some(path) = map.get("path").and_then(Value::as_str) else {
            return Ok(());
        };
        if !readable {
            return Ok(());
        }
        let (bytes, images) = crate::host::read_definition_inputs(
            path,
            api::commands::doc::MAX_IMPORT_DEFINITION_BYTES,
        )?;
        map.remove("path");
        map.insert(
            "bytes_base64".to_string(),
            Value::String(api::commands::doc::encode_base64(&bytes)),
        );
        if !images.is_empty() {
            map.insert("images".to_string(), images_json(images));
        }
        Ok(())
    }
    match request.method.as_str() {
        DEFINITION_IMPORT => match request.params.as_mut() {
            Some(params) => attach(params).map_err(|r| (0, r)),
            None => Ok(()),
        },
        "hew.doc.transact" => {
            let params = request.params.as_ref();
            if params.and_then(|p| p.get("dry_run")) == Some(&Value::Bool(true)) {
                return Ok(());
            }
            let Some(commands) = request
                .params
                .as_mut()
                .and_then(|p| p.get_mut("commands"))
                .and_then(Value::as_array_mut)
            else {
                return Ok(());
            };
            let mut held = 0usize;
            for (index, command) in commands.iter_mut().enumerate() {
                if command.get("method").and_then(Value::as_str) == Some(DEFINITION_IMPORT)
                    && let Some(params) = command.get_mut("params")
                {
                    attach(params).map_err(|r| (index, r))?;
                    held = held.saturating_add(carried_bytes(params));
                    if held > api::commands::doc::MAX_IMPORT_DEFINITION_BYTES {
                        return Err((index, api::commands::doc::definition_too_large(held)));
                    }
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// The file and picture bytes one definition import sends, decoded.
fn carried_bytes(params: &Value) -> usize {
    let len = |v: &Value| {
        v.get("bytes_base64")
            .and_then(Value::as_str)
            .map_or(0, api::commands::doc::decoded_len)
    };
    let images = params.get("images").and_then(Value::as_object);
    images
        .into_iter()
        .flat_map(|images| images.values())
        .map(len)
        .fold(len(params), usize::saturating_add)
}

/// The `images` member an import carries, from the files read here.
fn images_json(images: std::collections::BTreeMap<String, api::ImportImage>) -> Value {
    Value::Object(
        images
            .into_iter()
            .map(|(uri, image)| {
                (
                    uri,
                    json!({
                        "bytes_base64": api::commands::doc::encode_base64(&image.bytes),
                        "format": image.format,
                    }),
                )
            })
            .collect(),
    )
}

/// `hew.material.create {texture: {path}}` against a live app: the app has no
/// filesystem, so read the image HERE and send it as `texture.bytes_base64`
/// in place of `path`, for the bare command and inside a transaction. A
/// texture that already carries `bytes_base64` is left alone (the app's
/// params check refuses one with both). An unreadable file is refused
/// `load_failed`, exactly as the headless host would.
fn attach_texture_inputs(request: &mut Request) -> Result<(), (usize, api::Refusal)> {
    fn attach(params: &mut Value) -> Result<(), api::Refusal> {
        let Some(texture) = params.get_mut("texture").and_then(Value::as_object_mut) else {
            return Ok(());
        };
        if texture.contains_key("bytes_base64") {
            return Ok(());
        }
        let Some(path) = texture
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return Ok(());
        };
        let bytes = crate::host::read_texture_file(&path)?;
        texture.remove("path");
        texture.insert(
            "bytes_base64".to_string(),
            Value::String(api::commands::doc::encode_base64(&bytes)),
        );
        Ok(())
    }
    match request.method.as_str() {
        "hew.material.create" => match request.params.as_mut() {
            Some(params) => attach(params).map_err(|r| (0, r)),
            None => Ok(()),
        },
        "hew.doc.transact" => {
            let Some(commands) = request
                .params
                .as_mut()
                .and_then(|p| p.get_mut("commands"))
                .and_then(Value::as_array_mut)
            else {
                return Ok(());
            };
            for (index, command) in commands.iter_mut().enumerate() {
                if command.get("method").and_then(Value::as_str) == Some("hew.material.create")
                    && let Some(params) = command.get_mut("params")
                {
                    attach(params).map_err(|r| (index, r))?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// `hew.doc.open {path}` is resolved by the APP, whose working directory is
/// not the caller's: a relative `path` would open (or fail to open) the
/// wrong file. Make it absolute against THIS process's directory first,
/// for the bare command and for the one-command transaction MCP sends.
fn absolutize_open_path(request: &mut Request) {
    // A document REFERENCE can be a path too (`--document ./house.hew`):
    // make it absolute when it names a file here, so it resolves against
    // the app's open paths — an id or a title that merely looks relative
    // (it names no file on disk) is left alone, a folder of the same name
    // included.
    fn absolutize_reference(reference: &mut String) {
        let path = Path::new(reference.as_str());
        if !path.is_absolute()
            && path.is_file()
            && let Ok(absolute) = std::path::absolute(path)
        {
            *reference = absolute.to_string_lossy().into_owned();
        }
    }
    if let Some(document) = request.document.as_mut() {
        absolutize_reference(document);
    }
    if request.method == "hew.doc.attach"
        && let Some(Value::String(document)) =
            request.params.as_mut().and_then(|p| p.get_mut("document"))
    {
        absolutize_reference(document);
    }
    fn absolutize(params: &mut Value) {
        let Some(path) = params.get("path").and_then(Value::as_str) else {
            return;
        };
        if Path::new(path).is_absolute() {
            return;
        }
        if let Ok(absolute) = std::path::absolute(path) {
            params["path"] = Value::String(absolute.to_string_lossy().into_owned());
        }
    }
    match request.method.as_str() {
        "hew.doc.open" | "hew.doc.save" => {
            if let Some(params) = request.params.as_mut() {
                absolutize(params);
            }
        }
        "hew.doc.transact" => {
            let Some(commands) = request
                .params
                .as_mut()
                .and_then(|p| p.get_mut("commands"))
                .and_then(Value::as_array_mut)
            else {
                return;
            };
            for command in commands {
                if matches!(
                    command.get("method").and_then(Value::as_str),
                    Some("hew.doc.open" | "hew.doc.save")
                ) && let Some(params) = command.get_mut("params")
                {
                    absolutize(params);
                }
            }
        }
        _ => {}
    }
}

/// Whether `response` is a live host's `host_capability_missing` refusal
/// of one of the render commands the client can do itself.
fn is_unrendered_by_live_host(method: &str, response: &Response) -> bool {
    matches!(
        method,
        "hew.view.snapshot" | "hew.view.line_drawing" | "hew.print.pdf"
    ) && response
        .error
        .as_ref()
        .and_then(|e| e.data.as_ref())
        .and_then(|d| d.get("refusal"))
        .and_then(Value::as_str)
        == Some("host_capability_missing")
}

/// A `hew.meta.hello` request built by `hew-cli` itself (as opposed to one
/// coming from a `run` script, which supplies its own) — `dispatch` and
/// `mcp` both start a live connection this way.
pub fn build_hello_request(client_name: &str) -> Request {
    Request {
        document: None,
        jsonrpc: "2.0".to_string(),
        id: Some(RequestId::Text("live-hello".to_string())),
        method: "hew.meta.hello".to_string(),
        params: Some(json!({
            "protocol": 1,
            "client": { "name": client_name, "version": crate::VERSION },
            "encodings": ["json"],
        })),
    }
}

/// Resolves `opts` (discovery, disambiguation, optionally `--launch`) to a
/// connected, hello'd [`LiveSession`] — the one entry point `run.rs` and
/// `mcp.rs` both call. `hello_request` is the frame that goes out first on
/// the wire, token injected (§11.2).
pub fn connect_live(opts: &LiveOptions, hello_request: Request) -> Result<LiveSession, LiveError> {
    let found = without_gone(discover());
    if found.is_empty() {
        if !opts.launch {
            return Err(LiveError::NoInstances);
        }
        return launch_and_wait(opts, hello_request);
    }
    let instance = select(found, opts.instance)?;
    let socket = instance.socket.clone();
    match LiveSession::handshake(instance, hello_request.clone()) {
        Err(_) if opts.launch && opts.instance.is_none() && transport::is_gone(&socket) => {
            launch_and_wait(opts, hello_request)
        }
        outcome => outcome,
    }
}

/// Drops the entries nothing listens behind when there is a choice to make:
/// a crash leaves its discovery file, and its pid may since belong to
/// another program. A lone entry is left to the connection itself. Deletes
/// nothing.
fn without_gone(mut instances: Vec<Instance>) -> Vec<Instance> {
    if instances.len() > 1 {
        instances.retain(|i| !transport::is_gone(&i.socket));
    }
    instances
}

/// `--launch`: spawns a desktop instance detached, then waits for it
/// ([`await_launched`]). Launch command: `open -a Hew` on macOS if
/// installed, else the executable named by `HEW_APP` (documented override —
/// no hardcoded private paths); other platforms require `HEW_APP` today.
fn launch_and_wait(opts: &LiveOptions, hello_request: Request) -> Result<LiveSession, LiveError> {
    spawn_app()?;
    await_launched(opts, hello_request, discover, LAUNCH_TIMEOUT, LAUNCH_LIMIT)
}

/// Polls `discover` until an instance appears and answers `hello`. A
/// failure is retried until `appear` has passed; no `hello` is waited for
/// past `limit`.
fn await_launched(
    opts: &LiveOptions,
    hello_request: Request,
    mut discover: impl FnMut() -> Vec<Instance>,
    appear: Duration,
    limit: Duration,
) -> Result<LiveSession, LiveError> {
    let start = Instant::now();
    let retry_until = start + appear;
    loop {
        let found = without_gone(discover());
        if !found.is_empty() {
            let instance = select(found, opts.instance)?;
            match LiveSession::handshake_by(instance, hello_request.clone(), Some((start, limit))) {
                Ok(session) => return Ok(session),
                Err(_) if Instant::now() < retry_until => {
                    // The discovery file appeared but the socket isn't
                    // accepting/answering hello yet — keep polling.
                }
                Err(e) => return Err(e),
            }
        }
        if Instant::now() >= retry_until {
            return Err(LiveError::LaunchFailed(format!(
                "timed out waiting for the launched instance to become ready ({appear:?})"
            )));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn spawn_app() -> Result<(), LiveError> {
    if let Ok(custom) = std::env::var("HEW_APP") {
        return std::process::Command::new(&custom)
            .spawn()
            .map(|_| ())
            .map_err(|e| {
                LiveError::LaunchFailed(format!("launching \"{custom}\" (from HEW_APP): {e}"))
            });
    }
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("open")
            .args(["-a", "Hew"])
            .status()
            .map_err(|e| LiveError::LaunchFailed(format!("\"open -a Hew\": {e}")))?;
        if !status.success() {
            return Err(LiveError::LaunchFailed(
                "\"open -a Hew\" failed — is Hew installed? Set HEW_APP to override the launch command.".to_string(),
            ));
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        // No invented install path: Windows has no single canonical
        // install location (NSIS installer, winget, per-user vs
        // per-machine, a portable zip, ...), so guessing one and being
        // wrong would be worse than asking. HEW_APP (checked above) is the
        // one honest answer until there's a real installed-location
        // lookup (e.g. reading the NSIS uninstall registry key) to add.
        Err(LiveError::LaunchFailed(
            "no default launch command on Windows — set HEW_APP to the full path of the installed hew.exe"
                .to_string(),
        ))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Err(LiveError::LaunchFailed(
            "no default launch command on this platform — set HEW_APP to the Hew executable path"
                .to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    /// A read that times out mid-frame keeps what it read, so the next
    /// read finishes the same frame; a zero timeout is a timeout, not an
    /// I/O error.
    #[cfg(unix)]
    #[test]
    fn a_timed_out_read_keeps_its_partial_frame() {
        use std::io::Write;
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut conn = transport::RawConn::from_stream(client);
        assert!(matches!(
            conn.read_frame(Some(Duration::ZERO)),
            Err(LiveError::Timeout(_))
        ));
        server
            .write_all(br#"{"jsonrpc":"2.0","method":"hew.ev"#)
            .unwrap();
        assert!(matches!(
            conn.read_frame(Some(Duration::from_millis(20))),
            Err(LiveError::Timeout(_))
        ));
        server
            .write_all(b"ent.units_changed\",\"params\":{}}\n")
            .unwrap();
        let frame = conn.read_frame(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(frame["method"], "hew.event.units_changed");
        // Polling takes what is readable and drops a stray reply.
        server
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{}}\n{\"jsonrpc\":\"2.0\",\"method\":\"hew.event.plugin_state\",\"params\":{}}\n")
            .unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let polled = conn.poll_events();
        assert_eq!(polled.len(), 1);
        assert_eq!(polled[0]["method"], "hew.event.plugin_state");
        drop(server);
        assert!(matches!(conn.read_frame(None), Err(LiveError::Closed)));
    }

    /// An idle poll must not wait: a timed read on a quiet socket sleeps a
    /// whole scheduler tick (a millisecond at best), which used to be paid
    /// twice around every live tool call. The fastest of several batches
    /// is compared, so a loaded machine cannot fail it; the old timed read
    /// could never finish a batch of 20 in under 20 ms.
    #[cfg(unix)]
    #[test]
    fn polling_an_idle_socket_does_not_wait() {
        let (client, _server) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut conn = transport::RawConn::from_stream(client);
        let mut fastest = Duration::MAX;
        for _ in 0..10 {
            let start = Instant::now();
            for _ in 0..20 {
                assert!(conn.poll_events().is_empty());
            }
            fastest = fastest.min(start.elapsed());
        }
        assert!(
            fastest < Duration::from_millis(15),
            "20 idle polls took {fastest:?}"
        );
    }

    /// Events queued before a poll are all delivered in order, a frame
    /// split across polls is reassembled, and the socket is left blocking.
    #[cfg(unix)]
    #[test]
    fn polling_delivers_queued_and_split_frames() {
        use std::io::Write;
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut conn = transport::RawConn::from_stream(client);
        server
            .write_all(
                b"{\"jsonrpc\":\"2.0\",\"method\":\"hew.event.a\",\"params\":{}}\n\
                  {\"jsonrpc\":\"2.0\",\"method\":\"hew.event.b\",\"params\":{}}\n\
                  {\"jsonrpc\":\"2.0\",\"method\":\"hew.ev",
            )
            .unwrap();
        let polled = conn.poll_events();
        let methods: Vec<_> = polled.iter().map(|e| e["method"].clone()).collect();
        assert_eq!(methods, ["hew.event.a", "hew.event.b"]);
        // The half frame is still held, not dropped.
        assert!(conn.poll_events().is_empty());
        server.write_all(b"ent.c\",\"params\":{}}\n").unwrap();
        let polled = conn.poll_events();
        assert_eq!(polled.len(), 1);
        assert_eq!(polled[0]["method"], "hew.event.c");
        // A blocking read still blocks for its timeout: a socket left
        // non-blocking would report the same timeout at once.
        let started = Instant::now();
        assert!(matches!(
            conn.read_frame(Some(Duration::from_millis(20))),
            Err(LiveError::Timeout(_))
        ));
        assert!(
            started.elapsed() >= Duration::from_millis(15),
            "a blocking read returned after {:?}",
            started.elapsed()
        );
        server
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"hew.event.d\",\"params\":{}}\n")
            .unwrap();
        let frame = conn.read_frame(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(frame["method"], "hew.event.d");
        drop(server);
        assert!(conn.poll_events().is_empty());
        assert!(matches!(conn.read_frame(None), Err(LiveError::Closed)));
    }

    use super::*;
    #[cfg(unix)]
    use std::io::Write;

    fn request(method: &str, params: Value) -> Request {
        Request {
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(1)),
            method: method.to_string(),
            params: Some(params),
            document: None,
        }
    }

    #[test]
    fn a_relative_open_path_is_made_absolute_for_the_app() {
        let mut bare = request("hew.doc.open", json!({ "path": "models/house.hew" }));
        absolutize_open_path(&mut bare);
        let path = bare.params.unwrap()["path"].as_str().unwrap().to_string();
        assert!(Path::new(&path).is_absolute(), "{path}");
        // By component: Windows writes the separators its own way.
        assert!(Path::new(&path).ends_with("models/house.hew"), "{path}");

        let mut wrapped = request(
            "hew.doc.transact",
            json!({ "commands": [{ "method": "hew.doc.open", "params": { "path": "a.hew" } }] }),
        );
        absolutize_open_path(&mut wrapped);
        let path = wrapped.params.unwrap()["commands"][0]["params"]["path"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(Path::new(&path).is_absolute(), "{path}");
    }

    #[test]
    fn a_texture_path_is_read_here_and_sent_as_bytes() {
        let dir = scratch_dir("texture");
        let file = dir.join("grain.png");
        std::fs::write(&file, b"\x89PNG\r\n\x1a\nrest").unwrap();
        let path = file.to_str().unwrap();

        let mut bare = request(
            "hew.material.create",
            json!({ "name": "B", "texture": { "path": path, "world_size": [1, 1] } }),
        );
        attach_texture_inputs(&mut bare).unwrap();
        let texture = &bare.params.unwrap()["texture"];
        assert!(
            texture.get("path").is_none(),
            "the app gets bytes, not a path"
        );
        assert_eq!(
            api::commands::doc::decode_base64(texture["bytes_base64"].as_str().unwrap()).unwrap(),
            b"\x89PNG\r\n\x1a\nrest"
        );
        assert_eq!(texture["world_size"], json!([1, 1]));

        let mut wrapped = request(
            "hew.doc.transact",
            json!({ "commands": [
                { "method": "hew.material.create", "params": { "name": "B", "texture": { "path": path, "world_size": [1, 1] } } },
                { "method": "hew.material.create", "params": { "name": "C", "color": [1, 2, 3] } }
            ] }),
        );
        attach_texture_inputs(&mut wrapped).unwrap();
        let commands = &wrapped.params.unwrap()["commands"];
        assert!(commands[0]["params"]["texture"]["bytes_base64"].is_string());
        assert_eq!(
            commands[1]["params"],
            json!({ "name": "C", "color": [1, 2, 3] })
        );

        // Inline bytes are left alone; an unreadable file refuses load_failed.
        let mut inline = request(
            "hew.material.create",
            json!({ "name": "B", "texture": { "bytes_base64": "AAAA", "world_size": [1, 1] } }),
        );
        attach_texture_inputs(&mut inline).unwrap();
        assert_eq!(inline.params.unwrap()["texture"]["bytes_base64"], "AAAA");
        let mut missing = request(
            "hew.material.create",
            json!({ "name": "B", "texture": { "path": dir.join("nope.png").to_str().unwrap(), "world_size": [1, 1] } }),
        );
        let (index, refusal) = attach_texture_inputs(&mut missing).unwrap_err();
        assert_eq!((index, refusal.name.as_str()), (0, "load_failed"));

        // Inside a transaction the refusal names the command that failed.
        let mut second = request(
            "hew.doc.transact",
            json!({ "commands": [
                { "method": "hew.material.create", "params": { "name": "A", "color": [1, 2, 3] } },
                { "method": "hew.material.create", "params": { "name": "B", "texture": { "path": dir.join("nope.png").to_str().unwrap(), "world_size": [1, 1] } } }
            ] }),
        );
        assert_eq!(attach_texture_inputs(&mut second).unwrap_err().0, 1);

        // Only a regular file is read: a FIFO is refused at once, not waited on.
        #[cfg(unix)]
        {
            let fifo = dir.join("pipe");
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(&fifo)
                    .status()
                    .unwrap()
                    .success()
            );
            let mut piped = request(
                "hew.material.create",
                json!({ "name": "B", "texture": { "path": fifo.to_str().unwrap(), "world_size": [1, 1] } }),
            );
            let (_, refusal) = attach_texture_inputs(&mut piped).unwrap_err();
            assert_eq!(refusal.name, "load_failed");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn absolute_paths_and_other_commands_are_left_alone() {
        // On Windows a path with no drive letter is relative to the current
        // drive, so an absolute one needs the letter.
        let given = if cfg!(windows) {
            r"C:\m\a.hew"
        } else {
            "/m/a.hew"
        };
        let mut abs = request("hew.doc.open", json!({ "path": given }));
        absolutize_open_path(&mut abs);
        assert_eq!(abs.params.unwrap()["path"], given);
        let mut other = request(
            "hew.doc.export",
            json!({ "path": "rel.stl", "format": "stl" }),
        );
        absolutize_open_path(&mut other);
        assert_eq!(other.params.unwrap()["path"], "rel.stl");
    }

    #[test]
    fn only_a_live_hosts_capability_refusal_of_a_render_command_triggers_the_fallback() {
        let refusal = |name: &str| Response {
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(1)),
            result: None,
            error: Some(api::ErrorObject {
                code: -32000,
                message: "refused".to_string(),
                data: Some(json!({ "refusal": name })),
            }),
        };
        let missing = refusal("host_capability_missing");
        assert!(is_unrendered_by_live_host("hew.view.snapshot", &missing));
        assert!(is_unrendered_by_live_host(
            "hew.view.line_drawing",
            &missing
        ));
        assert!(!is_unrendered_by_live_host("hew.query.scene", &missing));
        assert!(!is_unrendered_by_live_host(
            "hew.view.snapshot",
            &refusal("nothing_to_render")
        ));
    }

    /// A fresh, process-unique scratch directory under `std::env::temp_dir()`.
    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hew-cli-live-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("scratch dir creates");
        dir
    }

    /// A short path for a real `UnixListener` bind: `std::env::temp_dir()`
    /// (already used by `scratch_dir` above for discovery-file fixtures) is
    /// too long on macOS once a test-specific subdirectory and filename are
    /// appended — `AF_UNIX` paths are capped at `SUN_LEN` (~104 bytes on
    /// macOS/BSD), so socket fixtures bind directly under `/tmp` instead.
    /// Windows has no `/tmp`, and discovery there trusts a plain file only
    /// under `%LOCALAPPDATA%`, where the temp dir is by default.
    fn short_socket_path(tag: &str) -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let base = if cfg!(windows) {
            std::env::temp_dir()
        } else {
            PathBuf::from("/tmp")
        };
        base.join(format!("hew-{tag}-{}-{n}.sock", std::process::id()))
    }

    fn write_instance_file(dir: &Path, pid: u32, socket: &str, token: &str, version: &str) {
        // Discovery only trusts an entry whose socket file is ours, so a
        // fixture must materialize the path it advertises (a plain file is
        // enough — nothing here connects).
        if !socket.is_empty() && !Path::new(socket).exists() {
            let _ = std::fs::write(socket, b"");
        }
        let path = dir.join(format!("instance-{pid}.json"));
        let body = json!({ "socket": socket, "token": token, "pid": pid, "version": version });
        std::fs::write(&path, serde_json::to_vec(&body).unwrap()).unwrap();
    }

    /// A discovery entry whose socket belongs to someone else (or does
    /// not exist at all) is never trusted: connecting to it would forward
    /// every envelope to whoever owns that socket. Adversarial review
    /// found the client trusting the `socket` field verbatim.
    #[test]
    fn discover_in_skips_an_entry_whose_socket_is_not_ours() {
        let dir = scratch_dir("foreign-socket");
        let path = dir.join(format!("instance-{}.json", std::process::id()));
        // /dev/null is a real path this user does not own (root does).
        let body = json!({
            "socket": "/dev/null", "token": "t", "pid": std::process::id(), "version": "0.5.0",
        });
        std::fs::write(&path, serde_json::to_vec(&body).unwrap()).unwrap();

        assert!(
            discover_in(&dir).is_empty(),
            "an entry pointing at a socket we do not own must not be trusted"
        );
        assert!(
            path.exists(),
            "an untrusted-but-live entry is left alone, not deleted"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Sweeping a stale entry removes its socket too — deleting only the
    /// JSON orphans the socket permanently, since nothing else knows the
    /// pairing once the entry is gone. Found while tearing down a live
    /// verification run.
    #[test]
    fn discover_in_sweeps_a_stale_entrys_socket_alongside_its_file() {
        let dir = scratch_dir("stale-socket");
        let dead_pid = 999_998_u32;
        let sock = dir.join(format!("instance-{dead_pid}.sock"));
        std::fs::write(&sock, b"").unwrap();
        write_instance_file(&dir, dead_pid, sock.to_str().unwrap(), "tok", "0.5.0");
        let json = dir.join(format!("instance-{dead_pid}.json"));

        assert!(discover_in(&dir).is_empty());
        assert!(!json.exists(), "the stale discovery file is deleted");
        assert!(!sock.exists(), "and so is the socket it named");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Staleness cleanup must not depend on the socket check: a dead pid's
    /// file is deleted whatever its socket field names (the ordering bug
    /// the socket check introduced when it ran first).
    #[test]
    fn discover_in_still_deletes_a_dead_entry_with_an_unusable_socket() {
        let dir = scratch_dir("dead-unusable");
        let dead_pid = 999_999_u32;
        let path = dir.join(format!("instance-{dead_pid}.json"));
        let body = json!({
            "socket": "/dev/null", "token": "t", "pid": dead_pid, "version": "0.5.0",
        });
        std::fs::write(&path, serde_json::to_vec(&body).unwrap()).unwrap();

        assert!(discover_in(&dir).is_empty());
        assert!(!path.exists(), "a dead pid's file is swept regardless");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn discover_in_ignores_a_directory_that_does_not_exist() {
        let dir = std::env::temp_dir().join("hew-cli-live-test-nonexistent-dir-really");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(discover_in(&dir).is_empty());
    }

    #[test]
    fn discover_in_finds_a_live_instance_and_ignores_non_matching_files() {
        let dir = scratch_dir("basic");
        let sock = short_socket_path("basic");
        write_instance_file(
            &dir,
            std::process::id(),
            sock.to_str().unwrap(),
            "tok-a",
            "1.2.3",
        );
        // Noise that must not be picked up.
        std::fs::write(dir.join("not-an-instance.json"), b"{}").unwrap();
        std::fs::write(dir.join("instance-not-json.txt"), b"nope").unwrap();

        let found = discover_in(&dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, std::process::id());
        assert_eq!(found[0].token, "tok-a");
        assert_eq!(found[0].version, "1.2.3");

        let _ = std::fs::remove_file(&sock);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn discover_in_ignores_unknown_fields_and_a_malformed_file() {
        let dir = scratch_dir("lenient");
        let sock = short_socket_path("lenient");
        std::fs::write(&sock, b"").unwrap();
        let path = dir.join(format!("instance-{}.json", std::process::id()));
        let body = json!({
            "socket": sock, "token": "t", "pid": std::process::id(), "version": "0.5.0",
            "future_field_we_have_never_heard_of": { "nested": true },
        });
        std::fs::write(&path, serde_json::to_vec(&body).unwrap()).unwrap();
        std::fs::write(dir.join("instance-garbage.json"), b"{not json at all").unwrap();

        let found = discover_in(&dir);
        assert_eq!(
            found.len(),
            1,
            "the malformed sibling is skipped, not fatal"
        );
        assert_eq!(found[0].token, "t");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A discovery file naming a pid that is not (and, for a fixed high
    /// constant, will essentially never be) a running process is stale:
    /// discovery both excludes it AND deletes the file, per §11.2's
    /// validate-then-use contract.
    #[test]
    fn discover_in_deletes_a_stale_file_for_a_dead_pid() {
        let dir = scratch_dir("stale");
        // A pid vanishingly unlikely to be alive.
        const DEAD_PID: u32 = 999_999;
        write_instance_file(&dir, DEAD_PID, "/tmp/dead.sock", "tok-dead", "0.5.0");
        let file_path = dir.join(format!("instance-{DEAD_PID}.json"));
        assert!(file_path.exists());

        let found = discover_in(&dir);
        assert!(found.is_empty(), "a dead pid's instance is not a candidate");
        assert!(!file_path.exists(), "the stale file was deleted");

        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------- windows pipe-path shape
    //
    // `is_local_pipe_path` is pure string logic and runs on every
    // platform (see its doc comment) — this is the compile-checked-
    // everywhere, run-everywhere counterpart to the Windows-only
    // `owned_by_us`/`is_under_real_local_appdata` tests further down,
    // which need a real Windows filesystem.

    #[test]
    fn is_local_pipe_path_accepts_the_documented_shape() {
        assert!(is_local_pipe_path(r"\\.\pipe\hew-1234"));
    }

    #[test]
    fn is_local_pipe_path_rejects_a_remote_unc_host() {
        assert!(!is_local_pipe_path(r"\\attacker-host\pipe\x"));
    }

    #[test]
    fn is_local_pipe_path_rejects_the_bare_dot_with_no_pipe_name() {
        assert!(!is_local_pipe_path(r"\\.\pipe\"));
    }

    #[test]
    fn is_local_pipe_path_rejects_a_non_pipe_path() {
        assert!(!is_local_pipe_path(r"C:\Windows\System32"));
        assert!(!is_local_pipe_path("/tmp/whatever.sock"));
    }

    #[test]
    fn is_local_pipe_path_rejects_embedded_separators() {
        assert!(!is_local_pipe_path(r"\\.\pipe\hew-1234\..\other"));
        assert!(!is_local_pipe_path(r"\\.\pipe\hew-1234/other"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_owned_by_us_accepts_a_local_pipe_path() {
        assert!(owned_by_us(Path::new(r"\\.\pipe\hew-1234")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_owned_by_us_rejects_a_remote_unc_pipe_path() {
        assert!(!owned_by_us(Path::new(r"\\attacker-host\pipe\x")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_is_under_real_local_appdata_accepts_local_appdata_itself() {
        let local = std::env::var_os("LOCALAPPDATA").expect("set on any real Windows session");
        assert!(is_under_real_local_appdata(Path::new(&local)));
    }

    #[cfg(windows)]
    #[test]
    fn windows_is_under_real_local_appdata_rejects_a_path_outside_it() {
        // The Windows drive root is never under %LOCALAPPDATA%.
        let local = std::env::var_os("LOCALAPPDATA").expect("set on any real Windows session");
        let root = Path::new(&local)
            .components()
            .next()
            .map(|c| Path::new(c.as_os_str()))
            .expect("a drive-letter root component");
        assert!(!is_under_real_local_appdata(root));
    }

    #[test]
    fn select_with_zero_candidates_is_no_instances() {
        assert!(matches!(
            select(Vec::new(), None),
            Err(LiveError::NoInstances)
        ));
    }

    #[test]
    fn select_with_multiple_candidates_and_no_instance_flag_is_ambiguous() {
        let a = Instance {
            socket: "s1".into(),
            token: "t1".into(),
            pid: 100,
            version: "0.5.0".into(),
            file: PathBuf::new(),
        };
        let b = Instance {
            socket: "s2".into(),
            token: "t2".into(),
            pid: 200,
            version: "0.5.1".into(),
            file: PathBuf::new(),
        };
        let err = select(vec![a, b], None).unwrap_err();
        match err {
            LiveError::Ambiguous(instances) => assert_eq!(instances.len(), 2),
            other => panic!("expected Ambiguous, got {other:?}"),
        }
    }

    #[test]
    fn select_with_instance_flag_picks_the_matching_pid() {
        let a = Instance {
            socket: "s1".into(),
            token: "t1".into(),
            pid: 100,
            version: "0.5.0".into(),
            file: PathBuf::new(),
        };
        let b = Instance {
            socket: "s2".into(),
            token: "t2".into(),
            pid: 200,
            version: "0.5.1".into(),
            file: PathBuf::new(),
        };
        let picked = select(vec![a, b], Some(200)).expect("pid 200 exists");
        assert_eq!(picked.pid, 200);
        assert_eq!(picked.token, "t2");
    }

    #[test]
    fn select_with_instance_flag_and_no_match_is_instance_not_found() {
        let a = Instance {
            socket: "s1".into(),
            token: "t1".into(),
            pid: 100,
            version: "0.5.0".into(),
            file: PathBuf::new(),
        };
        let err = select(vec![a], Some(999)).unwrap_err();
        assert!(matches!(err, LiveError::InstanceNotFound(999)));
    }

    // ------------------------------------------------- loopback handshake

    /// A fake desktop instance: a background thread accepts exactly one
    /// connection on a real `UnixListener`, asserts the first frame is
    /// `hew.meta.hello` carrying the expected token, replies a canned hello
    /// result, then echoes back one canned reply for whatever envelope it
    /// receives next — proving `LiveSession`'s handshake + forwarding
    /// without any real Hew app involved.
    #[cfg(unix)]
    #[test]
    fn live_session_handshakes_with_the_token_and_forwards_one_envelope() {
        use std::io::{BufRead, BufReader};
        use std::os::unix::net::UnixListener;

        let socket_path = short_socket_path("loopback");
        let listener = UnixListener::bind(&socket_path).expect("bind the fake socket");

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept the one connection");
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;

            // First frame: hello, carrying the injected token.
            let mut line = String::new();
            reader.read_line(&mut line).expect("read hello frame");
            let hello: Value = serde_json::from_str(line.trim_end()).unwrap();
            assert_eq!(hello["method"], "hew.meta.hello");
            assert_eq!(hello["params"]["token"], "secret-token");
            // Other hello params are preserved through the injection.
            assert_eq!(hello["params"]["client"]["name"], "hew-cli:test");

            let hello_reply = json!({
                "jsonrpc": "2.0", "id": hello["id"],
                "result": {
                    "protocol": 1, "app": { "name": "hew", "version": "0.5.0" },
                    "profile": "app", "encoding": "json", "documents": [],
                },
            });
            writeln!(writer, "{hello_reply}").unwrap();

            // One forwarded envelope, echoed back as a canned reply.
            let mut line2 = String::new();
            reader.read_line(&mut line2).expect("read forwarded frame");
            let forwarded: Value = serde_json::from_str(line2.trim_end()).unwrap();
            assert_eq!(forwarded["method"], "hew.query.scene");

            let canned_reply = json!({
                "jsonrpc": "2.0", "id": forwarded["id"],
                "result": { "tree": [] },
            });
            writeln!(writer, "{canned_reply}").unwrap();
        });

        let instance = Instance {
            socket: socket_path.to_str().unwrap().to_string(),
            token: "secret-token".to_string(),
            pid: std::process::id(),
            version: "0.5.0".to_string(),
            file: PathBuf::new(),
        };
        let hello_request = build_hello_request("hew-cli:test");
        let mut session =
            LiveSession::handshake(instance, hello_request).expect("handshake succeeds");
        assert_eq!(session.granted_grant(), Grant::app());
        assert_eq!(
            session.hello_response.result.as_ref().unwrap()["profile"],
            "app"
        );

        let request = Request {
            document: None,
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Text("q1".to_string())),
            method: "hew.query.scene".to_string(),
            params: Some(json!({})),
        };
        let outcome = session.dispatch(request).expect("forward succeeds");
        let DispatchOutcome::Reply(response) = outcome else {
            panic!("a request with an id must reply");
        };
        assert_eq!(response.result.unwrap()["tree"], json!([]));

        server
            .join()
            .expect("fake instance thread completes cleanly");
        let _ = std::fs::remove_file(&socket_path);
    }

    /// A notification (no `id`) is dropped without ever touching the wire —
    /// mirrors `api::Connection::dispatch`'s own contract (§4.1).
    #[cfg(unix)]
    #[test]
    fn live_session_drops_a_notification_without_writing_to_the_socket() {
        use std::io::BufReader;
        use std::os::unix::net::UnixListener;

        let socket_path = short_socket_path("loopback-notif");
        let listener = UnixListener::bind(&socket_path).expect("bind the fake socket");

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
            let hello: Value = serde_json::from_str(line.trim_end()).unwrap();
            let hello_reply = json!({
                "jsonrpc": "2.0", "id": hello["id"],
                "result": { "protocol": 1, "app": {"name":"hew","version":"0.5.0"}, "profile": "app", "encoding": "json", "documents": [] },
            });
            writeln!(writer, "{hello_reply}").unwrap();
            // Nothing else should ever arrive — the test proves this by
            // simply not reading again and letting the client-side
            // assertion (Dropped, no hang) be the real check.
        });

        let instance = Instance {
            socket: socket_path.to_str().unwrap().to_string(),
            token: "tok".to_string(),
            pid: std::process::id(),
            version: "0.5.0".to_string(),
            file: PathBuf::new(),
        };
        let mut session = LiveSession::handshake(instance, build_hello_request("hew-cli:test"))
            .expect("handshake succeeds");

        let notification = Request {
            document: None,
            jsonrpc: "2.0".to_string(),
            id: None,
            method: "hew.event.whatever".to_string(),
            params: None,
        };
        let outcome = session
            .dispatch(notification)
            .expect("dropping never errors");
        assert!(matches!(outcome, DispatchOutcome::Dropped));

        server
            .join()
            .expect("fake instance thread completes cleanly");
        let _ = std::fs::remove_file(&socket_path);
    }

    #[test]
    fn build_hello_request_carries_protocol_1_and_the_client_name() {
        let req = build_hello_request("hew-cli:test");
        assert_eq!(req.method, "hew.meta.hello");
        let params = req.params.unwrap();
        assert_eq!(params["protocol"], 1);
        assert_eq!(params["client"]["name"], "hew-cli:test");
    }

    // -------------------------------------------------- windows transport
    //
    // These compile-check on every platform this crate targets but only
    // RUN on Windows (`cargo test -p hew-cli` on macOS/Linux silently skips
    // them, same as the `#[cfg(unix)]` loopback tests above skip on
    // Windows) — this file's module doc explains why a real Windows run is
    // still needed beyond `cargo check --target x86_64-pc-windows-msvc`.

    #[cfg(windows)]
    #[test]
    fn windows_is_pid_alive_is_true_for_the_current_process() {
        assert!(is_pid_alive(std::process::id()));
    }

    #[cfg(windows)]
    #[test]
    fn windows_is_pid_alive_is_false_for_a_pid_that_is_almost_certainly_dead() {
        assert!(!is_pid_alive(999_999));
    }

    /// The Windows analogue of `live_session_handshakes_with_the_token_and_
    /// forwards_one_envelope` above: a fake desktop instance built directly
    /// from `windows-sys` named-pipe calls (not through
    /// `shells/tauri`, a separate crate this one cannot depend on) accepts
    /// one connection, asserts the first frame is `hew.meta.hello` carrying
    /// the injected token, replies, then echoes one forwarded envelope —
    /// proving `RawConn`/`LiveSession` end to end against a real pipe.
    #[cfg(windows)]
    #[test]
    fn live_session_handshakes_over_a_named_pipe_and_forwards_one_envelope() {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::ptr;
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
        use windows_sys::Win32::System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_TYPE_BYTE, PIPE_WAIT,
        };

        struct SendHandle(HANDLE);
        unsafe impl Send for SendHandle {}

        fn wide(s: &str) -> Vec<u16> {
            OsStr::new(s)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        }

        fn read_line(handle: HANDLE) -> String {
            let mut buf = [0u8; 4096];
            let mut n: u32 = 0;
            let ok = unsafe {
                ReadFile(
                    handle,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    &mut n,
                    ptr::null_mut(),
                )
            };
            assert_ne!(ok, 0, "ReadFile failed");
            String::from_utf8_lossy(&buf[..n as usize])
                .trim_end()
                .to_string()
        }

        fn write_line(handle: HANDLE, line: &str) {
            let mut bytes = line.as_bytes().to_vec();
            bytes.push(b'\n');
            let mut n: u32 = 0;
            let ok = unsafe {
                WriteFile(
                    handle,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                    &mut n,
                    ptr::null_mut(),
                )
            };
            assert_ne!(ok, 0, "WriteFile failed");
        }

        let pipe_name = format!(r"\\.\pipe\hew-cli-test-{}", std::process::id());
        let name_w = wide(&pipe_name);
        let handle = unsafe {
            CreateNamedPipeW(
                name_w.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                ptr::null_mut(),
            )
        };
        assert_ne!(handle, INVALID_HANDLE_VALUE, "CreateNamedPipeW failed");
        let server_handle = SendHandle(handle);

        let server = std::thread::spawn(move || {
            // Force whole-value capture of `server_handle` (and so its
            // `Send` impl; Rust 2021 closures otherwise capture the bare
            // `HANDLE` field, a raw pointer) before projecting into it.
            let server_handle = server_handle;
            let handle = server_handle.0;
            let connected = unsafe { ConnectNamedPipe(handle, ptr::null_mut()) };
            let _ = connected; // ERROR_PIPE_CONNECTED (already connected) is fine too

            let hello_line = read_line(handle);
            let hello: Value = serde_json::from_str(&hello_line).unwrap();
            assert_eq!(hello["method"], "hew.meta.hello");
            assert_eq!(hello["params"]["token"], "secret-token");
            assert_eq!(hello["params"]["client"]["name"], "hew-cli:test");

            write_line(
                handle,
                &json!({
                    "jsonrpc": "2.0", "id": hello["id"],
                    "result": {
                        "protocol": 1, "app": { "name": "hew", "version": "0.5.0" },
                        "profile": "app", "encoding": "json", "documents": [],
                    },
                })
                .to_string(),
            );

            let forwarded_line = read_line(handle);
            let forwarded: Value = serde_json::from_str(&forwarded_line).unwrap();
            assert_eq!(forwarded["method"], "hew.query.scene");
            write_line(
                handle,
                &json!({
                    "jsonrpc": "2.0", "id": forwarded["id"],
                    "result": { "tree": [] },
                })
                .to_string(),
            );

            unsafe { CloseHandle(handle) };
        });

        let instance = Instance {
            socket: pipe_name,
            token: "secret-token".to_string(),
            pid: std::process::id(),
            version: "0.5.0".to_string(),
            file: PathBuf::new(),
        };
        let hello_request = build_hello_request("hew-cli:test");
        let mut session =
            LiveSession::handshake(instance, hello_request).expect("handshake succeeds");
        assert_eq!(session.granted_grant(), Grant::app());

        let request = Request {
            document: None,
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Text("q1".to_string())),
            method: "hew.query.scene".to_string(),
            params: Some(json!({})),
        };
        let outcome = session.dispatch(request).expect("forward succeeds");
        let DispatchOutcome::Reply(response) = outcome else {
            panic!("a request with an id must reply");
        };
        assert_eq!(response.result.unwrap()["tree"], json!([]));

        server
            .join()
            .expect("fake instance thread completes cleanly");
    }

    /// The Windows twin of `a_timed_out_read_keeps_its_partial_frame`, plus
    /// what a synchronous handle could not do: after reads that timed out
    /// (and were cancelled), a request still goes out and its reply, with
    /// the event the server sent ahead of it, comes back; events sent while
    /// the client is idle are picked up by `poll_events`.
    #[cfg(windows)]
    #[test]
    fn windows_timed_out_reads_keep_partial_frames_and_leave_the_pipe_usable() {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::ptr;
        use windows_sys::Win32::Foundation::{
            CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
        };
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile,
            WriteFile,
        };
        use windows_sys::Win32::System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_TYPE_BYTE, PIPE_WAIT,
        };

        struct SendHandle(HANDLE);
        unsafe impl Send for SendHandle {}

        let name: Vec<u16> = OsStr::new(&format!(
            r"\\.\pipe\hew-cli-test-overlapped-{}",
            std::process::id()
        ))
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
        // The fake server stays synchronous: only the client's handle
        // mode is under test.
        let server = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                ptr::null_mut(),
            )
        };
        assert_ne!(server, INVALID_HANDLE_VALUE, "CreateNamedPipeW failed");
        let server = SendHandle(server);
        let (step_tx, step_rx) = std::sync::mpsc::channel::<&'static [u8]>();
        let server_thread = std::thread::spawn(move || {
            let server = server;
            unsafe { ConnectNamedPipe(server.0, ptr::null_mut()) };
            for bytes in step_rx {
                if bytes.is_empty() {
                    // Answer one request: read it, then send an event and
                    // the reply to its id.
                    let mut buf = [0u8; 4096];
                    let mut n = 0u32;
                    let ok = unsafe {
                        ReadFile(server.0, buf.as_mut_ptr(), 4096, &mut n, ptr::null_mut())
                    };
                    assert_ne!(ok, 0, "server ReadFile");
                    let request: Value =
                        serde_json::from_slice(&buf[..n as usize]).expect("one whole request");
                    let reply = format!(
                        "{{\"jsonrpc\":\"2.0\",\"method\":\"hew.event.units_changed\",\"params\":{{}}}}\n{}\n",
                        json!({"jsonrpc": "2.0", "id": request["id"], "result": {}})
                    );
                    let mut n = 0u32;
                    unsafe {
                        WriteFile(
                            server.0,
                            reply.as_ptr(),
                            reply.len() as u32,
                            &mut n,
                            ptr::null_mut(),
                        )
                    };
                    continue;
                }
                let mut n = 0u32;
                let ok = unsafe {
                    WriteFile(
                        server.0,
                        bytes.as_ptr(),
                        bytes.len() as u32,
                        &mut n,
                        ptr::null_mut(),
                    )
                };
                assert_ne!(ok, 0, "server WriteFile");
            }
            unsafe { CloseHandle(server.0) };
        });
        let client = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                ptr::null_mut(),
            )
        };
        assert_ne!(client, INVALID_HANDLE_VALUE, "the client end opens");
        let mut conn = transport::from_handle(client);

        assert!(matches!(
            conn.read_frame(Some(Duration::ZERO)),
            Err(LiveError::Timeout(_))
        ));
        step_tx
            .send(br#"{"jsonrpc":"2.0","method":"hew.ev"#)
            .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(matches!(
            conn.read_frame(Some(Duration::from_millis(20))),
            Err(LiveError::Timeout(_))
        ));
        step_tx
            .send(b"ent.units_changed\",\"params\":{}}\n")
            .unwrap();
        let frame = conn.read_frame(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(frame["method"], "hew.event.units_changed");

        // An idle client's events, a stray reply dropped.
        step_tx
            .send(b"{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{}}\n{\"jsonrpc\":\"2.0\",\"method\":\"hew.event.plugin_state\",\"params\":{}}\n")
            .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let polled = conn.poll_events();
        assert_eq!(polled.len(), 1);
        assert_eq!(polled[0]["method"], "hew.event.plugin_state");

        // After all those cancelled reads, a request still round-trips,
        // and the event ahead of its reply is set aside.
        step_tx.send(b"").unwrap();
        let reply = conn
            .send_receive(&Request {
                document: None,
                jsonrpc: "2.0".to_string(),
                id: Some(RequestId::Number(7)),
                method: "hew.meta.ping".to_string(),
                params: None,
            })
            .expect("the request round-trips");
        assert_eq!(reply.id, Some(RequestId::Number(7)));
        let events = conn.take_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["method"], "hew.event.units_changed");

        drop(step_tx);
        server_thread.join().unwrap();
        assert!(matches!(conn.read_frame(None), Err(LiveError::Closed)));
    }

    #[test]
    fn granted_grant_reads_core_app_and_plugin_hellos() {
        assert_eq!(
            grant_from_hello(Some(&json!({"profile": "core"}))),
            Grant::core()
        );
        assert_eq!(
            grant_from_hello(Some(&json!({"profile": "app"}))),
            Grant::app()
        );
        let grant = json!({
            "ceiling": "core",
            "permissions": ["model.read"],
            "plugin": "com.example.p",
            "app": null,
            "document": "doc_1"
        });
        let got = grant_from_hello(Some(&json!({"profile": "plugin", "grant": grant})));
        assert_eq!(got.plugin.as_deref(), Some("com.example.p"));
        assert!(got.holds(&api::Permission::ModelRead));
        // A plugin hello without a readable grant falls back to core.
        assert_eq!(
            grant_from_hello(Some(&json!({"profile": "plugin"}))),
            Grant::core()
        );
        assert_eq!(
            grant_from_hello(Some(&json!({"profile": "plugin", "grant": {"ceiling": 3}}))),
            Grant::core()
        );
    }

    /// A fake app for [`await_launched`]: each connection reads one hello
    /// and, `after` that long, answers it as `error` says (`None` success).
    /// `after: None` never answers. Returns the instance and the count of
    /// connections.
    #[cfg(unix)]
    fn launched_app(
        tag: &str,
        after: Option<Duration>,
        error: Option<i64>,
    ) -> (Instance, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{BufRead, BufReader, Write};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let socket = format!("/tmp/hew-launch-{tag}-{}.sock", std::process::id());
        let _ = std::fs::remove_file(&socket);
        let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
        let count = std::sync::Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.expect("accept");
                seen.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let mut line = String::new();
                    BufReader::new(stream.try_clone().unwrap())
                        .read_line(&mut line)
                        .unwrap();
                    let Some(after) = after else {
                        std::thread::sleep(Duration::from_secs(60));
                        return;
                    };
                    std::thread::sleep(after);
                    let id = serde_json::from_str::<Value>(&line).unwrap()["id"].clone();
                    let reply = match error {
                        Some(code) => json!({ "jsonrpc": "2.0", "id": id,
                            "error": { "code": code, "message": "no" } }),
                        None => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
                    };
                    let _ = writeln!(stream, "{reply}");
                });
            }
        });
        let instance = Instance {
            socket: socket.clone(),
            token: "t".to_string(),
            pid: std::process::id(),
            version: "0.0.0".to_string(),
            file: PathBuf::from(socket),
        };
        (instance, count)
    }

    /// Runs [`await_launched`] with `appear` 300 ms and `limit` 2 s; `None`
    /// if it is still waiting after 8 s.
    #[cfg(unix)]
    fn launch_against(found: Vec<Instance>) -> Option<(Result<(), String>, Duration)> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let start = Instant::now();
            let outcome = await_launched(
                &LiveOptions::default(),
                build_hello_request("test"),
                move || found.clone(),
                Duration::from_millis(300),
                Duration::from_secs(2),
            );
            let _ = tx.send((
                outcome.map(|_| ()).map_err(|e| e.to_string()),
                start.elapsed(),
            ));
        });
        rx.recv_timeout(Duration::from_secs(8)).ok()
    }

    #[cfg(unix)]
    #[test]
    fn a_launch_that_never_appears_gives_up_after_the_appear_span() {
        let (outcome, took) = launch_against(Vec::new()).expect("it gives up");
        assert!(outcome.is_err());
        assert!(took < Duration::from_millis(1500), "{took:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_hello_sent_in_time_is_waited_for() {
        let (instance, count) = launched_app("slow", Some(Duration::from_millis(900)), None);
        let (outcome, _) = launch_against(vec![instance]).expect("it ends");
        assert_eq!(outcome, Ok(()));
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_hello_refused_after_the_appear_span_is_not_retried() {
        let (instance, count) =
            launched_app("refused", Some(Duration::from_millis(900)), Some(-32003));
        let (outcome, _) = launch_against(vec![instance]).expect("it gives up");
        let message = outcome.expect_err("refused");
        assert!(message.contains("-32003"), "{message}");
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_hello_never_answered_ends_at_the_limit() {
        let (instance, _) = launched_app("silent", None, None);
        let (outcome, took) = launch_against(vec![instance]).expect("it gives up");
        let message = outcome.expect_err("never answered");
        assert!(message.contains("hello"), "{message}");
        assert!(took < Duration::from_secs(4), "{took:?}");
    }

    /// A connect that times out is reported as itself, however late: only a
    /// wait for the hello's reply is the launch running out of time. The
    /// listener never accepts and its backlog is full, so a connect blocks.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_late_connect_timeout_keeps_its_cause() {
        use std::os::unix::net::{UnixListener, UnixStream};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let socket = format!("/tmp/hew-launch-backlog-{}.sock", std::process::id());
        let _ = std::fs::remove_file(&socket);
        let _listener = UnixListener::bind(&socket).expect("bind");
        let queued = std::sync::Arc::new(AtomicUsize::new(0));
        let (count, path) = (queued.clone(), socket.clone());
        // Ends blocked in `connect` once the backlog is full; a closed
        // connection keeps its place in the queue.
        std::thread::spawn(move || {
            while UnixStream::connect(&path).is_ok() {
                count.fetch_add(1, Ordering::SeqCst);
            }
        });
        let mut last = usize::MAX;
        while queued.load(Ordering::SeqCst) != last {
            last = queued.load(Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(500));
        }
        let instance = Instance {
            socket: socket.clone(),
            token: "t".to_string(),
            pid: std::process::id(),
            version: "0.0.0".to_string(),
            file: PathBuf::from(&socket),
        };
        let outcome = await_launched(
            &LiveOptions::default(),
            build_hello_request("test"),
            move || vec![instance.clone()],
            Duration::from_millis(300),
            Duration::from_secs(30),
        );
        let _ = std::fs::remove_file(&socket);
        let message = outcome.map(|_| ()).expect_err("no connection").to_string();
        assert!(message.contains("connecting to"), "{message}");
    }
}
