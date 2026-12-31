//! Every native dialog is worded from the shell's own templates
//! (`locales/dialog.<locale>.json`), in the locale [`Ui::locale`] gives.
//!
//! English renders byte for byte what `plugin_host`'s builders say (the
//! tests beside these pin it). The second locale is the pseudo-locale: it
//! accents every letter of every template, so any ASCII letter left after
//! the values are taken out is a word Hew wrote without a template.

use super::super::plugin_files::{panel_title, PanelKind};
use super::*;
use std::cell::RefCell;
use std::collections::HashMap;

const EN: &str = "en";
const PSEUDO: &str = "pseudo-LOCALE";
const ID: &str = "com.example.dialog";
const NAME: &str = "Test Plugin";
const NOW: u64 = 1_000_000;

/// A [`Ui`] in one locale that says yes and records what it was asked.
struct Stub {
    locale: &'static str,
    /// Whether this build warns that a plugin's window can send.
    warns: bool,
    asked: RefCell<Vec<Asked>>,
}

#[derive(Clone)]
struct Asked {
    title: String,
    body: String,
    accept: String,
}

impl Stub {
    fn new(locale: &'static str) -> Stub {
        Stub {
            locale,
            warns: window_send_warned(std::env::consts::OS, None),
            asked: RefCell::new(Vec::new()),
        }
    }
    fn last(&self) -> Asked {
        self.asked.borrow().last().expect("a question").clone()
    }
}

impl Ui for Stub {
    fn locale(&self) -> String {
        self.locale.to_string()
    }
    fn warns_window_send(&self) -> bool {
        self.warns
    }
    fn confirm(&self, title: &str, body: &str, accept: &str) -> bool {
        self.asked.borrow_mut().push(Asked {
            title: title.to_string(),
            body: body.to_string(),
            accept: accept.to_string(),
        });
        true
    }
    fn changed(&self) {}
    fn storage_changed(&self, _: StorageChanged) {}
    fn dev_changed(&self, _: DevChanged) {}
    fn dev_request(&self, _: Option<DevRequested>) {}
    fn doc_storage_changed(&self, _: super::super::plugin_data::DocStorageChanged) {}
    fn state_changed(&self, _: &str) {}
    fn console_changed(&self, _: &str) {}
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The temp folder in its canonical form: on macOS `/var` is a link to
/// `/private/var`, and a staged folder is named by its canonical path.
/// Windows' canonical form carries a `\\?\` prefix that a dialog drops,
/// so it is dropped here too.
fn temp_root() -> PathBuf {
    let real = std::env::temp_dir()
        .canonicalize()
        .unwrap_or_else(|_| std::env::temp_dir());
    PathBuf::from(plugin_host::display_path(&real.to_string_lossy()).into_owned())
}

fn setup() -> (Temp, PluginState) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = temp_root().join(format!(
        "hew-dialogs-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp folder");
    let state = PluginState::new(Some(PluginDir::at(path.join("store"))));
    state.dev_mode.store(true, Ordering::Release);
    (Temp(path), state)
}

/// Writes (or rewrites) the plugin folder `root/name` with `manifest`.
fn folder(root: &Path, name: &str, manifest: &serde_json::Value) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hew-plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.join("main.js"), "// nothing\n").unwrap();
    dir
}

fn manifest(id: &str, name: &str, version: &str, permissions: &[&str]) -> serde_json::Value {
    serde_json::json!({
        "manifest": 1, "id": id, "name": name, "version": version,
        "api": 1, "main": "main.js", "permissions": permissions,
    })
}

/// Stages `source` and accepts it, recording the question in `ui`.
fn install(state: &PluginState, source: &Path, ui: &Stub) -> PendingView {
    let picked = record_pick(state, source, PickKind::Folder).unwrap();
    let view = stage_dir("main", state, &picked, NOW).expect("stage");
    commit("main", state, &view.token, true, ui, NOW)
        .expect("commit")
        .expect("installed");
    view
}

/// `text` with every value taken out, longest first.
fn without(text: &str, values: &[String]) -> String {
    let mut sorted: Vec<&String> = values.iter().filter(|v| !v.is_empty()).collect();
    sorted.sort_by_key(|v| std::cmp::Reverse(v.len()));
    sorted
        .into_iter()
        .fold(text.to_string(), |out, v| out.replace(v.as_str(), ""))
}

fn template(locale: &str) -> HashMap<String, String> {
    let json = match locale {
        EN => include_str!("../../locales/dialog.en.json"),
        _ => include_str!("../../locales/dialog.pseudo-LOCALE.json"),
    };
    serde_json::from_str(json).expect("a flat table of strings")
}

#[track_caller]
fn assert_pseudo(asked: &Asked, values: &[String]) {
    let table = template(PSEUDO);
    for (what, label) in [("title", &asked.title), ("accept", &asked.accept)] {
        assert!(
            table.values().any(|v| v == label),
            "the {what} is not a line of dialog.pseudo-LOCALE.json: {label}"
        );
    }
    // Windows' canonical form of a folder is not for a person to read.
    assert!(!asked.body.contains(r"\\?\"), "{}", asked.body);
    for line in without(&asked.body, values).lines() {
        assert!(
            !line.chars().any(|c| c.is_ascii_alphabetic()),
            "a word with no template: {line:?} in\n{}",
            asked.body
        );
    }
    assert!(asked.body.contains('⟦'), "{}", asked.body);
    for value in [NAME, ID] {
        if values.iter().any(|v| v == value) {
            assert!(asked.body.contains(value), "{value} in\n{}", asked.body);
        }
    }
}

fn values(root: &Path, more: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = [NAME, ID, "1.0.0", "2.0.0"]
        .iter()
        .chain(more)
        .map(|s| s.to_string())
        .collect();
    out.push(root.to_string_lossy().into_owned());
    out
}

/// The value lines of a body that name a folder under `root` (a long path
/// is cut in the middle, so it cannot be matched as a whole).
fn with_paths(mut values: Vec<String>, body: &str) -> Vec<String> {
    let tmp = temp_root().to_string_lossy().into_owned();
    let head: String = tmp.chars().take(4).collect();
    values.extend(
        body.lines()
            .filter(|l| l.starts_with(&head))
            .map(str::to_string),
    );
    values
}

#[test]
fn install_update_and_reinstall_render_from_templates() {
    for locale in [EN, PSEUDO] {
        let (temp, state) = setup();
        let ui = Stub::new(locale);
        let first = folder(
            &temp.0,
            "one",
            &manifest(ID, NAME, "1.0.0", &["model.read"]),
        );
        let view = install(&state, &first, &ui);
        let fresh = ui.last();

        let mut next = manifest(ID, NAME, "2.0.0", &["view", "files"]);
        next["activation"] = serde_json::json!(["on_startup"]);
        next["activationReason"] = "XYZZY".into();
        let second = folder(&temp.0, "two", &next);
        let update_view = install(&state, &second, &ui);
        let update = ui.last();
        install(&state, &second, &ui);
        let again = ui.last();

        if locale == EN {
            assert_eq!(fresh.body, plugin_host::consent_summary(&view.consent));
            assert_eq!(
                update.body,
                plugin_host::consent_summary(&update_view.consent)
            );
            assert_eq!(update.title, "Update this plugin?");
            assert_eq!(again.title, "Install this plugin again?");
        } else {
            for asked in [&fresh, &update, &again] {
                assert_pseudo(asked, &with_paths(values(&temp.0, &["XYZZY"]), &asked.body));
            }
            assert_ne!(fresh.title, update.title);
            assert_ne!(fresh.title, again.title);
        }
    }
}

#[test]
fn an_install_from_a_file_renders_from_templates() {
    for locale in [EN, PSEUDO] {
        let (temp, state) = setup();
        let ui = Stub::new(locale);
        let pkg = super::tests::package(
            &temp.0,
            "a.hewplugin",
            &manifest(ID, NAME, "1.0.0", &["model.read"]).to_string(),
        );
        let picked = record_pick(&state, &pkg, PickKind::Package).unwrap();
        let view = stage_file("main", &state, &picked, NOW).unwrap();
        commit("main", &state, &view.token, true, &ui, NOW).unwrap();
        if locale == EN {
            assert_eq!(ui.last().body, plugin_host::consent_summary(&view.consent));
        } else {
            assert_pseudo(&ui.last(), &values(&temp.0, &["a.hewplugin"]));
        }
    }
}

#[test]
fn a_review_renders_from_templates() {
    for locale in [EN, PSEUDO] {
        let (temp, state) = setup();
        let ui = Stub::new(locale);
        let src = folder(
            &temp.0,
            "dev",
            &manifest(ID, NAME, "1.0.0", &["model.read"]),
        );
        install(&state, &src, &ui);
        folder(
            &temp.0,
            "dev",
            &manifest(ID, NAME, "1.0.0", &["model.read", "view"]),
        );
        folder_changed(&state, ID, &ui);
        let view = review("main", &state, ID, NOW).expect("review");
        commit("main", &state, &view.token, true, &ui, NOW).unwrap();
        let asked = ui.last();
        if locale == EN {
            assert_eq!(asked.title, "Allow this plugin's changes?");
            assert_eq!(asked.body, plugin_host::consent_summary(&view.consent));
        } else {
            assert_pseudo(&asked, &with_paths(values(&temp.0, &[]), &asked.body));
        }
    }
}

#[test]
fn a_wider_grant_a_rollback_and_turning_on_render_from_templates() {
    for locale in [EN, PSEUDO] {
        let (temp, state) = setup();
        let ui = Stub::new(locale);
        let perms = ["model.read", "view"];
        let one = folder(&temp.0, "one", &manifest(ID, NAME, "1.0.0", &perms));
        let two = folder(&temp.0, "two", &manifest(ID, NAME, "2.0.0", &perms));
        install(&state, &one, &ui);
        install(&state, &two, &ui);
        let narrow = ["model.read".to_string()];
        let wide = perms.map(str::to_string);

        set_grant("main", &state, ID, &narrow, &[], &ui).unwrap();
        set_grant("main", &state, ID, &wide, &[], &ui).unwrap();
        let grant = ui.last();
        set_grant("main", &state, ID, &narrow, &[], &ui).unwrap();

        rollback("main", &state, ID, &ui).unwrap();
        let back = ui.last();

        set_enabled("main", &state, ID, false, &ui).unwrap();
        set_enabled("main", &state, ID, true, &ui).unwrap();
        let on = ui.last();

        if locale == EN {
            assert_eq!(grant.title, "Allow more for this plugin?");
            assert_eq!(
                grant.body,
                plugin_host::grant_change_summary(
                    ID,
                    &format!("{NAME} 2.0.0"),
                    &[PermissionName::parse("view").unwrap()],
                    &[],
                )
            );
            assert_eq!(back.title, "Roll back this plugin?");
            assert!(
                back.body.contains("Goes back from v2.0.0 to v1.0.0."),
                "{}",
                back.body
            );
            let dir = state.dir().unwrap();
            let (record, stored) = store::installed(dir, ID).unwrap();
            assert_eq!(on.body, plugin_host::enable_summary(&record, &stored));
        } else {
            for asked in [&grant, &back, &on] {
                assert_pseudo(asked, &values(&temp.0, &[]));
            }
        }
    }
}

#[test]
fn an_uninstall_and_the_plugins_it_turns_off_render_from_templates() {
    for locale in [EN, PSEUDO] {
        let (temp, state) = setup();
        let ui = Stub::new(locale);
        let base = folder(&temp.0, "base", &manifest(ID, NAME, "1.0.0", &[]));
        install(&state, &base, &ui);
        // More dependents than a list shows, so "and N more" is said.
        let dependents = plugin_host::MAX_SUMMARY_LINES + 2;
        let mut names = Vec::new();
        for i in 0..dependents {
            let id = format!("com.example.dep{i}");
            let name = format!("Dependent Q{i:02}");
            let mut m = manifest(&id, &name, "1.0.0", &[]);
            m["requires"] = serde_json::json!([{ "id": ID, "range": "^1" }]);
            let src = folder(&temp.0, &id, &m);
            install(&state, &src, &ui);
            names.push(name);
        }
        uninstall("main", &state, ID, &ui).unwrap();
        let asked = ui.last();
        let more = asked.body.lines().last().expect("a line");
        assert!(more.contains('2'), "{more}");
        assert!(!more.contains(['{', '#']), "{more}");
        if locale == EN {
            assert_eq!(asked.title, "Uninstall this plugin?");
            assert_eq!(more, "…and 2 more");
            assert!(
                asked.body.contains(plugin_host::FOLDER_KEPT_LINE),
                "{}",
                asked.body
            );
        } else {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            assert_pseudo(&asked, &values(&temp.0, &names));
        }
    }
}

#[test]
fn an_uninstall_of_an_unreadable_record_renders_from_templates() {
    for locale in [EN, PSEUDO] {
        let (temp, state) = setup();
        let ui = Stub::new(locale);
        let src = folder(&temp.0, "one", &manifest(ID, NAME, "1.0.0", &[]));
        install(&state, &src, &ui);
        std::fs::write(
            temp.0.join("store").join(ID).join("installed.json"),
            format!(r#"{{"schema": 99, "id": "{ID}"}}"#),
        )
        .unwrap();
        uninstall("main", &state, ID, &ui).unwrap();
        if locale == PSEUDO {
            assert_pseudo(&ui.last(), &[ID.to_string()]);
        } else {
            assert!(ui.last().body.contains("cannot read this plugin's record"));
        }
    }
}

#[test]
fn the_developer_mode_question_renders_from_templates() {
    let ask_in = |locale| {
        let (_temp, state) = setup();
        state.dev_mode.store(false, Ordering::Release);
        let ui = Stub::new(locale);
        set_dev_mode("main", &state, true, &ui).unwrap();
        ui.last()
    };
    assert_eq!(ask_in(EN).title, "Turn on developer mode?");
    assert_pseudo(&ask_in(PSEUDO), &[]);
    // A locale with no dialog file reads English.
    assert_eq!(ask_in("xx").title, "Turn on developer mode?");
}

#[test]
fn a_panel_title_is_the_shells_words_and_the_stores_name() {
    let (temp, state) = setup();
    let hostile = "Test\u{202e} Plugin";
    let src = folder(&temp.0, "one", &manifest(ID, hostile, "1.0.0", &[]));
    install(&state, &src, &Stub::new(EN));
    let title = |locale, kind, id| panel_title(&state, locale, kind, id);
    for (kind, english) in [
        (PanelKind::Save, "save a file"),
        (PanelKind::Open, "open a file"),
        (PanelKind::OpenMany, "open files"),
    ] {
        assert_eq!(title(EN, kind, ID), format!("{NAME}: {english}"));
        let pseudo = title(PSEUDO, kind, ID);
        assert!(pseudo.contains(NAME) && pseudo.contains('⟦'), "{pseudo}");
        assert!(
            !pseudo
                .replace(NAME, "")
                .chars()
                .any(|c| c.is_ascii_alphabetic()),
            "{pseudo}"
        );
    }
    // No record to read a name from: the id stands for it.
    assert_eq!(
        title(EN, PanelKind::Save, "com.example.none"),
        "com.example.none: save a file"
    );
}

#[test]
fn the_page_names_a_panel_kind_and_never_a_title() {
    let kind = |s: &str| serde_json::from_value::<PanelKind>(s.into()).ok();
    assert!(matches!(kind("save"), Some(PanelKind::Save)));
    assert!(matches!(kind("open"), Some(PanelKind::Open)));
    assert!(matches!(kind("open_many"), Some(PanelKind::OpenMany)));
    assert!(kind("Save your password").is_none());

    let source = include_str!("plugin_files.rs");
    for command in ["plugin_pick_save", "plugin_pick_open"] {
        let from = source
            .split_once(&format!("pub async fn {command}("))
            .expect("the command")
            .1;
        let params = from.split_once(") ->").expect("its parameters").0;
        assert!(!params.contains("title"), "{command}: {params}");
        assert!(params.contains("kind: PanelKind"), "{command}: {params}");
    }
}

#[test]
fn the_shells_own_pickers_are_worded_from_templates() {
    let source = include_str!("plugins.rs");
    for command in ["plugin_pick_package", "plugin_pick_dir"] {
        let body = source
            .split_once(&format!("pub async fn {command}("))
            .expect("the command")
            .1
            .split_once("#[tauri::command]")
            .expect("the next command")
            .0;
        for literal in ["set_title(\"", "add_filter(\""] {
            assert!(!body.contains(literal), "{command} still has {literal}");
        }
    }
    let english = template(EN);
    let pseudo = template(PSEUDO);
    for text in [
        "Install a Plugin",
        "Install from a Developer Folder",
        "Hew plugin",
        "Cancel",
    ] {
        let key = english
            .iter()
            .find(|(_, v)| *v == text)
            .map(|(k, _)| k)
            .unwrap_or_else(|| panic!("no template says {text:?}"));
        assert_ne!(pseudo[key], text, "{key}");
    }
}

#[test]
fn the_app_reads_the_menus_persisted_locale_and_words_cancel_itself() {
    let source = include_str!("plugins.rs");
    let ui = source
        .split_once("impl Ui for WindowUi {")
        .expect("the app's Ui")
        .1
        .split_once("\n}\n")
        .expect("its end")
        .0;
    assert!(
        ui.contains("fn locale(") && ui.contains("read_persisted_locale"),
        "{ui}"
    );

    let confirm = include_str!("confirm.rs");
    let shipped = confirm.split("#[cfg(all(test").next().unwrap();
    assert!(!shipped.contains("\"Cancel\""), "a literal Cancel button");
    // The system's common Cancel button speaks the system's language, not
    // Hew's.
    assert!(!shipped.contains("TDCBF_CANCEL_BUTTON"));
}

// ------------------------------------------- the plugin-window warning

const WARNING: &str = "This plugin opens a window. A plugin's window may be able to send what the plugin reads to the internet without asking you.";

/// Writes a plugin folder whose manifest declares a window.
fn windowed_folder(root: &Path, name: &str, mut m: serde_json::Value) -> PathBuf {
    m["contributes"] = serde_json::json!({ "windows": [
        { "id": "main", "title": "Main", "html": "window.html" } ] });
    let dir = folder(root, name, &m);
    std::fs::write(dir.join("window.html"), "<p>window</p>\n").unwrap();
    dir
}

/// The warning is there once, on its own line after a blank one and after
/// the permission lines, and before anything the plugin says.
#[track_caller]
fn assert_warned(asked: &Asked, line: &str) {
    let body = &asked.body;
    assert_eq!(body.matches(line).count(), 1, "{}:\n{body}", asked.title);
    assert!(body.contains(&format!("\n\n{line}")), "{body}");
    let at = body.find(line).unwrap();
    let after = &body[at + line.len()..];
    assert!(after.is_empty() || after.starts_with('\n'), "{body}");
    assert!(
        !after.contains('•'),
        "{}: a permission line follows the warning:\n{body}",
        asked.title
    );
    if let Some(says) = body.find("XYZZY") {
        assert!(at < says, "{body}");
    }
}

/// Every native confirmation that follows a sheet, for a plugin with a
/// window: install, update, reinstall, a wider grant, roll back, turn on.
fn windowed_questions(locale: &'static str, warns: bool) -> Vec<Asked> {
    let (temp, state) = setup();
    let mut ui = Stub::new(locale);
    ui.warns = warns;
    let perms = ["model.read", "view"];
    let one = windowed_folder(&temp.0, "one", manifest(ID, NAME, "1.0.0", &perms));
    let mut next = manifest(ID, NAME, "2.0.0", &perms);
    next["activationReason"] = "XYZZY".into();
    let two = windowed_folder(&temp.0, "two", next);
    let mut out = Vec::new();
    install(&state, &one, &ui);
    out.push(ui.last());
    install(&state, &two, &ui);
    out.push(ui.last());
    install(&state, &two, &ui);
    out.push(ui.last());

    let narrow = ["model.read".to_string()];
    set_grant("main", &state, ID, &narrow, &[], &ui).unwrap();
    set_grant("main", &state, ID, &perms.map(str::to_string), &[], &ui).unwrap();
    out.push(ui.last());

    rollback("main", &state, ID, &ui).unwrap();
    out.push(ui.last());

    set_enabled("main", &state, ID, false, &ui).unwrap();
    set_enabled("main", &state, ID, true, &ui).unwrap();
    out.push(ui.last());
    out
}

#[test]
fn every_confirmation_of_a_windowed_plugin_carries_the_warning() {
    let asked = windowed_questions(EN, true);
    assert_eq!(asked.len(), 6);
    for a in &asked {
        assert_warned(a, WARNING);
    }
}

#[test]
fn the_warning_is_worded_from_each_locales_template() {
    let pseudo = template(PSEUDO)["warning.window_can_send"].clone();
    assert_ne!(pseudo, WARNING);
    for a in &windowed_questions(PSEUDO, true) {
        assert_warned(a, &pseudo);
        assert!(!a.body.contains("window_can_send"), "{}", a.body);
    }
    assert_eq!(template(EN)["warning.window_can_send"], WARNING);
}

#[test]
fn a_build_where_the_route_is_closed_says_nothing() {
    for a in &windowed_questions(EN, false) {
        assert!(!a.body.contains(WARNING), "{}", a.body);
        assert!(!a.body.contains("window_can_send"), "{}", a.body);
    }
}

#[test]
fn a_plugin_without_a_window_gets_no_warning() {
    let (temp, state) = setup();
    let mut ui = Stub::new(EN);
    ui.warns = true;
    let one = folder(
        &temp.0,
        "one",
        &manifest(ID, NAME, "1.0.0", &["model.read"]),
    );
    install(&state, &one, &ui);
    let body = ui.last().body;
    assert!(!body.contains(WARNING), "{body}");
    assert!(!body.contains("window_can_send"), "{body}");
}

/// A developer folder's "Allow this plugin's changes?" warns only when the
/// change brings the plugin's first window.
#[test]
fn a_review_warns_only_for_a_first_window() {
    for had_window in [false, true] {
        let (temp, state) = setup();
        let mut ui = Stub::new(EN);
        ui.warns = true;
        let before = manifest(ID, NAME, "1.0.0", &["model.read"]);
        let src = if had_window {
            windowed_folder(&temp.0, "dev", before)
        } else {
            folder(&temp.0, "dev", &before)
        };
        install(&state, &src, &ui);
        windowed_folder(
            &temp.0,
            "dev",
            manifest(ID, NAME, "1.0.0", &["model.read", "view"]),
        );
        folder_changed(&state, ID, &ui);
        let view = review("main", &state, ID, NOW).expect("review");
        commit("main", &state, &view.token, true, &ui, NOW).unwrap();
        let asked = ui.last();
        assert_eq!(asked.title, "Allow this plugin's changes?");
        if had_window {
            assert!(!asked.body.contains(WARNING), "{}", asked.body);
        } else {
            assert_warned(&asked, WARNING);
        }
    }
}

/// The shell decides from its own target platform and, on Linux, from what
/// became of link preconnect in the asking webview: only a known "off" is
/// closed. Anything it does not know warns.
#[test]
fn the_shells_rule_is_by_target_platform_and_on_linux_by_preconnect() {
    assert!(!window_send_warned("linux", Some(true)));
    assert!(window_send_warned("linux", Some(false)));
    assert!(window_send_warned("linux", None));
    for os in ["macos", "windows", "freebsd", ""] {
        for off in [Some(true), Some(false), None] {
            assert!(window_send_warned(os, off), "{os} {off:?}");
        }
    }
}

#[test]
fn the_app_takes_the_rule_from_its_own_webview_and_nothing_from_the_page() {
    let source = include_str!("plugins.rs");
    let ui = source
        .split_once("impl Ui for WindowUi {")
        .expect("the app's Ui")
        .1
        .split_once("\n}\n")
        .expect("its end")
        .0;
    let rule = ui
        .split_once("fn warns_window_send(&self) -> bool {")
        .expect("the app's Ui answers for its webview")
        .1
        .split_once("\n    }\n")
        .expect("its end")
        .0;
    let rule: String = rule.split_whitespace().collect();
    assert!(
        rule.contains("window_send_warned(std::env::consts::OS,"),
        "{rule}"
    );
    assert!(
        rule.contains("PRECONNECT.get(self.window.label())"),
        "{rule}"
    );
}

/// One `platform` module per system, and each build compiles only its own,
/// so a signature left behind in another is not seen until that system
/// builds. Every `confirm` takes what [`super::super::confirm::confirm_native`]
/// hands on.
#[test]
fn every_systems_confirmation_takes_the_refusing_label() {
    let source = include_str!("confirm.rs");
    let mut seen = 0;
    let mut short = Vec::new();
    for module in source.split("\nmod platform {").skip(1) {
        for name in ["confirm", "confirm_cancellable"] {
            let start = module
                .find(&format!("pub fn {name}("))
                .unwrap_or_else(|| panic!("a platform module without {name}"));
            let signature = &module[start..];
            let signature = &signature[..signature.find(") -> bool").expect("answers a bool")];
            seen += 1;
            if !signature.contains("refuse: &str") {
                let system = if module.contains("NSAlert") {
                    "macOS"
                } else if module.contains("windows_sys") {
                    "Windows"
                } else {
                    "GTK"
                };
                short.push(format!("{system} {name}"));
            }
        }
    }
    assert_eq!(seen, 6, "three platform modules, two functions each");
    assert!(short.is_empty(), "no `refuse` parameter: {short:?}");
}

#[test]
fn an_update_from_the_kept_copy_renders_from_templates() {
    for locale in [EN, PSEUDO] {
        let (temp, state) = setup();
        let ui = Stub::new(locale);
        let one = folder(&temp.0, "one", &manifest(ID, NAME, "1.0.0", &[]));
        let two = folder(&temp.0, "two", &manifest(ID, NAME, "2.0.0", &[]));
        install(&state, &one, &ui);
        install(&state, &two, &ui);
        rollback("main", &state, ID, &ui).unwrap();
        rollback("main", &state, ID, &ui).unwrap();
        let asked = ui.last();
        if locale == EN {
            assert_eq!(asked.title, "Update this plugin?");
            assert_eq!(asked.accept, "Update");
            assert!(
                asked.body.contains("Updates from v1.0.0 to v2.0.0."),
                "{}",
                asked.body
            );
        } else {
            assert_pseudo(&asked, &values(&temp.0, &[]));
        }
    }
}

#[test]
fn every_dialog_table_has_the_update_line() {
    for (locale, table) in [
        ("en", include_str!("../../locales/dialog.en.json")),
        ("de", include_str!("../../locales/dialog.de.json")),
        ("ar", include_str!("../../locales/dialog.ar.json")),
        ("ru", include_str!("../../locales/dialog.ru.json")),
        ("ja", include_str!("../../locales/dialog.ja.json")),
        (
            "pseudo",
            include_str!("../../locales/dialog.pseudo-LOCALE.json"),
        ),
    ] {
        let table: HashMap<String, String> = serde_json::from_str(table).unwrap();
        let line = table.get("summary.goes_forward");
        assert!(
            line.is_some_and(|l| l.contains("{from}") && l.contains("{to}")),
            "{locale}"
        );
    }
}
