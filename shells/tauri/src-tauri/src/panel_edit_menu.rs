//! Cut, Copy, Paste and Select All in native macOS panels.
//!
//! Hew's Edit items carry an app-defined action, which reaches a WebKit
//! text field through the menu event (see the Edit menu in `main.rs`). The
//! Save and Open panels run out of process and take these keys only from
//! menu items holding AppKit's own actions; with any other action the menu
//! swallows the key and the panel's name field never sees it. So while a
//! panel or sheet is key, the four items hold `cut:`, `copy:`, `paste:` and
//! `selectAll:`, and get Hew's action back when it stops being key.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
use objc2::{sel, ClassType, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem, NSSavePanel, NSWindow,
    NSWindowDidBecomeKeyNotification, NSWindowDidResignKeyNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSNotificationName};
use std::cell::RefCell;
use std::ptr::NonNull;

/// An item's own action and target, to put back.
pub struct Saved {
    item: Retained<NSMenuItem>,
    action: Option<Sel>,
    target: Option<Retained<AnyObject>>,
}

/// Give the Command-X, C, V and A items under `menu` AppKit's actions and
/// no target, returning what they held.
pub fn use_standard_actions(menu: &NSMenu) -> Vec<Saved> {
    let mut saved = Vec::new();
    for item in menu.itemArray() {
        if let Some(submenu) = item.submenu() {
            saved.extend(use_standard_actions(&submenu));
            continue;
        }
        // Found by key, not title, which is translated. The exact mask
        // leaves Paste In Place and Select None alone.
        if item.keyEquivalentModifierMask() != NSEventModifierFlags::Command {
            continue;
        }
        let standard = match item.keyEquivalent().to_string().as_str() {
            "x" => sel!(cut:),
            "c" => sel!(copy:),
            "v" => sel!(paste:),
            "a" => sel!(selectAll:),
            _ => continue,
        };
        // SAFETY: reading the target, then setting an editing action that
        // goes to whatever has the keyboard.
        unsafe {
            saved.push(Saved {
                action: item.action(),
                target: item.target(),
                item: item.clone(),
            });
            item.setTarget(None);
            item.setAction(Some(standard));
        }
    }
    saved
}

/// Put back what `use_standard_actions` replaced.
pub fn restore(saved: Vec<Saved>) {
    for Saved {
        item,
        action,
        target,
    } in saved
    {
        // SAFETY: the item's own action and target, as they were.
        unsafe {
            item.setAction(action);
            item.setTarget(target.as_deref());
        }
    }
}

thread_local! {
    /// What the items held before the current panel took them; empty while
    /// no panel is key. Only the main thread touches it.
    static SWAPPED: RefCell<Vec<Saved>> = const { RefCell::new(Vec::new()) };
}

/// Swap the actions whenever a panel becomes or stops being key. Call once,
/// on the main thread; the observers live as long as the app.
pub fn install() {
    observe(
        // SAFETY: AppKit's constant name.
        unsafe { NSWindowDidBecomeKeyNotification },
        |window| {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let app = NSApplication::sharedApplication(mtm);
            let Some(menu) = app.mainMenu() else {
                return;
            };
            SWAPPED.with_borrow_mut(|saved| {
                if saved.is_empty() && takes_edit_keys(window) {
                    *saved = use_standard_actions(&menu);
                }
            });
        },
    );
    observe(
        // SAFETY: AppKit's constant name.
        unsafe { NSWindowDidResignKeyNotification },
        |_| restore(SWAPPED.take()),
    );
}

fn observe(name: &NSNotificationName, on_window: fn(&NSWindow)) {
    let block = block2::RcBlock::new(move |note: NonNull<NSNotification>| {
        // SAFETY: AppKit passes a live notification for this call.
        let note = unsafe { note.as_ref() };
        if let Some(window) = note.object().and_then(|o| o.downcast::<NSWindow>().ok()) {
            on_window(&window);
        }
    });
    // SAFETY: no object filter and no queue: the block runs where the
    // notification is posted, which for window notifications is the main
    // thread, before the panel sees a key.
    let token = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(name),
            None,
            None,
            &block,
        )
    };
    std::mem::forget(token);
}

/// Whether `window` takes the Edit keys itself: a Save or Open panel
/// (NSOpenPanel is an NSSavePanel), a sheet, or the app-modal window.
fn takes_edit_keys(window: &NSWindow) -> bool {
    let modal = MainThreadMarker::new().is_some_and(|mtm| {
        NSApplication::sharedApplication(mtm)
            .modalWindow()
            .is_some_and(|m| std::ptr::eq(&*m, window))
    });
    modal || window.isSheet() || window.isKindOfClass(NSSavePanel::class())
}
