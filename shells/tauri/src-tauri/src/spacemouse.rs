//! 3D mouse input (a 3Dconnexion SpaceMouse or a compatible device), desktop
//! side.
//!
//! The device is read here and its events are forwarded to the frontend,
//! which computes the navigation itself. Each platform has its own reader,
//! and both emit the same two events with the axes in one convention:
//! spacenavd on Linux and the BSDs (`spnav.rs`), Raw Input on Windows
//! (`win.rs`). `spacemouse_present` tells the frontend whether there is
//! anything to read. macOS has no reader yet, so this module is not built there
//! and the frontend shows no 3D mouse settings.
//!
//! Axes are the device's own: `x` right, `y` toward the user, `z` up, and
//! each rotation follows the right-hand rule about its axis.
//!
//! A motion event is the cap's deflection, which the frontend keeps applying
//! until the next one. A reader that loses its device must therefore emit
//! `Motion::REST`, or the view would go on turning by itself.

use serde::Serialize;

#[cfg(any(windows, test))]
mod hid;
#[cfg(unix)]
mod spnav;
#[cfg(windows)]
mod win;

/// Event name for a motion record.
const MOTION_EVENT: &str = "hew://spacemouse-motion";
/// Event name for a button press or release.
const BUTTON_EVENT: &str = "hew://spacemouse-button";

/// One motion record: translation and rotation as the device reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct Motion {
    /// `x` right, `y` toward the user, `z` up.
    t: [i32; 3],
    /// Rotation about each of those axes, right-hand rule.
    r: [i32; 3],
    /// Milliseconds since the previous motion record.
    period: i32,
}

impl Motion {
    /// The cap at rest.
    const REST: Motion = Motion {
        t: [0; 3],
        r: [0; 3],
        period: 0,
    };
}

/// One button change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct Button {
    button: i32,
    pressed: bool,
}

/// Whether a 3D mouse can be read now: on Linux and the BSDs the daemon is
/// connected, on Windows a device is plugged in. Settings asks, to say so
/// where a button would otherwise be waited for without end.
#[tauri::command]
pub fn spacemouse_present() -> bool {
    #[cfg(unix)]
    return spnav::connected();
    #[cfg(windows)]
    return win::present();
}

/// Starts reading the device on a thread of its own: spacenavd's socket on
/// Linux and the BSDs, Raw Input on Windows.
pub fn spawn(app: tauri::AppHandle) {
    #[cfg(unix)]
    spnav::start(app);
    #[cfg(windows)]
    win::start(app);
}
