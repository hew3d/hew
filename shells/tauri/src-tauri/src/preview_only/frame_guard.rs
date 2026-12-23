//! The all-frames guard: a Hew-owned Tauri plugin whose only content is an
//! initialization script for every frame of every webview the app makes.
//!
//! On Windows the webview injects the shell's bridge (`__TAURI_INTERNALS__`,
//! `ipc`, `chrome.webview`) into every frame, sandboxed plugin frames
//! included, and five of its globals cannot be removed. The realm boot script
//! makes them inert in the frames Hew makes (its step 0), but a frame a
//! plugin makes itself never runs the boot script. This script is the boot
//! script's step 0 (`sdk/plugin/src/frameLock.ts`, built by
//! `sdk/plugin/build.mjs` into `frame_guard.js`), run in every document that
//! is not a top one, after the shell's own scripts and before any script of
//! the document. Plugin init scripts follow Tauri's core scripts and apply to
//! every webview, so it covers the main, settings, library, update and plugin
//! windows alike; Hew's top documents are left alone.
//!
//! Registered on every platform in a preview build only: a production build
//! has no plugin frame and no other iframe. The probe build of the bridge
//! test's row B2 leaves it out (`HEW_PROBE_NO_FRAME_GUARD=1`, build.rs), so
//! the barriers under it can be measured on their own.
//!
//! On Linux it also turns WebKitGTK's `LinkPreconnect` feature off in every
//! webview (CB-RULINGS R49): a `<link rel=preconnect>` a plugin window's
//! page adds opens a connection to the host and port it names before any
//! policy sees a request, and can have a host name of its choosing looked
//! up. No Hew document uses the hint. Where that fails (a WebKitGTK older
//! than 2.42, no such feature, or no webview to reach), the webview is
//! recorded as open to the hint, and `plugin_link_preconnect_off` tells the
//! app so: plugin windows still open on that run, and the app and the
//! shell's own confirmations warn that a window may be able to send.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::Runtime;

/// The plugin's name, also a loader marker in preview-features.json.
pub const NAME: &str = "hew-frame-guard";

/// The script, as `sdk/plugin/build.mjs` wrote it.
pub const GUARD: &str = include_str!("frame_guard.js");

/// The plugin, for `tauri::Builder::plugin`.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    let builder = Builder::new(NAME).js_init_script_on_all_frames(GUARD);
    #[cfg(target_os = "linux")]
    let builder = builder.on_webview_ready(|webview| {
        let label = webview.label().to_string();
        let inner = label.clone();
        let done = webview.with_webview(move |pw| {
            let off = link_hints::no_link_preconnect(&pw.inner());
            if !off {
                eprintln!("hew: could not turn off link preconnect in the {inner} webview");
            }
            PRECONNECT.record(&inner, off);
        });
        if let Err(e) = done {
            eprintln!("hew: could not reach a webview to turn off link preconnect: {e}");
            PRECONNECT.record(&label, false);
        }
    });
    builder.build()
}

/// What each webview's link preconnect came to: off, or not (any failure
/// on the way counts as not). A webview not yet recorded is not off.
pub struct PreconnectRecord {
    by_label: std::sync::Mutex<Vec<(String, bool)>>,
}

impl PreconnectRecord {
    const fn new() -> Self {
        Self {
            by_label: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// Webview `label`'s outcome. A failure is never overwritten by a later
    /// success: the webview was open to the hint for a while.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn record(&self, label: &str, off: bool) {
        let mut all = self.by_label.lock().unwrap_or_else(|e| e.into_inner());
        match all.iter_mut().find(|(l, _)| l == label) {
            Some((_, was)) => *was = *was && off,
            None => all.push((label.to_string(), off)),
        }
    }

    /// Webview `label`'s outcome; `None` before it is known.
    pub fn get(&self, label: &str) -> Option<bool> {
        self.by_label
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, off)| *off)
    }
}

/// Every webview's outcome in this process.
pub static PRECONNECT: PreconnectRecord = PreconnectRecord::new();

/// How long `plugin_link_preconnect_off` waits for the caller's webview to
/// be recorded before it answers that the hint is not off.
const PRECONNECT_WAIT_MS: u64 = 3_000;

/// Whether the outcome `recorded` shows WebKitGTK's link preconnect is known
/// off: only a known success does. Off Linux there is no hint to close, so
/// the answer is true there. It gates no window; the answer only decides
/// whether a plugin window shows the warning.
pub fn link_preconnect_known_off(recorded: Option<bool>) -> bool {
    if !cfg!(target_os = "linux") {
        return true;
    }
    recorded == Some(true)
}

/// `plugin_link_preconnect_off`: whether the calling webview has WebKitGTK's
/// link preconnect off, so its plugin windows need no warning (R49). Waits a
/// moment for a webview that is still coming up; no record counts as not off.
#[tauri::command]
pub async fn plugin_link_preconnect_off(webview: tauri::Webview) -> bool {
    let label = webview.label().to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let start = std::time::Instant::now();
        loop {
            let recorded = PRECONNECT.get(&label);
            if recorded.is_some()
                || start.elapsed() >= std::time::Duration::from_millis(PRECONNECT_WAIT_MS)
            {
                return link_preconnect_known_off(recorded);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    })
    .await
    .unwrap_or(false)
}

/// The WebKitGTK feature named [`LINK_PRECONNECT`], off in one webview.
/// `webkit_settings_set_feature_enabled` and its feature list exist from
/// WebKitGTK 2.42; they are looked up when called, so an older library
/// still starts, and then this reports `false`.
#[cfg(target_os = "linux")]
pub mod link_hints {
    use gtk::glib::object::ObjectType;
    use std::ffi::{c_char, c_int, c_void, CStr};
    use webkit2gtk::WebViewExt;

    /// The feature's identifier in `webkit_settings_get_all_features`.
    pub const LINK_PRECONNECT: &str = "LinkPreconnect";

    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    /// `RTLD_DEFAULT`: every object the process has loaded.
    const RTLD_DEFAULT: *mut c_void = std::ptr::null_mut();

    fn symbol(name: &CStr) -> Option<*mut c_void> {
        // SAFETY: dlsym with RTLD_DEFAULT and a NUL-terminated name.
        let p = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
        (!p.is_null()).then_some(p)
    }

    /// Turns [`LINK_PRECONNECT`] off in `webview`'s settings; whether it is
    /// off now. Runs on the main thread, as `with_webview` does.
    pub fn no_link_preconnect(webview: &webkit2gtk::WebView) -> bool {
        type AllFeatures = unsafe extern "C" fn() -> *mut c_void;
        type ListLength = unsafe extern "C" fn(*mut c_void) -> usize;
        type ListGet = unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void;
        type ListUnref = unsafe extern "C" fn(*mut c_void);
        type Identifier = unsafe extern "C" fn(*mut c_void) -> *const c_char;
        type SetEnabled = unsafe extern "C" fn(*mut c_void, *mut c_void, c_int);
        type GetEnabled = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
        let (Some(all), Some(len), Some(get), Some(unref), Some(ident), Some(set), Some(is_set)) = (
            symbol(c"webkit_settings_get_all_features"),
            symbol(c"webkit_feature_list_get_length"),
            symbol(c"webkit_feature_list_get"),
            symbol(c"webkit_feature_list_unref"),
            symbol(c"webkit_feature_get_identifier"),
            symbol(c"webkit_settings_set_feature_enabled"),
            symbol(c"webkit_settings_get_feature_enabled"),
        ) else {
            return false;
        };
        let Some(settings) = WebViewExt::settings(webview) else {
            return false;
        };
        let settings_ptr = settings.as_ptr() as *mut c_void;
        // SAFETY: each pointer is the WebKitGTK function of that name, with
        // the signature its header gives; the feature list is ours until the
        // unref, and a feature from it is valid while the list is.
        unsafe {
            let all: AllFeatures = std::mem::transmute(all);
            let len: ListLength = std::mem::transmute(len);
            let get: ListGet = std::mem::transmute(get);
            let unref: ListUnref = std::mem::transmute(unref);
            let ident: Identifier = std::mem::transmute(ident);
            let set: SetEnabled = std::mem::transmute(set);
            let is_set: GetEnabled = std::mem::transmute(is_set);
            let list = all();
            if list.is_null() {
                return false;
            }
            let mut off = false;
            for i in 0..len(list) {
                let feature = get(list, i);
                let id = ident(feature);
                if !feature.is_null()
                    && !id.is_null()
                    && CStr::from_ptr(id).to_bytes() == LINK_PRECONNECT.as_bytes()
                {
                    set(settings_ptr, feature, 0);
                    off = is_set(settings_ptr, feature) == 0;
                    break;
                }
            }
            unref(list);
            off
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guard_is_the_built_script_and_spares_top_documents() {
        assert!(
            GUARD.starts_with(
                "// Generated by sdk/plugin/build.mjs from sdk/plugin/src/frameGuard.ts"
            ),
            "frame_guard.js is not the built guard; run `pnpm --dir sdk/plugin build`"
        );
        assert!(
            GUARD.contains("window !== window.top"),
            "the guard must skip top-level documents"
        );
        for name in [
            "Headers",
            "fetch",
            "XMLHttpRequest",
            "sendBeacon",
            "__TAURI_TO_IPC_KEY__",
            "JSON",
            "alert",
            "confirm",
            "webview",
            "messageHandlers",
            "RTCPeerConnection",
            "webkitRTCPeerConnection",
            "RTCDataChannel",
            "RTCSessionDescription",
            "RTCIceCandidate",
        ] {
            assert!(GUARD.contains(name), "the guard does not lock {name}");
        }
    }

    /// R49: on Linux every webview has WebKitGTK's link preconnect off, set
    /// as the webview comes up; the identifier is the one WebKitGTK lists.
    #[cfg(target_os = "linux")]
    #[test]
    fn every_linux_webview_turns_link_preconnect_off() {
        assert_eq!(link_hints::LINK_PRECONNECT, "LinkPreconnect");
        let src = include_str!("frame_guard.rs");
        let init = &src[src.find("pub fn init<R: Runtime>").unwrap()..];
        let init = &init[..init.find("\n}\n").unwrap()];
        assert!(init.contains(".on_webview_ready("));
        assert!(init.contains("link_hints::no_link_preconnect(&pw.inner())"));
        // Each outcome is recorded, failures included.
        assert!(init.contains("PRECONNECT.record(&inner, off)"));
        assert!(init.contains("PRECONNECT.record(&label, false)"));
    }

    /// Linux counts link preconnect as off only where it is known to be; a
    /// failure, a later success after one, or no word at all does not.
    #[test]
    fn link_preconnect_known_off_fails_closed() {
        let record = PreconnectRecord::new();
        let linux = cfg!(target_os = "linux");
        assert_eq!(link_preconnect_known_off(record.get("main")), !linux);
        record.record("main", true);
        assert!(link_preconnect_known_off(record.get("main")));
        record.record("settings", false);
        assert_eq!(link_preconnect_known_off(record.get("settings")), !linux);
        record.record("settings", true);
        assert_eq!(record.get("settings"), Some(false));
        record.record("main", false);
        assert_eq!(link_preconnect_known_off(record.get("main")), !linux);
    }

    /// The command answers from the record and is registered with the
    /// preview's other plugin commands.
    #[test]
    fn the_preconnect_answer_is_a_preview_command() {
        let main = include_str!("../main.rs");
        let at = main
            .find("preview_only::frame_guard::plugin_link_preconnect_off,")
            .expect("registered");
        let before = &main[..at];
        assert_eq!(
            before[before.rfind("#[cfg(").unwrap()..]
                .lines()
                .next()
                .unwrap()
                .trim(),
            "#[cfg(hew_preview)]"
        );
    }

    /// main.rs registers the guard in every preview build except the B2
    /// probe build, and nowhere else.
    #[test]
    fn main_registers_the_guard_under_the_preview_cfg() {
        let main = include_str!("../main.rs");
        let call = "builder.plugin(preview_only::frame_guard::init())";
        assert_eq!(
            main.matches(call).count(),
            1,
            "one registration of the frame guard"
        );
        let at = main.find(call).unwrap();
        let before = &main[..at];
        let cfg = before.rfind("#[cfg(").unwrap();
        assert_eq!(
            before[cfg..].lines().next().unwrap().trim(),
            "#[cfg(all(hew_preview, not(hew_no_frame_guard)))]",
            "the registration's own cfg"
        );
    }
}
