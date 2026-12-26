//! The Edit items while a native panel is key. A `harness = false` target,
//! because AppKit objects may only be made on the main thread and the test
//! harness runs tests on worker threads.

#[cfg(target_os = "macos")]
#[path = "../src/panel_edit_menu.rs"]
mod panel_edit_menu;

#[cfg(target_os = "macos")]
fn main() {
    use objc2::runtime::Sel;
    use objc2::{sel, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSApplication, NSEventModifierFlags as Flags, NSMenu, NSMenuItem, NSSavePanel, NSWindow,
        NSWindowDidBecomeKeyNotification, NSWindowDidResignKeyNotification,
    };
    use objc2_foundation::{NSNotificationCenter, NSString};

    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);

    // A menu bar shaped like Hew's: an Edit submenu of app-defined items.
    let edit = NSMenu::new(mtm);
    let item = |key: &str, mask: Flags| {
        // SAFETY: an action nothing is ever sent for.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(key),
                Some(sel!(hewAction:)),
                &NSString::from_str(key),
            )
        };
        item.setKeyEquivalentModifierMask(mask);
        edit.addItem(&item);
        item
    };
    let cmd = Flags::Command;
    let cut = item("x", cmd);
    let copy = item("c", cmd);
    let paste = item("v", cmd);
    let all = item("a", cmd);
    let none = item("a", cmd | Flags::Shift);
    let undo = item("z", cmd);
    let bar = NSMenu::new(mtm);
    let top = NSMenuItem::new(mtm);
    top.setSubmenu(Some(&edit));
    bar.addItem(&top);
    app.setMainMenu(Some(&bar));

    let actions = || -> Vec<Option<Sel>> {
        [&cut, &copy, &paste, &all, &none, &undo]
            .iter()
            .map(|i| i.action())
            .collect()
    };
    let own = Some(sel!(hewAction:));
    let hews = vec![own; 6];
    let standard = vec![
        Some(sel!(cut:)),
        Some(sel!(copy:)),
        Some(sel!(paste:)),
        Some(sel!(selectAll:)),
        own,
        own,
    ];

    let saved = panel_edit_menu::use_standard_actions(&bar);
    assert_eq!(actions(), standard, "swapped");
    panel_edit_menu::restore(saved);
    assert_eq!(actions(), hews, "restored");

    // The wiring: the window notifications AppKit posts.
    panel_edit_menu::install();
    let center = NSNotificationCenter::defaultCenter();
    let post = |name, window: &NSWindow| {
        // SAFETY: a window notification with its window as the object.
        unsafe { center.postNotificationName_object(name, Some(window)) };
    };
    // SAFETY: AppKit's constant names.
    let (became, resigned) = unsafe {
        (
            NSWindowDidBecomeKeyNotification,
            NSWindowDidResignKeyNotification,
        )
    };
    let panel = NSSavePanel::savePanel(mtm);
    // SAFETY: a bare window, never shown.
    let plain = unsafe { NSWindow::new(mtm) };

    post(became, &plain);
    assert_eq!(actions(), hews, "a document window keeps Hew's actions");
    post(became, &panel);
    assert_eq!(actions(), standard, "a panel gets AppKit's");
    post(became, &panel);
    post(resigned, &panel);
    assert_eq!(actions(), hews, "and gives them back, once or twice key");
    println!("panel_edit_menu: ok");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
