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
    /// The state of a launch whose command line named a package (decided by
    /// the caller, `cold_start_args`, so the flag rules are applied once).
    pub fn for_launch(package: bool) -> Self {
        Self(AtomicBool::new(package))
    }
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
