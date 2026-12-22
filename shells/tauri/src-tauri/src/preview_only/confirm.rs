//! The native confirmation the plugin commands show before anything that
//! widens what a plugin may do or removes it: installing, widening a
//! grant, rolling back, turning a plugin on, and uninstalling.
//!
//! One contract on every platform: [`confirm_native`] answers true only
//! when the user activated the accept button itself. Cancel is the default
//! button and holds the focus, so Enter on a fresh dialog answers no;
//! Escape, closing the dialog or its window, any error showing it, and a
//! dialog that went away without answering are all no.
//!
//! The dialog plugin cannot be used for this: it has no default-button
//! setting, its default is the first button, and it reports a plain
//! cancel (Escape, closing the window) as the second label, so no button
//! order makes Enter and Escape both mean no.
//!
//! - Linux: a `gtk::MessageDialog`, modal and transient for the calling
//!   window, with Cancel added first, made the default response and given
//!   the focus. Shown from the main thread; the calling thread waits.
//! - Windows: `TaskDialogIndirect` with the accept button and the common
//!   Cancel button, Cancel the default, and dialog cancellation allowed
//!   (Escape and the close box answer Cancel).
//! - macOS: an app-modal `NSAlert`, shown from the main thread while the
//!   calling thread waits, with Cancel added first (so it is the default
//!   button and Return presses it) and given the focus, a zero-size
//!   transparent button that clicks Cancel on Escape, and the accept button
//!   given no key. An app-modal alert has no close control.
//!
//! A confirmation asked under a request token can be withdrawn
//! ([`ConfirmCancel`]): GTK answers the dialog Cancel from the main thread,
//! Windows clicks its Cancel button through the handle the dialog's
//! callback captured, and macOS does not close its alert, so there a late
//! accept is ignored by the caller.

/// Shows a modal confirmation over `window` and blocks until it is
/// answered. True only when the button labeled `accept` was activated;
/// `refuse` labels the Cancel button, in Hew's language.
/// Must not be called on the main thread, which shows the dialog; called
/// there it answers false without showing anything.
pub fn confirm_native(
    window: &tauri::WebviewWindow,
    title: &str,
    body: &str,
    accept: &str,
    refuse: &str,
) -> bool {
    platform::confirm(window, title, body, accept, refuse)
}

/// A way to withdraw a confirmation that is showing. The command asking
/// holds one per request token; a cancel ([`ConfirmCancel::cancel`]) marks
/// it and runs the closer the dialog gave ([`ConfirmCancel::on_cancel`]),
/// once. Where the dialog cannot be closed (macOS), the mark alone is what
/// keeps a late accept from counting: the caller reads it after the answer.
/// Clones share one state.
#[derive(Clone, Default)]
pub struct ConfirmCancel {
    inner: std::sync::Arc<std::sync::Mutex<CancelState>>,
}

#[derive(Default)]
struct CancelState {
    cancelled: bool,
    closer: Option<Box<dyn FnOnce() + Send>>,
}

impl ConfirmCancel {
    fn state(&self) -> std::sync::MutexGuard<'_, CancelState> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether the request was cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.state().cancelled
    }

    /// Gives how to close the dialog: run once at the cancel, or at once
    /// if the cancel came first. A later closer replaces one not yet run.
    #[cfg_attr(
        all(target_os = "macos", not(test)),
        expect(dead_code, reason = "the macOS alert cannot be closed from outside")
    )]
    pub fn on_cancel(&self, closer: Box<dyn FnOnce() + Send>) {
        let mut state = self.state();
        if state.cancelled {
            drop(state);
            closer();
        } else {
            state.closer = Some(closer);
        }
    }

    /// Cancels the request and closes its dialog, if one said how. A second
    /// cancel does nothing more.
    pub fn cancel(&self) {
        let closer = {
            let mut state = self.state();
            state.cancelled = true;
            state.closer.take()
        };
        if let Some(closer) = closer {
            closer();
        }
    }
}

/// [`confirm_native`] for a request that can be withdrawn: on Linux and
/// Windows a cancel closes the dialog, which then answers no. macOS cannot
/// close its dialog; there the caller ignores a late accept on a cancelled
/// request.
pub fn confirm_native_cancellable(
    window: &tauri::WebviewWindow,
    title: &str,
    body: &str,
    accept: &str,
    refuse: &str,
    cancel: &ConfirmCancel,
) -> bool {
    if cancel.is_cancelled() {
        return false;
    }
    platform::confirm_cancellable(window, title, body, accept, refuse, cancel)
}

/// The answer from the main thread; a dialog that went away without
/// answering (its sender dropped) is a no.
fn received(rx: std::sync::mpsc::Receiver<bool>) -> bool {
    rx.recv().unwrap_or(false)
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use gtk::prelude::*;
    use std::cell::Cell;
    use std::sync::mpsc;

    pub fn confirm(
        window: &tauri::WebviewWindow,
        title: &str,
        body: &str,
        accept: &str,
        refuse: &str,
    ) -> bool {
        confirm_with(window, title, body, accept, refuse, None)
    }

    pub fn confirm_cancellable(
        window: &tauri::WebviewWindow,
        title: &str,
        body: &str,
        accept: &str,
        refuse: &str,
        cancel: &super::ConfirmCancel,
    ) -> bool {
        confirm_with(window, title, body, accept, refuse, Some(cancel.clone()))
    }

    fn confirm_with(
        window: &tauri::WebviewWindow,
        title: &str,
        body: &str,
        accept: &str,
        refuse: &str,
        cancel: Option<super::ConfirmCancel>,
    ) -> bool {
        // The dialog runs on the main thread while this one waits, so on
        // the main thread itself it could never answer.
        if gtk::is_initialized_main_thread() {
            return false;
        }
        let (tx, rx) = mpsc::channel::<bool>();
        let parent = window.clone();
        let (title, body, accept) = (title.to_owned(), body.to_owned(), accept.to_owned());
        let refuse = refuse.to_owned();
        let shown = window.run_on_main_thread(move || {
            // GTK objects live on the main thread only.
            let app_window = parent.gtk_window().ok();
            let parent = app_window.as_ref().map(|w| w.upcast_ref::<gtk::Window>());
            let dialog = show(parent, &title, &body, &accept, &refuse, tx);
            if let Some(cancel) = cancel {
                close_on_cancel(dialog, &cancel);
            }
        });
        if shown.is_err() {
            return false;
        }
        super::received(rx)
    }

    /// Closes `dialog` when `cancel` fires, as Cancel would. Called on the
    /// main thread; the cancel comes on another, so the close is sent to
    /// the main context, where the dialog is found again by a key only that
    /// thread reads.
    pub fn close_on_cancel(dialog: gtk::MessageDialog, cancel: &super::ConfirmCancel) {
        thread_local! {
            static OPEN: std::cell::RefCell<std::collections::HashMap<u64, gtk::MessageDialog>> =
                std::cell::RefCell::new(std::collections::HashMap::new());
        }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let key = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        OPEN.with(|open| open.borrow_mut().insert(key, dialog.clone()));
        // Answered (by the person or the cancel): forget it, so a later
        // cancel finds nothing and the dialog is not kept alive.
        dialog.connect_response(move |_, _| {
            OPEN.with(|open| open.borrow_mut().remove(&key));
        });
        cancel.on_cancel(Box::new(move || {
            gtk::glib::MainContext::default().invoke(move || {
                let dialog = OPEN.with(|open| open.borrow_mut().remove(&key));
                if let Some(dialog) = dialog {
                    dialog.response(gtk::ResponseType::Cancel);
                }
            });
        }));
    }

    /// Builds and shows the dialog; `tx` gets the one answer.
    pub fn show(
        parent: Option<&gtk::Window>,
        title: &str,
        body: &str,
        accept: &str,
        refuse: &str,
        tx: mpsc::Sender<bool>,
    ) -> gtk::MessageDialog {
        // Plain text only: neither label reads markup.
        let dialog = gtk::MessageDialog::builder()
            .message_type(gtk::MessageType::Warning)
            .buttons(gtk::ButtonsType::None)
            .title(title)
            .text(title)
            .secondary_text(body)
            .use_markup(false)
            .secondary_use_markup(false)
            .modal(true)
            .destroy_with_parent(true)
            .build();
        if let Some(parent) = parent {
            dialog.set_transient_for(Some(parent));
        }
        let cancel = dialog.add_button(refuse, gtk::ResponseType::Cancel);
        dialog.add_button(accept, gtk::ResponseType::Accept);
        dialog.set_default_response(gtk::ResponseType::Cancel);
        let answer = Cell::new(Some(tx));
        dialog.connect_response(move |dialog, response| {
            if let Some(tx) = answer.take() {
                // Escape, the window's close box and a destroyed parent all
                // come here as something other than Accept.
                let _ = tx.send(response == gtk::ResponseType::Accept);
            }
            dialog.close();
        });
        dialog.show_all();
        // After showing, so nothing GTK focuses on map takes it back.
        dialog.set_focus(Some(&cancel));
        cancel.grab_focus();
        dialog
    }
}

#[cfg(windows)]
mod platform {
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex, PoisonError};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Foundation::{LPARAM, WPARAM};
    use windows_sys::Win32::UI::Controls::{
        TaskDialogIndirect, TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION,
        TDF_POSITION_RELATIVE_TO_WINDOW, TD_WARNING_ICON,
    };
    use windows_sys::Win32::UI::Controls::{TDM_CLICK_BUTTON, TDN_CREATED, TDN_DESTROYED};
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, IDCANCEL};

    /// The accept button's id: not `IDOK`, so nothing but that button can
    /// produce it.
    const ACCEPT_ID: i32 = 1000;

    pub fn confirm(
        window: &tauri::WebviewWindow,
        title: &str,
        body: &str,
        accept: &str,
        refuse: &str,
    ) -> bool {
        confirm_with(window, title, body, accept, refuse, None)
    }

    pub fn confirm_cancellable(
        window: &tauri::WebviewWindow,
        title: &str,
        body: &str,
        accept: &str,
        refuse: &str,
        cancel: &super::ConfirmCancel,
    ) -> bool {
        confirm_with(window, title, body, accept, refuse, Some(cancel.clone()))
    }

    fn confirm_with(
        window: &tauri::WebviewWindow,
        title: &str,
        body: &str,
        accept: &str,
        refuse: &str,
        cancel: Option<super::ConfirmCancel>,
    ) -> bool {
        let Ok(owner) = window.hwnd() else {
            return false;
        };
        // A window handle is not `Send`; it crosses as a number.
        let owner = owner.0 as isize;
        let (tx, rx) = mpsc::channel::<bool>();
        let (title, body, accept) = (wide(title), wide(body), wide(accept));
        let refuse = wide(refuse);
        let shown = window.run_on_main_thread(move || {
            let _ = tx.send(show(owner as HWND, &title, &body, &accept, &refuse, cancel));
        });
        if shown.is_err() {
            return false;
        }
        super::received(rx)
    }

    /// UTF-16 with one terminating NUL; any NUL inside is dropped so the
    /// text cannot end early.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16()
            .filter(|&c| c != 0)
            .chain(std::iter::once(0))
            .collect()
    }

    /// What the dialog's callback needs to let a cancel close it: the
    /// cancel, and the dialog's handle while it is up (as a number; the
    /// closer runs on another thread).
    struct Closing {
        cancel: super::ConfirmCancel,
        hwnd: Arc<Mutex<Option<isize>>>,
    }

    /// The dialog's callback: once it exists, a cancel clicks its Cancel
    /// button (posted, so it lands on the dialog's own thread); once it is
    /// gone, a cancel does nothing.
    unsafe extern "system" fn on_notify(
        hwnd: HWND,
        msg: u32,
        _: WPARAM,
        _: LPARAM,
        data: isize,
    ) -> windows_sys::core::HRESULT {
        // SAFETY: `data` is the `Closing` that `show` keeps alive until
        // `TaskDialogIndirect` returns, and notifications come only before.
        let closing = unsafe { &*(data as *const Closing) };
        if msg == TDN_CREATED as u32 {
            *closing.hwnd.lock().unwrap_or_else(PoisonError::into_inner) = Some(hwnd as isize);
            let slot = closing.hwnd.clone();
            closing.cancel.on_cancel(Box::new(move || {
                let open = slot.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(h) = *open {
                    // SAFETY: the handle is the live dialog's: it is cleared
                    // under this lock when the dialog is destroyed.
                    unsafe {
                        PostMessageW(h as HWND, TDM_CLICK_BUTTON as u32, IDCANCEL as WPARAM, 0);
                    }
                }
            }));
        } else if msg == TDN_DESTROYED as u32 {
            *closing.hwnd.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        0
    }

    fn show(
        owner: HWND,
        title: &[u16],
        body: &[u16],
        accept: &[u16],
        refuse: &[u16],
        cancel: Option<super::ConfirmCancel>,
    ) -> bool {
        let closing = cancel.map(|cancel| Closing {
            cancel,
            hwnd: Arc::new(Mutex::new(None)),
        });
        // Cancel is a button of our own, under the common button's id, so it
        // speaks Hew's language; Escape and the close box still answer it.
        let buttons = [
            TASKDIALOG_BUTTON {
                nButtonID: ACCEPT_ID,
                pszButtonText: accept.as_ptr(),
            },
            TASKDIALOG_BUTTON {
                nButtonID: IDCANCEL,
                pszButtonText: refuse.as_ptr(),
            },
        ];
        let mut config = TASKDIALOGCONFIG {
            cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
            hwndParent: owner,
            dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
            pszWindowTitle: title.as_ptr(),
            pszMainInstruction: title.as_ptr(),
            pszContent: body.as_ptr(),
            cButtons: buttons.len() as u32,
            pButtons: buttons.as_ptr(),
            nDefaultButton: IDCANCEL,
            ..Default::default()
        };
        config.Anonymous1.pszMainIcon = TD_WARNING_ICON;
        if let Some(closing) = &closing {
            config.pfCallback = Some(on_notify);
            config.lpCallbackData = closing as *const Closing as isize;
        }
        let mut pressed: i32 = 0;
        // SAFETY: `config` and every string, button and callback datum it
        // points to live until the call returns; the out-pointers we do
        // not want are null, which the API allows.
        let result = unsafe {
            TaskDialogIndirect(
                &config,
                &mut pressed,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        result == 0 && pressed == ACCEPT_ID
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2::runtime::AnyObject;
    use objc2::{sel, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSAlert, NSAlertSecondButtonReturn, NSAlertStyle, NSButton, NSResponder, NSView,
    };
    use objc2_foundation::{NSRect, NSString};
    use std::sync::mpsc;

    /// An app-modal alert cannot be closed from outside: a cancel only
    /// marks the request, and the caller ignores a late accept.
    pub fn confirm_cancellable(
        window: &tauri::WebviewWindow,
        title: &str,
        body: &str,
        accept: &str,
        refuse: &str,
        _cancel: &super::ConfirmCancel,
    ) -> bool {
        confirm(window, title, body, accept, refuse)
    }

    pub fn confirm(
        window: &tauri::WebviewWindow,
        title: &str,
        body: &str,
        accept: &str,
        refuse: &str,
    ) -> bool {
        // The alert runs on the main thread while this one waits, so on the
        // main thread itself it could never answer.
        if MainThreadMarker::new().is_some() {
            return false;
        }
        let (tx, rx) = mpsc::channel::<bool>();
        let (title, body, accept) = (title.to_owned(), body.to_owned(), accept.to_owned());
        let refuse = refuse.to_owned();
        let shown = window.run_on_main_thread(move || {
            let answer = MainThreadMarker::new()
                .is_some_and(|mtm| show(mtm, &title, &body, &accept, &refuse));
            let _ = tx.send(answer);
        });
        if shown.is_err() {
            return false;
        }
        super::received(rx)
    }

    /// Shows the alert and waits for it. Cancel is added first, given
    /// Return and the focus, so it is the default button and Space presses
    /// it too. A button holds one key, so Escape goes to a second,
    /// zero-size, transparent button in the accessory view that clicks
    /// Cancel. The accept button has no key at all: only pressing it
    /// answers yes, and any other way the modal session ends answers no.
    fn show(mtm: MainThreadMarker, title: &str, body: &str, accept: &str, refuse: &str) -> bool {
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Warning);
        // Plain text: neither field reads markup.
        alert.setMessageText(&NSString::from_str(title));
        alert.setInformativeText(&NSString::from_str(body));
        let cancel = alert.addButtonWithTitle(&NSString::from_str(refuse));
        let yes = alert.addButtonWithTitle(&NSString::from_str(accept));
        cancel.setKeyEquivalent(&NSString::from_str("\r"));
        yes.setKeyEquivalent(&NSString::from_str(""));
        let target: &AnyObject = &cancel;
        // SAFETY: the target is the alert's own Cancel button, which the
        // alert keeps for as long as this button can be pressed, and
        // `performClick:` takes the one sender argument an action is sent.
        let escape = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(""),
                Some(target),
                Some(sel!(performClick:)),
                mtm,
            )
        };
        escape.setKeyEquivalent(&NSString::from_str("\u{1b}"));
        escape.setRefusesFirstResponder(true);
        // Not hidden: a hidden button takes no key equivalent. A transparent
        // one draws nothing but still sends its action.
        escape.setTransparent(true);
        escape.setFrame(NSRect::ZERO);
        let holder = NSView::initWithFrame(NSView::alloc(mtm), NSRect::ZERO);
        holder.addSubview(&escape);
        alert.setAccessoryView(Some(&*holder));
        // Lay out now, so the focus set below is not replaced: with Full
        // Keyboard Access, Space presses the focused button, and it must
        // be Cancel.
        alert.layout();
        let window = alert.window();
        let cancel_view: &NSView = &cancel;
        let cancel_responder: &NSResponder = &cancel;
        window.setInitialFirstResponder(Some(cancel_view));
        window.makeFirstResponder(Some(cancel_responder));
        alert.runModal() == NSAlertSecondButtonReturn
    }
}

/// The Linux dialog under real input. Ignored in every ordinary run: it
/// needs a display, and something outside the test to press the keys. A
/// driver starts it on a display with `HEW_CONFIRM_DRIVEN=1`, reads the
/// dialog's window title and button positions from stdout, presses keys or
/// clicks, and reads the `ANSWER=` line.
#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use gtk::prelude::*;
    use std::sync::mpsc;

    #[test]
    #[ignore = "needs a display and an input driver"]
    fn the_dialog_under_real_input() {
        if std::env::var_os("HEW_CONFIRM_DRIVEN").is_none() {
            return;
        }
        gtk::init().expect("a display");
        let (tx, rx) = mpsc::channel::<bool>();
        super::platform::show(
            None,
            "Install this plugin?",
            "Fixture 1.0.0\nUnsigned. Hew cannot tell who made this.",
            "Install",
            "Cancel",
            tx,
        );
        // Report where the two buttons are once the dialog is laid out.
        let mut reported = false;
        let answer = loop {
            if let Ok(answer) = rx.try_recv() {
                break answer;
            }
            if !reported {
                let dialog = gtk::Window::list_toplevels()
                    .into_iter()
                    .filter_map(|w| w.downcast::<gtk::MessageDialog>().ok())
                    .find(|d| d.is_mapped());
                if let Some(dialog) = dialog {
                    let buttons: Vec<gtk::Widget> =
                        [gtk::ResponseType::Cancel, gtk::ResponseType::Accept]
                            .into_iter()
                            .filter_map(|r| dialog.widget_for_response(r))
                            .collect();
                    let mut lines = Vec::new();
                    for b in &buttons {
                        let Some(label) = b.downcast_ref::<gtk::Button>().and_then(|b| b.label())
                        else {
                            continue;
                        };
                        let a = b.allocation();
                        if a.width() <= 1 {
                            continue;
                        }
                        let (x, y) = b
                            .translate_coordinates(&dialog, 0, 0)
                            .unwrap_or((a.x(), a.y()));
                        lines.push(format!(
                            "BUTTON {label} {} {} {} {}",
                            x,
                            y,
                            a.width(),
                            a.height()
                        ));
                    }
                    if lines.len() == 2 {
                        let focused = dialog
                            .focused_widget()
                            .and_then(|w| w.downcast::<gtk::Button>().ok())
                            .and_then(|b| b.label())
                            .map_or_else(|| "none".to_string(), |l| l.to_string());
                        for line in lines {
                            println!("{line}");
                        }
                        println!("FOCUS {focused}");
                        println!("READY");
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                        reported = true;
                    }
                }
            }
            gtk::main_iteration_do(false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        println!("ANSWER={answer}");
    }

    /// A cancel from another thread closes the Linux dialog, which answers
    /// no. Ignored in ordinary runs: it needs a display
    /// (`HEW_CONFIRM_DRIVEN=1` under `xvfb-run`).
    #[test]
    #[ignore = "needs a display"]
    fn a_cancel_closes_the_dialog_on_screen() {
        if std::env::var_os("HEW_CONFIRM_DRIVEN").is_none() {
            return;
        }
        gtk::init().expect("a display");
        let (tx, rx) = mpsc::channel::<bool>();
        let dialog = super::platform::show(
            None,
            "Allow more for this plugin?",
            "Fixture",
            "Allow",
            "Cancel",
            tx,
        );
        let cancel = super::ConfirmCancel::default();
        super::platform::close_on_cancel(dialog.clone(), &cancel);
        let mapped = || {
            gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::MessageDialog>().ok())
                .any(|d| d.is_mapped())
        };
        let start = std::time::Instant::now();
        while !mapped() {
            assert!(start.elapsed().as_secs() < 10, "the dialog never showed");
            gtk::main_iteration_do(false);
        }
        println!("SHOWN");
        let from = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            from.cancel();
        });
        let answer = loop {
            if let Ok(answer) = rx.try_recv() {
                break answer;
            }
            assert!(
                start.elapsed().as_secs() < 10,
                "the cancel never closed the dialog"
            );
            gtk::main_iteration_do(false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        for _ in 0..50 {
            gtk::main_iteration_do(false);
        }
        assert!(!answer, "a cancelled dialog answers no");
        assert!(!mapped(), "the dialog left the screen");
        println!("CLOSED ANSWER={answer}");
    }
}
