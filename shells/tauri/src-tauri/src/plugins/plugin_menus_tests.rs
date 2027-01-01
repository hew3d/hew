//! Specs for the plugins' part of the native menu: the planner, and the
//! few facts about the shell around it that can be checked without a
//! macOS menu bar.

use super::*;

const A: &str = "com.example.alpha";
const B: &str = "com.example.beta";

const MAIN_RS: &str = include_str!("../main.rs");
const THIS_MODULE: &str = include_str!("plugin_menus.rs");
const PLUGINS_RS: &str = include_str!("plugins.rs");

fn item(id: &str, label: &str, plugin_name: &str, enabled: bool) -> SpecNode {
    SpecNode::Item {
        id: id.to_string(),
        label: label.to_string(),
        plugin_name: plugin_name.to_string(),
        enabled,
    }
}

fn mark() -> SpecNode {
    item("plugin:com.example.alpha:mark", "Mark", "Alpha", true)
}

fn sub(label: &str, items: Vec<SpecNode>) -> SpecNode {
    SpecNode::Submenu {
        label: label.to_string(),
        items,
    }
}

fn root_spec(root: &str, nodes: Vec<SpecNode>) -> MenuSpec {
    MenuSpec {
        roots: [(root.to_string(), nodes)].into_iter().collect(),
        toolbars_title: "Toolbars".to_string(),
        ..MenuSpec::default()
    }
}

fn own_menu(plugin: &str, name: &str, items: Vec<SpecNode>) -> SpecPluginMenu {
    SpecPluginMenu {
        plugin: plugin.to_string(),
        name: name.to_string(),
        items,
    }
}

fn toolbar(plugin: &str, id: &str, name: &str, label: &str, shown: bool) -> SpecToolbar {
    SpecToolbar {
        plugin: plugin.to_string(),
        id: id.to_string(),
        plugin_name: name.to_string(),
        label: label.to_string(),
        shown,
    }
}

fn entry(id: &str, label: &str, enabled: bool) -> Entry {
    Entry::Item {
        id: id.to_string(),
        label: label.to_string(),
        enabled,
    }
}

fn mark_entry() -> Entry {
    entry("plugin:com.example.alpha:mark", "Mark (Alpha)", true)
}

fn planned(spec: &MenuSpec) -> MenuPlan {
    plan(spec).expect("the push is accepted")
}

/// The entries appended to `submenu`; the plan names a menu at most once.
fn appended<'a>(plan: &'a MenuPlan, submenu: &str) -> &'a [Entry] {
    let found: Vec<&RootPlan> = plan.roots.iter().filter(|r| r.submenu == submenu).collect();
    assert_eq!(found.len(), 1, "{submenu} in {plan:?}");
    &found[0].entries
}

/// The labels of a first-party root's one item, through the whole planner.
fn label_of(label: &str, name: &str) -> String {
    let spec = root_spec(
        "edit",
        vec![item("plugin:com.example.alpha:mark", label, name, true)],
    );
    match appended(&planned(&spec), "submenu:edit") {
        [Entry::Separator, Entry::Item { label, .. }] => label.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_empty_push_plans_nothing() {
    assert_eq!(planned(&MenuSpec::default()), MenuPlan::default());
    // A window with no contributions still sends its word for Toolbars.
    let spec = MenuSpec {
        toolbars_title: "Toolbars".to_string(),
        ..MenuSpec::default()
    };
    assert_eq!(planned(&spec), MenuPlan::default());
}

#[test]
fn the_push_reads_the_page_field_names() {
    let json = r#"{
        "roots": {"edit": [
            {"kind":"item","id":"plugin:com.example.alpha:mark","label":"Mark","pluginName":"Alpha","enabled":true},
            {"kind":"separator"},
            {"kind":"submenu","label":"More","items":[]}
        ]},
        "pluginMenus": [{"plugin":"com.example.alpha","name":"Alpha","items":[]}],
        "toolbars": [{"plugin":"com.example.alpha","id":"main","pluginName":"Alpha","label":"Bar","shown":false}],
        "toolbarsTitle": "Toolbars"
    }"#;
    let spec: MenuSpec = serde_json::from_str(json).expect("the page's shape");
    assert_eq!(
        spec,
        MenuSpec {
            roots: [(
                "edit".to_string(),
                vec![mark(), SpecNode::Separator, sub("More", vec![])]
            )]
            .into_iter()
            .collect(),
            plugin_menus: vec![own_menu(A, "Alpha", vec![])],
            toolbars: vec![toolbar(A, "main", "Alpha", "Bar", false)],
            toolbars_title: "Toolbars".to_string(),
            more: false,
        }
    );
    assert!(serde_json::from_str::<MenuSpec>(
        r#"{"roots":{},"pluginMenus":[],"toolbars":[],"toolbarsTitle":"T","icon":"x"}"#
    )
    .is_err());
}

#[test]
fn every_root_appends_to_its_own_menu_behind_one_separator() {
    let roots = [
        ("file", "submenu:file"),
        ("edit", "submenu:edit"),
        ("object", "submenu:object"),
        ("view", "submenu:view"),
        ("draw", "submenu:draw"),
        ("tools", "submenu:tools"),
        ("camera", "submenu:camera"),
        ("window", "submenu:window"),
        ("help", "submenu:help"),
    ];
    for (root, submenu) in roots {
        let plan = planned(&root_spec(root, vec![mark()]));
        assert_eq!(
            plan,
            MenuPlan {
                roots: vec![RootPlan {
                    submenu,
                    entries: vec![Entry::Separator, mark_entry()],
                }],
                menus: vec![],
            },
            "{root}"
        );
        // The menu it names is one main.rs builds.
        assert!(
            MAIN_RS.contains(&format!("\"{submenu}\"")),
            "main.rs builds no {submenu}"
        );
    }
}

#[test]
fn items_keep_their_order_and_their_enabled_flags() {
    let spec = root_spec(
        "tools",
        vec![
            item("plugin:com.example.alpha:zulu", "Zulu", "Alpha", false),
            item("plugin:com.example.alpha:tool:pick", "pick", "Alpha", false),
            item("plugin:com.example.beta:mike", "Mike", "Beta", true),
        ],
    );
    assert_eq!(
        appended(&planned(&spec), "submenu:tools"),
        [
            Entry::Separator,
            entry("plugin:com.example.alpha:zulu", "Zulu (Alpha)", false),
            entry("plugin:com.example.alpha:tool:pick", "pick (Alpha)", false),
            entry("plugin:com.example.beta:mike", "Mike (Beta)", true),
        ]
    );
}

#[test]
fn separators_never_lead_trail_or_double_and_empty_submenus_go() {
    let s = || SpecNode::Separator;
    let spec = root_spec(
        "edit",
        vec![
            s(),
            s(),
            mark(),
            s(),
            sub("Empty", vec![s(), sub("Deeper", vec![])]),
            s(),
            sub("More", vec![s(), mark(), s(), s(), mark(), s()]),
            s(),
        ],
    );
    assert_eq!(
        appended(&planned(&spec), "submenu:edit"),
        [
            Entry::Separator,
            mark_entry(),
            Entry::Separator,
            Entry::Submenu {
                label: "More".to_string(),
                entries: vec![mark_entry(), Entry::Separator, mark_entry()],
            },
        ]
    );
    let nothing = root_spec("edit", vec![s(), sub("Empty", vec![s()])]);
    assert_eq!(planned(&nothing), MenuPlan::default());
    assert_eq!(planned(&root_spec("edit", vec![])), MenuPlan::default());
}

#[test]
fn each_plugin_menu_is_a_top_level_menu_in_the_order_given() {
    let spec = MenuSpec {
        plugin_menus: vec![
            own_menu(A, "Alpha & Co", vec![SpecNode::Separator, mark()]),
            own_menu("com.example.empty", "Empty", vec![SpecNode::Separator]),
            own_menu(
                B,
                "Beta",
                vec![item("plugin:com.example.beta:go", "Go", "Beta", true)],
            ),
        ],
        ..MenuSpec::default()
    };
    let plan = planned(&spec);
    assert!(plan.roots.is_empty());
    assert_eq!(
        plan.menus,
        vec![
            TopMenu {
                id: "plugin-menu:com.example.alpha".to_string(),
                title: "Alpha && Co".to_string(),
                entries: vec![mark_entry()],
            },
            TopMenu {
                id: "plugin-menu:com.example.beta".to_string(),
                title: "Beta".to_string(),
                entries: vec![entry("plugin:com.example.beta:go", "Go (Beta)", true)],
            },
        ]
    );
}

#[test]
fn toolbars_are_a_view_submenu_of_check_items() {
    let spec = MenuSpec {
        toolbars: vec![
            toolbar(A, "main", "Alpha", "Bar & Grill", true),
            toolbar(B, "side", "Beta", "Side", false),
        ],
        toolbars_title: "Toolbars".to_string(),
        ..MenuSpec::default()
    };
    let check = |id: &str, label: &str, checked: bool| Entry::Check {
        id: id.to_string(),
        label: label.to_string(),
        checked,
    };
    let expected = Entry::Submenu {
        label: "Toolbars".to_string(),
        entries: vec![
            check(
                "plugin-toolbar:com.example.alpha:main",
                "Bar && Grill (Alpha)",
                true,
            ),
            check("plugin-toolbar:com.example.beta:side", "Side (Beta)", false),
        ],
    };
    assert_eq!(
        planned(&spec).roots,
        vec![RootPlan {
            submenu: "submenu:view",
            entries: vec![Entry::Separator, expected.clone()],
        }]
    );

    // With items contributed to View too, there is still one append to it,
    // it holds both, and it still reads cleanly.
    let mut both = spec;
    both.roots.insert("view".to_string(), vec![mark()]);
    let plan = planned(&both);
    let view = appended(&plan, "submenu:view");
    assert_eq!(view.first(), Some(&Entry::Separator));
    assert_ne!(view.last(), Some(&Entry::Separator));
    assert!(view
        .windows(2)
        .all(|w| !(w[0] == Entry::Separator && w[1] == Entry::Separator)));
    assert_eq!(view.iter().filter(|e| **e == expected).count(), 1);
    assert_eq!(view.iter().filter(|e| **e == mark_entry()).count(), 1);
}

#[test]
fn text_is_cleaned_capped_and_named_and_an_ampersand_stays_a_character() {
    assert_eq!(
        label_of("Cut & Dry && Co", "A&B"),
        "Cut && Dry &&&& Co (A&&B)"
    );
    assert_eq!(
        label_of("  Ma\u{202E}rk\n\tit\u{200B} ", "Al\u{7}pha\r\nInc"),
        "Mark it (Alpha Inc)"
    );
    // Each half is capped on its own, so a long label cannot push the
    // plugin's name off the item.
    let long = label_of(&"L".repeat(500), &"N".repeat(500));
    assert_eq!(
        long,
        format!("{}\u{2026} ({}\u{2026})", "L".repeat(63), "N".repeat(63))
    );
    // Capped first, escaped second: a cut never splits a doubled mark.
    let marks = label_of(&"&".repeat(100), "A");
    assert_eq!(marks, format!("{}\u{2026} (A)", "&&".repeat(63)));
    // Nothing left to show: the id's last part, and the plugin id.
    assert_eq!(label_of("\u{200B}", " "), "mark (com.example.alpha)");
}

#[test]
fn submenu_titles_and_the_toolbars_word_are_cleaned() {
    let mut spec = root_spec("edit", vec![sub("Mo\u{202E}re &\nstill", vec![mark()])]);
    spec.toolbars = vec![toolbar(A, "main", "Alpha", "Ba\u{202E}r", true)];
    spec.toolbars_title = "Tool\u{200B}bars".to_string();
    let plan = planned(&spec);
    assert!(matches!(
        &appended(&plan, "submenu:edit")[1],
        Entry::Submenu { label, .. } if label == "More && still"
    ));
    assert!(matches!(
        &appended(&plan, "submenu:view")[1],
        Entry::Submenu { label, entries }
            if label == "Toolbars"
                && matches!(&entries[0], Entry::Check { label, .. } if label == "Bar (Alpha)")
    ));
}

#[test]
fn an_id_outside_the_grammar_refuses_the_whole_push() {
    let long = "a".repeat(65);
    let bad = [
        // A first-party id would dispatch as a first-party command.
        "file-save".to_string(),
        "edit-delete".to_string(),
        "recent:/etc/passwd".to_string(),
        "win-focus:main".to_string(),
        "libmenu:x".to_string(),
        "plugin:".to_string(),
        "plugin:com.example.alpha".to_string(),
        "plugin:com.example.alpha:".to_string(),
        "plugin::mark".to_string(),
        "plugin:Com.Example:mark".to_string(),
        "plugin:com.example.alpha:Mark".to_string(),
        "plugin:com.example.alpha:-mark".to_string(),
        "plugin:com.example.alpha:ma rk".to_string(),
        "plugin:com.example.alpha:mark:more".to_string(),
        "plugin:com.example.alpha:tool:".to_string(),
        "plugin:com.example.alpha:tool:pick:more".to_string(),
        "plugin-toolbar:com.example.alpha:main".to_string(),
        format!("plugin:com.example.alpha:{long}"),
    ];
    for id in &bad {
        let node = || item(id, "Mark", "Alpha", true);
        let nested = root_spec("edit", vec![mark(), sub("More", vec![node()])]);
        assert_eq!(plan(&nested), Err(PlanError::BadId(id.clone())), "{id}");
        let own = MenuSpec {
            plugin_menus: vec![own_menu(A, "Alpha", vec![node()])],
            ..MenuSpec::default()
        };
        assert_eq!(plan(&own), Err(PlanError::BadId(id.clone())), "{id}");
    }
    let longest = format!("plugin:com.example.alpha:{}", "a".repeat(64));
    assert!(plan(&root_spec("edit", vec![item(&longest, "M", "A", true)])).is_ok());

    for plugin in ["", "Alpha", "com.example.alpha:x", "../x"] {
        let menu = MenuSpec {
            plugin_menus: vec![own_menu(plugin, "Alpha", vec![mark()])],
            ..MenuSpec::default()
        };
        assert!(matches!(plan(&menu), Err(PlanError::BadId(_))), "{plugin}");
        let bar = MenuSpec {
            toolbars: vec![toolbar(plugin, "main", "Alpha", "Bar", true)],
            ..MenuSpec::default()
        };
        assert!(matches!(plan(&bar), Err(PlanError::BadId(_))), "{plugin}");
    }
    for id in ["", "Main", "main:x", "tool:pick", long.as_str()] {
        let bar = MenuSpec {
            toolbars: vec![toolbar(A, id, "Alpha", "Bar", true)],
            ..MenuSpec::default()
        };
        assert!(matches!(plan(&bar), Err(PlanError::BadId(_))), "{id}");
    }
}

#[test]
fn only_the_nine_first_party_menus_take_items() {
    for root in [
        "shop.document",
        "shop.settings",
        "app",
        "plugin",
        "context",
        "dock",
        "submenu:edit",
        "",
    ] {
        assert_eq!(
            plan(&root_spec(root, vec![mark()])),
            Err(PlanError::UnknownRoot(root.to_string())),
            "{root}"
        );
    }
}

#[test]
fn a_push_over_the_total_cap_is_refused() {
    assert_eq!(MAX_PUSH_BYTES, 256 * 1024);
    // The app's number is the same one.
    let path = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("../../../app/src/plugins/nativeMenuPush.ts");
    let app = std::fs::read_to_string(path).expect("the app's push module");
    assert!(
        app.contains("export const MAX_NATIVE_MENU_BYTES = 256 * 1024"),
        "the app and the shell cap a push at different sizes"
    );
    // A push of exactly `bytes` bytes of compact JSON.
    let sized = |bytes: usize| {
        let empty = root_spec("edit", vec![sub("", vec![])]);
        let base = serde_json::to_vec(&empty).expect("serializes").len();
        let spec = root_spec("edit", vec![sub(&"x".repeat(bytes - base), vec![])]);
        assert_eq!(serde_json::to_vec(&spec).expect("serializes").len(), bytes);
        spec
    };
    assert!(plan(&sized(MAX_PUSH_BYTES)).is_ok());
    assert_eq!(
        plan(&sized(MAX_PUSH_BYTES + 1)),
        Err(PlanError::TooLarge {
            bytes: MAX_PUSH_BYTES + 1
        })
    );
}

/// The Window menu ends in a list of open windows that is rebuilt by
/// removing its last N entries. Plugin entries must sit before that tail,
/// or the rebuild removes them and leaves stale window entries behind.
#[test]
fn plugin_window_items_sit_before_the_open_window_list() {
    assert_eq!(insert_position(4, 0), 4);
    assert_eq!(insert_position(7, 3), 4);
    assert_eq!(insert_position(0, 0), 0);
    assert_eq!(insert_position(2, 5), 0);

    let own = ["min", "zoom", "-", "library", "plugins"];
    let mut menu: Vec<&str> = own.to_vec();
    menu.extend(["-", "win:one", "win:two"]);
    let tail = 3;
    for plugin in ["plugin:-", "plugin:a", "plugin:b"] {
        menu.insert(insert_position(menu.len(), tail), plugin);
    }
    assert_eq!(
        menu,
        [
            "min", "zoom", "-", "library", "plugins", "plugin:-", "plugin:a", "plugin:b", "-",
            "win:one", "win:two"
        ]
    );
    // The window list's own rebuild, with one window fewer.
    menu.truncate(menu.len() - tail);
    menu.extend(["-", "win:one"]);
    assert_eq!(
        menu,
        [
            "min", "zoom", "-", "library", "plugins", "plugin:-", "plugin:a", "plugin:b", "-",
            "win:one"
        ]
    );
}

#[test]
fn only_a_document_window_pushes_menus() {
    for label in ["main", "doc-2"] {
        assert!(caller_allowed(label), "{label}");
    }
    for label in ["settings", "library", "update", "about"] {
        assert!(!caller_allowed(label), "{label}");
    }
}

/// The text of the function that begins at `head`, up to the next line
/// that closes a top-level item.
fn function<'a>(source: &'a str, head: &str) -> &'a str {
    let at = source
        .find(head)
        .unwrap_or_else(|| panic!("no `{head}` in the source"));
    let rest = &source[at..];
    &rest[..rest.find("\n}\n").expect("the function closes")]
}

/// One menu bar, many windows: the plugin push follows the same
/// focused-window rule as `sync_menu_state`.
#[test]
fn both_menu_pushes_share_the_focus_rule() {
    let sync = function(MAIN_RS, "\nfn sync_menu_state(");
    assert!(sync.contains("menu_push_accepted("));
    let command = function(THIS_MODULE, "\npub fn plugin_set_menus(");
    assert!(command.contains("menu_push_accepted("));
    assert!(command.contains("caller_allowed("));
}

/// A synchronous command runs on the main thread, where menus are changed,
/// and takes the page's pushes in the order they were sent.
#[test]
fn the_push_command_is_synchronous() {
    assert!(THIS_MODULE.contains("#[tauri::command]\npub fn plugin_set_menus("));
    assert!(MAIN_RS.contains("plugins::plugin_menus::plugin_set_menus,"));
}

/// With no document window open the menu holds no plugin items.
#[test]
fn closing_the_last_document_window_clears_the_plugin_menus() {
    let destroyed = {
        let at = MAIN_RS
            .find("tauri::WindowEvent::Destroyed => {\n                    fly_cursor")
            .expect("the document window's Destroyed arm");
        let rest = &MAIN_RS[at..];
        &rest[..rest
            .find(".on_menu_event(")
            .expect("the menu handler follows")]
    };
    let gone = function(PLUGINS_RS, "\npub fn window_gone(");
    assert!(
        destroyed.contains("plugin_menus::") || gone.contains("plugin_menus::"),
        "nothing clears the plugin menus when a window goes"
    );
}

#[test]
fn the_native_plugins_item_is_built_greyed() {
    // Until the document window's first menu push, the command would be
    // dropped, so the item must not be clickable.
    // The menu cannot be built without an app, so this reads the source: the
    // item is disabled where it is built, and stays where
    // `sync_menu_state` can enable it.
    let from = MAIN_RS
        .find("let win_plugins = ")
        .expect("main.rs builds win_plugins");
    let built = &MAIN_RS[from..];
    let built = &built[..built
        .find("let window_menu")
        .expect("the Window menu is built after its items")];
    assert!(built.contains("\"win-plugins\""));
    assert!(built.contains("enabled(false)"), "{built}");
    assert!(built.contains("gated"), "{built}");
}

/// The page asks for the "More plugin commands…" item when it had to leave
/// plugins out; the planner must take the field rather than refuse the push.
#[test]
fn a_push_may_ask_for_the_more_commands_item() {
    let spec: Result<MenuSpec, _> = serde_json::from_str(
        r#"{"roots":{},"pluginMenus":[],"toolbars":[],"toolbarsTitle":"Toolbars","more":true}"#,
    );
    let plan = plan(&spec.expect("a spec with `more`")).expect("planned");
    assert!(
        format!("{plan:?}").contains("win-more-plugin-commands"),
        "{plan:?}"
    );
}

/// A push that left plugins out, with `window` pushed to the Window menu.
fn with_more(window: Vec<SpecNode>, more: bool) -> MenuPlan {
    let spec = serde_json::json!({
        "roots": if window.is_empty() {
            serde_json::json!({})
        } else {
            serde_json::json!({ "window": window })
        },
        "pluginMenus": [],
        "toolbars": [],
        "toolbarsTitle": "Toolbars",
        "more": more,
    });
    planned(&serde_json::from_value(spec).expect("a spec with `more`"))
}

fn is_more(e: &Entry) -> bool {
    matches!(e, Entry::Item { id, enabled: true, .. } if id == "win-more-plugin-commands")
}

/// The Window menu's own last item is Plugins, and what a push appends
/// follows it. So "directly after Plugins" is the first appended entry,
/// ahead of the separator that sets the plugins' own items apart.
#[test]
fn the_more_commands_item_sits_directly_after_window_plugins() {
    let from = MAIN_RS.find("let window_menu =").expect("the Window menu");
    let built = &MAIN_RS[from..];
    let built = &built[..built.find(".build()?").expect("it is built")];
    assert!(
        built.trim_end().ends_with(".item(&win_plugins)"),
        "Plugins is no longer the last item: {built}"
    );

    let alone = with_more(vec![], true);
    let window = appended(&alone, "submenu:window");
    assert_eq!(window.len(), 1, "{window:?}");
    assert!(is_more(&window[0]), "{window:?}");

    let beside = with_more(vec![mark()], true);
    let window = appended(&beside, "submenu:window");
    assert_eq!(window.len(), 3, "{window:?}");
    assert!(is_more(&window[0]), "{window:?}");
    assert_eq!(window[1..], [Entry::Separator, mark_entry()]);
}

#[test]
fn the_more_commands_item_is_there_only_when_plugins_were_left_out() {
    assert_eq!(with_more(vec![], false), MenuPlan::default());
    assert_eq!(
        appended(&with_more(vec![mark()], false), "submenu:window"),
        [Entry::Separator, mark_entry()]
    );
}

/// It is enabled whenever Plugins is: greying Plugins greys it too, by
/// whichever of the two places changes a menu item's state.
#[test]
fn the_more_commands_item_is_enabled_with_window_plugins() {
    let sync = function(MAIN_RS, "\nfn sync_menu_state(");
    assert!(
        sync.contains("win-more-plugin-commands") || THIS_MODULE.contains("\"win-plugins\""),
        "nothing ties the item's enabled state to win-plugins"
    );
}

/// The label comes from the app's label table, in the menu's language.
#[test]
fn the_more_commands_item_is_labeled_through_the_menu_labels() {
    let labels = crate::menu_labels::MenuLabels::for_locale("en");
    assert_eq!(
        labels.get("win-more-plugin-commands"),
        "More plugin commands\u{2026}"
    );
    assert!(
        THIS_MODULE.contains("current_menu_labels("),
        "the applier does not take the item's label from the menu labels"
    );
}
