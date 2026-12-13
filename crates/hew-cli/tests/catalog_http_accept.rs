//! The real `HttpFetcher` puts the caller's `Accept` on the wire, on every
//! hop to the host the request began at and on no other host. A loopback
//! server records what it received.

mod common;

use common::{Route, Server};
use hew_cli::catalog::{FetchPolicy, Fetcher, HttpFetcher, WEB_ORIGIN};
use std::collections::BTreeMap;
use std::time::Duration;

const SHA_TYPE: &str = "application/vnd.github.sha";

fn fetcher() -> HttpFetcher {
    let p = FetchPolicy::new(Duration::from_millis(0), Duration::from_secs(10)).with_loopback();
    HttpFetcher::new(&p, None)
}

fn redirect(to: &str) -> Route {
    Route {
        status: 301,
        headers: vec![("Location".into(), to.into())],
        body: vec![],
        cors: true,
    }
}

fn accept_of(server: &Server, path: &str) -> Option<String> {
    let seen = server.requests();
    let r = seen.iter().find(|r| r.path == path).expect("requested");
    r.accept.clone()
}

#[test]
fn the_accept_header_reaches_the_server_and_only_when_given() {
    let s = Server::start(BTreeMap::from([("/a".to_string(), b"x".to_vec())]));
    let url = format!("https://127.0.0.1:{}/a", s.port);
    fetcher()
        .get(&url, 100, WEB_ORIGIN, Some(SHA_TYPE))
        .unwrap();
    assert_eq!(accept_of(&s, "/a").as_deref(), Some(SHA_TYPE));
    s.clear_requests();
    fetcher().get(&url, 100, WEB_ORIGIN, None).unwrap();
    assert_eq!(
        accept_of(&s, "/a").as_deref(),
        Some("*/*"),
        "the client default"
    );
}

#[test]
fn the_accept_header_follows_a_redirect_on_the_same_host_but_not_to_another() {
    let s = Server::start(BTreeMap::from([
        ("/b".to_string(), b"x".to_vec()),
        ("/c".to_string(), b"x".to_vec()),
    ]));
    s.set("/a", redirect("/b"));
    s.set("/d", redirect(&format!("http://localhost:{}/c", s.port)));
    let f = fetcher();
    f.get(
        &format!("https://127.0.0.1:{}/a", s.port),
        100,
        WEB_ORIGIN,
        Some(SHA_TYPE),
    )
    .unwrap();
    assert_eq!(accept_of(&s, "/a").as_deref(), Some(SHA_TYPE));
    assert_eq!(accept_of(&s, "/b").as_deref(), Some(SHA_TYPE));
    f.get(
        &format!("https://127.0.0.1:{}/d", s.port),
        100,
        WEB_ORIGIN,
        Some(SHA_TYPE),
    )
    .unwrap();
    assert_eq!(accept_of(&s, "/d").as_deref(), Some(SHA_TYPE));
    assert_eq!(
        accept_of(&s, "/c").as_deref(),
        Some("*/*"),
        "another host gets the client default, not the SHA type"
    );
}
