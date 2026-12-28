//! The EXIF orientation of an embedded JPEG. Browsers, and Hew, show the
//! picture turned as it says; glTF consumers do not all agree. A GLB
//! therefore carries the stored pixels with the tag reset, and texture
//! coordinates that lay them out as Hew shows them.

use kernel::{ImageFormat, Texture};

/// A JPEG whose first EXIF block turns or mirrors the picture.
pub(crate) struct Turn {
    /// The orientation, 2 to 8.
    orientation: u16,
    /// Where its two bytes lie in the file, and their byte order.
    at: usize,
    little: bool,
}

impl Turn {
    /// `None` when the picture is shown as stored.
    pub(crate) fn of(texture: &Texture) -> Option<Turn> {
        if texture.format != ImageFormat::Jpeg {
            return None;
        }
        let (start, tiff) = exif_block(&texture.image)?;
        let little = match tiff.get(..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let u16_at = |at: usize| {
            let b: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
            Some(if little {
                u16::from_le_bytes(b)
            } else {
                u16::from_be_bytes(b)
            })
        };
        let b: [u8; 4] = tiff.get(4..8)?.try_into().ok()?;
        let ifd = usize::try_from(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
        .ok()?;
        // A count past the block's end stops at the first entry out of it.
        for i in 0..usize::from(u16_at(ifd)?) {
            let entry = ifd.checked_add(2 + i * 12)?;
            if u16_at(entry)? == 0x0112 {
                let value = entry.checked_add(8)?;
                let orientation = u16_at(value)?;
                return (2..=8).contains(&orientation).then_some(Turn {
                    orientation,
                    at: start + value,
                    little,
                });
            }
        }
        None
    }

    /// The image with its orientation tag reset to "as stored".
    pub(crate) fn untagged(&self, image: &[u8]) -> Vec<u8> {
        let mut out = image.to_vec();
        out[self.at..self.at + 2].copy_from_slice(&if self.little {
            1u16.to_le_bytes()
        } else {
            1u16.to_be_bytes()
        });
        out
    }

    /// Where a point of the picture as shown (`u` right, `v` down, in tiles)
    /// lies in the stored pixels.
    pub(crate) fn stored(&self, u: f32, v: f32) -> (f32, f32) {
        match self.orientation {
            2 => (1.0 - u, v),
            3 => (1.0 - u, 1.0 - v),
            4 => (u, 1.0 - v),
            5 => (v, u),
            6 => (v, 1.0 - u),
            7 => (1.0 - v, 1.0 - u),
            _ => (1.0 - v, u),
        }
    }

    /// The tile size of the stored picture: 5 to 8 lay it on its side.
    pub(crate) fn tile(&self, [width, height]: [f64; 2]) -> [f64; 2] {
        if self.orientation >= 5 {
            [height, width]
        } else {
            [width, height]
        }
    }
}

/// The first EXIF block of a JPEG, after its `Exif\0\0` header, and where it
/// starts in the file.
fn exif_block(jpeg: &[u8]) -> Option<(usize, &[u8])> {
    let mut at = 2; // past the start-of-image marker
    loop {
        let &[0xff, marker] = jpeg.get(at..at + 2)? else {
            return None;
        };
        match marker {
            // A fill byte before a marker.
            0xff => at += 1,
            // Markers with no length.
            0x01 | 0xd0..=0xd8 => at += 2,
            // Image data or the end: the header is over.
            0xd9 | 0xda => return None,
            _ => {
                let length: [u8; 2] = jpeg.get(at + 2..at + 4)?.try_into().ok()?;
                let end = at + 2 + usize::from(u16::from_be_bytes(length));
                let payload = jpeg.get(at + 4..end)?;
                if marker == 0xe1 && payload.starts_with(b"Exif\0\0") {
                    return Some((at + 10, &payload[6..]));
                }
                at = end;
            }
        }
    }
}
