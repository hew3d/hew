//! The relay binary over real sockets.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Relay {
    child: Child,
    addr: String,
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn relay() -> Relay {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let addr = format!("127.0.0.1:{port}");
    let child = Command::new(env!("CARGO_BIN_EXE_hew-relay"))
        .args(["--listen", &addr])
        .env_remove("HEW_RELAY_UPLOAD_KEY")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let relay = Relay { child, addr };
    let start = Instant::now();
    while TcpStream::connect(&relay.addr).is_err() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "relay not listening"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    relay
}

fn send(addr: &str, head: &str, body: &[u8]) -> TcpStream {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    write!(
        s,
        "{head} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .unwrap();
    s.write_all(body).unwrap();
    s
}

fn read_all(mut s: TcpStream) -> String {
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    String::from_utf8_lossy(&out).into_owned()
}

/// Finding B-09: a download that breaks off partway can be tried again.
#[test]
#[ignore = "finding B-09: held, see the audit findings"]
fn a_broken_off_download_can_be_retried() {
    let relay = relay();
    // Far more than the socket buffers hold, so the transfer cannot finish.
    let body = vec![b'x'; 30 * 1024 * 1024];
    let put = read_all(send(&relay.addr, "PUT /drop", &body));
    let token = put
        .split("\"token\":\"")
        .nth(1)
        .and_then(|t| t.split('"').next())
        .unwrap_or_else(|| panic!("no token: {put}"))
        .to_string();

    let mut first = send(&relay.addr, &format!("GET /drop/{token}"), &[]);
    let mut start = [0u8; 4096];
    first.read_exact(&mut start).unwrap();
    assert!(start.starts_with(b"HTTP/1.1 200"));
    // The phone's network drops here.
    drop(first);
    std::thread::sleep(Duration::from_millis(500));

    let mut retry = send(&relay.addr, &format!("GET /drop/{token}"), &[]);
    let mut status = [0u8; 12];
    retry.read_exact(&mut status).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&status),
        "HTTP/1.1 200",
        "the share is gone although it never arrived"
    );
}
