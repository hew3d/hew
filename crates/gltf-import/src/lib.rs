// Outside the determinism-critical kernel scope (kernel / inference /
// tessellate / mesh-heal). Like `dae-import`, this crate's maps are parse-time
// node/mesh lookups; the shared `mesh-heal` pass (in scope) owns output
// determinism. The workspace clippy.toml ban is suppressed here (submodules too).
#![allow(clippy::disallowed_types)]

//! glTF 2.0 / GLB import for Hew.
//!
//! The export-side sibling of `dae-import`: where COLLADA carries SketchUp
//! models, glTF/GLB is the open mesh-interchange format Blender and most DCC
//! tools round-trip, and what Hew's own export emits.
//!
//! I/O-free and WASM-bound (DEVELOPMENT.md rule 1 — depends on `kernel` +
//! `mesh-heal`, never the reverse). Parsing is in-memory (`gltf::Gltf::from_slice`,
//! handles both `.glb` and `.gltf`); embedded buffers/images are resolved from
//! the GLB binary chunk or `data:` URIs (external-file URIs are reported, not
//! fetched — there is no filesystem here). Texture bytes stay **encoded** (the
//! `image` pixel decoder is deliberately excluded to keep the WASM bundle small).
//!
//! # Pipeline
//!
//! ```text
//! glTF/GLB bytes ──Gltf::from_slice──> gltf::Document (+ GLB blob)
//!   ──buffers.rs──> resolved buffer bytes (blob / data-URI)
//!   ──convert.rs──> per-glTF-mesh raw positions / triangles / material refs / UVs
//!       ──mesh_heal::heal_mesh──> weld + dedup + T-junction + orient + coplanar-merge
//!       ──mesh_heal::uv::fit_uv_frame──> per-face affine UV frames
//!   ──material.rs──> Vec<kernel::Material> (base color + embedded texture)
//!   ──> kernel::ImportScene (defs for shared meshes, instances/objects/groups)
//! ```
//!
//! The heal pass is what turns glTF triangle soup back into *editable* n-gon
//! faces and watertight solids — the whole reason this is a kernel-side crate
//! rather than three.js mesh loading.

mod access;
pub mod buffers;
pub mod convert;
pub mod material;

/// Typed failures from [`import`].
#[derive(Debug, Clone)]
pub enum GltfError {
    /// The bytes could not be parsed as glTF 2.0 / GLB.
    Parse(String),
    /// The file uses a feature Hew does not support for import.
    Unsupported(String),
}

impl std::fmt::Display for GltfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GltfError::Parse(msg) => write!(f, "glTF parse error: {msg}"),
            GltfError::Unsupported(msg) => write!(f, "unsupported glTF feature: {msg}"),
        }
    }
}

impl std::error::Error for GltfError {}

/// A parsed glTF/GLB, ready for `Document::ingest`.
pub struct GltfScene {
    /// The import recipe (`ingest` consumes it).
    pub scene: kernel::ImportScene,
    /// Pictures that could not be resolved in-memory, by file name or image
    /// name; they are dropped, not faked (DEVELOPMENT.md rule 4) — pass to
    /// `ingest` as `textures_missing`.
    pub missing: Vec<String>,
    /// User-visible conversion warnings: unloaded data files, non-manifold
    /// splits, and anything left out (rule 4: loudly, never silently).
    /// Surface these in the import report.
    pub warnings: Vec<String>,
}

/// Parse glTF 2.0 / GLB bytes into a kernel [`ImportScene`](kernel::ImportScene)
/// recipe. I/O-free: all referenced data must be embedded (GLB blob or `data:`
/// URIs).
///
/// On success returns a [`GltfScene`]: the scene, the pictures that did not
/// come in, and any conversion warnings. A totally
/// unparseable file returns `Err(GltfError)`.
pub fn import(bytes: &[u8]) -> Result<GltfScene, GltfError> {
    // The `gltf-json` validator itself can panic on hostile input (e.g. a
    // primitive whose POSITION accessor index is out of range of an empty
    // accessors array indexes `root.accessors[i]` unchecked in 1.4.1), so
    // a byte-mutated file could crash the app instead of failing typed.
    // Contain the whole parse/convert pipeline: a panic becomes a Parse
    // error at this boundary (DEVELOPMENT.md rule 3 — malformed input
    // fails typed, never crashes). On wasm32 (panic = abort) the wrapper
    // is a passthrough; the trap surfaces as a load failure there.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| import_inner(bytes))).unwrap_or_else(
        |_| {
            Err(GltfError::Parse(
                "malformed glTF: parser rejected the file".to_string(),
            ))
        },
    )
}

fn import_inner(bytes: &[u8]) -> Result<GltfScene, GltfError> {
    let (gltf, ignored) = parse(bytes)?;
    let (buffers, unloaded) = buffers::resolve(&gltf);
    let mut warnings = unloaded_warnings(&unloaded);
    let (scene, missing, converted) = convert::build_scene(&gltf, &buffers)?;
    warnings.extend(converted);
    if !ignored.is_empty() {
        warnings.push(format!(
            "this file requires glTF features that are not read yet ({}), so it may \
             look different",
            ignored.join(", "),
        ));
    }
    if places_pictures_differently(&gltf, bytes) {
        warnings.push(
            "some pictures are moved, scaled, turned, or mapped from a second set of \
             coordinates in this file; that is not read yet, so they may sit differently"
                .to_string(),
        );
    }
    Ok(GltfScene {
        scene,
        missing,
        warnings,
    })
}

/// Required extensions that change only how a model looks (or add lights and
/// notes), never its shape. A file requiring only these is imported without
/// them. Anything else required refuses the file, as the validator does.
const LOOKS_ONLY: [&str; 19] = [
    "EXT_texture_avif",
    "EXT_texture_webp",
    "KHR_lights_punctual",
    "KHR_materials_anisotropy",
    "KHR_materials_clearcoat",
    "KHR_materials_dispersion",
    "KHR_materials_emissive_strength",
    "KHR_materials_ior",
    "KHR_materials_iridescence",
    "KHR_materials_pbrSpecularGlossiness",
    "KHR_materials_sheen",
    "KHR_materials_specular",
    "KHR_materials_transmission",
    "KHR_materials_unlit",
    "KHR_materials_variants",
    "KHR_materials_volume",
    "KHR_texture_basisu",
    "KHR_texture_transform",
    "MSFT_texture_dds",
];

/// Extensions under which a texture names its picture, with no plain `source`.
const PICTURE_SOURCES: [&str; 4] = [
    "EXT_texture_avif",
    "EXT_texture_webp",
    "KHR_texture_basisu",
    "MSFT_texture_dds",
];

/// Parse and validate, and name the required extensions that were set aside.
/// The validator indexes the accessor array with each POSITION index before
/// checking it, so that is checked first.
fn parse(bytes: &[u8]) -> Result<(gltf::Gltf, Vec<String>), GltfError> {
    let error = |e: gltf::Error| GltfError::Parse(e.to_string());
    let gltf = gltf::Gltf::from_slice_without_validation(bytes).map_err(error)?;
    let blob = gltf.blob;
    let mut json = gltf.document.into_json();
    let mut ignored = Vec::new();
    if json
        .extensions_required
        .iter()
        .all(|e| LOOKS_ONLY.contains(&e.as_str()))
    {
        ignored = std::mem::take(&mut json.extensions_required);
        ignored.sort();
        ignored.dedup();
    }
    if ignored
        .iter()
        .any(|e| PICTURE_SOURCES.contains(&e.as_str()))
    {
        name_picture_sources(&mut json, bytes);
    }
    let accessors = json.accessors.len();
    let out_of_range = json
        .meshes
        .iter()
        .flat_map(|m| &m.primitives)
        .flat_map(|p| &p.attributes)
        .any(|(_, index)| index.value() >= accessors);
    if out_of_range {
        return Err(GltfError::Parse(
            "a mesh refers to vertex data the file does not have".to_string(),
        ));
    }
    let document = gltf::Document::from_json(json).map_err(error)?;
    Ok((gltf::Gltf { document, blob }, ignored))
}

/// Give each texture with no `source` the picture its extension names, so it
/// is reported as a picture that cannot be read rather than refusing the file.
fn name_picture_sources(json: &mut gltf::json::Root, bytes: &[u8]) {
    let Some(root) = json_value(bytes) else {
        return;
    };
    let images = json.images.len();
    for (i, texture) in json.textures.iter_mut().enumerate() {
        if texture.source.value() < images {
            continue;
        }
        let named = PICTURE_SOURCES.iter().find_map(|extension| {
            root.pointer(&format!("/textures/{i}/extensions/{extension}/source"))?
                .as_u64()
                .filter(|&n| n < images as u64)
        });
        if let Some(n) = named {
            texture.source = gltf::json::Index::new(n as u32);
        }
    }
}

/// The file's JSON as written, extensions and all.
fn json_value(bytes: &[u8]) -> Option<gltf::json::Value> {
    let json = if bytes.starts_with(b"glTF") {
        gltf::binary::Glb::from_slice(bytes).ok()?.json
    } else {
        bytes.into()
    };
    gltf::json::deserialize::from_slice(&json).ok()
}

/// The report lines for the buffers not in the bytes given: a few by name,
/// the rest as a count.
fn unloaded_warnings(unloaded: &[String]) -> Vec<String> {
    const NAMED: usize = 8;
    let mut lines: Vec<String> = unloaded
        .iter()
        .take(NAMED)
        .map(|uri| unloaded_warning(uri))
        .collect();
    let extra = unloaded.len().saturating_sub(NAMED);
    if extra > 0 {
        lines.push(format!(
            "{extra} more data file{} not loaded, so the parts of the model stored in \
             them are missing",
            if extra == 1 { " was" } else { "s were" },
        ));
    }
    lines
}

/// The report line for a buffer that is not in the bytes given.
fn unloaded_warning(uri: &str) -> String {
    let name = if uri.starts_with("data:") {
        "embedded data"
    } else {
        uri
    };
    format!("'{name}' was not loaded, so the parts of the model stored in it are missing")
}

/// Whether any picture is placed by something the import does not read: a
/// texture coordinate set other than the first, or a texture transform.
fn places_pictures_differently(gltf: &gltf::Gltf, bytes: &[u8]) -> bool {
    let second_set = gltf.document.materials().any(|m| {
        m.pbr_metallic_roughness()
            .base_color_texture()
            .is_some_and(|t| t.tex_coord() != 0)
    });
    if second_set {
        return true;
    }
    // The crate drops extensions it was not built for, so a transform is read
    // from the JSON, and only when the file says it uses one.
    if !gltf
        .document
        .extensions_used()
        .any(|e| e == "KHR_texture_transform")
    {
        return false;
    }
    let Some(root) = json_value(bytes) else {
        return false;
    };
    let materials = root.get("materials").and_then(|m| m.as_array());
    materials.into_iter().flatten().any(|material| {
        let transform = material
            .pointer("/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform");
        let differs = |key: &str, identity: f64| {
            transform
                .and_then(|t| t.get(key))
                .is_some_and(|v| match v.as_array() {
                    Some(a) => a.iter().any(|x| x.as_f64() != Some(identity)),
                    None => v.as_f64() != Some(identity),
                })
        };
        differs("offset", 0.0)
            || differs("rotation", 0.0)
            || differs("scale", 1.0)
            || differs("texCoord", 0.0)
    })
}
