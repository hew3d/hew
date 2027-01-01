//! 3D mouse input on Windows: Raw Input.
//!
//! The HID reports of every multi-axis controller (usage page 0x01, usage
//! 0x08) are delivered as `WM_INPUT` to an invisible, message-only window.
//! Those of a 3D mouse (`hid::is_3d_mouse`) are parsed in `hid.rs`; a
//! joystick's or a throttle's are dropped. That window has a thread and a message loop of its
//! own and lives as long as the app, so the 3D mouse works in every document
//! window, whichever of them are opened or closed.
//!
//! Raw Input broadcasts the reports to every registered client, so it
//! coexists with the 3Dconnexion driver. The driver also emulates the mouse
//! wheel for an application it has no profile for; the frontend drops those
//! wheel turns (`app/src/input/emulatedWheel.ts`).
//!
//! `HEW_SPACEMOUSE=off` disables it. `HEW_SPACEMOUSE_LOG=1` prints every
//! report.

use super::{Button, Motion, BUTTON_EVENT, MOTION_EVENT};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use tauri::Emitter;
use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, RegisterClassW, GIDC_ARRIVAL, GIDC_REMOVAL, HWND_MESSAGE, MSG,
    WM_INPUT, WM_INPUT_DEVICE_CHANGE, WNDCLASSW,
};

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
static LOG: AtomicBool = AtomicBool::new(false);

/// The message-only window's class.
const CLASS: PCWSTR = w!("HewSpaceMouse");

fn logging() -> bool {
    LOG.load(Ordering::Relaxed)
}

/// True when the foreground window belongs to Hew (a document window,
/// Settings, any other of ours).
fn app_is_foreground() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, &mut pid);
        pid == GetCurrentProcessId()
    }
}

fn emit_motion(motion: Motion) {
    let Some(app) = APP.get() else { return };
    if let Err(e) = app.emit(MOTION_EVENT, motion) {
        eprintln!("hew: could not forward a 3D mouse event: {e}");
    }
}

fn emit_button(change: Button) {
    let Some(app) = APP.get() else { return };
    let Button { button, pressed } = change;
    if logging() {
        eprintln!(
            "hew: 3D mouse button {button} {}",
            if pressed { "down" } else { "up" }
        );
    }
    if let Err(e) = app.emit(BUTTON_EVENT, change) {
        eprintln!("hew: could not forward a 3D mouse event: {e}");
    }
}

/// Whether a 3D mouse is plugged in now.
pub(super) fn present() -> bool {
    rawinput::present()
}

pub(super) fn start(app: tauri::AppHandle) {
    if std::env::var("HEW_SPACEMOUSE").is_ok_and(|v| v == "off") {
        eprintln!("hew: 3D mouse input off (HEW_SPACEMOUSE=off)");
        return;
    }
    LOG.store(
        std::env::var("HEW_SPACEMOUSE_LOG").is_ok_and(|v| v != "0"),
        Ordering::Relaxed,
    );
    let _ = APP.set(app);
    let spawned = std::thread::Builder::new()
        .name("hew-spacemouse".into())
        .spawn(|| {
            if let Err(e) = listen() {
                eprintln!("hew: 3D mouse input disabled — {e}");
            }
        });
    if let Err(e) = spawned {
        eprintln!("hew: 3D mouse input disabled — {e}");
    }
}

/// An error naming the call that failed, with the thread's last error code.
fn last_error(call: &str) -> String {
    format!("{call} failed ({})", unsafe { GetLastError() })
}

/// Opens the message-only window and registers it for the devices' reports.
/// A window's messages go to the thread that made it, which must therefore
/// run the message loop too (`listen`).
fn open_window() -> Result<HWND, String> {
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = Some(window_proc);
        class.hInstance = instance;
        class.lpszClassName = CLASS;
        if RegisterClassW(&class) == 0 {
            return Err(last_error("RegisterClassW"));
        }
        let hwnd = CreateWindowExW(
            0,
            CLASS,
            CLASS,
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return Err(last_error("CreateWindowExW"));
        }
        rawinput::register(hwnd)?;
        Ok(hwnd)
    }
}

/// Opens the window and runs its message loop until the app exits.
fn listen() -> Result<(), String> {
    open_window()?;
    eprintln!("hew: 3D mouse: listening through Raw Input");
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        // 0 is WM_QUIT, which nothing posts here; -1 is an error.
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
        Err(last_error("GetMessageW"))
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_INPUT => rawinput::handle(lparam),
        WM_INPUT_DEVICE_CHANGE if wparam == GIDC_ARRIVAL as usize => rawinput::arrived(lparam),
        WM_INPUT_DEVICE_CHANGE if wparam == GIDC_REMOVAL as usize => rawinput::removed(lparam),
        _ => {}
    }
    // WM_INPUT needs it too: the default procedure frees the report.
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

mod rawinput {
    //! The Raw Input calls: registering for the devices and taking their
    //! reports out of `WM_INPUT`.

    use super::super::hid::{is_3d_mouse, Change, Device};
    use super::{app_is_foreground, emit_button, emit_motion, last_error, logging, Motion};
    use std::sync::Mutex;
    use std::time::Instant;
    use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM};
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, RegisterRawInputDevices,
        HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RIDEV_DEVNOTIFY,
        RIDEV_INPUTSINK, RIDI_DEVICEINFO, RID_DEVICE_INFO, RID_INPUT, RIM_TYPEHID,
    };

    struct State {
        device: Device,
        last: Option<Instant>,
        /// The devices that have reported, and whether each is a 3D mouse.
        seen: Vec<(usize, bool)>,
    }

    static STATE: Mutex<State> = Mutex::new(State {
        device: Device::new(),
        last: None,
        seen: Vec::new(),
    });

    pub(super) fn register(hwnd: HWND) -> Result<(), String> {
        let dev = RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x08,
            // INPUTSINK delivers the reports although this window never has
            // the focus. Every window of ours gets the events, Settings
            // included, which learns a button by its press; each window
            // ignores them while another has the focus, and
            // `app_is_foreground` drops whatever arrives while another app
            // is in front. DEVNOTIFY tells when a device comes or goes
            // (`arrived`, `removed`).
            dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            hwndTarget: hwnd,
        };
        let ok = unsafe {
            RegisterRawInputDevices(&dev, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32)
        };
        if ok == 0 {
            return Err(last_error("RegisterRawInputDevices"));
        }
        Ok(())
    }

    /// A HID device's USB vendor and product ids and its usage; `None` for a
    /// device that is not HID or does not answer.
    fn ids(device: HANDLE) -> Option<(u32, u32, u16, u16)> {
        let mut info: RID_DEVICE_INFO = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<RID_DEVICE_INFO>() as u32;
        let mut size = info.cbSize;
        let got = unsafe {
            GetRawInputDeviceInfoW(
                device,
                RIDI_DEVICEINFO,
                (&mut info as *mut RID_DEVICE_INFO).cast(),
                &mut size,
            )
        };
        if got == u32::MAX || info.dwType != RIM_TYPEHID {
            return None;
        }
        let hid = unsafe { info.Anonymous.hid };
        Some((
            hid.dwVendorId,
            hid.dwProductId,
            hid.usUsagePage,
            hid.usUsage,
        ))
    }

    /// Whether a device that reports for the first time is a 3D mouse, said
    /// once on the log either way.
    fn accept(device: HANDLE) -> bool {
        let Some((vendor, product, page, usage)) = ids(device) else {
            eprintln!("hew: Raw Input: device {device:?} ignored, it does not say what it is");
            return false;
        };
        let accepted = is_3d_mouse(vendor, product);
        eprintln!(
            "hew: Raw Input: device {vendor:04x}:{product:04x} (usage {page:#x}/{usage:#x}) {}",
            if accepted {
                "is read"
            } else {
                "ignored, not a 3D mouse"
            }
        );
        accepted
    }

    /// Whether a 3D mouse is plugged in now.
    pub(super) fn present() -> bool {
        let entry = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
        let mut count = 0u32;
        if unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, entry) } == u32::MAX {
            return false;
        }
        let mut list: Vec<RAWINPUTDEVICELIST> = Vec::with_capacity(count as usize);
        let got = unsafe { GetRawInputDeviceList(list.as_mut_ptr(), &mut count, entry) };
        if got == u32::MAX {
            return false;
        }
        // Only the entries the call filled in.
        unsafe { list.set_len(got.min(count) as usize) };
        list.iter()
            .filter(|d| d.dwType == RIM_TYPEHID)
            .filter_map(|d| ids(d.hDevice))
            .any(|(vendor, product, page, usage)| {
                page == 0x01 && usage == 0x08 && is_3d_mouse(vendor, product)
            })
    }

    /// A device was plugged in, or was there when the window registered.
    /// Nothing to set up: its reports come by themselves.
    pub(super) fn arrived(device: LPARAM) {
        if logging() {
            eprintln!("hew: Raw Input: device {device:#x} arrived");
        }
    }

    /// A device went away, perhaps with its cap off center: stop the view.
    /// Sent whether or not Hew is in front, since a stop is always right.
    pub(super) fn removed(device: LPARAM) {
        if logging() {
            eprintln!("hew: Raw Input: device {device:#x} removed");
        }
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        state.seen.retain(|(d, _)| *d != device as usize);
        state.device = Device::new();
        state.last = None;
        drop(state);
        emit_motion(Motion::REST);
    }

    pub(super) fn handle(lparam: LPARAM) {
        let header = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        let input = lparam as HRAWINPUT;
        let mut size = 0u32;
        unsafe { GetRawInputData(input, RID_INPUT, std::ptr::null_mut(), &mut size, header) };
        if size == 0 {
            return;
        }
        // A short HID report is smaller than RAWINPUT itself, whose union is
        // sized for a mouse: the buffer is never shorter than the struct that
        // is read through it. u64s keep its alignment.
        let bytes = (size as usize).max(std::mem::size_of::<RAWINPUT>());
        let mut buf = vec![0u64; bytes.div_ceil(8)];
        let got = unsafe {
            GetRawInputData(input, RID_INPUT, buf.as_mut_ptr().cast(), &mut size, header)
        };
        if got != size {
            return;
        }
        let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
        if raw.header.dwType != RIM_TYPEHID {
            return;
        }
        let hid = unsafe { &raw.data.hid };
        let len = hid.dwSizeHid as usize;
        let count = hid.dwCount as usize;
        // The reports follow the header and RAWHID's two counts, and must lie
        // within what was read.
        let start = header as usize + 2 * std::mem::size_of::<u32>();
        let Some(end) = len.checked_mul(count).and_then(|n| n.checked_add(start)) else {
            return;
        };
        if len == 0 || end > size as usize {
            return;
        }
        let data = unsafe {
            std::slice::from_raw_parts(buf.as_ptr().cast::<u8>().add(start), end - start)
        };

        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let device = raw.header.hDevice as usize;
        let accepted = match state.seen.iter().find(|(d, _)| *d == device) {
            Some((_, accepted)) => *accepted,
            None => {
                let accepted = accept(raw.header.hDevice);
                state.seen.push((device, accepted));
                accepted
            }
        };
        if !accepted {
            return;
        }
        let active = app_is_foreground();
        for report in data.chunks(len) {
            parse(&mut state, report, active);
        }
    }

    fn parse(state: &mut State, report: &[u8], active: bool) {
        if logging() {
            eprintln!("hew: Raw Input report {report:02x?}");
        }
        match state.device.report(report) {
            Some(Change::Motion(t, r)) => {
                let now = Instant::now();
                let period = state
                    .last
                    .map(|then| now.duration_since(then).as_millis().min(1000) as i32)
                    .unwrap_or(0);
                state.last = Some(now);
                if active {
                    emit_motion(Motion { t, r, period });
                }
            }
            Some(Change::Buttons(buttons)) if active => {
                buttons.into_iter().for_each(emit_button);
            }
            _ => {}
        }
    }

    #[cfg(test)]
    mod tests {
        use super::super::open_window;
        use super::*;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DestroyWindow, SendMessageW, GIDC_ARRIVAL, GIDC_REMOVAL, WM_INPUT_DEVICE_CHANGE,
        };

        fn state() -> std::sync::MutexGuard<'static, State> {
            STATE.lock().unwrap_or_else(|e| e.into_inner())
        }

        // One test, since the window's class and `STATE` are the process's.
        // The messages are sent, not posted, so no message loop is needed and
        // a real device's reports stay in the queue.
        #[test]
        fn the_window_forgets_the_deflection_of_a_removed_device() {
            const DEVICE: usize = 0x1234;
            let hwnd = open_window().expect("the message-only window opens");
            let tell = |change: u32| unsafe {
                SendMessageW(
                    hwnd,
                    WM_INPUT_DEVICE_CHANGE,
                    change as usize,
                    DEVICE as LPARAM,
                )
            };

            // The cap off center and a button held.
            let mut held = state();
            held.seen.push((DEVICE, true));
            parse(&mut held, &[0x01, 100, 0, 0, 0, 0, 0], false);
            parse(&mut held, &[0x03, 0b1], false);
            drop(held);

            // Another device's arrival leaves them alone.
            tell(GIDC_ARRIVAL);
            let held = state();
            assert_eq!(held.seen, [(DEVICE, true)]);
            assert!(held.last.is_some());
            drop(held);

            tell(GIDC_REMOVAL);
            let mut after = state();
            assert!(after.seen.is_empty());
            assert!(after.last.is_none());
            // Plugged in again, it starts from rest: no translation is left
            // over, and the button counts as a new press.
            assert_eq!(
                after.device.report(&[0x02, 5, 0, 0, 0, 0, 0]),
                Some(Change::Motion([0, 0, 0], [5, 0, 0]))
            );
            assert!(matches!(
                after.device.report(&[0x03, 0b1]),
                Some(Change::Buttons(buttons)) if buttons.len() == 1 && buttons[0].pressed
            ));
            drop(after);
            unsafe { DestroyWindow(hwnd) };
        }
    }
}
