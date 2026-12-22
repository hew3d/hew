//! Failing tests for audit findings about memory and repeated work; each is
//! ignored until its finding is fixed. Run with `--ignored`.
//!
//! The global allocator counts what each thread asks for, so a blow-up is
//! seen with inputs far too small to trouble the machine.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use dae_import::{ImageMap, import};

struct Counting;

thread_local! {
    static TOTAL: Cell<usize> = const { Cell::new(0) };
    static LARGEST: Cell<usize> = const { Cell::new(0) };
}

fn count(added: usize, block: usize) {
    let _ = TOTAL.try_with(|t| t.set(t.get().saturating_add(added)));
    let _ = LARGEST.try_with(|l| l.set(l.get().max(block)));
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size(), layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size.saturating_sub(layout.size()), size);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// `(total bytes allocated, largest single block)` while importing.
fn cost(xml: &str, images: &ImageMap) -> (usize, usize) {
    TOTAL.set(0);
    LARGEST.set(0);
    let _ = import(xml.as_bytes(), images);
    (TOTAL.get(), LARGEST.get())
}

fn collada(root: &str, libraries: &str, scene: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\
         <COLLADA xmlns=\"http://www.collada.org/2005/11/COLLADASchema\" {root} version=\"1.4.1\">\
         <asset><created>2024-01-01</created><modified>2024-01-01</modified>\
         <unit meter=\"1\"/><up_axis>Z_UP</up_axis></asset>{libraries}\
         <library_visual_scenes><visual_scene id=\"S\">{scene}</visual_scene></library_visual_scenes>\
         <scene><instance_visual_scene url=\"#S\"/></scene></COLLADA>"
    )
}

/// A geometry `g` of `vertices` points holding `primitives`.
fn geometry(vertices: usize, primitives: &str) -> String {
    let floats: String = (0..vertices)
        .map(|i| format!("{} {} 0 ", i % 100, i / 100))
        .collect();
    format!(
        "<library_geometries><geometry id=\"g\"><mesh><source id=\"gp\">\
         <float_array id=\"ga\" count=\"{n}\">{floats}</float_array><technique_common>\
         <accessor source=\"#ga\" count=\"{vertices}\" stride=\"3\"><param type=\"float\"/>\
         </accessor></technique_common></source>\
         <vertices id=\"gv\"><input semantic=\"POSITION\" source=\"#gp\"/></vertices>\
         {primitives}</mesh></geometry></library_geometries>",
        n = vertices * 3
    )
}

const PLACE_G: &str = "<node><instance_geometry url=\"#g\"/></node>";

#[test]
fn an_array_count_the_file_cannot_back_reserves_nothing() {
    let g = geometry(3, "").replace("count=\"9\"", "count=\"100000000\"");
    let xml = collada("", &g, PLACE_G);
    let (_, largest) = cost(&xml, &ImageMap::new());
    assert!(
        largest < 1 << 20,
        "a {}-byte file asked for {largest} bytes at once",
        xml.len()
    );
}

#[test]
#[ignore = "audit2-import F26"]
fn many_namespace_declarations_are_not_copied_for_every_element() {
    let names: String = (0..2000).map(|i| format!("xmlns:n{i}=\"u{i}\" ")).collect();
    let many = format!(
        "<extra><technique profile=\"x\">{}</technique></extra>",
        "<e/>".repeat(2000)
    );
    let scene = format!("<node><extra><technique profile=\"y\"/></extra></node>{many}");
    let xml = collada(&names, "", &scene);
    let (total, _) = cost(&xml, &ImageMap::new());
    assert!(
        total < 1000 * xml.len(),
        "a {}-byte file cost {total} bytes of allocation",
        xml.len()
    );
}

#[test]
#[ignore = "audit2-import F48"]
fn each_primitive_group_does_not_copy_every_position() {
    const VERTICES: usize = 20_000;
    let group = "<triangles count=\"1\"><input semantic=\"VERTEX\" source=\"#gv\" offset=\"0\"/>\
         <p>0 1 100</p></triangles>";
    let cost_of = |groups: usize| {
        let xml = collada("", &geometry(VERTICES, &group.repeat(groups)), PLACE_G);
        cost(&xml, &ImageMap::new()).0
    };
    let (one, many) = (cost_of(1), cost_of(200));
    assert!(
        many < 3 * one,
        "1 group costs {one} bytes, 200 groups cost {many}"
    );
}

#[test]
#[ignore = "audit2-import F49"]
fn one_picture_under_many_materials_is_not_copied_for_each() {
    const IMAGE: usize = 1 << 20;
    let effects: String = (0..100)
        .map(|i| {
            format!(
                "<effect id=\"e{i}\"><profile_COMMON>\
                 <newparam sid=\"surf\"><surface type=\"2D\"><init_from>img</init_from></surface>\
                 </newparam><newparam sid=\"samp\"><sampler2D><source>surf</source></sampler2D>\
                 </newparam><technique sid=\"t\"><lambert><diffuse>\
                 <texture texture=\"samp\" texcoord=\"UV\"/></diffuse></lambert></technique>\
                 </profile_COMMON></effect>"
            )
        })
        .collect();
    let materials: String = (0..100)
        .map(|i| format!("<material id=\"m{i}\"><instance_effect url=\"#e{i}\"/></material>"))
        .collect();
    let libraries = format!(
        "<library_images><image id=\"img\"><init_from>wood.png</init_from></image>\
         </library_images><library_effects>{effects}</library_effects>\
         <library_materials>{materials}</library_materials>"
    );
    let mut images = ImageMap::new();
    images.insert(
        "wood.png".into(),
        (vec![0; IMAGE], kernel::ImageFormat::Png),
    );
    let (total, _) = cost(&collada("", &libraries, ""), &images);
    assert!(
        total < 20 * IMAGE,
        "one {IMAGE}-byte picture cost {total} bytes of allocation"
    );
}
