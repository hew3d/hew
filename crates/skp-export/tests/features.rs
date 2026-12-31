//! The post-2017 features of a 2026-container file survive an edit in Hew:
//! layer folders and page extras are keyed by layer and scene index, so a
//! deleted tag or scene must not leave them pointing at the wrong record.

use kernel::{Document, GeoReference, Material, Pbr, Rgba8};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::Model;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures/2027")
        .join(name),
    )
    .unwrap()
}

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    (doc, src)
}

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn folder_layers(m: &Model) -> Vec<(String, Vec<String>)> {
    m.features
        .layer_folders
        .iter()
        .map(|f| {
            (
                f.name.clone(),
                f.layers.iter().map(|&i| m.layers[i].name.clone()).collect(),
            )
        })
        .collect()
}

#[test]
fn an_unchanged_save_keeps_the_layer_folders() {
    let bytes = fixture("f-layer-folder.skp");
    let before = folder_layers(&Model::parse(&bytes).unwrap());
    let (doc, src) = open(&bytes);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(folder_layers(&after), before);
}

#[test]
fn a_deleted_tag_leaves_the_folders_on_the_right_layers() {
    let bytes = fixture("f-layer-folder.skp");
    let before = folder_layers(&Model::parse(&bytes).unwrap());
    let (mut doc, src) = open(&bytes);
    // (The layer InA is the tag Folder A / InA since layer folders open
    // as tag paths.)
    doc.delete_tag(&[String::from("Folder A"), String::from("InA")])
        .unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    let want: Vec<_> = before
        .into_iter()
        .map(|(n, ls)| (n, ls.into_iter().filter(|l| l != "InA").collect::<Vec<_>>()))
        .collect();
    assert_eq!(folder_layers(&after), want);
}

#[test]
fn a_deleted_scene_leaves_the_page_extras_on_the_right_scenes() {
    let bytes = fixture("g-page-folders.skp");
    let m0 = Model::parse(&bytes).unwrap();
    let names = |m: &Model, s: &[(usize, skpwright::PageExtras)]| {
        s.iter()
            .map(|(i, e)| (m.scenes[*i].name.clone(), e.hidden_layer_folders.clone()))
            .collect::<Vec<_>>()
    };
    let before = names(&m0, &m0.features.scene_pages);
    assert!(!before.is_empty());
    let (mut doc, src) = open(&bytes);
    let first = doc.scenes().first().map(|s| s.sid).expect("a scene");
    doc.remove_scene(first).unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m1 = Model::parse(&saved.export.bytes).unwrap();
    let gone = m0.scenes[0].name.clone();
    let want: Vec<_> = before.into_iter().filter(|(n, _)| *n != gone).collect();
    assert_eq!(names(&m1, &m1.features.scene_pages), want);
}

fn path(segs: &[&str]) -> Vec<String> {
    segs.iter().map(|s| s.to_string()).collect()
}

fn tags(doc: &Document) -> Vec<(Vec<String>, bool)> {
    doc.tag_meta().map(|(p, h)| (p.to_vec(), h)).collect()
}

fn folder_tree(m: &Model) -> Vec<(String, bool, Vec<String>, usize)> {
    fn walk(
        m: &Model,
        list: &[skpwright::LayerFolder],
        out: &mut Vec<(String, bool, Vec<String>, usize)>,
    ) {
        for f in list {
            out.push((
                f.name.clone(),
                f.hidden,
                f.layers.iter().map(|&i| m.layers[i].name.clone()).collect(),
                f.folders.len(),
            ));
            walk(m, &f.folders, out);
        }
    }
    let mut out = Vec::new();
    walk(m, &m.features.layer_folders, &mut out);
    out
}

#[test]
fn layer_folders_open_as_nested_tag_paths() {
    let (doc, _) = open(&fixture("f-layer-folder.skp"));
    let t = tags(&doc);
    // A layer in a folder takes the folders' names before its own; a
    // layer in none stays top level; a hidden folder is a hidden tag
    // (hiding its subtree), a visible one needs no tag of its own.
    assert!(t.contains(&(path(&["Folder A", "InA"]), false)), "{t:?}");
    assert!(t.contains(&(path(&["Folder A", "Sub B", "InB"]), false)));
    assert!(t.contains(&(path(&["Folder A", "Sub B"]), true)));
    assert!(t.contains(&(path(&["Loose"]), false)));
    assert!(!t.iter().any(|(p, _)| p == &path(&["InA"])));
}

#[test]
fn an_empty_hidden_folder_opens_as_a_hidden_tag() {
    let (doc, _) = open(&fixture("k-folder-hidden.skp"));
    assert_eq!(tags(&doc), vec![(path(&["F"]), true)]);
}

#[test]
fn an_unchanged_save_keeps_empty_and_hidden_folders() {
    for name in [
        "k-folder-hidden.skp",
        "f-layer-folder.skp",
        "g-page-folders.skp",
    ] {
        let bytes = fixture(name);
        let before = Model::parse(&bytes).unwrap();
        let (doc, src) = open(&bytes);
        let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
        let after = Model::parse(&saved.export.bytes).unwrap();
        assert_eq!(folder_tree(&after), folder_tree(&before), "{name}");
        assert_eq!(
            after.layers.iter().map(|l| &l.name).collect::<Vec<_>>(),
            before.layers.iter().map(|l| &l.name).collect::<Vec<_>>(),
            "{name}"
        );
        assert_eq!(
            after.features.layer_folders, before.features.layer_folders,
            "{name}"
        );
    }
}

#[test]
fn a_tag_moved_under_a_new_parent_writes_a_new_folder() {
    let bytes = fixture("f-layer-folder.skp");
    let (mut doc, src) = open(&bytes);
    doc.rename_tag(&path(&["Loose"]), path(&["Fresh", "Loose"]))
        .unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let tree = folder_tree(&m);
    assert!(
        tree.contains(&("Fresh".into(), false, vec!["Loose".into()], 0)),
        "{tree:?}"
    );
    // The file's own folders and their layers did not move, and the layer
    // kept its name.
    assert!(tree.contains(&("Folder A".into(), false, vec!["InA".into()], 1)));
    // It opens again as the same paths.
    let (again, _) = open(&saved.export.bytes);
    assert!(tags(&again).contains(&(path(&["Fresh", "Loose"]), false)));
    // The provenance maps the path to the file's layer.
    assert!(saved.source.layers.values().any(|n| n == "Loose"));
}

#[test]
fn a_hidden_folder_survives_as_hidden_in_a_save() {
    let bytes = fixture("f-layer-folder.skp");
    let (mut doc, src) = open(&bytes);
    doc.set_tag_hidden(path(&["Folder A"]), true);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let tree = folder_tree(&m);
    assert!(tree.iter().any(|(n, h, _, _)| n == "Folder A" && *h));
    // The folder is a folder, not also a layer.
    assert!(!m.layers.iter().any(|l| l.name == "Folder A"));
}

#[test]
fn a_new_document_writes_its_tag_paths_as_folders() {
    let mut doc = Document::new();
    doc.set_tag_hidden(path(&["Structure", "Roof"]), false);
    doc.set_tag_hidden(path(&["Structure", "Walls"]), true);
    doc.set_tag_hidden(path(&["Site", "Walls"]), false);
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let tree = folder_tree(&m);
    // Layers are named by the last segment; the same one under two
    // folders is made unique.
    let layers_of = |f: &str| tree.iter().find(|t| t.0 == f).unwrap().2.clone();
    let (structure, site) = (layers_of("Structure"), layers_of("Site"));
    assert_eq!((structure.len(), site.len()), (2, 1), "{tree:?}");
    assert!(structure.contains(&"Roof".to_string()));
    let walls: Vec<_> = structure
        .iter()
        .chain(&site)
        .filter(|n| n.starts_with("Walls"))
        .collect();
    assert_eq!(walls.len(), 2, "{tree:?}");
    assert_ne!(walls[0], walls[1]);
    let (again, _) = open(&saved.export.bytes);
    let t = tags(&again);
    assert!(t.contains(&(path(&["Structure", "Walls"]), true)));
    assert!(t.contains(&(path(&["Site", "Walls"]), false)));
}

#[test]
fn a_2017_save_keeps_flat_layers() {
    let bytes = fixture("f-layer-folder.skp");
    let (doc, src) = open(&bytes);
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert!(m.features.is_empty());
    let names: Vec<_> = m.layers.iter().map(|l| l.name.as_str()).collect();
    assert!(names.contains(&"Folder A/InA"), "{names:?}");
    assert!(names.contains(&"Folder A/Sub B/InB"), "{names:?}");
    let (again, _) = open(&saved.export.bytes);
    assert!(
        tags(&again)
            .iter()
            .any(|(p, _)| p == &path(&["Folder A", "InA"]))
    );
}

#[test]
fn a_page_hiding_a_folder_opens_as_a_hidden_tag_subtree() {
    let (doc, _) = open(&fixture("g-page-folders.skp"));
    let s2 = doc.scenes().iter().find(|s| s.name == "S2").unwrap();
    let resolved = doc.resolve_scene(s2.sid).unwrap();
    let hidden = resolved.hidden_tag_paths.unwrap();
    assert!(hidden.contains(&path(&["Folder A"])), "{hidden:?}");
    let s1 = doc.scenes().iter().find(|s| s.name == "S1").unwrap();
    assert!(
        doc.resolve_scene(s1.sid)
            .unwrap()
            .hidden_tag_paths
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_page_hiding_a_folder_keeps_it_through_a_save() {
    let bytes = fixture("g-page-folders.skp");
    let (doc, src) = open(&bytes);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let pages: Vec<_> = m
        .features
        .scene_pages
        .iter()
        .map(|(i, e)| (m.scenes[*i].name.clone(), e.hidden_layer_folders.clone()))
        .collect();
    assert_eq!(pages, vec![("S2".to_string(), vec![0])]);
    let s2 = m.scenes.iter().find(|s| s.name == "S2").unwrap();
    assert_eq!(s2.hidden_layers, vec![1]);
}

#[test]
fn a_page_hiding_a_new_folder_writes_it() {
    let bytes = fixture("f-layer-folder.skp");
    let (mut doc, src) = open(&bytes);
    let sid = doc
        .add_scene(
            Some("Pg".into()),
            kernel::SceneProps {
                hidden_tags: true,
                ..kernel::SceneProps::NONE
            },
            None,
            None,
            None,
        )
        .unwrap();
    let _ = sid;
    doc.set_tag_hidden(path(&["Folder A"]), true);
    let s = doc.scenes().iter().find(|s| s.name == "Pg").unwrap().sid;
    doc.update_scene(
        s,
        kernel::SceneProps {
            hidden_tags: true,
            ..kernel::SceneProps::NONE
        },
        None,
        None,
    )
    .unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let i = m.scenes.iter().position(|s| s.name == "Pg").unwrap();
    let page = m
        .features
        .scene_pages
        .iter()
        .find(|(k, _)| *k == i)
        .map(|(_, e)| e)
        .expect("a page entry");
    // Folder A is folder 0, Sub B (under it, so hidden with it) is 1.
    assert_eq!(page.hidden_layer_folders, vec![0, 1]);
    let names: Vec<_> = m.scenes[i]
        .hidden_layers
        .iter()
        .map(|&l| m.layers[l].name.as_str())
        .collect();
    assert!(
        names.contains(&"InA") && names.contains(&"InB"),
        "{names:?}"
    );
}

#[test]
fn scene_timing_opens_and_saves_back() {
    let bytes = fixture("k-page-times.skp");
    let (mut doc, src) = open(&bytes);
    let sid = doc.scenes()[0].sid;
    assert_eq!(doc.scenes()[0].transition_s, Some(1.25));
    assert_eq!(doc.scenes()[0].delay_s, Some(3.5));
    // Unchanged save keeps them.
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let e = &m.features.scene_pages[0].1;
    assert_eq!((e.transition_s, e.delay_s), (Some(1.25), Some(3.5)));
    // Changed and cleared.
    doc.set_scene_transition(sid, Some(4.0)).unwrap();
    doc.set_scene_delay(sid, None).unwrap();
    assert!(doc.set_scene_delay(sid, Some(-1.0)).is_err());
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let e = &m.features.scene_pages[0].1;
    assert_eq!((e.transition_s, e.delay_s), (Some(4.0), None));
    // A fresh document writes them too.
    let mut fresh = Document::new();
    let sid = fresh
        .add_scene(Some("A".into()), kernel::SceneProps::NONE, None, None, None)
        .unwrap();
    fresh.set_scene_transition(sid, Some(2.0)).unwrap();
    fresh.set_scene_delay(sid, Some(0.5)).unwrap();
    let saved = save(&fresh, Target::ByContent, env(), None).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let e = &m.features.scene_pages[0].1;
    assert_eq!((e.transition_s, e.delay_s), (Some(2.0), Some(0.5)));
    let (again, _) = open(&saved.export.bytes);
    assert_eq!(again.scenes()[0].transition_s, Some(2.0));
}

#[test]
fn scene_timing_survives_the_hew_file() {
    let (mut doc, _) = open(&fixture("k-page-times.skp"));
    let sid = doc.scenes()[0].sid;
    doc.set_scene_delay(sid, Some(7.0)).unwrap();
    let bytes = doc.save();
    let loaded = Document::load(&bytes).unwrap();
    assert_eq!(loaded.scenes()[0].transition_s, Some(1.25));
    assert_eq!(loaded.scenes()[0].delay_s, Some(7.0));
}

/// Each hatched placement's pattern, by the placement's pid: the writer
/// names an instance by its place among the runs' placements, so that is
/// the order read here, and the pattern by its name.
fn hatch_by_pid(m: &Model) -> std::collections::BTreeMap<u32, String> {
    let pids: Vec<u32> = m
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter().map(|p| p.pid))
        .collect();
    m.features
        .instance_hatch
        .iter()
        .map(|&(i, h)| (pids[i], m.features.hatch_patterns[h].name.clone()))
        .collect()
}

#[test]
fn a_hatched_group_keeps_its_hatch_through_a_save() {
    for name in ["g-group-hatch.skp", "i-group-hatch2.skp"] {
        let bytes = fixture(name);
        let before = hatch_by_pid(&Model::parse(&bytes).unwrap());
        assert!(!before.is_empty(), "{name}: has a hatched placement");
        let (doc, src) = open(&bytes);
        let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
        let after = hatch_by_pid(&Model::parse(&saved.export.bytes).unwrap());
        assert_eq!(after, before, "{name}: hatch by pid");
    }
}

#[test]
fn a_hatched_group_keeps_its_hatch_when_it_is_renamed() {
    for name in ["g-group-hatch.skp", "i-group-hatch2.skp"] {
        let bytes = fixture(name);
        let before = hatch_by_pid(&Model::parse(&bytes).unwrap());
        let (mut doc, src) = open(&bytes);
        // A rename rewrites the placement rather than putting it back.
        for node in doc.top_level_nodes() {
            doc.set_node_name(node, Some("renamed".into())).unwrap();
        }
        let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
        let after = hatch_by_pid(&Model::parse(&saved.export.bytes).unwrap());
        assert_eq!(after, before, "{name}: hatch by pid");
    }
}

#[test]
fn a_page_that_stops_saving_its_tags_drops_its_hidden_folders() {
    let bytes = fixture("g-page-folders.skp");
    let (mut doc, src) = open(&bytes);
    let s2 = doc.scenes().iter().find(|s| s.name == "S2").unwrap().sid;
    let mut props = doc.scene(s2).unwrap().props();
    assert!(props.hidden_tags, "S2 captures its tags");
    props.hidden_tags = false;
    doc.set_scene_props(s2, props, None, None).unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert!(
        m.features
            .scene_pages
            .iter()
            .all(|(_, e)| e.hidden_layer_folders.is_empty())
    );
}

/// Save a document of the tags `[A, x]` and `[B, y]` as a 2026 file, then
/// move layer `x` as SketchUp would: into folder B, or out to the top.
fn moved_layer_file(into: Option<&str>) -> Vec<u8> {
    let mut doc = Document::new();
    doc.set_tag_hidden(path(&["A", "x"]), false);
    doc.set_tag_hidden(path(&["B", "y"]), false);
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    let mut m = Model::parse(&saved.export.bytes).unwrap();
    let x = m.layers.iter().position(|l| l.name == "x").unwrap();
    for f in &mut m.features.layer_folders {
        f.layers.retain(|&i| i != x);
    }
    if let Some(name) = into {
        m.features
            .layer_folders
            .iter_mut()
            .find(|f| f.name == name)
            .unwrap()
            .layers
            .push(x);
    }
    let file = std::env::temp_dir().join(format!("hew-moved-layer-{}.skp", into.unwrap_or("top")));
    m.write(&file).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    bytes
}

#[test]
fn a_layer_moved_between_folders_opens_where_the_file_has_it() {
    let bytes = moved_layer_file(Some("B"));
    let (doc, _) = open(&bytes);
    let t = tags(&doc);
    assert!(t.contains(&(path(&["B", "x"]), false)), "{t:?}");
    assert!(!t.iter().any(|(p, _)| *p == path(&["A", "x"])), "{t:?}");
}

#[test]
fn a_layer_moved_out_of_its_folder_opens_at_the_top() {
    let bytes = moved_layer_file(None);
    let (doc, _) = open(&bytes);
    let t = tags(&doc);
    assert!(t.contains(&(path(&["x"]), false)), "{t:?}");
    assert!(!t.iter().any(|(p, _)| *p == path(&["A", "x"])), "{t:?}");
}

#[test]
fn a_page_hiding_a_folder_that_is_no_tag_of_its_own_hides_its_tags() {
    // A file Hew wrote with the folders, where the folder is implied by
    // its layers' paths (so it is no tag of its own), then a page of
    // SketchUp's hiding that folder.
    let mut doc = Document::new();
    doc.set_tag_hidden(path(&["A", "x"]), false);
    doc.set_tag_hidden(path(&["B", "y"]), false);
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    let mut m = Model::parse(&saved.export.bytes).unwrap();
    let mut scene = m.scenes.first().cloned().unwrap_or_default();
    scene.name = "Pg".into();
    scene.saved =
        skpwright::SceneProperties(scene.saved.0 | skpwright::SceneProperties::VISIBLE_LAYERS);
    m.scenes.push(scene);
    let k = m.scenes.len() - 1;
    let a = m
        .features
        .layer_folders
        .iter()
        .position(|f| f.name == "A")
        .unwrap();
    m.features.scene_pages.push((
        k,
        skpwright::PageExtras {
            hidden_layer_folders: vec![a],
            ..Default::default()
        },
    ));
    let file = std::env::temp_dir().join("hew-page-folder.skp");
    m.write(&file).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let (doc, _) = open(&bytes);
    let pg = doc.scenes().iter().find(|s| s.name == "Pg").unwrap();
    let hidden = doc.resolve_scene(pg.sid).unwrap().hidden_tag_paths.unwrap();
    assert!(hidden.contains(&path(&["A", "x"])), "{hidden:?}");
    assert!(!hidden.contains(&path(&["B", "y"])), "{hidden:?}");
}

fn folder_attrs(m: &Model) -> Vec<(String, Vec<(String, skpwright::Value)>)> {
    let mut pre = Vec::new();
    fn walk(list: &[skpwright::LayerFolder], out: &mut Vec<String>) {
        for f in list {
            out.push(f.name.clone());
            walk(&f.folders, out);
        }
    }
    walk(&m.features.layer_folders, &mut pre);
    m.dictionaries
        .iter()
        .filter_map(|a| match a.owner {
            skpwright::Owner::LayerFolder(i) => Some((
                pre[i].clone(),
                a.dictionaries
                    .iter()
                    .flat_map(|d| d.entries.clone())
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_removed_folder_leaves_the_other_folders_attributes_on_their_folders() {
    let mut doc = Document::new();
    for p in [["A", "x"], ["B", "y"], ["C", "z"]] {
        doc.set_tag_hidden(path(&p), false);
    }
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    let mut m = Model::parse(&saved.export.bytes).unwrap();
    let c = m
        .features
        .layer_folders
        .iter()
        .position(|f| f.name == "C")
        .unwrap();
    m.dictionaries.push(skpwright::Attributes {
        owner: skpwright::Owner::LayerFolder(c),
        dictionaries: vec![skpwright::Dictionary {
            name: "d".into(),
            entries: vec![("k".into(), skpwright::Value::Text("v".into()))],
            flag: 0,
            ..Default::default()
        }],
    });
    let file = std::env::temp_dir().join("hew-folder-attrs.skp");
    m.write(&file).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    assert_eq!(folder_attrs(&Model::parse(&bytes).unwrap())[0].0, "C");
    let (mut doc, src) = open(&bytes);
    doc.delete_tag(&path(&["B", "y"])).unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    let attrs = folder_attrs(&after);
    assert_eq!(attrs.len(), 1, "{attrs:?}");
    assert_eq!(attrs[0].0, "C", "{attrs:?}");
}

#[test]
fn the_attributes_of_a_tag_that_is_only_a_folder_move_to_the_folder() {
    let mut doc = Document::new();
    doc.set_tag_hidden(path(&["A", "x"]), false);
    doc.set_tag_hidden(path(&["A"]), false);
    doc.attr_set(
        kernel::AttrTarget::Entity(kernel::EntityRef::Tag(path(&["A"]))),
        "ns",
        "k",
        kernel::AttrValue::Int(7),
    )
    .unwrap();
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let attrs = folder_attrs(&m);
    assert_eq!(attrs.len(), 1, "{attrs:?}");
    assert_eq!(attrs[0].0, "A");
    assert!(attrs[0].1.iter().any(|(k, _)| k == "k"), "{attrs:?}");
}

#[test]
fn a_tag_attribute_on_a_released_folder_keeps_the_folders_other_dictionaries() {
    let mut doc = Document::new();
    doc.set_tag_hidden(path(&["A", "x"]), false);
    doc.set_tag_hidden(path(&["A"]), false);
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    let mut m = Model::parse(&saved.export.bytes).unwrap();
    let a = m
        .features
        .layer_folders
        .iter()
        .position(|f| f.name == "A")
        .unwrap();
    m.dictionaries.push(skpwright::Attributes {
        owner: skpwright::Owner::LayerFolder(a),
        dictionaries: vec![skpwright::Dictionary {
            name: "own".into(),
            entries: vec![("keep".into(), skpwright::Value::Int(3))],
            flag: 0,
            ..Default::default()
        }],
    });
    let file = std::env::temp_dir().join("hew-folder-own-dict.skp");
    m.write(&file).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let (mut doc, src) = open(&bytes);
    doc.set_tag_hidden(path(&["A"]), false);
    doc.attr_set(
        kernel::AttrTarget::Entity(kernel::EntityRef::Tag(path(&["A"]))),
        "ns",
        "k",
        kernel::AttrValue::Int(7),
    )
    .unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    let attrs = folder_attrs(&after);
    assert_eq!(attrs.len(), 1, "{attrs:?}");
    let keys: Vec<&str> = attrs[0].1.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        keys.contains(&"keep"),
        "the folder's own dictionary: {keys:?}"
    );
    assert!(keys.contains(&"k"), "the tag's attribute: {keys:?}");
}

#[test]
fn a_layer_kept_for_unread_content_stays_in_its_folder() {
    let mut doc = Document::new();
    doc.set_tag_hidden(path(&["A", "x"]), false);
    doc.set_tag_hidden(path(&["A", "w"]), false);
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    let mut m = Model::parse(&saved.export.bytes).unwrap();
    let x = m.layers.iter().position(|l| l.name == "x").unwrap();
    let slot = m.layer_links.iter().find(|l| l.1 == x).unwrap().0;
    // A deactivated section plane on the layer: content Hew does not read.
    m.geometry[0].sections.push(skpwright::SectionPlane {
        pid: 900,
        plane: [0.0, 0.0, 1.0, 0.0],
        layer: slot,
        hidden: true,
        ..Default::default()
    });
    let file = std::env::temp_dir().join("hew-unread-layer.skp");
    m.write(&file).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let (mut doc, src) = open(&bytes);
    doc.delete_tag(&path(&["A", "x"])).unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    let tree = folder_tree(&after);
    let a = tree.iter().find(|t| t.0 == "A").unwrap();
    assert!(a.2.contains(&"x".to_string()), "{tree:?}");
    assert!(a.2.contains(&"w".to_string()), "{tree:?}");
}

/// A scene as the file holds it, apart from its name.
fn scene_without_name(m: &Model, i: usize) -> skpwright::Scene {
    let mut s = m.scenes[i].clone();
    s.name = String::new();
    s
}

fn page_of(m: &Model, i: usize) -> Option<skpwright::PageExtras> {
    m.features
        .scene_pages
        .iter()
        .find(|(k, _)| *k == i)
        .map(|(_, e)| e.clone())
}

#[test]
fn a_renamed_scene_keeps_the_page_state_the_file_holds() {
    for name in ["k-page-times.skp", "g-page-folders.skp"] {
        let bytes = fixture(name);
        let (mut doc, src) = open(&bytes);
        let plain = Model::parse(
            &save(&doc, Target::ByContent, env(), Some(&src))
                .unwrap()
                .export
                .bytes,
        )
        .unwrap();
        let n = plain.scenes.len();
        assert!(n > 0, "{name}");
        for i in 0..n {
            let sid = doc.scenes()[i].sid;
            doc.rename_scene(sid, format!("Renamed {i}")).unwrap();
        }
        let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
        let after = Model::parse(&saved.export.bytes).unwrap();
        assert_eq!(after.scenes.len(), n);
        for i in 0..n {
            assert_eq!(after.scenes[i].name, format!("Renamed {i}"));
            assert_eq!(
                scene_without_name(&after, i),
                scene_without_name(&plain, i),
                "{name}: scene {i}"
            );
            assert_eq!(page_of(&after, i), page_of(&plain, i), "{name}: page {i}");
        }
        // The old behaviour (no record of where a scene came from, matched
        // by name) lost it: this is what the file holds that a fresh scene
        // does not.
        let mut blind = src.clone();
        blind.scenes.clear();
        let lost = Model::parse(
            &save(&doc, Target::ByContent, env(), Some(&blind))
                .unwrap()
                .export
                .bytes,
        )
        .unwrap();
        let differs = (0..n).any(|i| scene_without_name(&lost, i) != scene_without_name(&plain, i));
        assert!(
            differs,
            "{name}: the control must show what a name match loses"
        );
    }
}

#[test]
fn a_deleted_scene_does_not_donate_its_state_to_a_scene_reusing_its_name() {
    let bytes = fixture("k-page-times.skp");
    let m0 = Model::parse(&bytes).unwrap();
    let (mut doc, src) = open(&bytes);
    let first = doc.scenes()[0].clone();
    assert_eq!(first.transition_s, Some(1.25));
    doc.remove_scene(first.sid).unwrap();
    let fresh = doc
        .add_scene(
            Some(first.name.clone()),
            kernel::SceneProps::NONE,
            None,
            None,
            None,
        )
        .unwrap();
    assert_ne!(fresh, first.sid);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m1 = Model::parse(&saved.export.bytes).unwrap();
    let i = m1.scenes.iter().position(|s| s.name == first.name).unwrap();
    // Nothing of the deleted scene's record rides on the new scene.
    assert!(
        m0.scenes[0].rendering.is_some(),
        "sanity: the file scene has a style"
    );
    assert!(m1.scenes[i].rendering.is_none());
    assert!(m1.scenes[i].shadows.is_none());
    let e = page_of(&m1, i).unwrap_or_default();
    assert_eq!((e.transition_s, e.delay_s), (None, None));
}

#[test]
fn scene_identity_survives_a_save_and_the_blob() {
    let bytes = fixture("g-page-folders.skp");
    let (mut doc, src) = open(&bytes);
    assert_eq!(src.scenes.len(), doc.scenes().len());
    let back = SkpSource::from_blob(&src.to_blob()).unwrap();
    assert_eq!(back.scenes, src.scenes);
    // Rename, save, rename again, save: each save still finds the scene.
    let sid = doc.scenes()[0].sid;
    doc.rename_scene(sid, "One".into()).unwrap();
    let first = save(&doc, Target::ByContent, env(), Some(&back)).unwrap();
    doc.rename_scene(sid, "Two".into()).unwrap();
    let second = save(&doc, Target::ByContent, env(), Some(&first.source)).unwrap();
    let (plain_doc, plain_src) = open(&bytes);
    let m0 = Model::parse(
        &save(&plain_doc, Target::ByContent, env(), Some(&plain_src))
            .unwrap()
            .export
            .bytes,
    )
    .unwrap();
    let m2 = Model::parse(&second.export.bytes).unwrap();
    assert_eq!(m2.scenes[0].name, "Two");
    assert_eq!(scene_without_name(&m2, 0), scene_without_name(&m0, 0));
    assert_eq!(page_of(&m2, 0), page_of(&m0, 0));
}

/// A 2026 file from a Hew document of the tags `paths` (each visible),
/// opened as a model for the test to reshape and write back out.
fn authored_model(paths: &[&[&str]]) -> Model {
    let mut doc = Document::new();
    for p in paths {
        doc.set_tag_hidden(path(p), false);
    }
    let saved = save(&doc, Target::ByContent, env(), None).unwrap();
    Model::parse(&saved.export.bytes).unwrap()
}

/// `m` written by the format writer itself.
fn written(m: &Model) -> Vec<u8> {
    skpwright::Document::from_model(m).unwrap().write().unwrap()
}

fn layer_index(m: &Model, name: &str) -> usize {
    m.layers.iter().position(|l| l.name == name).unwrap()
}

#[test]
fn a_folder_and_a_root_layer_of_one_name_are_one_tag_hidden_when_either_is() {
    for (folder_hidden, layer_visible) in [(true, true), (false, false), (true, false)] {
        let mut m = authored_model(&[&["A", "x"], &["Q"]]);
        let q = layer_index(&m, "Q");
        m.layers[q].name = "A".into();
        m.layers[q].visible = layer_visible;
        m.features.layer_folders[0].hidden = folder_hidden;
        let (doc, _) = open(&written(&m));
        let t = tags(&doc);
        assert!(
            t.contains(&(path(&["A"]), folder_hidden || !layer_visible)),
            "folder hidden {folder_hidden}, layer visible {layer_visible}: {t:?}"
        );
        assert!(t.contains(&(path(&["A", "x"]), false)), "{t:?}");
        assert_eq!(t.iter().filter(|(p, _)| *p == path(&["A"])).count(), 1);
    }
}

#[test]
fn a_folder_and_a_root_layer_of_one_name_are_both_kept_on_save() {
    let mut m = authored_model(&[&["A", "x"], &["Q"]]);
    let q = layer_index(&m, "Q");
    m.layers[q].name = "A".into();
    m.features.layer_folders[0].hidden = true;
    let bytes = written(&m);
    let (doc, src) = open(&bytes);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    // The folder A (hidden) holds x, and the layer A stands beside it.
    assert_eq!(
        folder_tree(&after),
        vec![("A".to_string(), true, vec!["x".to_string()], 0)]
    );
    assert!(after.layers.iter().any(|l| l.name == "A"));
    assert!(
        after.features.layer_folders[0]
            .layers
            .iter()
            .all(|&i| after.layers[i].name != "A")
    );
    // And a second save changes nothing.
    let (doc2, src2) = open(&saved.export.bytes);
    let again = save(&doc2, Target::ByContent, env(), Some(&src2)).unwrap();
    assert_eq!(
        folder_tree(&Model::parse(&again.export.bytes).unwrap()),
        folder_tree(&after)
    );
}

#[test]
fn an_empty_folder_beside_a_layer_of_its_name_survives_a_save() {
    let mut m = authored_model(&[&["Q"], &["Z"]]);
    let q = layer_index(&m, "Q");
    m.layers[q].name = "A".into();
    m.features.layer_folders.push(skpwright::LayerFolder {
        name: "A".into(),
        ..Default::default()
    });
    let (doc, src) = open(&written(&m));
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(
        folder_tree(&after),
        vec![("A".to_string(), false, Vec::<String>::new(), 0)]
    );
    assert!(after.layers.iter().any(|l| l.name == "A"));
}

fn two_folders_of_one_name() -> Model {
    let mut m = authored_model(&[&["F", "x"], &["G", "y"]]);
    m.features.layer_folders[1].name = "F".into();
    m
}

#[test]
fn sibling_folders_of_one_name_open_as_distinct_tags_and_save_back_by_name() {
    let m = two_folders_of_one_name();
    let before = folder_tree(&m);
    assert_eq!(
        before.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(),
        vec!["F", "F"]
    );
    let bytes = written(&m);
    let (doc, src) = open(&bytes);
    let t = tags(&doc);
    assert!(t.contains(&(path(&["F", "x"]), false)), "{t:?}");
    assert!(t.contains(&(path(&["F (2)", "y"]), false)), "{t:?}");
    // The same segments on every open.
    let (again, _) = open(&bytes);
    assert_eq!(tags(&again), t);
    // An unchanged save writes the file's own folder names.
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    assert_eq!(folder_tree(&after), before);
    // So does a save of the saved file.
    let (doc2, src2) = open(&saved.export.bytes);
    assert_eq!(tags(&doc2), t);
    let twice = save(&doc2, Target::ByContent, env(), Some(&src2)).unwrap();
    assert_eq!(
        folder_tree(&Model::parse(&twice.export.bytes).unwrap()),
        before
    );
}

#[test]
fn hiding_the_second_of_two_same_named_folders_hides_only_that_one() {
    let bytes = written(&two_folders_of_one_name());
    let (mut doc, src) = open(&bytes);
    doc.set_tag_hidden(path(&["F (2)"]), true);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    let tree = folder_tree(&after);
    assert_eq!(
        tree.iter().map(|f| (f.0.as_str(), f.1)).collect::<Vec<_>>(),
        vec![("F", false), ("F", true)]
    );
}

#[test]
fn deleting_a_same_named_folders_tag_leaves_the_other_folder_alone() {
    let bytes = written(&two_folders_of_one_name());
    let (mut doc, src) = open(&bytes);
    doc.delete_tag(&path(&["F", "x"])).unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let tree = folder_tree(&Model::parse(&saved.export.bytes).unwrap());
    assert_eq!(
        tree.iter()
            .map(|f| (f.0.as_str(), f.2.clone()))
            .collect::<Vec<_>>(),
        vec![("F", vec!["y".to_string()])]
    );
}

#[test]
fn folder_segments_are_deterministic_and_distinct() {
    assert_eq!(
        skp_import::folder_segments(&["F", "F", "G", "F"]),
        vec!["F", "F (2)", "G", "F (3)"]
    );
    assert_eq!(
        skp_import::folder_segments(&["F", "F (2)", "F"]),
        vec!["F", "F (2)", "F (3)"]
    );
}

#[test]
fn a_hidden_layer_hides_the_tag_it_shares_with_a_visible_folder() {
    // The folder (visible, empty) is listed before the layer (hidden).
    let mut m = authored_model(&[&["Q"], &["Z"]]);
    let q = layer_index(&m, "Q");
    m.layers[q].name = "A".into();
    m.layers[q].visible = false;
    m.features.layer_folders.push(skpwright::LayerFolder {
        name: "A".into(),
        ..Default::default()
    });
    let (doc, _) = open(&written(&m));
    let t = tags(&doc);
    assert!(t.contains(&(path(&["A"]), true)), "{t:?}");
}

/// The writer's notes of a save of `name` to `target`, one entry per kind of
/// content the target drops.
fn notes_of(name: &str, target: Target) -> Vec<String> {
    let (doc, src) = open(&fixture(name));
    save(&doc, target, env(), Some(&src))
        .unwrap()
        .export
        .writer_notes
}

#[test]
fn a_save_to_a_stream_release_itemises_the_post_2017_content_it_drops() {
    let r2017 = Target::Release(skpwright::Release::R2017);
    let has = |notes: &[String], what: &str| notes.iter().any(|n| n.starts_with(what));

    // Layer folders are Hew's to flatten (D3): its line reports them, and the
    // writer gets no folder tree to drop.
    let saved = |name: &str| {
        let (doc, src) = open(&fixture(name));
        save(&doc, r2017, env(), Some(&src)).unwrap().export
    };
    let folders = saved("f-layer-folder.skp");
    let (simplified, notes) = (&folders.simplified, &folders.writer_notes);
    assert!(has(simplified, "layer folders"), "{simplified:?}");
    assert!(!has(notes, "layer folders"), "{notes:?}");

    let hatch = notes_of("g-group-hatch.skp", r2017);
    assert!(has(&hatch, "hatch patterns"), "{hatch:?}");
    assert!(has(&hatch, "instance hatch patterns"), "{hatch:?}");

    let pages = saved("g-page-folders.skp");
    let (simplified, notes) = (&pages.simplified, &pages.writer_notes);
    assert!(has(simplified, "layer folders"), "{simplified:?}");
    assert!(!has(notes, "layer folders"), "{notes:?}");
    // The page's one extra was the folder it hides: flat, the page hides the
    // layer under it instead, so nothing of the page is lost or noted.
    assert!(!has(notes, "page extras"), "{notes:?}");
    let m = Model::parse(&pages.bytes).unwrap();
    let in_a = m
        .layers
        .iter()
        .position(|l| l.name == "Folder A/InA")
        .expect("the folder's layer, named by path");
    assert!(!m.layers[in_a].visible);
    let s2 = m.scenes.iter().find(|s| s.name == "S2").unwrap();
    assert!(s2.hidden_layers.contains(&in_a), "{:?}", s2.hidden_layers);
}

#[test]
fn a_2026_save_itemises_what_only_2027_holds() {
    let notes = notes_of(
        "g-group-hatch.skp",
        Target::Release(skpwright::Release::R2026),
    );
    assert!(
        notes
            .iter()
            .any(|n| n.contains("SketchUp 2026 does not hold hatch patterns")),
        "{notes:?}"
    );
    // And the file is a 2026 one: it reads as such, and its save back keeps
    // to 2026.
    let (doc, src) = open(&fixture("g-group-hatch.skp"));
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2026),
        env(),
        Some(&src),
    )
    .unwrap();
    assert_eq!(
        skp_export::target_of(&saved.export.bytes),
        Target::Release(skpwright::Release::R2026)
    );
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert!(m.features.is_empty());
}

#[test]
fn a_save_that_drops_nothing_reports_nothing() {
    for name in [
        "f-layer-folder.skp",
        "g-group-hatch.skp",
        "g-page-folders.skp",
        "k-page-times.skp",
    ] {
        // By content, the file keeps all it holds.
        let notes = notes_of(name, Target::ByContent);
        assert!(notes.is_empty(), "{name}: {notes:?}");
        let bytes = fixture(name);
        let (doc, src) = open(&bytes);
        let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
        // These files are 2027 files (revision 18): the file a by-content
        // save writes is labeled 2027, which `target_of` names as the year.
        assert_eq!(
            skp_export::target_of(&saved.export.bytes),
            Target::Release(skpwright::Release::R2027),
            "{name}"
        );
    }
    // A model with no post-2017 content loses nothing to any version from
    // SketchUp 4 up (a clean document notes nothing there), nor by content.
    let doc = Document::new();
    let versions = skpwright::Release::ALL
        .into_iter()
        .filter(|r| *r >= skpwright::Release::R4)
        .chain(skpwright::Release::ARCHIVE)
        .map(Target::Release);
    assert_eq!(versions.clone().count(), 20);
    for t in std::iter::once(Target::ByContent).chain(versions) {
        let out = skp_export::export(&doc, t, env()).unwrap();
        assert!(out.writer_notes.is_empty(), "{t:?}: {:?}", out.writer_notes);
        assert!(out.simplified.is_empty(), "{t:?}: {:?}", out.simplified);
    }
}

#[test]
fn nested_tags_flattened_for_a_target_without_folders_are_noted() {
    let mut doc = Document::new();
    doc.set_tag_hidden(path(&["Walls", "Exterior"]), false);
    let flat_line = |out: &skp_export::Export| {
        out.simplified
            .iter()
            .filter(|n| n.starts_with("layer folders"))
            .count()
    };
    // 2022 and later hold layer folders: nothing is flattened, nothing said.
    for year in [
        skpwright::Release::R2022,
        skpwright::Release::R2023,
        skpwright::Release::R2024,
        skpwright::Release::R2025,
        skpwright::Release::R2026,
        skpwright::Release::R2027,
    ] {
        let out = skp_export::export(&doc, Target::Release(year), env()).unwrap();
        assert!(out.simplified.is_empty(), "{year:?}: {:?}", out.simplified);
        let m = Model::parse(&out.bytes).unwrap();
        assert!(!m.features.layer_folders.is_empty(), "{year:?}");
    }
    // 2021 holds none: the layers are flat, named by path, and Hew says so.
    let r2021 =
        skp_export::export(&doc, Target::Release(skpwright::Release::R2021), env()).unwrap();
    assert_eq!(flat_line(&r2021), 1, "{:?}", r2021.simplified);
    let m = Model::parse(&r2021.bytes).unwrap();
    assert!(m.features.layer_folders.is_empty());
    assert!(m.layers.iter().any(|l| l.name == "Walls/Exterior"));
    // So do the stream releases.
    let stream =
        skp_export::export(&doc, Target::Release(skpwright::Release::R2017), env()).unwrap();
    assert_eq!(flat_line(&stream), 1, "{:?}", stream.simplified);
    let full = skp_export::export(&doc, Target::ByContent, env()).unwrap();
    assert!(full.simplified.is_empty(), "{:?}", full.simplified);
}

/// A hidden tag hides its subtree. Where the layers are flat, each layer
/// under a hidden tag is hidden, and a scene that hides a tag hides the
/// layers under it.
#[test]
fn a_hidden_parent_tag_hides_its_flat_layers() {
    let mut doc = Document::new();
    doc.set_tag_hidden(path(&["Walls", "Exterior"]), false);
    doc.set_tag_hidden(path(&["Roof", "Tiles"]), false);
    doc.set_tag_hidden(path(&["Walls"]), true);
    doc.add_scene(
        Some("Pg".into()),
        kernel::SceneProps {
            hidden_tags: true,
            ..kernel::SceneProps::NONE
        },
        None,
        None,
        None,
    )
    .unwrap();
    doc.set_tag_hidden(path(&["Walls"]), false);
    doc.set_tag_hidden(path(&["Roof"]), true);
    for year in [skpwright::Release::R2021, skpwright::Release::R2017] {
        let out = skp_export::export(&doc, Target::Release(year), env()).unwrap();
        let m = Model::parse(&out.bytes).unwrap();
        let at = |name: &str| m.layers.iter().position(|l| l.name == name).unwrap();
        assert!(m.layers[at("Walls/Exterior")].visible, "{year:?}");
        assert!(!m.layers[at("Roof/Tiles")].visible, "{year:?}");
        let pg = m.scenes.iter().find(|s| s.name == "Pg").unwrap();
        assert!(
            pg.hidden_layers.contains(&at("Walls/Exterior")),
            "{year:?}: {:?}",
            pg.hidden_layers
        );
        assert!(!pg.hidden_layers.contains(&at("Roof/Tiles")), "{year:?}");
    }
}

// ── One document, every version ───────────────────────────────────────────

/// A nested tag, a physically based material (metallic and roughness
/// values, no maps), a scene with its own transition and delay, and a
/// geo-location: the four things a person can make in Hew that some years
/// cannot hold.
fn one_of_each() -> Document {
    let mut doc = Document::new();
    doc.set_tag_hidden(path(&["Walls", "Exterior"]), false);
    let mut steel = Material::solid("Steel", Rgba8::rgb(180, 180, 190));
    steel.pbr = Some(Pbr {
        metallic: 0.95,
        roughness: 0.2,
        ..Pbr::PLAIN
    });
    doc.add_material(steel);
    let sid = doc
        .add_scene(Some("A".into()), kernel::SceneProps::NONE, None, None, None)
        .unwrap();
    doc.set_scene_transition(sid, Some(2.0)).unwrap();
    doc.set_scene_delay(sid, Some(0.5)).unwrap();
    doc.set_geo_reference(Some(GeoReference {
        name: "Oregon North".to_string(),
        description: "survey grid".to_string(),
        easting: 2_500_000.5,
        northing: 250_000.25,
        height: 12.75,
        x_axis: [0.0, 1.0],
        scale: 0.9999,
        geodetic_datum: "NAD83".to_string(),
        vertical_datum: "NAVD88".to_string(),
        map_projection: "Lambert".to_string(),
        map_zone: "3601".to_string(),
        map_unit: "foot".to_string(),
        map_unit_metres: Some(0.3048),
        tgl_id: "EPSG:2913".to_string(),
        calibration_file_name: "site.cal".to_string(),
    }))
    .unwrap();
    doc
}

/// How many lines across `simplified` and `writer_notes` name `what`.
fn mentions(out: &skp_export::Export, what: &str) -> usize {
    out.simplified
        .iter()
        .chain(&out.writer_notes)
        .filter(|n| n.contains(what))
        .count()
}

/// Section 1's table of what each container year drops, for the document of
/// `one_of_each`: (year, coordinate reference system, physically based
/// materials, page extras, layer folders flattened by Hew). Each kind is
/// reported once across both lists where the year drops it, else not at all.
#[test]
fn each_container_year_drops_what_the_table_says_and_says_so_once() {
    use skpwright::Release as R;
    let table = [
        (R::R2027, 0, 0, 0, 0),
        (R::R2026, 1, 0, 0, 0),
        (R::R2025, 1, 0, 0, 0),
        (R::R2024, 1, 1, 0, 0),
        (R::R2023, 1, 1, 0, 0),
        (R::R2022, 1, 1, 0, 0),
        (R::R2021, 1, 1, 1, 1),
    ];
    let doc = one_of_each();
    for (year, crs, pbr, pages, folders) in table {
        let out = skp_export::export(&doc, Target::Release(year), env()).unwrap();
        let all: Vec<_> = out.simplified.iter().chain(&out.writer_notes).collect();
        let n = skp_import::public_number(year);
        for (what, want) in [
            ("the coordinate reference system", crs),
            ("physically based materials", pbr),
            ("page extras", pages),
            ("layer folders", folders),
        ] {
            assert_eq!(mentions(&out, what), want, "{year:?}: {what}: {all:?}");
        }
        if pbr == 1 {
            let line = format!("SketchUp {n} does not hold physically based materials; 1 left out");
            assert!(out.writer_notes.contains(&line), "{year:?}: {all:?}");
        }
        // The 2025 to 2027 rows hold a material with no maps whole.
        if year >= R::R2025 {
            assert_eq!(mentions(&out, "physically based"), 0, "{year:?}");
        }
        // The file reads back as the year it was written as.
        let m = Model::parse(&out.bytes).unwrap();
        assert_eq!(m.release(), Some(year));
    }
}

/// `Some(what)` when `note` names a version by an internal number: "release
/// 14", "revision 17", or "SketchUp 14" to "SketchUp 27" with no century.
fn internal_number(note: &str) -> Option<String> {
    let lower = note.to_lowercase();
    for key in ["release ", "revision "] {
        for (i, _) in lower.match_indices(key) {
            if lower[i + key.len()..].starts_with(|c: char| c.is_ascii_digit()) {
                return Some(format!("{key}<digit> in {note:?}"));
            }
        }
    }
    for (i, _) in note.match_indices("SketchUp ") {
        let digits: String = note[i + "SketchUp ".len()..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if digits.len() == 2 && (13..=27).contains(&digits.parse::<u32>().unwrap()) {
            return Some(format!("SketchUp {digits} in {note:?}"));
        }
    }
    None
}

#[test]
fn no_note_carries_an_internal_version_number() {
    let native = Document::load(
        &std::fs::read(
            std::path::PathBuf::from(
                std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
            )
            .join("tests/fixtures/native.hew"),
        )
        .unwrap(),
    )
    .unwrap();
    let targets: Vec<Target> = std::iter::once(Target::ByContent)
        .chain(
            skpwright::Release::ALL
                .into_iter()
                .chain(skpwright::Release::ARCHIVE)
                .map(Target::Release),
        )
        .collect();
    assert_eq!(targets.len(), 22);
    let mut seen = 0;
    for doc in [one_of_each(), native] {
        for &t in &targets {
            let out = skp_export::export(&doc, t, env()).unwrap();
            for note in out.simplified.iter().chain(&out.writer_notes) {
                seen += 1;
                assert_eq!(internal_number(note), None, "{t:?}");
            }
        }
    }
    assert!(seen > 0, "the matrix produced notes to check");
    // A stream release names itself by its public name.
    let out = skp_export::export(
        &one_of_each(),
        Target::Release(skpwright::Release::R2014),
        env(),
    )
    .unwrap();
    assert!(
        out.writer_notes.iter().any(|n| n.contains("SketchUp 2014")),
        "{:?}",
        out.writer_notes
    );
    assert!(
        !out.writer_notes.iter().any(|n| n.contains("release 14")),
        "{:?}",
        out.writer_notes
    );
}

/// Saving a 2027 file with nested layer folders to a target that holds no
/// folders flattens them to layers named by path and reports the loss once,
/// with a source file as without one.
#[test]
fn a_source_with_layer_folders_is_flattened_by_path_for_a_target_without_folders() {
    let bytes = fixture("f-layer-folder.skp");
    for year in [skpwright::Release::R2021, skpwright::Release::R2017] {
        let (doc, src) = open(&bytes);
        let out = save(&doc, Target::Release(year), env(), Some(&src))
            .unwrap()
            .export;
        let m = Model::parse(&out.bytes).unwrap();
        assert!(m.features.layer_folders.is_empty(), "{year:?}");
        let names: Vec<_> = m.layers.iter().map(|l| l.name.as_str()).collect();
        assert!(names.contains(&"Folder A/InA"), "{year:?}: {names:?}");
        assert!(names.contains(&"Folder A/Sub B/InB"), "{year:?}: {names:?}");
        assert!(!names.contains(&"InB"), "{year:?}: {names:?}");
        assert_eq!(
            mentions(&out, "layer folders"),
            1,
            "{year:?}: {:?} {:?}",
            out.simplified,
            out.writer_notes
        );
        let (again, _) = open(&out.bytes);
        assert!(
            tags(&again)
                .iter()
                .any(|(p, _)| p == &path(&["Folder A", "Sub B", "InB"])),
            "{year:?}"
        );
    }
    // 2022 holds the folders: the tree stays and nothing is said.
    let (doc, src) = open(&bytes);
    let out = save(
        &doc,
        Target::Release(skpwright::Release::R2022),
        env(),
        Some(&src),
    )
    .unwrap()
    .export;
    let m = Model::parse(&out.bytes).unwrap();
    assert!(!m.features.layer_folders.is_empty());
    assert_eq!(mentions(&out, "layer folders"), 0, "{:?}", out.writer_notes);
}

const HEW_FOLDER_LINE: &str =
    "layer folders: nested tags are written as flat layers named by their path";

/// D3: a source with layer folders saved to any target that holds no
/// folders. Hew's line is the one report (Skpwright's is not a second), the
/// layers are flat and named by path, and no folder tree or empty folder
/// layer is written.
#[test]
fn a_source_with_folders_saved_without_folders_is_flat_and_reported_once() {
    let bytes = fixture("f-layer-folder.skp");
    for year in [
        skpwright::Release::R2021,
        skpwright::Release::R2020,
        skpwright::Release::R2019,
        skpwright::Release::R2017,
    ] {
        let (doc, src) = open(&bytes);
        let out = save(&doc, Target::Release(year), env(), Some(&src))
            .unwrap()
            .export;
        let ctx = format!("{year:?}: {:?} {:?}", out.simplified, out.writer_notes);
        assert_eq!(
            out.simplified
                .iter()
                .filter(|n| n.as_str() == HEW_FOLDER_LINE)
                .count(),
            1,
            "{ctx}"
        );
        assert_eq!(mentions(&out, "layer folders"), 1, "{ctx}");
        let m = Model::parse(&out.bytes).unwrap();
        assert!(m.features.layer_folders.is_empty(), "{ctx}");
        let names: Vec<_> = m.layers.iter().map(|l| l.name.as_str()).collect();
        assert!(names.contains(&"Folder A/InA"), "{ctx}: {names:?}");
        assert!(names.contains(&"Folder A/Sub B/InB"), "{ctx}: {names:?}");
        assert!(
            !names.contains(&"Folder A") && !names.contains(&"Folder A/Sub B"),
            "empty folder layers: {ctx}: {names:?}"
        );
    }
}

/// D3: a 2020 save of a 2027 source with folders reports the loss (it was
/// silent: the writer keeps the source's tree there and says nothing).
#[test]
fn a_2020_save_of_a_source_with_folders_reports_the_loss() {
    for name in [
        "f-layer-folder.skp",
        "g-page-folders.skp",
        "k-folder-hidden.skp",
    ] {
        let (doc, src) = open(&fixture(name));
        let out = save(
            &doc,
            Target::Release(skpwright::Release::R2020),
            env(),
            Some(&src),
        )
        .unwrap()
        .export;
        assert_eq!(
            mentions(&out, "layer folders"),
            1,
            "{name}: {:?} {:?}",
            out.simplified,
            out.writer_notes
        );
    }
}

/// A file whose only folder is one empty hidden folder has no nested tag, so
/// the flattening line ("nested tags are written as flat layers") is false
/// for it and must not be reported, whatever the source. A file that does
/// nest (f-layer-folder.skp) still gets the line exactly once.
#[test]
fn an_empty_folder_alone_is_not_reported_as_flattened_nesting() {
    for year in [
        skpwright::Release::R2021,
        skpwright::Release::R2022,
        skpwright::Release::R2027,
    ] {
        let (doc, src) = open(&fixture("k-folder-hidden.skp"));
        let out = save(&doc, Target::Release(year), env(), Some(&src))
            .unwrap()
            .export;
        let ctx = format!("{year:?}: {:?} {:?}", out.simplified, out.writer_notes);
        assert!(
            !out.simplified.iter().any(|n| n == HEW_FOLDER_LINE),
            "k-folder-hidden has no nested tag, yet the flattening line was reported: {ctx}"
        );
    }
    let (doc, src) = open(&fixture("f-layer-folder.skp"));
    let out = save(
        &doc,
        Target::Release(skpwright::Release::R2021),
        env(),
        Some(&src),
    )
    .unwrap()
    .export;
    assert_eq!(
        out.simplified
            .iter()
            .filter(|n| n.as_str() == HEW_FOLDER_LINE)
            .count(),
        1,
        "{:?}",
        out.simplified
    );
}

// ── Names ─────────────────────────────────────────────────────────────────

fn every_target() -> Vec<Target> {
    std::iter::once(Target::ByContent)
        .chain(
            skpwright::Release::ALL
                .into_iter()
                .chain(skpwright::Release::ARCHIVE)
                .map(Target::Release),
        )
        .collect()
}

#[test]
fn target_names_round_trip_for_every_target() {
    let targets = every_target();
    assert_eq!(targets.len(), 22);
    for t in targets {
        let name = skp_export::target_name(t);
        assert_eq!(skp_export::target_from_name(&name), Some(t), "{name}");
    }
}

#[test]
fn target_names_are_public_numbers() {
    use skpwright::Release as R;
    assert_eq!(skp_export::target_name(Target::ByContent), "skp");
    for (r, name) in [
        (R::R3, "skp3"),
        (R::R8, "skp8"),
        (R::R2013, "skp2013"),
        (R::R2017, "skp2017"),
        (R::R2020, "skp2020"),
        (R::R2021, "skp2021"),
        (R::R2023, "skp2023"),
        (R::R2026, "skp2026"),
        (R::R2027, "skp2027"),
    ] {
        assert_eq!(skp_export::target_name(Target::Release(r)), name);
        assert_eq!(skp_export::target_from_name(name), Some(Target::Release(r)));
    }
    assert_eq!(skp_export::target_from_name("skp"), Some(Target::ByContent));
}

#[test]
fn target_from_name_refuses_header_numbers_and_malformed_names() {
    for name in [
        "skp14", "skp21", "skp9", "skp2012", "skp2028", "skp03", "SKP2023", "skp0", "skp2026 ",
        " skp", "hew", "", "2023", "skp-8", "skp+8", "skp2023x",
    ] {
        assert_eq!(skp_export::target_from_name(name), None, "{name:?}");
    }
}

#[test]
fn a_zip_file_stamped_as_a_stream_release_is_by_content() {
    // A container file whose header label says 17 (a stream release) names
    // no year: Save writes by content, not as a stream release.
    let out = skp_export::export(
        &Document::new(),
        Target::Release(skpwright::Release::R2026),
        env(),
    )
    .unwrap();
    let mut b = out.bytes;
    let at = b
        .windows(8)
        .position(|w| w == [0x7b, 0, b'2', 0, b'6', 0, b'.', 0])
        .expect("the label of a 2026 file");
    b[at + 2] = b'1';
    b[at + 4] = b'7';
    assert_eq!(
        skpwright::detect_container(&b),
        skpwright::Container::Zip,
        "still a ZIP file"
    );
    assert_eq!(skp_export::target_of(&b), Target::ByContent);
}

#[test]
fn target_of_names_the_year_of_every_container_file() {
    for year in skpwright::Release::ARCHIVE {
        let out = skp_export::export(&Document::new(), Target::Release(year), env()).unwrap();
        assert_eq!(skp_export::target_of(&out.bytes), Target::Release(year));
    }
}
