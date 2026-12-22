//! Races between a question or a consent sheet and a change made elsewhere:
//! each test forces the race and expects the command to adapt.

use super::*;
use std::cell::{Cell, RefCell};

const NOW: u64 = 1_000_000;
const LATE: u64 = NOW + 3 * PENDING_TTL_MS;

type During<'a> = Box<dyn FnOnce(Option<&super::super::confirm::ConfirmCancel>) + 'a>;

/// A [`Ui`] with one scripted answer and one hook per question, in order.
/// A question past the script is a failure.
#[derive(Default)]
struct Script<'a> {
    answers: RefCell<VecDeque<bool>>,
    during: RefCell<VecDeque<Option<During<'a>>>>,
    bodies: RefCell<Vec<String>>,
    changed: Cell<usize>,
    focused: RefCell<Vec<String>>,
}

impl<'a> Script<'a> {
    fn answering(answers: &[bool]) -> Script<'a> {
        Script {
            answers: RefCell::new(answers.iter().copied().collect()),
            ..Script::default()
        }
    }

    /// Runs `hook` while the next question without a hook is open.
    fn then(self, hook: impl FnOnce() + 'a) -> Script<'a> {
        self.then_cancel(move |_| hook())
    }

    fn then_cancel(
        self,
        hook: impl FnOnce(Option<&super::super::confirm::ConfirmCancel>) + 'a,
    ) -> Script<'a> {
        self.during.borrow_mut().push_back(Some(Box::new(hook)));
        self
    }

    fn asked(&self) -> usize {
        self.bodies.borrow().len()
    }

    fn answer(&self, body: &str, cancel: Option<&super::super::confirm::ConfirmCancel>) -> bool {
        self.bodies.borrow_mut().push(body.to_string());
        let hook = self.during.borrow_mut().pop_front().flatten();
        if let Some(hook) = hook {
            hook(cancel);
        }
        self.answers
            .borrow_mut()
            .pop_front()
            .expect("asked more often than the script expects")
    }
}

impl Ui for Script<'_> {
    fn confirm(&self, _: &str, body: &str, _: &str) -> bool {
        self.answer(body, None)
    }
    fn confirm_cancellable(
        &self,
        _: &str,
        body: &str,
        _: &str,
        cancel: &super::super::confirm::ConfirmCancel,
    ) -> bool {
        self.answer(body, Some(cancel))
    }
    fn changed(&self) {
        self.changed.set(self.changed.get() + 1);
    }
    fn storage_changed(&self, _: StorageChanged) {}
    fn dev_changed(&self, _: DevChanged) {}
    fn focus_question(&self, window: &str) {
        self.focused.borrow_mut().push(window.to_string());
    }
}

fn yes<'a>() -> Script<'a> {
    Script::answering(&[true; 8])
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An empty store with developer mode on, so folders install.
fn setup(name: &str) -> (Temp, PluginState) {
    let root = std::env::temp_dir().join(format!("hew-shell-races-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("temp folder");
    let state = PluginState::new(Some(PluginDir::at(root.join("store"))));
    state.dev_mode.store(true, Ordering::Release);
    (Temp(root), state)
}

fn manifest(id: &str, version: &str, permissions: &[&str], optional: &[&str]) -> String {
    serde_json::json!({
        "manifest": 1, "id": id, "name": "Race Plugin", "version": version,
        "api": 1, "main": "main.js",
        "permissions": permissions, "optionalPermissions": optional,
    })
    .to_string()
}

fn folder(temp: &Temp, name: &str, manifest: &str) -> PathBuf {
    let dir = temp.0.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hew-plugin.json"), manifest).unwrap();
    std::fs::write(dir.join("main.js"), "// nothing\n").unwrap();
    dir
}

fn stage(state: &PluginState, temp: &Temp, id: &str, version: &str, now: u64) -> PendingView {
    let src = folder(
        temp,
        &format!("{id}-{version}"),
        &manifest(id, version, &[], &[]),
    );
    let picked = record_pick(state, &src, PickKind::Folder).unwrap();
    stage_dir("main", state, &picked, now).expect("stages")
}

/// Installs `id` with `permissions` and `optional` from a folder.
fn install(
    state: &PluginState,
    temp: &Temp,
    id: &str,
    version: &str,
    permissions: &[&str],
    optional: &[&str],
) {
    let src = folder(
        temp,
        &format!("{id}-{version}"),
        &manifest(id, version, permissions, optional),
    );
    let picked = record_pick(state, &src, PickKind::Folder).unwrap();
    let view = stage_dir("main", state, &picked, NOW).expect("stages");
    commit("main", state, &view.token, true, &yes(), NOW)
        .expect("commit")
        .expect("installed");
}

fn record(state: &PluginState, id: &str) -> (Installed, plugin_manifest::Manifest) {
    store::installed(state.dir().unwrap(), id).expect("installed")
}

fn names(p: &[PermissionName]) -> Vec<&str> {
    p.iter().map(PermissionName::as_str).collect()
}

fn refused<T: std::fmt::Debug>(result: Result<T, ShellError>) -> String {
    let e = result.expect_err("refused");
    e.split(':').next().unwrap_or_default().to_string()
}

fn accept(state: &PluginState, token: &str, now: u64) -> Result<Option<Installed>, ShellError> {
    commit("main", state, token, true, &yes(), now)
}

fn held(state: &PluginState, token: &str, now: u64) -> bool {
    hold_pending("main", state, token, now).expect("answers")
}

// A pending install does not expire while its sheet is open.

#[test]
fn a_held_install_never_expires() {
    let (temp, state) = setup("held");
    let view = stage(&state, &temp, "com.example.a", "1.0.0", NOW);
    assert!(held(&state, &view.token, NOW + 1));
    // A later stage prunes the waiting set; it leaves the held one.
    let other = stage(&state, &temp, "com.example.b", "1.0.0", LATE);
    assert!(held(&state, &other.token, LATE));
    // No further hold is needed, however late the answer comes.
    let done = accept(&state, &view.token, LATE + LATE).expect("still waiting");
    assert_eq!(done.expect("installed").id, "com.example.a");
}

#[test]
fn a_held_folder_review_never_expires() {
    let (temp, state) = setup("held-review");
    let id = "com.example.dev";
    install(&state, &temp, id, "1.0.0", &[], &[]);
    let src = temp.0.join(format!("{id}-1.0.0"));
    std::fs::write(
        src.join("hew-plugin.json"),
        manifest(id, "1.0.0", &["view"], &[]),
    )
    .unwrap();
    folder_changed(&state, id, &yes());
    assert!(store::needs_consent(&record(&state, id).0));
    let view = review("main", &state, id, NOW).unwrap();
    assert!(held(&state, &view.token, NOW));
    accept(&state, &view.token, LATE)
        .expect("still waiting")
        .expect("accepted");
    assert!(!store::needs_consent(&record(&state, id).0));
}

#[test]
fn a_held_request_install_is_still_waiting_to_the_live_api() {
    let (temp, state) = setup("held-request");
    let src = std::fs::canonicalize(folder(
        &temp,
        "src",
        &manifest("com.example.a", "1.0.0", &[], &[]),
    ))
    .unwrap();
    let params = serde_json::json!({ "path": src.to_string_lossy() });
    host_present("main", &state, true, &yes()).unwrap();
    let asked = bus_dev(&state, &params, NOW, &|_: &str| true)
        .unwrap()
        .unwrap();
    let picked = pick_dir("main", &state, Some(&asked.id), NOW, |_| Some(src.clone()))
        .unwrap()
        .unwrap();
    let view = stage_dir("main", &state, &picked, NOW).unwrap();
    assert!(held(&state, &view.token, NOW));
    let list = bus_list(&state, LATE, &|_: &str| true).unwrap();
    assert_eq!(list["request_waiting"], true);
}

#[test]
fn holding_says_no_once_nothing_can_be_installed_from_it() {
    let (temp, state) = setup("hold-no");
    assert!(!held(&state, &"0".repeat(32), NOW));

    // Left unheld past the limit.
    let old = stage(&state, &temp, "com.example.old", "1.0.0", NOW);
    assert!(!held(&state, &old.token, LATE));

    // Another window staged the same plugin.
    let first = stage(&state, &temp, "com.example.a", "1.0.0", NOW);
    assert!(held(&state, &first.token, NOW));
    let second = stage(&state, &temp, "com.example.a", "1.1.0", NOW);
    assert!(!held(&state, &first.token, NOW));
    assert!(held(&state, &second.token, NOW));

    // The installed record changed: installed, turned off, removed.
    let dir = state.dir().unwrap();
    let b = "com.example.b";
    let fresh = stage(&state, &temp, b, "2.0.0", NOW);
    let src = folder(&temp, "elsewhere", &manifest(b, "1.0.0", &[], &[]));
    let package = store::read_package_dir(&src).unwrap();
    let source = InstallSource::Dir {
        path: src.to_string_lossy().into_owned(),
    };
    let staged = store::stage(
        dir,
        package,
        source,
        store::Origin::default(),
        running_version(),
        NOW,
    )
    .unwrap();
    store::commit(dir, staged, true, NOW).unwrap();
    assert!(!held(&state, &fresh.token, NOW), "installed elsewhere");

    let update = stage(&state, &temp, b, "3.0.0", NOW);
    assert!(held(&state, &update.token, NOW));
    store::set_enabled(dir, b, false).unwrap();
    assert!(!held(&state, &update.token, NOW), "turned off elsewhere");

    let again = stage(&state, &temp, b, "4.0.0", NOW);
    store::uninstall(dir, b).unwrap();
    assert!(!held(&state, &again.token, NOW), "removed elsewhere");

    // Developer mode went off, which drops folder stages.
    let dropped = stage(&state, &temp, "com.example.c", "1.0.0", NOW);
    set_dev_mode("main", &state, false, &yes()).unwrap();
    assert!(!held(&state, &dropped.token, NOW));
}

#[test]
fn holding_is_for_the_windows_that_manage_plugins() {
    let (temp, state) = setup("hold-window");
    let view = stage(&state, &temp, "com.example.a", "1.0.0", NOW);
    assert!(hold_pending("plugin-window", &state, &view.token, NOW).is_err());
    assert_eq!(hold_pending("library", &state, &view.token, NOW), Ok(true));
    assert_eq!(hold_pending("settings", &state, &view.token, NOW), Ok(true));
}

// A fifth waiting install evicts the oldest.

#[test]
fn a_fifth_install_evicts_the_oldest_even_a_held_one() {
    let (temp, state) = setup("evict");
    let views: Vec<PendingView> = (0..MAX_PENDING)
        .map(|i| {
            let id = format!("com.example.p{i}");
            stage(&state, &temp, &id, "1.0.0", NOW + i as u64)
        })
        .collect();
    assert!(held(&state, &views[0].token, NOW + 10));
    let fifth = stage(&state, &temp, "com.example.fifth", "1.0.0", NOW + 20);
    assert_eq!(lock(&state.pending).len(), MAX_PENDING);
    assert!(!held(&state, &views[0].token, NOW + 20));
    assert_eq!(
        refused(accept(&state, &views[0].token, NOW + 20)),
        "pending_unknown"
    );
    for view in views[1..].iter().chain([&fifth]) {
        assert!(held(&state, &view.token, NOW + 20));
    }
}

#[test]
fn a_dropped_install_is_told_to_every_window_once() {
    let (temp, state) = setup("tell");
    let told = |state: &PluginState| {
        let ui = yes();
        tell_dropped(state, &ui);
        ui.changed.get()
    };
    for i in 0..MAX_PENDING {
        stage(&state, &temp, &format!("com.example.p{i}"), "1.0.0", NOW);
    }
    assert_eq!(told(&state), 0, "nothing was dropped");
    stage(&state, &temp, "com.example.fifth", "1.0.0", NOW + 1);
    assert_eq!(told(&state), 1, "evicted");
    assert_eq!(told(&state), 0, "once");
    stage(&state, &temp, "com.example.fifth", "1.1.0", NOW + 2);
    assert_eq!(told(&state), 1, "replaced by a newer stage");
}

// A native question whose plugin changed is asked again.

/// `id` installed with `model.read` and `view`, then turned off.
fn off_plugin(name: &str) -> (Temp, PluginState, &'static str) {
    let (temp, state) = setup(name);
    let id = "com.example.on";
    install(&state, &temp, id, "1.0.0", &["model.read", "view"], &[]);
    set_enabled("main", &state, id, false, &yes()).unwrap();
    (temp, state, id)
}

/// Another window narrows the grant to `model.read`.
fn narrow(state: &PluginState, id: &str) {
    let grant = vec![PermissionName::parse("model.read").unwrap()];
    store::set_grant(state.dir().unwrap(), id, grant, vec![]).unwrap();
}

#[test]
fn turn_on_is_asked_again_and_the_stale_yes_applies_nothing() {
    let (_temp, state, id) = off_plugin("enable-again-no");
    let ui = Script::answering(&[true, false]).then(|| narrow(&state, id));
    assert_eq!(
        refused(set_enabled("main", &state, id, true, &ui)),
        "enable_declined"
    );
    assert_eq!(ui.asked(), 2);
    let (now, manifest) = record(&state, id);
    assert!(!now.enabled);
    let bodies = ui.bodies.borrow();
    assert_ne!(bodies[0], bodies[1]);
    assert_eq!(bodies[1], plugin_host::enable_summary(&now, &manifest));
}

#[test]
fn turn_on_applies_the_answer_to_the_second_question() {
    let (_temp, state, id) = off_plugin("enable-again-yes");
    let ui = Script::answering(&[false, true]).then(|| narrow(&state, id));
    // The first answer is stale whichever way it went.
    set_enabled("main", &state, id, true, &ui).expect("turned on");
    assert_eq!(ui.asked(), 2);
    let (now, _) = record(&state, id);
    assert!(now.enabled);
    assert_eq!(names(&now.grant), ["model.read"]);
}

#[test]
fn turn_on_of_a_plugin_turned_on_elsewhere_asks_nothing_more() {
    let (_temp, state, id) = off_plugin("enable-elsewhere");
    let ui = Script::answering(&[true]).then(|| {
        store::set_enabled(state.dir().unwrap(), id, true).unwrap();
    });
    assert_eq!(set_enabled("main", &state, id, true, &ui), Ok(vec![]));
    assert_eq!(ui.asked(), 1);
}

#[test]
fn turn_on_of_a_plugin_removed_while_asking_is_not_asked_again() {
    let (_temp, state, id) = off_plugin("enable-removed");
    let ui =
        Script::answering(&[true]).then(|| store::uninstall(state.dir().unwrap(), id).unwrap());
    assert_eq!(
        refused(set_enabled("main", &state, id, true, &ui)),
        "not_installed"
    );
    assert_eq!(ui.asked(), 1);
}

/// Another window installs `version` of `id`.
fn install_elsewhere(state: &PluginState, temp: &Temp, id: &str, version: &str) {
    let dir = state.dir().unwrap();
    let src = folder(temp, "elsewhere", &manifest(id, version, &[], &[]));
    let package = store::read_package_dir(&src).unwrap();
    let source = InstallSource::Dir {
        path: src.to_string_lossy().into_owned(),
    };
    let staged = store::stage(
        dir,
        package,
        source,
        store::Origin::default(),
        running_version(),
        NOW,
    )
    .unwrap();
    store::commit(dir, staged, true, NOW).unwrap();
}

#[test]
fn roll_back_is_asked_again_with_the_versions_there_are_now() {
    for (second, version) in [(false, "3.0.0"), (true, "2.0.0")] {
        let (temp, state) = setup(&format!("rollback-again-{second}"));
        let id = "com.example.r";
        install(&state, &temp, id, "1.0.0", &[], &[]);
        install(&state, &temp, id, "2.0.0", &[], &[]);
        let ui = Script::answering(&[true, second])
            .then(|| install_elsewhere(&state, &temp, id, "3.0.0"));
        let answer = rollback("main", &state, id, &ui);
        if second {
            assert_eq!(
                answer.expect("rolled back").version.to_string(),
                "2.0.0",
                "the version now kept, not the one first shown"
            );
        } else {
            assert_eq!(refused(answer), "rollback_declined");
        }
        assert_eq!(ui.asked(), 2);
        assert!(ui.bodies.borrow()[1].contains("3.0.0"));
        assert_eq!(record(&state, id).0.version.to_string(), version);
    }
}

/// `id` holding `model.read`, declaring `view`, which it does not hold.
fn narrow_plugin(name: &str) -> (Temp, PluginState, &'static str) {
    let (temp, state) = setup(name);
    let id = "com.example.g";
    install(&state, &temp, id, "1.0.0", &["model.read", "view"], &[]);
    narrow(&state, id);
    (temp, state, id)
}

fn wide() -> Vec<String> {
    vec!["model.read".into(), "view".into()]
}

/// Another window takes every permission away.
fn strip(state: &PluginState, id: &str) {
    store::set_grant(state.dir().unwrap(), id, vec![], vec![]).unwrap();
}

#[test]
fn allow_more_is_asked_again_with_what_would_now_be_added() {
    let read = plugin_host::permission_line(&PermissionName::parse("model.read").unwrap()).text;
    for second in [false, true] {
        let (_temp, state, id) = narrow_plugin(&format!("grant-again-{second}"));
        let ui = Script::answering(&[true, second]).then(|| strip(&state, id));
        let answered = set_grant("main", &state, id, &wide(), &[], &ui).expect("answers");
        assert_eq!(ui.asked(), 2);
        let bodies = ui.bodies.borrow();
        assert!(!bodies[0].contains(&read), "{}", bodies[0]);
        assert!(bodies[1].contains(&read), "{}", bodies[1]);
        let (now, _) = record(&state, id);
        assert_eq!(answered, now);
        let expected: &[&str] = if second { &["model.read", "view"] } else { &[] };
        assert_eq!(names(&now.grant), expected);
    }
}

#[test]
fn allow_more_already_allowed_elsewhere_asks_nothing_more() {
    let (_temp, state, id) = narrow_plugin("grant-elsewhere");
    let ui = Script::answering(&[false]).then(|| {
        let both = wide()
            .iter()
            .map(|n| PermissionName::parse(n).unwrap())
            .collect();
        store::set_grant(state.dir().unwrap(), id, both, vec![]).unwrap();
    });
    let answered = set_grant("main", &state, id, &wide(), &[], &ui).expect("answers");
    assert_eq!(ui.asked(), 1);
    assert_eq!(names(&answered.grant), ["model.read", "view"]);
}

#[test]
fn a_request_withdrawn_at_the_second_question_changes_nothing() {
    let (_temp, state, id) = narrow_plugin("grant-again-cancel");
    let token = "0123456789abcdef0123456789abcdef";
    let ui = Script::answering(&[true, true])
        .then(|| strip(&state, id))
        .then_cancel(|cancel| {
            cancel_confirm("main", &state, token).unwrap();
            assert!(cancel.expect("cancellable again").is_cancelled());
        });
    set_grant_cancellable("main", &state, id, &wide(), &[], Some(token), &ui).expect("answers");
    assert_eq!(ui.asked(), 2);
    assert!(record(&state, id).0.grant.is_empty());
}

// A second action while a question is open brings it to the front.

#[test]
fn a_second_action_focuses_the_open_question_and_does_nothing_else() {
    let (temp, state, id) = narrow_plugin("focus");
    let off = "com.example.off";
    install(&state, &temp, off, "1.0.0", &[], &[]);
    set_enabled("main", &state, off, false, &yes()).unwrap();
    install(&state, &temp, off, "2.0.0", &[], &[]);
    set_enabled("main", &state, off, false, &yes()).unwrap();
    let waiting = stage(&state, &temp, "com.example.w", "1.0.0", NOW);

    let ui = Script::answering(&[false]).then(|| {
        type Act<'a> = Box<dyn Fn(&dyn Ui) -> Result<(), ShellError> + 'a>;
        let acts: [(&str, Act<'_>); 5] = [
            (
                "turn on",
                Box::new(|ui| set_enabled("main-2", &state, off, true, ui).map(drop)),
            ),
            (
                "roll back",
                Box::new(|ui| rollback("main-2", &state, off, ui).map(drop)),
            ),
            (
                "uninstall",
                Box::new(|ui| uninstall("main-2", &state, off, ui)),
            ),
            (
                "allow more",
                Box::new(|ui| set_grant("main-2", &state, id, &wide(), &[], ui).map(drop)),
            ),
            (
                "install",
                Box::new(|ui| commit("main-2", &state, &waiting.token, true, ui, NOW).map(drop)),
            ),
        ];
        for (what, act) in acts {
            let second = Script::answering(&[]);
            assert_eq!(refused(act(&second)), "confirmation_open", "{what}");
            assert_eq!(*second.focused.borrow(), ["main"], "{what}");
            assert_eq!((second.asked(), second.changed.get()), (0, 0), "{what}");
        }
    });
    // The question open is window "main"'s.
    set_grant("main", &state, id, &wide(), &[], &ui).expect("answers");
    assert!(ui.focused.borrow().is_empty());
    assert!(lock(&state.pending).contains_key(&waiting.token));
}

// A control on a plugin removed elsewhere.

#[test]
fn uninstalling_a_plugin_that_is_gone_succeeds_without_asking() {
    let (_temp, state) = setup("gone");
    let ui = Script::answering(&[]);
    assert_eq!(uninstall("main", &state, "com.example.gone", &ui), Ok(()));
    assert_eq!(ui.asked(), 0);
}

#[test]
fn a_plugin_removed_while_the_uninstall_question_is_up_is_uninstalled() {
    let (temp, state) = setup("gone-asking");
    let id = "com.example.a";
    install(&state, &temp, id, "1.0.0", &[], &[]);
    let ui =
        Script::answering(&[true]).then(|| store::uninstall(state.dir().unwrap(), id).unwrap());
    assert_eq!(uninstall("main", &state, id, &ui), Ok(()));
    assert_eq!(ui.asked(), 1);
}

// A developer folder whose change cannot be accepted says so on its row
// before Review can be pressed, and a request says when it expires.

/// Installs `id` from a folder whose manifest is `manifest`.
fn install_manifest(state: &PluginState, temp: &Temp, name: &str, manifest: &str) -> PathBuf {
    let src = folder(temp, name, manifest);
    let picked = record_pick(state, &src, PickKind::Folder).unwrap();
    let view = stage_dir("main", state, &picked, NOW).expect("stages");
    commit("main", state, &view.token, true, &yes(), NOW)
        .expect("commit")
        .expect("installed");
    src
}

/// A manifest for `id` with `extra`'s members laid over it.
fn manifest_with(id: &str, extra: serde_json::Value) -> String {
    let mut m: serde_json::Value =
        serde_json::from_str(&manifest(id, "1.0.0", &["model.read"], &[])).unwrap();
    for (key, value) in extra.as_object().expect("an object") {
        m[key] = value.clone();
    }
    m.to_string()
}

/// `id`'s folder now holds `manifest`, and the watcher has seen it.
fn rewrite(state: &PluginState, src: &Path, id: &str, manifest: &str) {
    std::fs::write(src.join("hew-plugin.json"), manifest).unwrap();
    folder_changed(state, id, &yes());
}

fn review_block(state: &PluginState, id: &str) -> serde_json::Value {
    let rows = list_rows("main", state, &yes()).expect("lists");
    let row = rows
        .iter()
        .find(|r| r["installed"]["id"] == id)
        .expect("a row");
    row["review_block"].clone()
}

fn requires_dep() -> serde_json::Value {
    serde_json::json!({ "requires": [{ "id": "com.example.dep", "range": "^1" }] })
}

#[test]
fn a_change_that_can_be_accepted_has_no_review_block() {
    let (temp, state) = setup("block-none");
    let id = "com.example.dev";
    let src = install_manifest(
        &state,
        &temp,
        "dev",
        &manifest_with(id, serde_json::json!({})),
    );
    assert!(review_block(&state, id).is_null());
    rewrite(
        &state,
        &src,
        id,
        &manifest_with(
            id,
            serde_json::json!({ "permissions": ["model.read", "view"] }),
        ),
    );
    assert!(store::needs_consent(&record(&state, id).0));
    assert!(review_block(&state, id).is_null());
}

#[test]
fn a_folder_that_names_another_plugin_says_so_on_its_row() {
    let (temp, state) = setup("block-id");
    let id = "com.example.dev";
    let src = install_manifest(
        &state,
        &temp,
        "dev",
        &manifest_with(id, serde_json::json!({})),
    );
    rewrite(
        &state,
        &src,
        id,
        &manifest_with("com.example.else", serde_json::json!({})),
    );
    assert_eq!(review_block(&state, id)["reason"], "id_changed");
}

#[test]
fn a_folder_that_needs_a_newer_hew_says_so_on_its_row() {
    let (temp, state) = setup("block-hew");
    let id = "com.example.dev";
    let src = install_manifest(
        &state,
        &temp,
        "dev",
        &manifest_with(id, serde_json::json!({})),
    );
    rewrite(
        &state,
        &src,
        id,
        &manifest_with(id, serde_json::json!({ "hew": ">=99" })),
    );
    assert_eq!(review_block(&state, id)["reason"], "needs_hew");
}

#[test]
fn a_missing_requirement_blocks_review_until_it_is_installed() {
    let (temp, state) = setup("block-dep");
    let id = "com.example.dev";
    let src = install_manifest(
        &state,
        &temp,
        "dev",
        &manifest_with(id, serde_json::json!({})),
    );
    rewrite(&state, &src, id, &manifest_with(id, requires_dep()));
    let block = review_block(&state, id);
    assert_eq!(block["reason"], "needs_plugin");
    assert_eq!(block["names"], serde_json::json!(["com.example.dep"]));
    install(&state, &temp, "com.example.dep", "1.0.0", &[], &[]);
    assert!(review_block(&state, id).is_null());
    // And what the row then offers works.
    let view = review("main", &state, id, NOW).expect("stages");
    accept(&state, &view.token, NOW)
        .expect("commits")
        .expect("accepted");
}

#[test]
fn a_requirement_blocks_review_even_when_permissions_changed_too() {
    let (temp, state) = setup("block-both");
    let id = "com.example.dev";
    let src = install_manifest(
        &state,
        &temp,
        "dev",
        &manifest_with(id, serde_json::json!({})),
    );
    let mut extra = requires_dep();
    extra["permissions"] = serde_json::json!(["model.read", "view"]);
    rewrite(&state, &src, id, &manifest_with(id, extra));
    assert_eq!(review_block(&state, id)["reason"], "needs_plugin");
}

#[test]
fn a_taken_command_name_blocks_review() {
    let (temp, state) = setup("block-command");
    let commands = |name: &str| {
        serde_json::json!({
            "activation": ["on_command"],
            "contributes": { "commands": [{
                "id": name, "class": "read_only", "summary": "Says it ran.",
                "result": { "type": "object", "properties": {}, "additionalProperties": false },
            }] },
        })
    };
    install_manifest(
        &state,
        &temp,
        "first",
        &manifest_with("com.example.collide", commands("tool.run")),
    );
    let id = "com.example.collide.tool";
    let src = install_manifest(
        &state,
        &temp,
        "second",
        &manifest_with(id, serde_json::json!({})),
    );
    rewrite(&state, &src, id, &manifest_with(id, commands("run")));
    let block = review_block(&state, id);
    assert_eq!(block["reason"], "command_name_taken");
    assert_eq!(block["name"], "com.example.collide.tool.run");
}

#[test]
fn a_request_says_when_it_expires() {
    let (temp, state) = setup("request-expiry");
    let src = std::fs::canonicalize(folder(
        &temp,
        "src",
        &manifest("com.example.a", "1.0.0", &[], &[]),
    ))
    .unwrap();
    let params = serde_json::json!({ "path": src.to_string_lossy() });
    host_present("main", &state, true, &yes()).unwrap();
    let told = bus_dev(&state, &params, NOW, &|_: &str| true)
        .unwrap()
        .unwrap();
    let looked = dev_request("main", &state, NOW + 5).unwrap().unwrap();
    for request in [told, looked] {
        let wire = serde_json::to_value(&request).unwrap();
        assert_eq!(wire["expires_at_ms"], NOW + PENDING_TTL_MS);
    }
}
