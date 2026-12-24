//! A `.hewplugin` handed to the shell (a launch argument, a second launch,
//! a macOS open) is never read or opened: a document window is told that
//! plugins are installed from the Library (D26). The page gets no path, so
//! nothing can be staged from one.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::Manager;

/// A package arrived while no window could be told: the first window to ask
/// is told.
#[derive(Default)]
pub struct PendingPackageNotice(AtomicBool);

impl PendingPackageNotice {
    /// The state of a launch with `args` (argv\[0\] included).
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn for_launch(args: impl Iterator<Item = String>) -> Self {
        Self(AtomicBool::new(args.skip(1).any(|a| is_package_name(&a))))
    }
}

/// True when `name` is a plugin package: a `.hewplugin` with a name before
/// the extension, in any case.
pub fn is_package_name(name: &str) -> bool {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    file.to_lowercase()
        .strip_suffix(".hewplugin")
        .is_some_and(|stem| !stem.is_empty())
}

/// Tells the active document window, or keeps the news for the first one
/// that asks while none is listening.
pub fn announce<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let ready = app.try_state::<Mutex<crate::WindowMenuState>>().is_some()
        && crate::active_document_window(app).is_some_and(|w| {
            app.state::<Mutex<crate::ReadyWindows>>()
                .lock()
                .is_ok_and(|r| r.0.contains(w.label()))
        });
    if ready {
        crate::emit_to_active(app, crate::PACKAGE_OPENED_EVENT, "");
    } else if let Some(pending) = app.try_state::<PendingPackageNotice>() {
        pending.0.store(true, Ordering::SeqCst);
    }
}

/// Whether a package is waiting to be said; true once.
#[tauri::command]
pub fn take_pending_package_notice(app: tauri::AppHandle) -> bool {
    app.try_state::<PendingPackageNotice>()
        .is_some_and(|p| p.0.swap(false, Ordering::SeqCst))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_is_named_by_its_extension() {
        for name in ["a.hewplugin", "/x y/A.HewPlugin", "C:\\x\\a.hewplugin"] {
            assert!(is_package_name(name), "{name}");
        }
        for name in [".hewplugin", "/x/.hewplugin", "a.hewplugin.txt", "a.hew"] {
            assert!(!is_package_name(name), "{name}");
        }
    }
}
