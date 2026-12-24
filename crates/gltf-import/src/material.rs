//! glTF material → kernel [`Material`] translation.
//!
//! Maps each glTF material's `pbrMetallicRoughness.baseColorFactor` to a solid
//! color and, when a `baseColorTexture` is present with an *embedded* image
//! (GLB buffer view or `data:` URI), attaches a kernel [`Texture`] carrying the
//! image's **encoded** bytes (PNG/JPEG) — the pixel data is never decoded here.
//!
//! `baseColorFactor` is linear; a kernel color is the sRGB bytes a person sees,
//! so the factor's color channels are encoded on the way in.
//!
//! `metallicFactor` and `roughnessFactor` become a kernel [`Pbr`], except for
//! the pairs that mean a plain material (see [`surface`]).
//!
//! The resulting `materials` vec is dense and parallel to `document.materials()`,
//! so a primitive's `material().index()` is also its kernel material index.

use std::collections::HashMap;

use gltf::Gltf;
use gltf::image::Source as ImageSource;
use kernel::{ImageFormat, Material, Pbr, Rgba8, Texture, trig};

use crate::buffers::decode_data_uri;

/// Built materials plus any image URIs that could not be resolved in-memory.
pub struct MaterialTable {
    /// Deduplicated materials.
    pub materials: Vec<Material>,
    /// Maps each glTF material index → dense index into `materials`.
    pub remap: Vec<u32>,
    /// External image URIs / unsupported codecs that were skipped.
    pub missing: Vec<String>,
}

/// Identifies a resulting material: packed color; with a texture, its image
/// index and the bits of its tile size; and the bits of the metallic and
/// roughness factors (`None` for a plain material).
type MaterialKey = (u32, Option<(usize, [u64; 2])>, Option<(u32, u32)>);

/// Factor pairs that import as plain: the kernel's own plain, what Hew's GLB
/// export writes for every plain material, and what the `gltf` crate reports
/// when a file states neither.
const PLAIN_PAIRS: [(f32, f32); 3] = [(0.0, 1.0), (0.0, 0.8), (1.0, 1.0)];
const PLAIN_TOLERANCE: f32 = 0.001;

/// Build the deduplicated material table from a parsed glTF document.
///
/// SketchUp→glTF (and many exporters) emit a separate material per object even
/// when they share the same color + texture image — here, 748 materials over
/// just 17 images. Resolving a texture per material copies the (often large)
/// encoded image bytes once *per material*, ballooning a 21 MB file to ~1.5 GB
/// resident. We dedup by the resulting material: each distinct (color, image,
/// surface) triple becomes one kernel material (image resolved once), and
/// `remap` rewrites each glTF material index onto it. For a textured material,
/// a tile size Hew recorded is part of the key.
pub fn build(gltf: &Gltf, buffers: &[Option<Vec<u8>>]) -> MaterialTable {
    let mut materials: Vec<Material> = Vec::new();
    let mut missing = Vec::new();
    let mut remap: Vec<u32> = Vec::new();
    let mut seen: HashMap<MaterialKey, u32> = HashMap::new();

    for (i, mat) in gltf.document.materials().enumerate() {
        let pbr = mat.pbr_metallic_roughness();
        let color = factor_to_rgba8(pbr.base_color_factor());
        let img_idx = pbr
            .base_color_texture()
            .map(|info| info.texture().source().index());

        let surface = surface(pbr.metallic_factor(), pbr.roughness_factor());
        let world_size = texture_size(mat.extras());

        let key = (
            pack_rgba(color),
            img_idx.map(|image| (image, world_size.map(f64::to_bits))),
            surface
                .as_ref()
                .map(|p| (p.metallic.to_bits(), p.roughness.to_bits())),
        );
        if let Some(&dense) = seen.get(&key) {
            remap.push(dense);
            continue;
        }

        let name = mat
            .name()
            .map(str::to_string)
            .unwrap_or_else(|| format!("material_{i}"));
        let texture = pbr.base_color_texture().and_then(|info| {
            let image = info.texture().source();
            let found = resolve_image(gltf, &image, buffers);
            if found.is_none() {
                let label = image_label(gltf, &image);
                if !missing.contains(&label) {
                    missing.push(label);
                }
            }
            found.map(|(bytes, format)| Texture {
                image: bytes,
                format,
                world_size,
            })
        });

        let dense = materials.len() as u32;
        let mut material = match texture {
            Some(tex) => Material::textured(name, color, tex),
            None => Material::solid(name, color),
        };
        material.pbr = surface;
        materials.push(material);
        seen.insert(key, dense);
        remap.push(dense);
    }

    MaterialTable {
        materials,
        remap,
        missing,
    }
}

/// The surface properties for a glTF factor pair, or `None` for a plain
/// material. A non-finite factor counts as unstated (the glTF default, 1.0)
/// and a finite one is clamped to 0..=1, so the result is always valid to
/// store and to export again.
fn surface(metallic: f32, roughness: f32) -> Option<Pbr> {
    // Adding 0.0 turns -0.0 into 0.0, so both dedup to one material.
    let unit = |x: f32| {
        if x.is_finite() {
            x.clamp(0.0, 1.0) + 0.0
        } else {
            1.0
        }
    };
    let (metallic, roughness) = (unit(metallic), unit(roughness));
    let near = |a: f32, b: f32| (a - b).abs() <= PLAIN_TOLERANCE;
    let plain = PLAIN_PAIRS
        .iter()
        .any(|&(m, r)| near(metallic, m) && near(roughness, r));
    (!plain).then_some(Pbr {
        metallic,
        roughness,
        ..Pbr::PLAIN
    })
}

/// Pack an `Rgba8` into a `u32` for use as a hash key.
fn pack_rgba(c: Rgba8) -> u32 {
    (c.r as u32) << 24 | (c.g as u32) << 16 | (c.b as u32) << 8 | c.a as u32
}

/// What the report calls a picture that did not come in: the file it names, or
/// else its own name or number (never the contents of a `data:` URI).
fn image_label(gltf: &Gltf, image: &gltf::Image) -> String {
    let json = &gltf.document.as_json().images[image.index()];
    match &json.uri {
        Some(uri) if json.buffer_view.is_none() && !uri.starts_with("data:") => uri.clone(),
        _ => image
            .name()
            .map(str::to_string)
            .unwrap_or_else(|| format!("embedded image {}", image.index())),
    }
}

/// Resolve an image to `(encoded bytes, format)` if it is embedded and a
/// supported codec; otherwise `None`.
fn resolve_image(
    gltf: &Gltf,
    image: &gltf::Image,
    buffers: &[Option<Vec<u8>>],
) -> Option<(Vec<u8>, ImageFormat)> {
    // `Image::source` unwraps these, and the validator does not require them.
    let json = &gltf.document.as_json().images[image.index()];
    let complete = match json.buffer_view {
        Some(_) => json.mime_type.is_some(),
        None => json.uri.is_some(),
    };
    if !complete {
        return None;
    }
    match image.source() {
        ImageSource::View { view, mime_type } => {
            let format = mime_to_format(mime_type)?;
            let buf = buffers.get(view.buffer().index())?.as_ref()?;
            let start = view.offset();
            let end = start.checked_add(view.length())?;
            let bytes = buf.get(start..end)?.to_vec();
            Some((bytes, format))
        }
        ImageSource::Uri { uri, mime_type } => {
            // A `data:` URI may declare its own mime in the header; prefer the
            // glTF-declared `mime_type` when present, else sniff the URI header.
            let format = mime_type
                .and_then(mime_to_format)
                .or_else(|| uri_mime(uri).and_then(mime_to_format))?;
            let bytes = decode_data_uri(uri)?;
            Some((bytes, format))
        }
    }
}

fn mime_to_format(mime: &str) -> Option<ImageFormat> {
    match mime {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" => Some(ImageFormat::Jpeg),
        _ => None,
    }
}

/// Extract the mime from a `data:<mime>;base64,...` URI header.
fn uri_mime(uri: &str) -> Option<&str> {
    let rest = uri.strip_prefix("data:")?;
    let end = rest.find([';', ','])?;
    Some(&rest[..end])
}

/// The texture tile size in meters that Hew's own GLB export records in the
/// material's `extras` (`TEXTURE_SIZE_EXTRA` in `crates/mesh-export`), else
/// 1 × 1 m. A size under the making tolerance is no tile a person made, and
/// dividing by it would overflow texture coordinates, so it counts as missing.
/// The faces read here carry the size in their texture coordinates; this is
/// for faces painted later.
fn texture_size(extras: &gltf::json::Extras) -> [f64; 2] {
    use gltf::json::{deserialize::from_str, extras::RawValue};
    extras
        .as_ref()
        .and_then(|raw| from_str::<HashMap<String, Box<RawValue>>>(raw.get()).ok())
        .and_then(|map| from_str::<[f64; 2]>(map.get("hewTextureSize")?.get()).ok())
        .filter(|size| {
            size.iter()
                .all(|s| s.is_finite() && *s >= kernel::tol::MAKING)
        })
        .unwrap_or([1.0, 1.0])
}

/// Convert a glTF `[r,g,b,a]` base color factor to Hew's 8-bit sRGB color.
/// The factor's red, green and blue are linear light and take the sRGB curve
/// (IEC 61966-2-1); its alpha is a coverage and takes none.
fn factor_to_rgba8(f: [f32; 4]) -> Rgba8 {
    let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    let srgb = |x: f32| {
        let l = x.clamp(0.0, 1.0);
        byte(if l <= 0.003_130_8 {
            l * 12.92
        } else {
            1.055 * trig::powf(f64::from(l), 1.0 / 2.4) as f32 - 0.055
        })
    };
    Rgba8::rgba(srgb(f[0]), srgb(f[1]), srgb(f[2]), byte(f[3]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sRGB decoding curve (IEC 61966-2-1), which a glTF writer applies.
    fn decode(c: u8) -> f32 {
        let s = f32::from(c) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            trig::powf(f64::from((s + 0.055) / 1.055), 2.4) as f32
        }
    }

    /// The factor is linear light; alpha is not a color and has no curve.
    #[test]
    fn every_channel_value_survives_the_linear_factor() {
        for c in 0..=255u8 {
            let alpha = f32::from(c) / 255.0;
            let got = factor_to_rgba8([decode(c), decode(c), decode(c), alpha]);
            assert_eq!((got.r, got.g, got.b, got.a), (c, c, c, c));
        }
    }

    /// NaN cannot be written in JSON, so it is only reachable here.
    #[test]
    fn non_finite_factors_count_as_unstated() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(surface(bad, bad), None);
            let p = surface(bad, 0.25).expect("(1, 0.25) is reflective");
            assert_eq!((p.metallic, p.roughness), (1.0, 0.25));
            let p = surface(0.25, bad).expect("(0.25, 1) is reflective");
            assert_eq!((p.metallic, p.roughness), (0.25, 1.0));
        }
    }

    /// Every sRGB byte survives being decoded to linear, as an exporter
    /// does, and read back; alpha is not on the curve.
    #[test]
    #[allow(clippy::disallowed_methods)]
    fn every_srgb_byte_survives_the_linear_factor() {
        for byte in 0..=u8::MAX {
            let s = f32::from(byte) / 255.0;
            let linear = if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            };
            assert_eq!(
                factor_to_rgba8([linear, linear, linear, s]),
                Rgba8::rgba(byte, byte, byte, byte)
            );
        }
        assert_eq!(
            factor_to_rgba8([-1.0, 2.0, f32::NAN, 0.5]),
            Rgba8::rgba(0, 255, 0, 128)
        );
    }

    /// Only a pair of lengths a person could make is a tile size; other tools' extras,
    /// of any shape, leave the default.
    #[test]
    fn a_texture_size_is_read_only_when_it_is_one() {
        let read = |json: &str| {
            texture_size(&Some(
                gltf::json::deserialize::from_str(json).expect("valid JSON"),
            ))
        };
        assert_eq!(
            read(r#"{"a": [1], "hewTextureSize": [0.3, 0.7]}"#),
            [0.3, 0.7]
        );
        for other in [
            r#"{"hewTextureSize": [0, 1]}"#,
            r#"{"hewTextureSize": [-1, 1]}"#,
            r#"{"hewTextureSize": [1e-300, 1]}"#,
            r#"{"hewTextureSize": [1, 0.0000099]}"#,
            r#"{"hewTextureSize": [null, 1]}"#,
            r#"{"hewTextureSize": "big"}"#,
            r#"{}"#,
            r#""text""#,
            "7",
        ] {
            assert_eq!(read(other), [1.0, 1.0], "{other}");
        }
        assert_eq!(texture_size(&None), [1.0, 1.0]);
    }
}
