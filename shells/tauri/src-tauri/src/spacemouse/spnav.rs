//! 3D mouse input on Linux and the BSDs: spacenavd, the free 3D mouse daemon
//! (the webview, WebKitGTK, has no WebHID).
//!
//! A client connects to the daemon's Unix socket and receives fixed-size
//! records. spacenavd already applies the user's sensitivity, dead zones,
//! and axis mapping (spnavcfg), so the numbers forwarded here are the ones
//! every other spacenavd client sees.
//!
//! Every record is eight native-endian `i32`s:
//!
//! - motion: `[0, x, y, z, rx, ry, rz, period_ms]`
//! - button press: `[1, button, 1, 0, 0, 0, 0, 0]`
//! - button release: `[2, button, 0, 0, 0, 0, 0, 0]`
//! - device added or removed: `[3, 0 or 1, id, type, vendor, product, 0, 0]`
//!
//! A release of the cap sends a motion record of zeros, but unplugging the
//! device with the cap off center does not: only the device record tells.
//! spacenavd sends it since 1.0, to a client that asks for version 1 of the
//! protocol (`handshake`). An older daemon speaks version 0, the first three
//! records, and with it the view goes on after an unplug until the device
//! is back.
//!
//! The reader runs on its own thread for the life of the app. When the
//! socket is missing or the daemon goes away, it retries every few seconds,
//! so a daemon started (or restarted) after Hew is picked up.

use super::{Button, Motion, BUTTON_EVENT, MOTION_EVENT};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::Emitter;

/// Set while the daemon's socket is open.
static CONNECTED: AtomicBool = AtomicBool::new(false);

/// Whether the daemon is connected now.
pub(super) fn connected() -> bool {
    CONNECTED.load(Ordering::Relaxed)
}

/// How long to wait before looking for the daemon again.
const RETRY: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Record {
    Motion(Motion),
    Button(Button),
    /// A device went away.
    Removed,
}

/// Asks for version 1 of the protocol; the daemon answers with the same
/// word, the version it chose in the low byte.
const PROTOCOL_1: i32 = 0x7faa_5501;

/// How long the daemon has to answer `PROTOCOL_1`, as libspnav waits.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_millis(300);

/// Size of one record.
const RECORD_LEN: usize = 32;

/// Decodes one record; one of no interest here is `None`.
fn parse_record(bytes: &[u8; RECORD_LEN]) -> Option<Record> {
    let mut v = [0i32; 8];
    for (value, chunk) in v.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *value = i32::from_ne_bytes(*chunk);
    }
    match v[0] {
        0 => Some(Record::Motion(Motion {
            t: [v[1], v[2], v[3]],
            r: [v[4], v[5], v[6]],
            period: v[7],
        })),
        1 | 2 => Some(Record::Button(Button {
            button: v[1],
            pressed: v[0] == 1,
        })),
        3 if v[1] == 1 => Some(Record::Removed),
        _ => None,
    }
}

/// Where spacenavd listens: `SPNAV_SOCKET` when set (libspnav reads the
/// same variable), else its two default paths.
fn socket_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(p) = std::env::var_os("SPNAV_SOCKET") {
        paths.push(PathBuf::from(p));
    }
    paths.push(PathBuf::from("/run/spnav.sock"));
    paths.push(PathBuf::from("/var/run/spnav.sock"));
    paths
}

fn open(paths: &[PathBuf]) -> Option<UnixStream> {
    paths.iter().find_map(|p| UnixStream::connect(p).ok())
}

/// Asks for version 1 of the protocol. An error when the daemon does not
/// answer in time.
fn handshake(stream: &mut UnixStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.write_all(&PROTOCOL_1.to_ne_bytes())?;
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    loop {
        let mut word = [0u8; 4];
        stream.read_exact(&mut word)?;
        if i32::from_ne_bytes(word) == PROTOCOL_1 {
            return stream.set_read_timeout(None);
        }
        // A record sent before the answer: the word was its type, skip the
        // rest. The cap's next motion record brings it up to date.
        stream.read_exact(&mut [0u8; RECORD_LEN - 4])?;
        if Instant::now() >= deadline {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
    }
}

/// Connects to the daemon, with version 1 of the protocol if it knows it.
/// A daemon older than 1.0 takes the request for a sensitivity, and not a
/// number at that, so the connection it was sent on is dropped for a new
/// one, which starts from the default.
fn connect(paths: &[PathBuf]) -> Option<UnixStream> {
    let mut stream = open(paths)?;
    match handshake(&mut stream) {
        Ok(()) => Some(stream),
        Err(_) => {
            drop(stream);
            open(paths)
        }
    }
}

pub(super) fn start(app: tauri::AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("hew-spacemouse".into())
        .spawn(move || run(&app));
    if let Err(e) = spawned {
        eprintln!("hew: 3D mouse input disabled — could not start its thread: {e}");
    }
}

fn forward(app: &tauri::AppHandle, record: Record) {
    let sent = match record {
        Record::Motion(m) => app.emit(MOTION_EVENT, m),
        Record::Button(b) => app.emit(BUTTON_EVENT, b),
        // Perhaps with the cap off center: stop the view.
        Record::Removed => app.emit(MOTION_EVENT, Motion::REST),
    };
    if let Err(e) = sent {
        eprintln!("hew: could not forward a 3D mouse event: {e}");
    }
}

/// Hands on every record until the daemon goes away, which takes the device
/// with it.
fn read(mut stream: UnixStream, mut forward: impl FnMut(Record)) {
    let mut buf = [0u8; RECORD_LEN];
    while stream.read_exact(&mut buf).is_ok() {
        if let Some(record) = parse_record(&buf) {
            forward(record);
        }
    }
    forward(Record::Removed);
}

fn run(app: &tauri::AppHandle) {
    let paths = socket_paths();
    let mut announced = false;
    loop {
        let Some(stream) = connect(&paths) else {
            std::thread::sleep(RETRY);
            continue;
        };
        if !announced {
            eprintln!("hew: 3D mouse connected through spacenavd");
            announced = true;
        }
        CONNECTED.store(true, Ordering::Relaxed);
        read(stream, |record| forward(app, record));
        CONNECTED.store(false, Ordering::Relaxed);
        std::thread::sleep(RETRY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn record(v: [i32; 8]) -> [u8; RECORD_LEN] {
        let mut out = [0u8; RECORD_LEN];
        for (i, x) in v.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&x.to_ne_bytes());
        }
        out
    }

    #[test]
    fn a_motion_record_decodes_axes_and_period() {
        let got = parse_record(&record([0, 250, -12, 3, -250, 40, -500, 8]));
        assert_eq!(
            got,
            Some(Record::Motion(Motion {
                t: [250, -12, 3],
                r: [-250, 40, -500],
                period: 8,
            }))
        );
    }

    #[test]
    fn press_and_release_decode_as_button_changes() {
        assert_eq!(
            parse_record(&record([1, 6, 1, 0, 0, 0, 0, 0])),
            Some(Record::Button(Button {
                button: 6,
                pressed: true
            }))
        );
        assert_eq!(
            parse_record(&record([2, 6, 0, 0, 0, 0, 0, 0])),
            Some(Record::Button(Button {
                button: 6,
                pressed: false
            }))
        );
    }

    #[test]
    fn an_unknown_record_type_is_skipped() {
        assert_eq!(parse_record(&record([5, 1, 2, 3, 4, 5, 6, 7])), None);
    }
    #[test]
    fn only_a_device_going_away_counts_as_removed() {
        assert_eq!(
            parse_record(&record([3, 1, 0, 0x209, 0x46d, 0xc62b, 0, 0])),
            Some(Record::Removed)
        );
        assert_eq!(
            parse_record(&record([3, 0, 0, 0x209, 0x46d, 0xc62b, 0, 0])),
            None
        );
    }

    /// A stand-in for the daemon, listening on a socket of its own.
    struct Daemon {
        path: PathBuf,
        listener: UnixListener,
    }

    impl Daemon {
        fn new(name: &str) -> Daemon {
            let file = format!("hew-spnav-{name}-{}.sock", std::process::id());
            let path = std::env::temp_dir().join(file);
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path).expect("bind the daemon's socket");
            Daemon { path, listener }
        }

        fn accept(&self) -> UnixStream {
            self.listener.accept().expect("a client").0
        }
    }

    impl Drop for Daemon {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn request(client: &mut UnixStream) -> i32 {
        let mut word = [0u8; 4];
        client.read_exact(&mut word).expect("the handshake");
        i32::from_ne_bytes(word)
    }

    /// Everything the reader hands on, connected to `daemon` until it hangs up.
    fn read_all(paths: &[PathBuf]) -> Vec<Record> {
        let mut records = Vec::new();
        read(connect(paths).expect("a connection"), |r| records.push(r));
        records
    }

    const PRESS: Record = Record::Button(Button {
        button: 6,
        pressed: true,
    });

    #[test]
    fn a_daemon_that_knows_version_1_tells_of_an_unplugged_device() {
        let daemon = Daemon::new("v1");
        let paths = [daemon.path.clone()];
        let serving = std::thread::spawn(move || {
            let mut client = daemon.accept();
            assert_eq!(request(&mut client), PROTOCOL_1);
            // The cap was already moving: a record comes before the answer.
            client.write_all(&record([0, 9, 9, 9, 9, 9, 9, 8])).unwrap();
            client.write_all(&PROTOCOL_1.to_ne_bytes()).unwrap();
            client.write_all(&record([1, 6, 1, 0, 0, 0, 0, 0])).unwrap();
            client.write_all(&record([3, 1, 0, 0, 0, 0, 0, 0])).unwrap();
        });
        // The second removal is the daemon hanging up.
        assert_eq!(read_all(&paths), [PRESS, Record::Removed, Record::Removed]);
        serving.join().unwrap();
    }

    #[test]
    fn a_daemon_that_does_not_answer_is_read_over_a_fresh_connection() {
        let daemon = Daemon::new("v0");
        let paths = [daemon.path.clone()];
        let serving = std::thread::spawn(move || {
            let mut first = daemon.accept();
            assert_eq!(request(&mut first), PROTOCOL_1);
            let mut second = daemon.accept();
            assert_eq!(first.read(&mut [0u8; 4]).unwrap(), 0, "dropped");
            second.write_all(&record([1, 6, 1, 0, 0, 0, 0, 0])).unwrap();
            second.shutdown(std::net::Shutdown::Write).unwrap();
            // Nothing is asked of it: its sensitivity stays the default.
            assert_eq!(second.read(&mut [0u8; 4]).unwrap(), 0);
        });
        assert_eq!(read_all(&paths), [PRESS, Record::Removed]);
        serving.join().unwrap();
    }

    #[test]
    fn no_daemon_is_no_connection() {
        let missing = std::env::temp_dir().join("hew-spnav-not-there.sock");
        assert!(connect(&[missing]).is_none());
    }
}
