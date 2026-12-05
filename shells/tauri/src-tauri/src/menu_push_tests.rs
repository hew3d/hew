//! The rule both native menu pushes follow (`sync_menu_state` and the
//! preview build's `plugin_set_menus`).

use super::menu_push_accepted;

#[test]
fn the_focused_windows_push_is_taken() {
    for any in [false, true] {
        for last in [None, Some("main"), Some("doc-2")] {
            assert!(menu_push_accepted("main", true, any, last));
        }
    }
}

#[test]
fn a_background_window_cannot_repaint_while_a_document_has_focus() {
    for last in [None, Some("main"), Some("doc-2")] {
        assert!(!menu_push_accepted("main", false, true, last));
    }
}

#[test]
fn with_no_document_focused_only_the_menu_events_target_is_taken() {
    assert!(menu_push_accepted("main", false, false, Some("main")));
    assert!(!menu_push_accepted("doc-2", false, false, Some("main")));
    // Startup, before any focus event.
    assert!(menu_push_accepted("main", false, false, None));
}
