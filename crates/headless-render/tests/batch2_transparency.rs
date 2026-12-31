//! `hew.view.snapshot` with `transparency`: a surface whose material has
//! alpha below 255 is blended over what lies behind it. Without the option
//! the picture is the one the renderer made before the option existed.
//!
//! The request goes through the command, so these tests hold whatever shape
//! the renderer's own entry point takes. The reference picture is rewritten
//! by `REGENERATE_SNAPSHOT_REFERENCE=1`; it was made by the renderer as it
//! was before the option, and should not be rewritten to make this pass.

use api::{
    Connection, DispatchOutcome, Grant, Host, Refusal, Request, RequestId, SnapshotParams,
    SnapshotResult,
};
use kernel::{Document, Material, ObjectId, Plane, Point3, Rgba8};
use serde_json::{Value, json};

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

const SIZE: u32 = 128;
const RED: Rgba8 = Rgba8 {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};
const GLASS_BLUE: Rgba8 = Rgba8 {
    r: 0,
    g: 0,
    b: 255,
    a: 128,
};

#[derive(Default)]
struct Renderer {
    last: Option<SnapshotResult>,
}

impl Host for Renderer {
    fn snapshot(
        &mut self,
        doc: &Document,
        params: &SnapshotParams,
    ) -> Result<SnapshotResult, Refusal> {
        let result = headless_render::snapshot(doc, params)?;
        self.last = Some(result.clone());
        Ok(result)
    }
}

/// An axis-aligned box painted one material.
fn add_box(doc: &mut Document, min: [f64; 3], max: [f64; 3], name: &str, color: Rgba8) -> ObjectId {
    let z = min[2];
    let c = [
        Point3::new(min[0], min[1], z),
        Point3::new(max[0], min[1], z),
        Point3::new(max[0], max[1], z),
        Point3::new(min[0], max[1], z),
    ];
    let sketch = doc.add_sketch(Plane::from_polygon(&c).expect("planar"));
    for k in 0..4 {
        doc.sketch_mut(sketch)
            .expect("live")
            .add_segment(c[k], c[(k + 1) % 4])
            .expect("segment");
    }
    let region = doc.extrudable_regions(sketch).expect("live")[0];
    let normal = doc.sketch(sketch).expect("live").plane().normal();
    let distance = (max[2] - min[2]) * normal.z.signum();
    let object = doc
        .extrude_region(sketch, region, distance)
        .expect("extrude")
        .0;
    let material = doc.add_material(Material::solid(name, color));
    doc.set_object_material(object, Some(material))
        .expect("paint");
    object
}

/// A red box, x 0..1, standing behind a thin blue pane that covers its left
/// half as seen from -Y.
fn scene(pane: bool) -> Document {
    let mut doc = Document::new();
    add_box(&mut doc, [0.0, 1.0, 0.0], [1.0, 2.0, 1.0], "red", RED);
    if pane {
        add_box(
            &mut doc,
            [-0.25, 0.0, -0.25],
            [0.5, 0.05, 1.25],
            "glass",
            GLASS_BLUE,
        );
    }
    doc
}

/// Straight down +Y, parallel, 64 pixels to the meter: world `(x, z)` is
/// pixel `(32 + 64x, 96 - 64z)`.
fn front() -> Value {
    json!({ "width": SIZE, "height": SIZE, "camera": {
        "eye": [0.5, -10.0, 0.5], "target": [0.5, 0.0, 0.5], "up": [0, 0, 1],
        "projection": "parallel", "parallel_height": 2.0 } })
}

fn render(doc: &mut Document, mut params: Value, transparency: Option<bool>) -> SnapshotResult {
    if let Some(on) = transparency {
        params["transparency"] = json!(on);
    }
    let mut conn = Connection::new(Grant::core(), "test").with_strict_refusals();
    let mut host = Renderer::default();
    for (id, method, p) in [
        (1, "hew.meta.hello", json!({ "protocol": 1 })),
        (2, "hew.doc.attach", json!({})),
        (3, "hew.view.snapshot", params),
    ] {
        let request = Request {
            document: None,
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(id)),
            method: method.to_string(),
            params: Some(p),
        };
        let DispatchOutcome::Reply(r) = conn.dispatch(&REGISTRY, doc, &mut host, request) else {
            panic!("{method} replies")
        };
        assert!(r.error.is_none(), "{method}: {:?}", r.error);
    }
    host.last.expect("the host rendered")
}

struct Image {
    rgba: Vec<u8>,
    width: u32,
}

impl Image {
    fn decode(png: &[u8]) -> Image {
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .expect("a PNG");
        let mut rgba = vec![0; reader.output_buffer_size().expect("a size")];
        let info = reader.next_frame(&mut rgba).expect("a frame");
        assert_eq!(info.color_type, png::ColorType::Rgba);
        Image {
            rgba,
            width: info.width,
        }
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        self.rgba[i..i + 4].try_into().expect("four bytes")
    }
}

/// Inside both the pane and the box, clear of every edge.
const BEHIND_GLASS: (u32, u32) = (48, 64);
/// On the box, right of the pane.
const BESIDE_GLASS: (u32, u32) = (80, 64);

#[test]
fn the_box_shows_through_the_pane() {
    let image = Image::decode(&render(&mut scene(true), front(), Some(true)).png);
    let [r, _, b, a] = image.pixel(BEHIND_GLASS.0, BEHIND_GLASS.1);
    assert!((48..=208).contains(&r), "red {r}, blue {b}");
    assert!((48..=208).contains(&b), "red {r}, blue {b}");
    assert_eq!(a, 255);
}

#[test]
fn a_pixel_beside_the_pane_is_as_without_the_pane() {
    let with = Image::decode(&render(&mut scene(true), front(), Some(true)).png);
    let without = Image::decode(&render(&mut scene(false), front(), Some(true)).png);
    let (x, y) = BESIDE_GLASS;
    assert_eq!(with.pixel(x, y), without.pixel(x, y));
}

/// The box's left edge lies behind the pane and is drawn through it.
#[test]
fn an_edge_behind_the_pane_shows() {
    let image = Image::decode(&render(&mut scene(true), front(), Some(true)).png);
    let light = |x: u32| {
        let [r, g, b, _] = image.pixel(x, BEHIND_GLASS.1);
        u32::from(r) + u32::from(g) + u32::from(b)
    };
    let darkest = (30..=34).map(light).min().expect("pixels");
    assert!(
        darkest + 20 < light(BEHIND_GLASS.0),
        "{darkest} against {}",
        light(BEHIND_GLASS.0)
    );
}

/// Panes of two colors blend back to front whichever was made first.
#[test]
fn see_through_surfaces_blend_back_to_front_across_objects() {
    let green = Rgba8::rgba(0, 255, 0, 128);
    let near = ([-0.25, 0.0, -0.25], [0.5, 0.05, 1.25], "near", GLASS_BLUE);
    let far = ([-0.25, 0.5, -0.25], [0.5, 0.55, 1.25], "far", green);
    let [first, second] = [[near, far], [far, near]].map(|order| {
        let mut doc = scene(false);
        for (min, max, name, color) in order {
            add_box(&mut doc, min, max, name, color);
        }
        let image = Image::decode(&render(&mut doc, front(), Some(true)).png);
        image.pixel(BEHIND_GLASS.0, BEHIND_GLASS.1)
    });
    assert_eq!(first, second);
    assert!(first[2] > first[1], "the near pane weighs more: {first:?}");
}

/// The id, depth and normals passes report the glass.
#[test]
fn the_other_passes_do_not_change() {
    let mut params = front();
    params["include_ids"] = json!(true);
    params["include_depth"] = json!(true);
    params["include_normals"] = json!(true);
    let mut doc = scene(true);
    let off = render(&mut doc, params.clone(), None);
    let on = render(&mut doc, params, Some(true));
    assert_eq!(on.id_buffer, off.id_buffer);
    assert_eq!(on.id_palette, off.id_palette);
    assert_eq!(on.depth.map(|d| d.png), off.depth.map(|d| d.png));
    assert_eq!(on.normals_png, off.normals_png);
}

#[test]
fn without_the_option_the_picture_is_unchanged() {
    let params = json!({ "width": SIZE, "height": SIZE, "view": "iso" });
    let omitted = render(&mut scene(true), params.clone(), None).png;
    let path = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("tests/fixtures/batch2_opaque_glass.png");
    if std::env::var_os("REGENERATE_SNAPSHOT_REFERENCE").is_some() {
        std::fs::write(&path, &omitted).expect("write the reference");
    }
    let reference = Image::decode(&std::fs::read(&path).expect("the reference"));
    assert!(
        Image::decode(&omitted).rgba == reference.rgba,
        "the default picture changed"
    );
    let off = render(&mut scene(true), params, Some(false)).png;
    assert!(
        Image::decode(&off).rgba == reference.rgba,
        "transparency: false is the default picture"
    );
}
