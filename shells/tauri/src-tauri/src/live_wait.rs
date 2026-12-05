//! The waits of `--live` routing, apart from the `AppHandle`: one frame's
//! wait for its reply, and a window's readiness before it is handed a
//! connection's `hello`. Pure over a channel and closures, so both are
//! tested without a webview.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::live::{ReplyEvent, REPLY_TIMEOUT};

/// `crates/api/src/envelope.rs`'s `codes::NOT_READY`.
pub(crate) const NOT_READY: i64 = -32004;

/// One readiness probe's patience: the window's bridge may not have
/// registered its listener yet, in which case the emit lands nowhere and
/// only this timeout notices.
pub(crate) const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

/// The pause before the next probe once a window has said it is not ready.
const PROBE_PAUSE: Duration = Duration::from_millis(150);

/// What a readiness probe's id starts with; its number follows.
pub(crate) const PROBE_ID: &str = "hew-probe-";

/// How long a window other than a new connection's own is given to take
/// its `hello` before the request that addresses it is refused.
const WINDOW_READY_TIMEOUT: Duration = Duration::from_secs(45);

/// The readiness bound for a window. The one a new connection is bound to
/// (`first_hello`) may as well have been up for hours and be busy, so it
/// gets a frame's full reply clock; another one a request addresses gets
/// [`WINDOW_READY_TIMEOUT`].
pub(crate) fn ready_timeout(first_hello: bool) -> Duration {
    if first_hello {
        REPLY_TIMEOUT
    } else {
        WINDOW_READY_TIMEOUT
    }
}

/// How [`probe_hello`] paces itself.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pace {
    /// How long the whole wait may take.
    pub ready: Duration,
    /// How long one probe is waited on before the next is sent.
    pub probe: Duration,
    /// The pause before the next probe after a "not ready".
    pub pause: Duration,
}

impl Pace {
    pub(crate) fn within(ready: Duration) -> Pace {
        Pace {
            ready,
            probe: PROBE_TIMEOUT,
            pause: PROBE_PAUSE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SendError {
    Timeout,
    WindowGone,
}

pub(crate) fn error_code(reply: &str) -> Option<i64> {
    serde_json::from_str::<Value>(reply)
        .ok()?
        .pointer("/error/code")?
        .as_i64()
}

fn frame_id(frame: &str) -> Option<Value> {
    serde_json::from_str::<Value>(frame)
        .ok()?
        .get("id")
        .cloned()
}

/// The number of the probe an id names, if it names one.
fn probe_number(id: &Value) -> Option<u32> {
    id.as_str()?.strip_prefix(PROBE_ID)?.parse().ok()
}

/// `frame` with its `id` replaced.
fn with_id(frame: &str, id: Value) -> String {
    match serde_json::from_str::<Value>(frame) {
        Ok(Value::Object(mut object)) => {
            object.insert("id".to_string(), id);
            Value::Object(object).to_string()
        }
        _ => frame.to_string(),
    }
}

/// How long to wait in one slice, so a window destroyed mid-request is
/// noticed within a moment rather than after the full timeout: nothing
/// else wakes a wait.
fn slice_until(deadline: Instant) -> Duration {
    deadline
        .saturating_duration_since(Instant::now())
        .min(Duration::from_millis(250))
}

/// Waits on `events` for the reply to `frame`, just sent: the first one,
/// except a late reply to a probe the shell has stopped waiting for. A
/// frame the window queued behind a plugin command restarts the clock when
/// it is finally dispatched (`ReplyEvent::Started`).
pub(crate) fn await_reply(
    events: &mpsc::Receiver<ReplyEvent>,
    frame: &str,
    timeout: Duration,
    mut window_alive: impl FnMut() -> bool,
) -> Result<String, SendError> {
    let sent = frame_id(frame);
    let mut deadline = Instant::now() + timeout;
    loop {
        match events.recv_timeout(slice_until(deadline)) {
            Ok(ReplyEvent::Started) => deadline = Instant::now() + timeout,
            Ok(ReplyEvent::Queued) => {}
            Ok(ReplyEvent::Reply(reply)) => {
                let late_probe = frame_id(&reply)
                    .is_some_and(|id| probe_number(&id).is_some() && Some(&id) != sent.as_ref());
                if !late_probe {
                    return Ok(reply);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(SendError::WindowGone),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !window_alive() {
                    return Err(SendError::WindowGone);
                }
                if Instant::now() >= deadline {
                    return Err(SendError::Timeout);
                }
            }
        }
    }
}

/// Hands a window a connection's `hello` once the window can take it. A
/// window that has not finished starting has no listener yet (the frame
/// goes nowhere) or no Scene yet (it answers [`NOT_READY`]), so the `hello`
/// is sent as a probe under a private id, again and again, until one is
/// answered: success proves the listener is registered AND the WASM kernel
/// is up. Any of this wait's probes may be the one answered, since a busy
/// window answers late; the answer (a refusal other than `NOT_READY`
/// included) comes back under `hello`'s own id. An answer with no id is the
/// dispatcher unable to read the envelope, which no repeat will change. A
/// probe the window queued behind a plugin command has proved the window
/// ready: no more are sent, and it gets a frame's full reply clock.
///
/// `events` carries what the window reports for the connection through the
/// whole wait; `send` announces the connection and sends one frame.
pub(crate) fn probe_hello(
    hello: &str,
    probe_seq: &mut u32,
    pace: Pace,
    events: &mpsc::Receiver<ReplyEvent>,
    mut send: impl FnMut(&str) -> Result<(), SendError>,
    mut window_alive: impl FnMut() -> bool,
) -> Result<String, SendError> {
    let first = *probe_seq + 1;
    let mut deadline = Instant::now() + pace.ready;
    let mut next_probe = Instant::now();
    let mut queued = false;
    loop {
        if !queued && Instant::now() >= next_probe && Instant::now() < deadline {
            *probe_seq += 1;
            let id = Value::String(format!("{PROBE_ID}{probe_seq}"));
            send(&with_id(hello, id))?;
            next_probe = Instant::now() + pace.probe;
        }
        let until = if queued {
            deadline
        } else {
            deadline.min(next_probe)
        };
        match events.recv_timeout(slice_until(until)) {
            Ok(ReplyEvent::Queued | ReplyEvent::Started) => {
                queued = true;
                deadline = Instant::now() + REPLY_TIMEOUT;
            }
            Ok(ReplyEvent::Reply(reply)) => {
                let id = match frame_id(&reply) {
                    // The envelope could not be read.
                    None | Some(Value::Null) => return Ok(reply),
                    Some(id) => id,
                };
                if let Some(n) = probe_number(&id).filter(|n| (first..=*probe_seq).contains(n)) {
                    if error_code(&reply) != Some(NOT_READY) {
                        return Ok(match frame_id(hello) {
                            Some(id) => with_id(&reply, id),
                            None => reply,
                        });
                    }
                    if n == *probe_seq {
                        queued = false;
                        next_probe = Instant::now() + pace.pause;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(SendError::WindowGone),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !window_alive() {
                    return Err(SendError::WindowGone);
                }
            }
        }
        if Instant::now() >= deadline {
            return Err(SendError::Timeout);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;
    use std::collections::VecDeque;

    const HELLO: &str =
        r#"{"jsonrpc":"2.0","id":"live-hello","method":"hew.meta.hello","params":{"protocol":1}}"#;

    const LONG: Duration = Duration::from_secs(30);

    fn quick(ready: Duration) -> Pace {
        Pace {
            ready,
            probe: Duration::from_millis(100),
            pause: Duration::from_millis(10),
        }
    }

    fn success(id: &Value) -> String {
        json!({ "jsonrpc": "2.0", "id": id, "result": {} }).to_string()
    }

    fn refusal(id: &Value, code: i64) -> String {
        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": "no" } })
            .to_string()
    }

    fn reply(id: &str) -> ReplyEvent {
        ReplyEvent::Reply(success(&json!(id)))
    }

    /// What a fake window does with one frame it is sent.
    #[derive(Clone, Copy)]
    enum Window {
        /// No listener yet: the frame goes nowhere.
        Deaf,
        /// Listening, with no Scene yet.
        Loading,
        Ready,
        /// Ready, and answering this long after it was sent the frame.
        Late(Duration),
        /// The dispatcher refuses the frame.
        Refuses(i64),
        /// The dispatcher cannot read the envelope: no id to echo.
        Unreadable,
        /// Holds the frame behind a plugin command, then answers.
        Queues(Duration),
        Gone,
    }

    /// Runs [`probe_hello`] against a window that behaves as `script` says,
    /// frame by frame, then stays as its last entry.
    fn greet(script: &[Window], pace: Pace) -> (Result<Value, SendError>, usize) {
        let mut left: VecDeque<Window> = script.iter().copied().collect();
        let asked = Cell::new(0);
        let mut seq = 0;
        let (tx, rx) = mpsc::channel();
        let outcome = probe_hello(
            HELLO,
            &mut seq,
            pace,
            &rx,
            |frame| {
                asked.set(asked.get() + 1);
                let state = if left.len() > 1 {
                    left.pop_front().unwrap()
                } else {
                    left[0]
                };
                let sent: Value = serde_json::from_str(frame).unwrap();
                assert_eq!(sent["method"], "hew.meta.hello");
                assert_eq!(sent["params"]["protocol"], 1);
                let id = sent["id"].clone();
                let answer = |text: String| tx.send(ReplyEvent::Reply(text)).unwrap();
                match state {
                    Window::Deaf => {}
                    Window::Loading => answer(refusal(&id, NOT_READY)),
                    Window::Ready => answer(success(&id)),
                    Window::Late(after) => {
                        let tx = tx.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(after);
                            let _ = tx.send(ReplyEvent::Reply(success(&id)));
                        });
                    }
                    Window::Refuses(code) => answer(refusal(&id, code)),
                    Window::Unreadable => answer(refusal(&Value::Null, -32700)),
                    Window::Queues(held) => {
                        tx.send(ReplyEvent::Queued).unwrap();
                        let tx = tx.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(held);
                            let _ = tx.send(ReplyEvent::Started);
                            let _ = tx.send(ReplyEvent::Reply(success(&id)));
                        });
                    }
                    Window::Gone => return Err(SendError::WindowGone),
                }
                Ok(())
            },
            || true,
        );
        (
            outcome.map(|r| serde_json::from_str(&r).unwrap()),
            asked.get(),
        )
    }

    #[test]
    fn a_hello_waits_until_the_window_listens_and_is_ready() {
        use Window::{Deaf, Loading, Ready};
        let (outcome, asked) = greet(&[Deaf, Deaf, Loading, Ready], quick(LONG));
        let reply = outcome.expect("a reply");
        assert_eq!(reply["id"], "live-hello", "{reply}");
        assert!(reply.get("result").is_some(), "{reply}");
        assert_eq!(asked, 4);
    }

    /// A window that is up but slow answers each probe after the next one
    /// has gone out: those answers count.
    #[test]
    fn a_late_answer_to_an_earlier_probe_counts() {
        let late = Window::Late(Duration::from_millis(250));
        let (outcome, asked) = greet(&[late], quick(Duration::from_secs(3)));
        let reply = outcome.expect("a reply");
        assert_eq!(reply["id"], "live-hello", "{reply}");
        assert!(asked > 1, "{asked}");
    }

    #[test]
    fn a_hello_the_dispatcher_refuses_is_answered_at_once() {
        let (outcome, asked) = greet(&[Window::Refuses(-32602)], quick(LONG));
        let reply = outcome.expect("a reply");
        assert_eq!(reply["id"], "live-hello", "{reply}");
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
        assert_eq!(asked, 1);
    }

    #[test]
    fn a_hello_the_dispatcher_cannot_read_is_answered_at_once() {
        let (outcome, asked) = greet(&[Window::Unreadable], quick(Duration::from_secs(2)));
        let reply = outcome.expect("a reply");
        assert_eq!(reply["id"], Value::Null, "{reply}");
        assert_eq!(reply["error"]["code"], -32700, "{reply}");
        assert_eq!(asked, 1);
    }

    #[test]
    fn a_window_that_closes_ends_the_wait() {
        let (outcome, asked) = greet(&[Window::Deaf, Window::Gone], quick(LONG));
        assert_eq!(outcome, Err(SendError::WindowGone));
        assert_eq!(asked, 2);
    }

    #[test]
    fn a_window_that_never_becomes_ready_times_out_within_the_bound() {
        for state in [Window::Deaf, Window::Loading] {
            let (outcome, asked) = greet(&[state], quick(Duration::from_millis(400)));
            assert_eq!(outcome, Err(SendError::Timeout));
            assert!(asked > 1, "{asked}");
        }
    }

    /// A window that queues a probe behind a plugin command is listening
    /// and ready: it is sent no more, and the readiness bound gives way to
    /// the reply clock.
    #[test]
    fn a_queued_probe_gets_the_full_reply_clock() {
        let held = Window::Queues(Duration::from_millis(600));
        let (outcome, asked) = greet(&[held], quick(Duration::from_millis(200)));
        assert!(outcome.is_ok(), "{outcome:?}");
        assert_eq!(asked, 1);
    }

    /// A late success from an earlier wait (another window, say) is not an
    /// answer to this one.
    #[test]
    fn an_earlier_waits_probe_does_not_count() {
        let (tx, rx) = mpsc::channel();
        tx.send(reply("hew-probe-3")).unwrap();
        let mut seq = 7;
        let outcome = probe_hello(
            HELLO,
            &mut seq,
            quick(Duration::from_millis(250)),
            &rx,
            |_| Ok(()),
            || true,
        );
        assert_eq!(outcome, Err(SendError::Timeout));
    }

    /// The window a new connection is bound to may be a busy one that has
    /// been up for hours: it gets no less than a frame's reply clock.
    #[test]
    fn the_first_window_gets_no_less_than_a_frames_reply_clock() {
        assert!(ready_timeout(true) >= REPLY_TIMEOUT);
        assert_eq!(ready_timeout(false), Duration::from_secs(45));
    }

    const FRAME: &str = r#"{"jsonrpc":"2.0","id":7,"method":"hew.query.scene"}"#;

    #[test]
    fn a_late_probe_reply_does_not_answer_the_next_frame() {
        let (tx, rx) = mpsc::channel();
        tx.send(reply("hew-probe-2")).unwrap();
        tx.send(ReplyEvent::Reply(success(&json!(7)))).unwrap();
        let got = await_reply(&rx, FRAME, LONG, || true).unwrap();
        assert_eq!(frame_id(&got), Some(json!(7)));
    }

    #[test]
    fn a_frame_takes_its_own_reply_or_one_with_no_id() {
        let attach = r#"{"jsonrpc":"2.0","id":"hew-probe-4","method":"hew.doc.attach"}"#;
        let (tx, rx) = mpsc::channel();
        tx.send(reply("hew-probe-3")).unwrap();
        tx.send(reply("hew-probe-4")).unwrap();
        let got = await_reply(&rx, attach, LONG, || true).unwrap();
        assert_eq!(frame_id(&got), Some(json!("hew-probe-4")));
        tx.send(ReplyEvent::Reply(refusal(&Value::Null, -32700)))
            .unwrap();
        let got = await_reply(&rx, FRAME, LONG, || true).unwrap();
        assert_eq!(error_code(&got), Some(-32700));
    }

    #[test]
    fn an_unanswered_frame_times_out_and_a_vanished_window_is_noticed() {
        let (_tx, rx) = mpsc::channel();
        let short = Duration::from_millis(50);
        assert_eq!(
            await_reply(&rx, FRAME, short, || true),
            Err(SendError::Timeout)
        );
        assert_eq!(
            await_reply(&rx, FRAME, LONG, || false),
            Err(SendError::WindowGone)
        );
    }
}
