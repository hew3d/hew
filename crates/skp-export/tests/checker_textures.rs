//! The strict comparison judges a material's texture by its image bytes: a
//! texture that is lost or changed on a save back is a difference, and the
//! count of images a file embeds (thumbnails, previews and textures mixed)
//! is not part of the judgment.

mod common;

use std::sync::{Mutex, MutexGuard, PoisonError};

use common::sweep::compare;
use kernel::{Document, ImageFormat, Material, Rgba8, Texture};

fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn doc_with(name: &str, image: Option<Vec<u8>>) -> Document {
    let mut doc = Document::new();
    let mut m = Material::solid(name, Rgba8::rgb(200, 10, 10));
    m.texture = image.map(|image| Texture {
        image,
        format: ImageFormat::Png,
        world_size: [1.0, 1.0],
    });
    doc.add_material(m);
    doc
}

fn differs(want: &Document, got: &Document) -> bool {
    let _one = serial();
    !compare(want, got).is_empty()
}

#[test]
fn a_lost_texture_image_is_a_difference() {
    assert!(differs(
        &doc_with("Brick", Some(vec![1, 2, 3])),
        &doc_with("Brick", None)
    ));
}

#[test]
fn a_changed_texture_image_is_a_difference() {
    assert!(differs(
        &doc_with("Brick", Some(vec![1, 2, 3])),
        &doc_with("Brick", Some(vec![1, 2, 4]))
    ));
}

#[test]
fn the_same_texture_image_is_not_a_difference() {
    let _one = serial();
    let d = compare(
        &doc_with("Brick", Some(vec![1, 2, 3])),
        &doc_with("Brick", Some(vec![1, 2, 3])),
    );
    assert!(d.is_empty(), "{d:#?}");
}
