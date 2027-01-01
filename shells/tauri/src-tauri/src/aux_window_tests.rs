//! Specs for the pure rules behind the auxiliary windows: how tall the
//! Settings window is, what the menu bar does while an auxiliary window is
//! focused, and which actions such a window may hand to a document.

use super::*;

const MAIN_RS: &str = include_str!("main.rs");
const EN_MENU: &str = include_str!("../locales/menu.en.json");

// ---------------------------------------------------------------------------
// fit_height: FLOOR is 240, USABLE is 360
// ---------------------------------------------------------------------------

const CHROME: f64 = 28.0;

/// `fit_height` for a wanted frame height (content plus chrome).
fn fit(wanted: f64, document: Option<f64>, screen: f64) -> (f64, bool) {
    fit_height(wanted - CHROME, CHROME, document, screen)
}

#[test]
fn a_pane_that_fits_gets_its_own_height_plus_the_chrome() {
    assert_eq!(fit_height(500.0, 28.0, Some(700.0), 900.0), (528.0, false));
    assert_eq!(fit_height(500.0, 52.0, Some(700.0), 900.0), (552.0, false));
    assert_eq!(fit_height(500.0, 0.0, None, 900.0), (500.0, false));
}

#[test]
fn the_document_window_bottom_is_the_limit_when_it_leaves_usable_room() {
    assert_eq!(fit(800.0, Some(600.0), 900.0), (600.0, true));
}

#[test]
fn the_screen_bottom_wins_when_it_is_nearer_than_the_document_bottom() {
    assert_eq!(fit(800.0, Some(700.0), 500.0), (500.0, true));
    assert_eq!(fit(600.0, Some(700.0), 500.0), (500.0, true));
}

#[test]
fn a_document_bottom_leaving_exactly_usable_room_is_still_the_limit() {
    assert_eq!(fit(800.0, Some(360.0), 900.0), (360.0, true));
}

#[test]
fn a_document_bottom_leaving_less_than_usable_room_gives_way_to_the_screen() {
    for room in [359.0, 359.5, 100.0, 0.0, -200.0] {
        assert_eq!(fit(800.0, Some(room), 900.0), (800.0, false), "{room}");
        assert_eq!(fit(1000.0, Some(room), 900.0), (900.0, true), "{room}");
    }
}

#[test]
fn with_no_document_window_the_screen_is_the_limit() {
    assert_eq!(fit(800.0, None, 900.0), (800.0, false));
    assert_eq!(fit(1000.0, None, 900.0), (900.0, true));
    // Less than USABLE on screen is still the screen's room.
    assert_eq!(fit(500.0, None, 300.0), (300.0, true));
}

#[test]
fn a_height_exactly_at_the_limit_is_not_capped() {
    assert_eq!(fit(600.0, Some(600.0), 900.0), (600.0, false));
    assert_eq!(fit(900.0, None, 900.0), (900.0, false));
    assert_eq!(fit(601.0, Some(600.0), 900.0), (600.0, true));
}

#[test]
fn a_short_pane_is_held_at_the_floor_and_is_not_capped() {
    for wanted in [28.0, 100.0, 239.0, 240.0] {
        assert_eq!(fit(wanted, Some(600.0), 900.0), (240.0, false), "{wanted}");
    }
    assert_eq!(fit(241.0, Some(600.0), 900.0), (241.0, false));
}

#[test]
fn the_floor_wins_over_the_limit() {
    for screen in [239.0, 200.0, 0.0, -50.0] {
        // Taller than the floor: cut to the floor, and it scrolls.
        assert_eq!(fit(500.0, None, screen), (240.0, true), "{screen}");
        assert_eq!(fit(241.0, None, screen), (240.0, true), "{screen}");
        // Within the floor: nothing is cut, whatever the room.
        assert_eq!(fit(240.0, None, screen), (240.0, false), "{screen}");
        assert_eq!(fit(230.0, None, screen), (240.0, false), "{screen}");
        assert_eq!(fit(100.0, Some(screen), screen), (240.0, false), "{screen}");
    }
    assert_eq!(fit(500.0, None, 240.0), (240.0, true));
}

// ---------------------------------------------------------------------------
// fallback_show: (visible, app hidden, app active) -> (show, focus)
// ---------------------------------------------------------------------------

#[test]
fn the_fallback_leaves_a_visible_window_alone() {
    assert_eq!(fallback_show(true, false, true), (false, false));
}

#[test]
fn the_fallback_does_not_bring_a_hidden_app_back() {
    assert_eq!(fallback_show(false, true, false), (false, false));
}

#[test]
fn the_fallback_shows_and_focuses_in_the_active_app() {
    assert_eq!(fallback_show(false, false, true), (true, true));
}

#[test]
fn the_fallback_shows_without_focus_when_another_app_is_in_front() {
    assert_eq!(fallback_show(false, false, false), (true, false));
}

// ---------------------------------------------------------------------------
// aux_menu_route
// ---------------------------------------------------------------------------

use AuxRoute::{AsToday, Document, Drop as Dropped};

const FOCUS: AuxRoute = Document { focus: true };
const NO_FOCUS: AuxRoute = Document { focus: false };

/// Every id of an item the menu bar can send to the handler. `libmenu:` and
/// plugin ids are not here: the handler answers them before it asks which
/// window is focused.
const ROUTES: &[(&str, AuxRoute)] = &[
    // App menu. About and Check for Updates run in the shell.
    ("app-about", AsToday),
    ("app-settings", AsToday),
    ("app-check-updates", AsToday),
    // File
    ("file-new", AsToday),
    ("file-open", AsToday),
    ("recent:/home/a/model.hew", AsToday),
    ("recent-clear", AsToday),
    ("file-import", Dropped),
    ("file-import-image", Dropped),
    ("file-export", Dropped),
    ("file-print", Dropped),
    ("file-open-on-phone", Dropped),
    ("file-save", Dropped),
    ("file-save-as", Dropped),
    ("file-revert", Dropped),
    ("file-save-to-library", Dropped),
    ("file-purge-unused", Dropped),
    ("file-close", AsToday),
    // Edit: the four text-editing items go to the focused window.
    ("edit-undo", Dropped),
    ("edit-redo", Dropped),
    ("edit-cut", AsToday),
    ("edit-copy", AsToday),
    ("edit-paste", AsToday),
    ("edit-select-all", AsToday),
    ("edit-paste-in-place", Dropped),
    ("edit-paste-independent", Dropped),
    ("edit-paste-linked", Dropped),
    ("edit-delete", Dropped),
    ("edit-select-none", Dropped),
    ("edit-invert-selection", Dropped),
    ("edit-delete-guides", Dropped),
    ("edit-hide", Dropped),
    ("edit-unhide-last", Dropped),
    ("edit-unhide-all", Dropped),
    ("edit-group", Dropped),
    ("edit-ungroup", Dropped),
    ("edit-make-component", Dropped),
    ("edit-place-copy", Dropped),
    ("edit-explode", Dropped),
    ("edit-save-selection-to-library", Dropped),
    ("edit-make-unique", Dropped),
    ("edit-unlink", Dropped),
    ("edit-unlink-all", Dropped),
    ("edit-link-identical-copies", Dropped),
    ("edit-select-all-copies", Dropped),
    ("edit-lock", Dropped),
    ("edit-unlock-selected", Dropped),
    ("edit-unlock-all", Dropped),
    ("edit-flip-red", Dropped),
    ("edit-flip-green", Dropped),
    ("edit-flip-blue", Dropped),
    ("edit-union", Dropped),
    ("edit-subtract", Dropped),
    ("edit-intersect", Dropped),
    // Object
    ("object-make-solid", Dropped),
    ("object-model-health", Dropped),
    ("object-smooth-off", Dropped),
    ("object-smooth-1", Dropped),
    ("object-smooth-2", Dropped),
    ("object-smooth-3", Dropped),
    ("object-bake-smooth", Dropped),
    ("object-soften-edges", Dropped),
    // View
    ("scenes-add", Dropped),
    ("scenes-update", Dropped),
    ("scenes-next", Dropped),
    ("scenes-previous", Dropped),
    ("scenes-transitions", Dropped),
    ("view-axes", Dropped),
    ("view-part-axes", Dropped),
    ("view-realistic-materials", Dropped),
    ("view-grid", Dropped),
    ("view-hide-rest", Dropped),
    ("view-guides", Dropped),
    ("view-tangent-edges", Dropped),
    ("view-section-plane", Dropped),
    ("view-reset-axes", Dropped),
    ("view-xray", Dropped),
    ("view-wireframe", Dropped),
    ("view-compact-rail", Dropped),
    ("view-tray", Dropped),
    ("view-dock", Dropped),
    ("view-palette", Dropped),
    // Draw and Tools
    ("draw-rectangle", Dropped),
    ("draw-circle", Dropped),
    ("draw-polygon", Dropped),
    ("draw-arc", Dropped),
    ("draw-line", Dropped),
    ("draw-3d-text", Dropped),
    ("tool-select", Dropped),
    ("tool-paint", Dropped),
    ("tool-position-texture", Dropped),
    ("tool-move", Dropped),
    ("tool-rotate", Dropped),
    ("tool-scale", Dropped),
    ("tool-flip", Dropped),
    ("tool-pushpull", Dropped),
    ("tool-follow-me", Dropped),
    ("tool-eraser", Dropped),
    ("tool-fillet", Dropped),
    ("tool-chamfer", Dropped),
    ("tool-revolve", Dropped),
    ("tool-loft", Dropped),
    ("tool-deform-twist", Dropped),
    ("tool-deform-bend", Dropped),
    ("tool-deform-taper", Dropped),
    ("tool-deform-bend-path", Dropped),
    ("tool-path-array", Dropped),
    ("tool-shell", Dropped),
    ("tool-project", Dropped),
    ("tool-offset", Dropped),
    ("tool-tape-measure", Dropped),
    ("tool-dimension", Dropped),
    ("tool-protractor", Dropped),
    ("tool-slice", Dropped),
    ("tool-section-plane", Dropped),
    ("tool-edit-vertex", Dropped),
    ("tool-axes", Dropped),
    ("tool-text", Dropped),
    // Camera
    ("cam-orbit", Dropped),
    ("cam-pan", Dropped),
    ("cam-zoom", Dropped),
    ("cam-zoom-window", Dropped),
    ("cam-zoom-extents", Dropped),
    ("cam-position-camera", Dropped),
    ("cam-walk", Dropped),
    ("cam-look-around", Dropped),
    ("cam-fly", Dropped),
    ("cam-parallel-projection", Dropped),
    ("cam-view-top", Dropped),
    ("cam-view-bottom", Dropped),
    ("cam-view-front", Dropped),
    ("cam-view-back", Dropped),
    ("cam-view-left", Dropped),
    ("cam-view-right", Dropped),
    ("cam-view-iso", Dropped),
    ("cam-view-home", Dropped),
    // Window, with the panes that keep the `win-` prefix
    ("win-model-info", Dropped),
    ("win-object-info", Dropped),
    ("win-materials", Dropped),
    ("win-components", Dropped),
    ("win-tags", Dropped),
    ("win-scenes", Dropped),
    ("win-changes", Dropped),
    ("win-library", AsToday),
    ("win-plugins", AsToday),
    ("win-more-plugin-commands", AsToday),
    ("win-focus:main", AsToday),
    ("win-focus:main-2", AsToday),
    // Help
    ("win-debug-log", FOCUS),
    ("help-guide", NO_FOCUS),
    ("help-report-bug", FOCUS),
    ("help-sent-reports", FOCUS),
];

fn listed(id: &str) -> bool {
    ROUTES.iter().any(|(known, _)| *known == id)
}

#[test]
fn every_menu_id_has_its_route_beside_an_auxiliary_window() {
    let wrong: Vec<String> = ROUTES
        .iter()
        .filter_map(|&(id, expected)| {
            let got = aux_menu_route(id);
            (got != expected).then(|| format!("{id}: {got:?}, expected {expected:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn an_id_nobody_listed_is_dropped() {
    for id in [
        "",
        "nope",
        "file",
        "recent",
        "win-focus",
        "app-about-2",
        "help-guide ",
        "Help-guide",
        "help-sent-reports-new",
    ] {
        assert_eq!(aux_menu_route(id), Dropped, "{id:?}");
    }
}

/// The table cannot fall behind the menu: every item has a label key, and
/// every item sent to a document has an arm in `menu_action_for`.
#[test]
fn the_route_table_lists_every_item_the_menu_names() {
    let labels: std::collections::BTreeMap<String, String> =
        serde_json::from_str(EN_MENU).expect("menu.en.json");
    // Keys that name no item of the menu bar.
    let not_items = [
        "submenu:",
        "predefined:",
        "window:",
        "dialog:",
        "fallback:",
        "updater:",
    ];
    let missing: Vec<&String> = labels
        .keys()
        .filter(|key| !not_items.iter().any(|p| key.starts_with(p)))
        // The unread form of `help-sent-reports`' label.
        .filter(|key| *key != "help-sent-reports-new")
        .filter(|key| !listed(key))
        .collect();
    assert!(missing.is_empty(), "no route listed for {missing:?}");

    let from = MAIN_RS
        .find("\nfn menu_action_for(")
        .expect("menu_action_for");
    let body = &MAIN_RS[from..];
    let body = &body[..body.find("\n}\n").expect("the function closes")];
    let ids: Vec<&str> = body
        .lines()
        .filter_map(|line| line.trim().strip_prefix('"')?.split_once("\" =>"))
        .map(|(id, _)| id)
        .collect();
    assert!(ids.len() > 100, "the arms were not read: {}", ids.len());
    let missing: Vec<&&str> = ids.iter().filter(|id| !listed(id)).collect();
    assert!(missing.is_empty(), "no route listed for {missing:?}");
}

#[test]
fn no_id_is_listed_twice() {
    let mut seen = HashSet::new();
    for (id, _) in ROUTES {
        assert!(seen.insert(id), "{id}");
    }
}

/// An item sent to the document must have an action to send.
#[test]
fn every_document_route_has_a_menu_action() {
    for &(id, route) in ROUTES {
        if matches!(route, Document { .. }) {
            assert!(menu_action_for(id).is_some(), "{id}");
        }
    }
}

// ---------------------------------------------------------------------------
// document_action_allowed
// ---------------------------------------------------------------------------

#[test]
fn about_and_settings_may_open_the_two_report_dialogs() {
    for caller in ["about", "settings"] {
        for id in ["help-report-bug", "help-sent-reports"] {
            let action = menu_action_for(id).expect("an action");
            assert!(document_action_allowed(caller, action), "{caller} {action}");
        }
        // The literals the About window sends (app/src/about/AboutWindow.tsx).
        assert!(
            document_action_allowed(caller, "report-bug"),
            "{caller} report-bug"
        );
        assert!(
            document_action_allowed(caller, "sent-reports"),
            "{caller} sent-reports"
        );
    }
}

#[test]
fn no_other_window_may_ask() {
    for caller in [
        "main",
        "main-2",
        "library",
        "update",
        "",
        "About",
        "Settings",
        "about-2",
        "settings-2",
        "about ",
        "plugin-x",
    ] {
        for action in ["report-bug", "sent-reports"] {
            assert!(
                !document_action_allowed(caller, action),
                "{caller:?} {action}"
            );
        }
    }
}

#[test]
fn no_other_action_may_be_asked_for() {
    for caller in ["about", "settings"] {
        for action in [
            "",
            "new",
            "open",
            "close",
            "save",
            "edit-delete",
            "open-guide",
            "open-settings",
            "toggle-debug-log",
            "help-report-bug",
            "help-sent-reports",
            "Report-bug",
            "report-bug ",
            "report",
        ] {
            assert!(
                !document_action_allowed(caller, action),
                "{caller} {action:?}"
            );
        }
    }
}
