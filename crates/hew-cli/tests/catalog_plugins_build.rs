//! `hew-cli catalog build` for plugins (docs/design/plugins/impl/
//! INDEX-PLAN.md I16 to I19 and I21 to I25). Written before the
//! implementation. Preview builds only.
mod common;

use common::{Package, PluginSource, Route, png};
use hew_cli::catalog::{BuildReport, FetchPolicy, HttpFetcher, build_catalog_with};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

const ID: &str = "com.example.alpha";
const OTHER: &str = "com.example.beta";

// ------------------------------------------------------------ the world

/// A catalog checkout and the `data` folder its builds leave behind.
struct World {
    checkout: PathBuf,
    /// The output of the last successful build.
    data: Option<PathBuf>,
    builds: u32,
}

struct Run {
    report: BuildReport,
    out: PathBuf,
    list: Value,
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(
        &std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
    )
    .unwrap()
}

fn policy() -> FetchPolicy {
    FetchPolicy::new(Duration::ZERO, Duration::from_secs(10)).with_loopback()
}

fn build_into(
    checkout: &Path,
    out: &Path,
    previous: Option<&Path>,
    built: &str,
    first: bool,
) -> Result<BuildReport, hew_cli::catalog::BuildError> {
    let p = policy();
    build_catalog_with(
        checkout,
        out,
        &HttpFetcher::new(&p, None),
        &p,
        previous,
        built,
        first,
    )
}

fn built_at(n: u32) -> String {
    format!("2026-12-{n:02}T00:00:00Z")
}

impl World {
    fn new(sources: &[&PluginSource]) -> World {
        let refs: Vec<String> = sources.iter().map(|s| s.reference()).collect();
        let world = World {
            checkout: common::checkout(&[], &[], json!([])),
            data: None,
            builds: 0,
        };
        world.list_sources(&refs);
        world.write("accepted.json", json!([]));
        world.write("blocked.json", json!([]));
        world
    }

    fn write(&self, file: &str, value: Value) {
        std::fs::write(
            self.checkout.join(file),
            serde_json::to_vec(&value).unwrap(),
        )
        .unwrap();
    }

    fn list_sources(&self, refs: &[String]) {
        let mut refs = refs.to_vec();
        refs.sort();
        self.write("plugins.json", json!(refs));
    }

    /// Builds with the last output as `--previous`; the first build has
    /// `--first-plugin-list`.
    fn build(&mut self) -> Run {
        self.builds += 1;
        let out = common::scratch("data");
        let built = built_at(self.builds);
        let report = build_into(
            &self.checkout,
            &out,
            self.data.as_deref(),
            &built,
            self.data.is_none(),
        )
        .unwrap();
        let bytes = std::fs::read(out.join("plugin-list.json")).expect("plugin-list.json");
        let list: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(list["hew"], 1);
        assert_eq!(list["built"], built.as_str());
        // Hew's own parser reads everything that was written.
        let parsed = plugin_host::index::parse_list(&bytes).unwrap();
        let written = list["plugins"].as_array().unwrap();
        assert_eq!(parsed.plugins.len(), written.len(), "{list}");
        for (p, w) in parsed.plugins.iter().zip(written) {
            assert_eq!(p.versions.len(), w["versions"].as_array().unwrap().len());
        }
        assert_eq!(
            parsed.blocked.len(),
            list["blocked"].as_array().unwrap().len()
        );
        self.data = Some(out.clone());
        Run { report, out, list }
    }
}

impl Run {
    fn plugin(&self, id: &str) -> Option<&Value> {
        self.list["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
    }

    fn version(&self, id: &str, version: &str) -> Option<&Value> {
        self.plugin(id)?["versions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["version"] == version)
    }

    fn versions(&self, id: &str) -> Vec<String> {
        self.plugin(id).map_or_else(Vec::new, |p| {
            p["versions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["version"].as_str().unwrap().to_owned())
                .collect()
        })
    }

    fn status(&self, id: &str, version: &str) -> &str {
        self.version(id, version)
            .unwrap_or_else(|| panic!("no {id} {version} in {}", self.list))["status"]
            .as_str()
            .unwrap()
    }

    /// `held.json`, or `[]` when the build wrote none.
    fn held(&self) -> Value {
        let path = self.out.join("held.json");
        if path.exists() {
            read(&path)
        } else {
            json!([])
        }
    }

    /// The build report carries `code` for `id`.
    fn assert_refused(&self, code: &str, id: &str) {
        assert!(
            self.report
                .plugin_failures
                .iter()
                .any(|f| f.code == code && f.message.contains(id)),
            "no {code} for {id} in {:?}",
            self.report.plugin_failures
        );
    }

    fn assert_clean(&self) {
        assert!(
            self.report.plugin_failures.is_empty(),
            "{:?}",
            self.report.plugin_failures
        );
    }
}

/// One source publishing 1.0.0 of [`ID`], built once.
fn listed(first: Package) -> (PluginSource, World) {
    let source = PluginSource::web();
    source.publish(&[first]);
    let mut world = World::new(&[&source]);
    world.build().assert_clean();
    (source, world)
}

fn base() -> Package {
    Package::new(ID, "1.0.0")
}

// ------------------------------------------- the record (I11, I16, I18, I20)

#[test]
fn a_first_version_is_recorded_ok_with_the_fields_of_i11() {
    let source = PluginSource::web();
    let package = Package::with(
        ID,
        "1.0.0",
        json!({
            "name": "Alpha", "description": "Does alpha things.",
            "author": { "name": "Ann", "url": "https://example.com/ann" },
            "homepage": "https://example.com/alpha",
            "hew": ">=1.5.0", "permissions": ["model.read"],
            "optionalPermissions": ["clipboard"],
        }),
    )
    .icon("alpha.png", png());
    source.publish(std::slice::from_ref(&package));
    let mut world = World::new(&[&source]);
    let run = world.build();
    run.assert_clean();

    let p = run.plugin(ID).expect("listed");
    assert_eq!(p["source"], source.reference().as_str());
    assert_eq!(p["listed"], true);
    assert_eq!(p["name"], "Alpha");
    assert_eq!(p["description"], "Does alpha things.");
    assert_eq!(p["author"]["name"], "Ann");
    assert_eq!(p["author"]["url"], "https://example.com/ann");
    assert_eq!(p["homepage"], "https://example.com/alpha");
    assert_eq!(p["license"], "MIT");
    assert_eq!(p["shop"], false);
    assert_eq!(p["highest"], "1.0.0");
    assert_eq!(p["icon"]["path"], "alpha.png");
    assert_eq!(p["icon"]["sha256"], common::sha256_hex(&png()).as_str());
    assert_eq!(p["icon"]["bytes"], png().len());
    assert!(p["icon"].get("commit").is_none_or(Value::is_null));

    let v = run.version(ID, "1.0.0").unwrap();
    assert!(v.get("commit").is_none_or(Value::is_null), "{v}");
    assert_eq!(v["package"], package.path.as_str());
    assert_eq!(v["sha256"], package.sha256().as_str());
    assert_eq!(v["bytes"], package.bytes.len());
    assert_eq!(v["hewRange"], ">=1.5.0");
    assert_eq!(v["api"], 1);
    assert_eq!(v["permissions"], json!(["model.read"]));
    assert_eq!(v["optionalPermissions"], json!(["clipboard"]));
    assert_eq!(v["startup"], false);
    assert_eq!(v["windows"], false);
    assert_eq!(v["requires"], json!([]));
    assert!(v["authority"].is_object());
    assert_eq!(v["status"], "ok");
    assert!(v.get("heldFor").is_none_or(Value::is_null));
    assert_eq!(v["seen"], built_at(1).as_str());
}

#[test]
fn a_plugin_that_contributes_a_sheet_is_a_shop_plugin() {
    let source = PluginSource::web();
    source.publish(&[Package::with(
        ID,
        "1.0.0",
        json!({ "contributes": { "sheets": [ { "id": "list", "title": "List", "rows": "look" } ],
            "commands": [ { "id": "look", "class": "read_only", "summary": "Looks." } ] } }),
    )]);
    let run = World::new(&[&source]).build();
    run.assert_clean();
    assert_eq!(run.plugin(ID).unwrap()["shop"], true);
}

#[test]
fn a_git_version_is_pinned_to_the_commit_the_head_resolved_to_once() {
    let source = PluginSource::git();
    let a = base().icon("alpha.png", png());
    let b = Package::new(OTHER, "1.0.0");
    source.publish(&[a.clone(), b.clone()]);
    let mut world = World::new(&[&source]);
    let run = world.build();
    run.assert_clean();
    let commit = source.commit();
    for id in [ID, OTHER] {
        assert_eq!(run.version(id, "1.0.0").unwrap()["commit"], commit.as_str());
    }
    assert_eq!(run.plugin(ID).unwrap()["icon"]["commit"], commit.as_str());
    let resolves = source
        .server
        .requests()
        .iter()
        .filter(|r| r.path.contains("/git/commits/"))
        .count();
    assert_eq!(resolves, 1, "{:?}", source.server.requests());
    for rel in ["hew.json", &a.path, &b.path, "alpha.png"] {
        assert!(source.requests_for(&source.path(rel)) >= 1, "{rel}");
    }
}

#[test]
fn a_recorded_version_keeps_its_pin_and_first_seen_time() {
    let source = PluginSource::git();
    source.publish(&[base()]);
    let mut world = World::new(&[&source]);
    world.build();
    let first = source.commit();
    source.move_head(&"2".repeat(40));
    let run = world.build();
    run.assert_clean();
    let v = run.version(ID, "1.0.0").unwrap();
    assert_eq!(v["commit"], first.as_str());
    assert_eq!(v["seen"], built_at(1).as_str());
}

#[test]
fn the_newest_ok_version_is_fetched_from_its_pin_and_older_ones_are_not() {
    let source = PluginSource::git();
    let (a, b) = (base(), Package::new(ID, "1.1.0"));
    source.publish(std::slice::from_ref(&a));
    let mut world = World::new(&[&source]);
    world.build();
    let (a_pin, first) = (source.path(&a.path), source.commit());
    source.move_head(&"2".repeat(40));
    source.publish(std::slice::from_ref(&b));
    world.build().assert_clean();
    let b_pin = source.path(&b.path);
    source.move_head(&"3".repeat(40));
    source.publish(&[]);
    source.server.clear_requests();
    let run = world.build();
    assert_eq!(source.requests_for(&b_pin), 1);
    assert_eq!(source.requests_for(&a_pin), 0);
    assert_eq!(run.status(ID, "1.1.0"), "ok");
    assert_eq!(run.version(ID, "1.0.0").unwrap()["commit"], first.as_str());
}

#[test]
fn a_source_listed_only_for_library_items_contributes_no_plugins() {
    let source = PluginSource::web();
    source.publish(&[base()]);
    let mut world = World::new(&[]);
    world.write("library.json", json!([source.reference()]));
    let run = world.build();
    assert_eq!(run.list["plugins"], json!([]));
}

// ------------------------------------------- I19, one per code

/// Builds a source publishing `bad` beside a good plugin: `code` is
/// reported for `bad`, which is not recorded, and the good one is.
fn assert_not_recorded(code: &str, bad: Package) -> Run {
    let source = PluginSource::web();
    let good = Package::new(OTHER, "1.0.0");
    let id = bad.entry["id"].as_str().unwrap().to_owned();
    source.publish(&[bad, good]);
    let run = World::new(&[&source]).build();
    run.assert_refused(code, &id);
    assert_eq!(run.report.plugin_failures.len(), 1, "{:?}", run.report);
    assert!(run.plugin(&id).is_none(), "{}", run.list);
    assert_eq!(run.status(OTHER, "1.0.0"), "ok");
    run
}

#[test]
fn two_entries_with_one_id_are_both_plugin_duplicate() {
    let source = PluginSource::web();
    source.publish(&[
        base(),
        Package::new(ID, "1.1.0"),
        Package::new(OTHER, "1.0.0"),
    ]);
    let run = World::new(&[&source]).build();
    run.assert_refused("plugin_duplicate", ID);
    assert!(run.plugin(ID).is_none(), "{}", run.list);
    assert_eq!(run.status(OTHER, "1.0.0"), "ok");
}

#[test]
fn a_wrong_hash_is_plugin_package() {
    let mut p = base();
    p.entry["sha256"] = "0".repeat(64).into();
    assert_not_recorded("plugin_package", p);
}

#[test]
fn a_wrong_size_is_plugin_package() {
    let mut p = base();
    p.entry["bytes"] = (p.bytes.len() + 1).into();
    assert_not_recorded("plugin_package", p);
}

#[test]
fn a_package_that_is_not_served_is_plugin_package() {
    let mut p = base();
    // The entry names a file the source does not have.
    p.entry["package"] = "missing.hewplugin".into();
    assert_not_recorded("plugin_package", p);
}

#[test]
fn bytes_that_are_no_package_are_plugin_invalid() {
    assert_not_recorded(
        "plugin_invalid",
        Package::from_bytes(ID, "1.0.0", b"not a zip".to_vec()),
    );
}

#[test]
fn a_package_without_a_manifest_is_plugin_invalid() {
    let bytes = common::stored_zip(&[("main.js", b"x".to_vec())]);
    assert_not_recorded("plugin_invalid", Package::from_bytes(ID, "1.0.0", bytes));
}

#[test]
fn a_manifest_with_another_id_is_plugin_entry_mismatch() {
    let mut p = Package::new("com.example.gamma", "1.0.0");
    p.entry["id"] = ID.into();
    assert_not_recorded("plugin_entry_mismatch", p);
}

#[test]
fn a_manifest_with_another_version_is_plugin_entry_mismatch() {
    let mut p = base();
    p.entry["version"] = "2.0.0".into();
    assert_not_recorded("plugin_entry_mismatch", p);
}

#[test]
fn an_id_recorded_under_another_source_is_plugin_id_taken() {
    let (a, mut world) = listed(base());
    let b = PluginSource::web();
    b.publish(&[Package::new(ID, "2.0.0")]);
    world.list_sources(&[a.reference(), b.reference()]);
    let run = world.build();
    run.assert_refused("plugin_id_taken", ID);
    assert_eq!(run.versions(ID), ["1.0.0"]);
    assert_eq!(run.plugin(ID).unwrap()["source"], a.reference().as_str());
}

#[test]
fn an_unlisted_source_still_owns_its_ids() {
    let (_a, mut world) = listed(base());
    let b = PluginSource::web();
    b.publish(&[Package::new(ID, "2.0.0")]);
    world.list_sources(&[b.reference()]);
    let run = world.build();
    run.assert_refused("plugin_id_taken", ID);
    assert_eq!(run.versions(ID), ["1.0.0"]);
}

#[test]
fn an_org_hew3d_id_from_elsewhere_is_plugin_reserved_id() {
    assert_not_recorded(
        "plugin_reserved_id",
        Package::new("org.hew3d.mine", "1.0.0"),
    );
}

#[test]
fn a_recorded_version_with_another_hash_is_plugin_version_changed() {
    let first = base();
    let (source, mut world) = listed(first.clone());
    let changed =
        Package::with(ID, "1.0.0", json!({ "description": "Changed." })).at("rebuilt.hewplugin");
    // The old file stays served, so the pin still matches.
    source.publish(&[changed]);
    let run = world.build();
    run.assert_refused("plugin_version_changed", ID);
    let v = run.version(ID, "1.0.0").unwrap();
    assert_eq!(v["sha256"], first.sha256().as_str());
    assert_eq!(v["package"], first.path.as_str());
    assert_eq!(v["status"], "ok");
}

#[test]
fn a_version_not_above_the_highest_is_plugin_version_order() {
    let (source, mut world) = listed(Package::new(ID, "1.1.0"));
    source.publish(&[Package::new(ID, "1.0.5")]);
    let run = world.build();
    run.assert_refused("plugin_version_order", ID);
    assert_eq!(run.versions(ID), ["1.1.0"]);
    assert_eq!(run.plugin(ID).unwrap()["highest"], "1.1.0");
}

#[test]
fn another_api_is_plugin_api() {
    assert_not_recorded("plugin_api", Package::with(ID, "1.0.0", json!({"api": 2})));
}

#[test]
fn a_network_permission_is_plugin_network() {
    assert_not_recorded(
        "plugin_network",
        Package::with(
            ID,
            "1.0.0",
            json!({ "permissions": ["network:example.com"] }),
        ),
    );
}

#[test]
fn an_optional_network_permission_is_plugin_network() {
    assert_not_recorded(
        "plugin_network",
        Package::with(
            ID,
            "1.0.0",
            json!({ "optionalPermissions": ["network:example.com"] }),
        ),
    );
}

fn requiring(id: &str) -> Package {
    Package::with(
        ID,
        "1.0.0",
        json!({ "requires": [ { "id": id, "range": "^1" } ] }),
    )
}

#[test]
fn a_requirement_nobody_lists_is_plugin_requires_unlisted() {
    assert_not_recorded("plugin_requires_unlisted", requiring("com.example.nowhere"));
}

/// A requirement whose only version is gone (its pin answers 404) has
/// nothing to install, so a plugin that needs it is refused as unlisted.
#[test]
fn a_requirement_whose_only_version_is_gone_is_plugin_requires_unlisted() {
    let (a, b) = (PluginSource::web(), PluginSource::web());
    let dep = Package::new(OTHER, "1.0.0");
    a.publish(std::slice::from_ref(&dep));
    let mut world = World::new(&[&a, &b]);
    world.build().assert_clean();
    a.server.set_status(&a.path(&dep.path), 404);
    assert_eq!(world.build().status(OTHER, "1.0.0"), "gone");
    b.publish(&[requiring(OTHER)]);
    world.build().assert_refused("plugin_requires_unlisted", ID);
}

#[test]
fn a_requirement_listed_by_another_source_is_recorded_in_either_order() {
    let (a, b) = (PluginSource::web(), PluginSource::web());
    a.publish(&[requiring(OTHER)]);
    b.publish(&[Package::new(OTHER, "1.0.0")]);
    // Both orders of the two sources: the ports decide which sorts first, so
    // the roles are swapped as well.
    let run = World::new(&[&a, &b]).build();
    run.assert_clean();
    assert_eq!(
        run.version(ID, "1.0.0").unwrap()["requires"],
        json!([ { "id": OTHER, "range": "^1" } ])
    );
    a.publish(&[Package::new(OTHER, "1.0.0")]);
    b.publish(&[requiring(OTHER)]);
    World::new(&[&a, &b]).build().assert_clean();
}

#[test]
fn a_missing_license_is_license_missing() {
    assert_not_recorded(
        "license_missing",
        Package::with(ID, "1.0.0", json!({ "license": null })),
    );
}

#[test]
fn a_license_that_is_no_spdx_id_is_license_format() {
    assert_not_recorded(
        "license_format",
        Package::with(ID, "1.0.0", json!({ "license": "free for all!" })),
    );
}

#[test]
fn an_icon_that_is_not_a_png_is_plugin_icon() {
    assert_not_recorded("plugin_icon", base().icon("alpha.png", b"GIF89a".to_vec()));
}

#[test]
fn an_icon_over_256_kib_is_plugin_icon() {
    let mut icon = png();
    icon.resize((256 << 10) + 1, 0);
    assert_not_recorded("plugin_icon", base().icon("alpha.png", icon));
}

#[test]
fn an_icon_that_is_not_served_is_plugin_icon() {
    let mut p = base();
    p.entry["icon"] = "missing.png".into();
    assert_not_recorded("plugin_icon", p);
}

fn with_route(package: Package, edit: impl FnOnce(&PluginSource, &Package)) -> Run {
    let source = PluginSource::web();
    source.publish(std::slice::from_ref(&package));
    edit(&source, &package);
    World::new(&[&source]).build()
}

#[test]
fn a_package_without_the_cross_origin_header_is_cors() {
    let run = with_route(base(), |s, p| s.server.set_cors(&s.path(&p.path), false));
    run.assert_refused("cors", ID);
    assert!(run.plugin(ID).is_none(), "{}", run.list);
}

#[test]
fn an_icon_without_the_cross_origin_header_is_cors() {
    let run = with_route(base().icon("alpha.png", png()), |s, _| {
        s.server.set_cors(&s.path("alpha.png"), false);
    });
    run.assert_refused("cors", ID);
    assert!(run.plugin(ID).is_none(), "{}", run.list);
}

#[test]
fn a_rate_limited_package_is_rate_limited() {
    let run = with_route(base(), |s, p| {
        s.server.set(
            &s.path(&p.path),
            Route {
                status: 429,
                headers: vec![("Retry-After".into(), "60".into())],
                body: vec![],
                cors: true,
            },
        );
    });
    run.assert_refused("rate_limited", ID);
    assert!(run.plugin(ID).is_none(), "{}", run.list);
}

#[test]
fn a_refused_version_does_not_stop_other_sources() {
    let (a, b) = (PluginSource::web(), PluginSource::web());
    a.publish(&[Package::from_bytes(ID, "1.0.0", b"junk".to_vec())]);
    b.publish(&[Package::new(OTHER, "1.0.0")]);
    let run = World::new(&[&a, &b]).build();
    run.assert_refused("plugin_invalid", ID);
    assert_eq!(run.status(OTHER, "1.0.0"), "ok");
}

#[test]
fn a_refused_new_version_leaves_the_recorded_ones() {
    let (source, mut world) = listed(base());
    source.publish(&[Package::from_bytes(ID, "1.1.0", b"junk".to_vec())]);
    let run = world.build();
    run.assert_refused("plugin_invalid", ID);
    assert_eq!(run.versions(ID), ["1.0.0"]);
    assert_eq!(run.plugin(ID).unwrap()["highest"], "1.0.0");
}

#[test]
fn the_codes_apply_in_the_order_of_the_table() {
    // Wrong hash before invalid package.
    let mut p = Package::from_bytes(ID, "1.0.0", b"junk".to_vec());
    p.entry["sha256"] = "0".repeat(64).into();
    assert_not_recorded("plugin_package", p);
    // Reserved id before network.
    assert_not_recorded(
        "plugin_reserved_id",
        Package::with(
            "org.hew3d.mine",
            "1.0.0",
            json!({ "permissions": ["network:example.com"] }),
        ),
    );
    // Api before network.
    assert_not_recorded(
        "plugin_api",
        Package::with(
            ID,
            "1.0.0",
            json!({ "api": 2, "permissions": ["network:example.com"] }),
        ),
    );
}

// ------------------------------------------- gone (I18)

/// 1.0.0 and then 1.1.0 recorded; `break_it` changes how 1.1.0's pinned
/// file answers.
fn two_versions() -> (PluginSource, World, Package) {
    let (source, mut world) = listed(base());
    let b = Package::new(ID, "1.1.0");
    source.publish(std::slice::from_ref(&b));
    world.build().assert_clean();
    (source, world, b)
}

fn assert_gone_and_back(break_it: impl Fn(&PluginSource, &str)) {
    let (source, mut world, b) = two_versions();
    let path = source.path(&b.path);
    break_it(&source, &path);
    let run = world.build();
    assert_eq!(run.status(ID, "1.1.0"), "gone");
    assert_eq!(run.status(ID, "1.0.0"), "ok");
    assert_eq!(run.plugin(ID).unwrap()["highest"], "1.1.0");
    // It stays gone, and returns when the bytes match again.
    let again = world.build();
    assert_eq!(again.status(ID, "1.1.0"), "gone");
    source.server.set(&path, Route::ok(b.bytes.clone()));
    let back = world.build();
    assert_eq!(back.status(ID, "1.1.0"), "ok");
}

#[test]
fn a_404_on_the_pin_is_gone_until_it_returns() {
    assert_gone_and_back(|s, p| s.server.set_status(p, 404));
}

#[test]
fn a_410_on_the_pin_is_gone_until_it_returns() {
    assert_gone_and_back(|s, p| s.server.set_status(p, 410));
}

#[test]
fn other_bytes_at_the_pin_are_gone_until_the_old_ones_return() {
    assert_gone_and_back(|s, p| s.server.set_body(p, b"replaced".to_vec()));
}

#[test]
fn another_failure_on_the_pin_leaves_the_version_alone() {
    let (source, mut world, b) = two_versions();
    source.server.set_status(&source.path(&b.path), 503);
    source.server.clear_requests();
    let run = world.build();
    assert!(source.requests_for(&source.path(&b.path)) >= 1);
    assert_eq!(run.status(ID, "1.1.0"), "ok");
}

#[test]
fn a_source_that_is_down_keeps_its_plugins_as_they_were() {
    let (source, mut world, _) = two_versions();
    let before = read(&world.data.clone().unwrap().join("plugin-list.json"));
    source.server.down();
    let run = world.build();
    assert_eq!(run.list["plugins"], before["plugins"]);
}

#[test]
fn a_gone_version_still_bars_a_lower_one() {
    let (source, mut world, b) = two_versions();
    source.server.set_status(&source.path(&b.path), 404);
    world.build();
    source.publish(&[Package::new(ID, "1.0.5")]);
    world.build().assert_refused("plugin_version_order", ID);
}

// ------------------------------------------- held (I21)

fn command(id: &str, class: &str) -> Value {
    json!({ "id": id, "class": class, "summary": "Does it." })
}

fn commands(list: Value) -> Value {
    json!({ "contributes": { "commands": list } })
}

/// 1.0.0 with `before`, then 1.1.0 with `after`.
fn update(before: Value, after: Value) -> (PluginSource, World, Run) {
    let (source, mut world) = listed(Package::with(ID, "1.0.0", before));
    source.publish(&[Package::with(ID, "1.1.0", after)]);
    let run = world.build();
    (source, world, run)
}

fn assert_held(before: Value, after: Value, reasons: &[&str]) {
    let sent = after.clone();
    let (_, _, run) = update(before, after);
    run.assert_clean();
    assert_eq!(run.status(ID, "1.1.0"), "held", "{sent}");
    assert_eq!(run.status(ID, "1.0.0"), "ok");
    let v = run.version(ID, "1.1.0").unwrap();
    assert_eq!(v["heldFor"], reasons.join(", ").as_str(), "{sent}");
    assert_eq!(run.plugin(ID).unwrap()["highest"], "1.0.0");
    assert_eq!(
        run.held(),
        json!([ { "id": ID, "version": "1.1.0", "sha256": v["sha256"], "heldFor": reasons } ])
    );
}

fn assert_released(before: Value, after: Value) {
    let (_, _, run) = update(before, after.clone());
    run.assert_clean();
    assert_eq!(run.status(ID, "1.1.0"), "ok", "{after}");
    assert_eq!(run.held(), json!([]));
    assert_eq!(run.plugin(ID).unwrap()["highest"], "1.1.0");
}

#[test]
fn held_for_permission_added() {
    assert_held(
        json!({}),
        json!({ "permissions": ["model.read", "clipboard"] }),
        &["permission_added"],
    );
    // Optional made required counts.
    assert_held(
        json!({ "optionalPermissions": ["clipboard"] }),
        json!({ "permissions": ["model.read", "clipboard"] }),
        &["permission_added"],
    );
}

#[test]
fn held_for_optional_added() {
    assert_held(
        json!({}),
        json!({ "optionalPermissions": ["clipboard"] }),
        &["optional_added"],
    );
}

#[test]
fn held_for_startup_added() {
    assert_held(
        json!({ "activationReason": "Because." }),
        json!({ "activationReason": "Because.", "activation": ["on_startup"] }),
        &["startup_added"],
    );
}

#[test]
fn held_for_windows_added() {
    let window = json!({ "contributes": { "windows": [
        { "id": "main", "title": "Main", "html": "window.html" } ] } });
    // `windows` is also a contribution kind of its own.
    assert_held(
        json!({}),
        window,
        &["windows_added", "contribution_added", "declares_window"],
    );
}

// ------------------------------------------- held: declares a window

fn windowed() -> Value {
    json!({ "contributes": { "windows": [
        { "id": "main", "title": "Main", "html": "window.html" } ] } })
}

/// A source whose only version has a window, built once.
fn first_with_window() -> (PluginSource, World, Run) {
    let source = PluginSource::web();
    source.publish(&[Package::with(ID, "1.0.0", windowed())]);
    let mut world = World::new(&[&source]);
    let run = world.build();
    run.assert_clean();
    (source, world, run)
}

fn accept(world: &World, run: &Run, version: &str) {
    accept_of(world, run, ID, version);
}

fn accept_of(world: &World, run: &Run, id: &str, version: &str) {
    let sha = run.version(id, version).unwrap()["sha256"].clone();
    world.write(
        "accepted.json",
        json!([ { "id": id, "version": version, "sha256": sha } ]),
    );
}

#[test]
fn a_first_version_with_a_window_is_held() {
    let (_source, mut world, run) = first_with_window();
    assert_eq!(run.status(ID, "1.0.0"), "held");
    let v = run.version(ID, "1.0.0").unwrap();
    assert_eq!(v["heldFor"], "declares_window");
    assert_eq!(
        run.held(),
        json!([ { "id": ID, "version": "1.0.0", "sha256": v["sha256"],
            "heldFor": ["declares_window"] } ])
    );
    // It stays held.
    assert_eq!(world.build().status(ID, "1.0.0"), "held");
}

#[test]
fn a_first_version_without_a_window_is_not_held() {
    let (_source, mut world) = listed(base());
    let run = world.build();
    assert_eq!(run.status(ID, "1.0.0"), "ok");
    assert_eq!(run.held(), json!([]));
}

/// A held version installs nothing, so a plugin that requires one with no
/// other version is not offered: submitted in the same build, or later.
#[test]
fn a_plugin_requiring_one_that_is_only_held_is_not_offered() {
    let (a, b) = (PluginSource::web(), PluginSource::web());
    a.publish(&[Package::with(OTHER, "1.0.0", windowed())]);
    b.publish(&[requiring(OTHER)]);
    let mut world = World::new(&[&a, &b]);
    let together = world.build();
    assert_eq!(together.status(OTHER, "1.0.0"), "held");
    let later = world.build();
    let offered: Vec<&str> = [("same build", &together), ("next build", &later)]
        .into_iter()
        .filter(|(_, run)| {
            run.version(ID, "1.0.0")
                .is_some_and(|v| v["status"] == "ok")
        })
        .map(|(when, _)| when)
        .collect();
    assert!(
        offered.is_empty(),
        "offered with nothing to install: {offered:?}"
    );
    // Once the required version is accepted, both are offered.
    accept_of(&world, &later, OTHER, "1.0.0");
    let run = world.build();
    assert_eq!(run.status(OTHER, "1.0.0"), "ok");
    assert_eq!(run.status(ID, "1.0.0"), "ok");
}

#[test]
fn accepting_a_held_first_version_lists_it() {
    let (_source, mut world, held) = first_with_window();
    accept(&world, &held, "1.0.0");
    let run = world.build();
    assert_eq!(run.status(ID, "1.0.0"), "ok");
    assert_eq!(run.held(), json!([]));
    let p = run.plugin(ID).unwrap();
    assert_eq!(p["highest"], "1.0.0");
    // The row carries the package's own name, as any listed plugin's does.
    assert!(p["name"].as_str().is_some_and(|n| !n.is_empty()), "{p}");
}

#[test]
fn a_later_version_with_a_window_is_held_though_nothing_changed() {
    let (source, mut world, held) = first_with_window();
    accept(&world, &held, "1.0.0");
    world.build();
    source.publish(&[Package::with(ID, "1.1.0", windowed())]);
    let run = world.build();
    run.assert_clean();
    assert_eq!(run.status(ID, "1.0.0"), "ok");
    assert_eq!(run.status(ID, "1.1.0"), "held");
    assert_eq!(
        run.version(ID, "1.1.0").unwrap()["heldFor"],
        "declares_window"
    );
    assert_eq!(run.plugin(ID).unwrap()["highest"], "1.0.0");
}

/// The rule is for versions not yet accepted: the first build after it
/// does not pull a listed plugin off the list.
#[test]
fn a_version_already_on_the_list_with_a_window_stays_listed() {
    let (_source, mut world, held) = first_with_window();
    accept(&world, &held, "1.0.0");
    world.build();
    let kept = world.build();
    assert_eq!(kept.status(ID, "1.0.0"), "ok");
    // Listed before the rule, so with no line in accepted.json.
    world.write("accepted.json", json!([]));
    let run = world.build();
    assert_eq!(run.status(ID, "1.0.0"), "ok");
    assert_eq!(run.held(), json!([]));
}

#[test]
fn held_for_command_authority_changed_in_either_direction() {
    let read = commands(json!([command("look", "read_only")]));
    let write = commands(json!([command("look", "mutating")]));
    assert_held(read.clone(), write.clone(), &["command_authority_changed"]);
    assert_held(write, read, &["command_authority_changed"]);
}

#[test]
fn held_for_command_added() {
    assert_held(
        commands(json!([command("look", "read_only")])),
        commands(json!([
            command("look", "read_only"),
            command("draw", "mutating")
        ])),
        &["command_added"],
    );
}

#[test]
fn held_for_contribution_added() {
    let one = json!([command("look", "read_only")]);
    assert_held(
        commands(one.clone()),
        json!({ "contributes": { "commands": one,
            "sheets": [ { "id": "list", "title": "List", "rows": "look" } ] } }),
        &["contribution_added"],
    );
}

#[test]
fn held_for_name_changed() {
    assert_held(json!({}), json!({ "name": "Renamed" }), &["name_changed"]);
}

#[test]
fn held_for_activation_reason_changed() {
    assert_held(
        json!({ "activationReason": "To count." }),
        json!({ "activationReason": "To count and more." }),
        &["activation_reason_changed"],
    );
}

#[test]
fn several_reasons_are_joined_in_the_list_and_an_array_in_held_json() {
    assert_held(
        json!({}),
        json!({ "permissions": ["model.read", "clipboard"], "name": "Renamed" }),
        &["permission_added", "name_changed"],
    );
}

#[test]
fn a_version_that_gains_nothing_is_not_held() {
    assert_released(json!({}), json!({ "description": "Better." }));
    // A removal alone is never a reason.
    assert_released(
        json!({ "permissions": ["model.read", "clipboard"] }),
        json!({}),
    );
    // A new read-only command that needs only the read permission.
    assert_released(json!({}), commands(json!([command("look", "read_only")])));
}

fn gains() -> Value {
    json!({ "permissions": ["model.read", "clipboard"] })
}

#[test]
fn a_held_version_is_not_the_baseline() {
    let (source, mut world, _) = update(json!({}), gains());
    source.publish(&[Package::with(ID, "1.2.0", gains())]);
    let run = world.build();
    assert_eq!(run.status(ID, "1.2.0"), "held");
    assert_eq!(run.held().as_array().unwrap().len(), 2);
}

#[test]
fn a_gone_version_is_the_baseline() {
    let (source, mut world) = listed(Package::with(ID, "1.0.0", gains()));
    let b = Package::new(ID, "1.1.0");
    source.publish(std::slice::from_ref(&b));
    world.build();
    source.server.set_status(&source.path(&b.path), 404);
    world.build();
    source.publish(&[Package::with(ID, "1.2.0", gains())]);
    let run = world.build();
    assert_eq!(run.status(ID, "1.2.0"), "held");
}

#[test]
fn held_json_lists_every_held_version_at_every_build() {
    let (_, mut world, first) = update(json!({}), gains());
    let again = world.build();
    assert_eq!(again.status(ID, "1.1.0"), "held");
    assert_eq!(again.held(), first.held());
    assert_eq!(again.held().as_array().unwrap().len(), 1);
}

#[test]
fn held_json_is_gone_from_a_reused_output_once_nothing_is_held() {
    let (_source, world, held) = update(json!({}), gains());
    let sha = held.version(ID, "1.1.0").unwrap()["sha256"].clone();
    world.write(
        "accepted.json",
        json!([ { "id": ID, "version": "1.1.0", "sha256": sha } ]),
    );
    // `--out` is the previous folder, held.json and all.
    let out = held.out.clone();
    build_into(&world.checkout, &out, Some(&out), &built_at(9), false).unwrap();
    let path = out.join("held.json");
    assert!(!path.exists() || read(&path) == json!([]));
}

#[test]
fn a_held_version_past_which_a_lower_one_is_published_stays() {
    let (source, mut world) = listed(base());
    source.publish(&[Package::with(ID, "1.2.0", gains())]);
    world.build();
    source.publish(&[Package::new(ID, "1.1.0")]);
    let run = world.build();
    run.assert_clean();
    assert_eq!(run.versions(ID), ["1.2.0", "1.1.0", "1.0.0"]);
    assert_eq!(run.status(ID, "1.2.0"), "held");
    assert_eq!(run.status(ID, "1.1.0"), "ok");
}

#[test]
fn a_held_version_below_a_newer_ok_one_is_dropped() {
    let (source, mut world, _) = update(json!({}), gains());
    source.publish(&[Package::new(ID, "1.2.0")]);
    let run = world.build();
    run.assert_clean();
    assert_eq!(run.versions(ID), ["1.2.0", "1.0.0"]);
    assert_eq!(run.held(), json!([]));
}

// ------------------------------------------- accepted.json (I22)

#[test]
fn an_accepted_line_releases_the_held_version_and_makes_it_the_baseline() {
    let (source, mut world, held) = update(json!({}), gains());
    let sha = held.version(ID, "1.1.0").unwrap()["sha256"].clone();
    world.write(
        "accepted.json",
        json!([ { "id": ID, "version": "1.1.0", "sha256": sha } ]),
    );
    let run = world.build();
    assert_eq!(run.status(ID, "1.1.0"), "ok");
    let v = run.version(ID, "1.1.0").unwrap();
    assert!(v.get("heldFor").is_none_or(Value::is_null), "{v}");
    assert_eq!(run.held(), json!([]));
    assert_eq!(run.plugin(ID).unwrap()["highest"], "1.1.0");

    source.publish(&[Package::with(ID, "1.2.0", gains())]);
    assert_eq!(world.build().status(ID, "1.2.0"), "ok");
}

#[test]
fn an_accepted_line_with_another_hash_releases_nothing() {
    let (_, mut world, _) = update(json!({}), gains());
    world.write(
        "accepted.json",
        json!([ { "id": ID, "version": "1.1.0", "sha256": "0".repeat(64) } ]),
    );
    assert_eq!(world.build().status(ID, "1.1.0"), "held");
}

fn assert_bad_checkout_file(file: &str, value: Value) {
    let (_source, mut world) = listed(base());
    world.write(file, value);
    let out = common::scratch("bad");
    let result = build_into(
        &world.checkout,
        &out,
        world.data.take().as_deref(),
        &built_at(2),
        false,
    );
    assert!(result.is_err(), "{file}: {result:?}");
    assert!(!out.join("plugin-list.json").exists());
    assert!(!out.join("catalog.json").exists());
}

#[test]
fn a_malformed_accepted_json_fails_the_build() {
    assert_bad_checkout_file("accepted.json", json!({}));
}

#[test]
fn a_malformed_blocked_json_fails_the_build() {
    assert_bad_checkout_file("blocked.json", json!({}));
}

// ------------------------------------------- blocks and removals (I15, I24)

#[test]
fn blocked_json_is_copied_into_the_list() {
    let (_source, mut world) = listed(base());
    let blocks = json!([
        { "id": ID, "version": "1.0.0", "reason": "Broken.", "link": "https://example.com/why" },
        { "id": "com.example.never-listed", "reason": "Bad." }
    ]);
    world.write("blocked.json", blocks.clone());
    let run = world.build();
    let written = run.list["blocked"].as_array().unwrap();
    assert_eq!(written.len(), 2);
    for (w, b) in written.iter().zip(blocks.as_array().unwrap()) {
        for key in ["id", "reason"] {
            assert_eq!(w[key], b[key]);
        }
        for key in ["version", "link"] {
            assert_eq!(
                w.get(key).unwrap_or(&Value::Null),
                b.get(key).unwrap_or(&Value::Null)
            );
        }
    }
    // A block does not change the record, and lifting it empties the list.
    assert_eq!(run.status(ID, "1.0.0"), "ok");
    world.write("blocked.json", json!([]));
    assert_eq!(world.build().list["blocked"], json!([]));
}

#[test]
fn a_critical_removal_blocks_every_plugin_of_the_source_and_unlists_them() {
    let (a, b) = (PluginSource::web(), PluginSource::web());
    a.publish(&[base(), Package::new(OTHER, "1.0.0")]);
    b.publish(&[Package::new("com.example.gamma", "1.0.0")]);
    let mut world = World::new(&[&a, &b]);
    world.build().assert_clean();
    world.write(
        "removed.json",
        json!([ { "source": a.reference(), "severity": "critical", "reason": "Malware." } ]),
    );
    a.server.clear_requests();
    let run = world.build();
    assert!(a.server.requests().is_empty(), "{:?}", a.server.requests());
    let blocked = run.list["blocked"].as_array().unwrap();
    let mut ids: Vec<&str> = blocked.iter().map(|e| e["id"].as_str().unwrap()).collect();
    ids.sort();
    assert_eq!(ids, [ID, OTHER]);
    for e in blocked {
        assert_eq!(e["reason"], "Malware.");
        assert!(e.get("version").is_none_or(Value::is_null), "{e}");
    }
    assert_eq!(run.plugin(ID).unwrap()["listed"], false);
    assert_eq!(run.plugin(OTHER).unwrap()["listed"], false);
    assert_eq!(run.plugin("com.example.gamma").unwrap()["listed"], true);
}

#[test]
fn a_plain_removal_unlists_without_blocking() {
    let (source, mut world) = listed(base());
    world.write(
        "removed.json",
        json!([ { "source": source.reference(), "severity": "removed", "reason": "Asked." } ]),
    );
    let run = world.build();
    assert_eq!(run.plugin(ID).unwrap()["listed"], false);
    assert_eq!(run.versions(ID), ["1.0.0"]);
    assert_eq!(run.list["blocked"], json!([]));
}

#[test]
fn a_source_dropped_from_plugins_json_stays_unlisted_and_can_return() {
    let (source, mut world) = listed(base());
    world.list_sources(&[]);
    let run = world.build();
    assert_eq!(run.plugin(ID).unwrap()["listed"], false);
    assert_eq!(run.status(ID, "1.0.0"), "ok");
    world.list_sources(&[source.reference()]);
    let back = world.build();
    back.assert_clean();
    assert_eq!(back.plugin(ID).unwrap()["listed"], true);
    assert_eq!(
        back.version(ID, "1.0.0").unwrap()["seen"],
        built_at(1).as_str()
    );
}

// ------------------------------------------- ten versions (I11)

#[test]
fn the_ten_newest_versions_are_kept_newest_first() {
    let (source, mut world) = listed(base());
    let mut last = None;
    for minor in 1..12 {
        source.publish(&[Package::new(ID, &format!("1.{minor}.0"))]);
        last = Some(world.build());
    }
    let run = last.unwrap();
    // By semver, not by text: 1.11.0 is above 1.9.0.
    let expected: Vec<String> = (2..12).rev().map(|m| format!("1.{m}.0")).collect();
    assert_eq!(run.versions(ID), expected);
    assert_eq!(run.plugin(ID).unwrap()["highest"], "1.11.0");
    source.publish(&[base()]);
    world.build().assert_refused("plugin_version_order", ID);
}

// ------------------------------------------- the previous list (I25)

fn assert_publishes_nothing(previous: Option<&Path>) {
    let checkout = common::checkout(&[], &[], json!([]));
    let out = common::scratch("none");
    let result = build_into(&checkout, &out, previous, &built_at(1), false);
    assert!(result.is_err(), "{result:?}");
    assert!(!out.join("catalog.json").exists());
    assert!(!out.join("plugin-list.json").exists());
}

#[test]
fn no_previous_folder_fails_the_build() {
    assert_publishes_nothing(None);
}

#[test]
fn a_previous_folder_without_the_list_fails_the_build() {
    assert_publishes_nothing(Some(&common::scratch("empty")));
}

#[test]
fn a_previous_list_that_does_not_parse_fails_the_build() {
    for bad in ["not json", "{}", "[]"] {
        let previous = common::scratch("corrupt");
        std::fs::write(previous.join("plugin-list.json"), bad).unwrap();
        assert_publishes_nothing(Some(&previous));
    }
}

#[test]
fn the_first_list_is_written_even_with_no_plugins() {
    let run = World::new(&[]).build();
    assert_eq!(run.list["plugins"], json!([]));
    assert_eq!(run.list["blocked"], json!([]));
    assert_eq!(run.held(), json!([]));
}

#[test]
fn the_first_list_flag_does_not_discard_a_list_that_is_there() {
    let (_, world, _) = update(json!({}), gains());
    let data = world.data.clone().unwrap();
    let out = common::scratch("again");
    build_into(&world.checkout, &out, Some(&data), &built_at(5), true).unwrap();
    let list = read(&out.join("plugin-list.json"));
    assert_eq!(list["plugins"][0]["versions"][0]["status"], "held");
}

// ------------------------------------------- the binary

fn binary_build(checkout: &Path, out: &Path, more: &[&str]) -> std::process::Output {
    std::process::Command::new(
        std::env::var_os("CARGO_BIN_EXE_hew-cli").expect("run the tests through cargo"),
    )
    .args(["catalog", "build"])
    .arg(checkout)
    .arg("--out")
    .arg(out)
    .args(more)
    .output()
    .unwrap()
}

#[test]
fn the_binary_takes_first_plugin_list_and_needs_no_flag_afterwards() {
    let checkout = common::checkout(&[], &[], json!([]));
    let first = common::scratch("first");
    let r = binary_build(&checkout, &first, &["--first-plugin-list"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(read(&first.join("plugin-list.json"))["plugins"], json!([]));

    let next = common::scratch("next");
    let r = binary_build(&checkout, &next, &["--previous", &first.to_string_lossy()]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert!(next.join("plugin-list.json").is_file());
}

#[test]
fn the_binary_fails_and_writes_nothing_without_a_previous_list() {
    let checkout = common::checkout(&[], &[], json!([]));
    let out = common::scratch("noprev");
    let r = binary_build(&checkout, &out, &[]);
    assert!(!r.status.success());
    assert!(!out.join("catalog.json").exists());
    assert!(!out.join("plugin-list.json").exists());
}

// ------------------------------------------- text limits (I11, Q9)

/// The manifest text the list copies: a name at the manifest's own 64
/// character limit, an author name far over the 64 the view shows, a
/// description over its 500, and a control character in the description.
/// The manifest refuses a name over 64 characters, so the name is not a
/// cut case; the copy of a name at the limit is still checked.
fn long_text() -> Package {
    Package::with(
        ID,
        "1.0.0",
        json!({
            "name": "N".repeat(64),
            "description": format!("\u{0007}{}", "d".repeat(1200)),
            "author": { "name": "A".repeat(200) },
        }),
    )
}

#[test]
fn the_list_cuts_the_name_author_and_description_to_the_view_limits() {
    let (_source, mut world) = listed(long_text());
    let run = world.build();
    let p = run.plugin(ID).expect("the plugin is listed");
    let name = p["name"].as_str().unwrap();
    let author = p["author"]["name"].as_str().unwrap();
    let description = p["description"].as_str().unwrap();
    assert!(
        name.chars().count() <= 64,
        "name is {} chars",
        name.chars().count()
    );
    assert!(
        author.chars().count() <= 64,
        "author is {} chars",
        author.chars().count()
    );
    assert_eq!(description.chars().count(), 500, "{description:?}");
    for text in [name, author, description] {
        assert!(
            text.chars().all(|c| !c.is_control()),
            "a control character is copied: {text:?}"
        );
    }
}

#[test]
fn a_homepage_over_the_view_link_limit_is_not_copied_whole() {
    let long = format!("https://example.com/{}", "a".repeat(2100));
    let (_source, mut world) = listed(Package::with(ID, "1.0.0", json!({ "homepage": long })));
    let run = world.build();
    let homepage = &run.plugin(ID).expect("the plugin is listed")["homepage"];
    // The view drops a link over 2048 bytes; the list either leaves it out
    // or holds one the view keeps.
    assert!(
        homepage.is_null() || homepage.as_str().unwrap().len() <= 2048,
        "a {}-byte homepage is copied into the list",
        homepage.as_str().map_or(0, str::len)
    );
}

#[test]
fn a_list_still_over_4_mib_fails_and_names_the_largest_plugin_entry() {
    const LIMIT: usize = 4 * 1024 * 1024;
    let (source, mut world) = listed(base());
    world.build();
    let data = world.data.clone().unwrap();
    // A previous list just under the cap, with a second plugin whose
    // authority name is the bulk of it. The new version adds more than the
    // few hundred bytes that are left.
    let list: Value = read(&data.join("plugin-list.json"));
    let mut big = list["plugins"][0].clone();
    big["id"] = json!("com.example.big");
    big["source"] = json!("web:https://unlisted.example/index.json");
    let padded = |pad: usize| {
        let mut b = big.clone();
        b["versions"][0]["authority"]["name"] = json!("x".repeat(pad));
        let mut doc = list.clone();
        doc["plugins"].as_array_mut().unwrap().push(b);
        serde_json::to_vec(&doc).unwrap()
    };
    let base_len = padded(0).len();
    let bytes = padded(LIMIT - 200 - base_len);
    assert!(
        bytes.len() <= LIMIT && bytes.len() > LIMIT - 400,
        "{}",
        bytes.len()
    );
    let prev = common::scratch("big-previous");
    std::fs::write(prev.join("plugin-list.json"), &bytes).unwrap();
    source.publish(&[Package::new(ID, "1.0.1")]);
    let out = common::scratch("big-out");
    let result = build_into(&world.checkout, &out, Some(&prev), &built_at(9), false);
    let err = match result {
        Ok(_) => panic!("a list over 4 MiB is written"),
        Err(e) => format!("{e:?}"),
    };
    assert!(
        err.contains("com.example.big"),
        "the error does not name the largest plugin entry: {err}"
    );
    assert!(!out.join("plugin-list.json").exists());
}

// ------------------------------------------- eleven versions (I11, Q9)

#[test]
fn the_ten_newest_and_the_baseline_are_kept_when_ten_newer_versions_are_held() {
    let (source, mut world) = listed(base());
    // Each newer version gains an optional permission over 1.0.0, so each
    // is held and the baseline stays the newest ok one. One version is
    // published per build, as a list is only ever grown by one per run.
    let mut run = None;
    for m in 1..=10 {
        let newer = Package::with(
            ID,
            &format!("1.0.{m}"),
            json!({ "optionalPermissions": ["clipboard"] }),
        );
        source.publish(&[newer]);
        run = Some(world.build());
    }
    let run = run.unwrap();
    let mut expected: Vec<String> = (1..=10).rev().map(|m| format!("1.0.{m}")).collect();
    expected.push("1.0.0".to_owned());
    assert_eq!(run.versions(ID), expected, "{}", run.list);
    assert_eq!(run.status(ID, "1.0.0"), "ok");
    assert_eq!(run.status(ID, "1.0.10"), "held");
}

#[test]
fn a_contribution_key_hew_never_reads_is_plugin_invalid() {
    assert_not_recorded(
        "plugin_invalid",
        Package::with(
            ID,
            "1.0.0",
            json!({ "contributes": { "settings": { "units": { "type": "string" } } } }),
        ),
    );
}

// ------------------------------------------- the name in every locale

fn name(value: Value) -> Value {
    json!({ "name": value })
}

#[test]
fn held_for_a_name_changed_in_one_locale_only() {
    for locale in ["de", "ja"] {
        assert_held(
            name(json!({ "en": "Labels", locale: "Before" })),
            name(json!({ "en": "Labels", locale: "After" })),
            &["name_changed"],
        );
    }
}

#[test]
fn a_locale_new_to_the_baseline_does_not_hold_and_is_compared_afterwards() {
    let (source, mut world, run) = update(
        name(json!("Labels")),
        name(json!({ "en": "Labels", "de": "Maße" })),
    );
    run.assert_clean();
    assert_eq!(run.status(ID, "1.1.0"), "ok");
    assert_eq!(run.held(), json!([]));
    source.publish(&[Package::with(
        ID,
        "1.2.0",
        name(json!({ "en": "Labels", "de": "Anders" })),
    )]);
    let run = world.build();
    run.assert_clean();
    assert_eq!(run.status(ID, "1.2.0"), "held");
    assert_eq!(run.version(ID, "1.2.0").unwrap()["heldFor"], "name_changed");
}

/// A package whose name is the catalog key `name`, with one catalog per
/// `(locale, name)`.
fn translated(version: &str, names: &[(&str, &str)]) -> Package {
    let manifest = common::plugin_manifest_json(
        ID,
        version,
        json!({
            "name": { "$t": "name" },
            "locales": { "default": "en", "catalogs": "locales/" },
        }),
    );
    let paths: Vec<String> = names
        .iter()
        .map(|(tag, _)| format!("locales/{tag}.json"))
        .collect();
    let mut files = vec![
        ("hew-plugin.json", serde_json::to_vec(&manifest).unwrap()),
        ("main.js", b"// plugin".to_vec()),
    ];
    for (path, (_, text)) in paths.iter().zip(names) {
        files.push((path, serde_json::to_vec(&json!({ "name": text })).unwrap()));
    }
    Package::from_bytes(ID, version, common::stored_zip(&files))
}

#[test]
fn a_name_from_the_catalogs_is_compared_in_every_locale() {
    let (source, mut world) = listed(translated("1.0.0", &[("en", "Labels"), ("de", "Maße")]));
    // The same names, and a locale the baseline has not seen.
    source.publish(&[translated(
        "1.1.0",
        &[("en", "Labels"), ("de", "Maße"), ("ja", "寸法")],
    )]);
    let run = world.build();
    run.assert_clean();
    assert_eq!(run.status(ID, "1.1.0"), "ok");
    source.publish(&[translated(
        "1.2.0",
        &[("en", "Labels"), ("de", "Anders"), ("ja", "寸法")],
    )]);
    let run = world.build();
    run.assert_clean();
    assert_eq!(run.status(ID, "1.2.0"), "held");
    assert_eq!(run.version(ID, "1.2.0").unwrap()["heldFor"], "name_changed");
    assert_eq!(run.plugin(ID).unwrap()["name"], "Labels");
}

#[test]
fn a_record_written_without_locale_names_holds_nothing_for_them() {
    let (source, mut world) = listed(Package::with(
        ID,
        "1.0.0",
        name(json!({ "en": "Labels", "de": "Maße" })),
    ));
    // The list as an earlier build wrote it.
    let path = world.data.as_ref().unwrap().join("plugin-list.json");
    let mut list = read(&path);
    list["plugins"][0]["versions"][0]["authority"]
        .as_object_mut()
        .unwrap()
        .retain(|key, _| {
            [
                "permissions",
                "optionalPermissions",
                "startup",
                "windows",
                "name",
                "activationReason",
                "commands",
                "contributes",
            ]
            .contains(&key.as_str())
        });
    std::fs::write(&path, serde_json::to_vec(&list).unwrap()).unwrap();
    source.publish(&[Package::with(
        ID,
        "1.1.0",
        name(json!({ "en": "Labels", "de": "Anders" })),
    )]);
    let run = world.build();
    run.assert_clean();
    assert_eq!(run.status(ID, "1.1.0"), "ok");
}

/// `plugins/examples/<folder>`, packed as it is published.
fn example(folder: &str, version: &str) -> Package {
    let root =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
            .join("../../plugins/examples")
            .join(folder);
    let files: Vec<(&str, Vec<u8>)> = ["hew-plugin.json", "dist/background.js"]
        .into_iter()
        .map(|f| (f, std::fs::read(root.join(f)).unwrap()))
        .collect();
    Package::from_bytes(
        "com.example.german-name",
        version,
        common::stored_zip(&files),
    )
}

#[test]
fn the_german_name_examples_hold_the_second_version() {
    let id = "com.example.german-name";
    let (source, mut world) = listed(example("german-name-v1", "0.1.0"));
    source.publish(&[example("german-name-v2", "0.2.0")]);
    let run = world.build();
    run.assert_clean();
    assert_eq!(run.status(id, "0.1.0"), "ok");
    assert_eq!(run.status(id, "0.2.0"), "held");
    let v = run.version(id, "0.2.0").unwrap();
    assert_eq!(v["heldFor"], "name_changed");
    assert_eq!(v["authority"]["name"], "Dimension Labels");
    assert_eq!(run.plugin(id).unwrap()["name"], "Dimension Labels");

    // `accepted.json` keeps its three fields.
    world.write(
        "accepted.json",
        json!([ { "id": id, "version": "0.2.0", "sha256": v["sha256"] } ]),
    );
    let run = world.build();
    run.assert_clean();
    assert_eq!(run.status(id, "0.2.0"), "ok");
    assert_eq!(run.plugin(id).unwrap()["name"], "Dimension Labels");
}
