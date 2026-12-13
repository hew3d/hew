//! The commit lookup of a GitHub source asks for the bare SHA. GitHub's
//! default answer to `repos/{o}/{r}/commits/{ref}` carries the commit's
//! file patches and can exceed the 64 KiB resolve cap by far; the
//! `application/vnd.github.sha` answer is 40 bytes whatever the commit.

use hew_cli::catalog::{FetchError, FetchPolicy, Fetcher, Response, WEB_ORIGIN, check_source};
use std::cell::RefCell;
use std::time::Duration;

const SHA: &str = "2943d5fd68ea1c2d297d90ebe0b29fddb04339bd";
const SHA_TYPE: &str = "application/vnd.github.sha";

/// Answers like api.github.com: the SHA for the SHA media type, otherwise a
/// large JSON body. Anything else is a 404. Records every request.
struct FakeGithub {
    seen: RefCell<Vec<(String, Option<String>)>>,
}

impl Fetcher for FakeGithub {
    fn get(
        &self,
        url: &str,
        max_bytes: usize,
        _origin: &str,
        accept: Option<&str>,
    ) -> Result<Response, FetchError> {
        self.seen
            .borrow_mut()
            .push((url.to_string(), accept.map(str::to_string)));
        let body = if url.starts_with("https://api.github.com/") {
            if accept == Some(SHA_TYPE) {
                SHA.as_bytes().to_vec()
            } else {
                let patch = "x".repeat(139_003);
                format!("{{\"sha\":\"{SHA}\",\"files\":[{{\"patch\":\"{patch}\"}}]}}").into_bytes()
            }
        } else {
            return Err(FetchError::HttpStatus(404));
        };
        if body.len() > max_bytes {
            return Err(FetchError::TooLarge);
        }
        Ok(Response {
            status: 200,
            final_url: url.to_string(),
            headers: vec![("access-control-allow-origin".into(), WEB_ORIGIN.into())],
            body,
        })
    }
}

#[test]
fn a_github_lookup_asks_for_the_bare_sha_and_survives_a_huge_default_answer() {
    let fake = FakeGithub {
        seen: RefCell::new(Vec::new()),
    };
    let p = FetchPolicy::new(Duration::from_millis(0), Duration::from_secs(10));
    let failures = check_source("github:owner/repo", &fake, &p);

    let seen = fake.seen.borrow();
    assert_eq!(
        seen[0],
        (
            "https://api.github.com/repos/owner/repo/commits/HEAD".to_string(),
            Some(SHA_TYPE.to_string())
        )
    );
    // The next request is hew.json, read at the commit the lookup named.
    assert!(seen[1].0.contains(SHA), "{seen:?}");
    assert_eq!(seen[1].1, None, "only the lookup asks for the SHA type");
    assert!(
        !failures.iter().any(|f| f.message.contains("commit lookup")),
        "{failures:?}"
    );
}
