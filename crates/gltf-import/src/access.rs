//! What the `gltf` crate's readers can take.
//!
//! They assume a well-formed accessor and panic on one that is not, which the
//! wasm build cannot catch, and they reserve memory for whatever element count
//! the file states. Every accessor is looked at here before it is read.

use std::cell::Cell;

use gltf::accessor::{DataType, Dimensions};
use gltf::{Accessor, buffer};

/// How an accessor may be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// The reader can take it.
    Readable,
    /// Its data is not there (an unloaded buffer, or a range past the end);
    /// the reader answers `None`.
    Absent,
    /// The reader would panic on it.
    Unreadable,
    /// It asks for more elements with no data behind them than an import
    /// reads ([`Unbacked`]).
    TooLarge,
}

/// The element layouts a reader accepts.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Positions,
    Indices,
    TexCoords,
}

/// How many more elements with no data behind them one import may read. An
/// accessor with no buffer view is all zeros but for its sparse values, so
/// nothing in the file bounds its count, and every primitive naming it reads
/// it again.
pub(crate) struct Unbacked(Cell<usize>);

impl Unbacked {
    /// What a small file may read.
    const FLOOR: usize = 1 << 20;

    /// As many elements as the file holds bytes, or [`Unbacked::FLOOR`].
    pub(crate) fn for_file(buffers: &[Option<Vec<u8>>]) -> Self {
        let held: usize = buffers.iter().flatten().map(Vec::len).sum();
        Self(Cell::new(held.max(Self::FLOOR)))
    }

    /// Take `count` elements, or none when fewer are left.
    fn take(&self, count: usize) -> bool {
        let left = self.0.get().checked_sub(count);
        if let Some(left) = left {
            self.0.set(left);
        }
        left.is_some()
    }
}

/// How `accessor` may be read as `kind`. Called once for every read, since an
/// accessor with no data behind it is counted against `unbacked`.
pub(crate) fn check(
    accessor: &Accessor,
    kind: Kind,
    buffers: &[Option<Vec<u8>>],
    unbacked: &Unbacked,
) -> Access {
    let data_type = accessor.data_type();
    let dimensions = accessor.dimensions();
    let layout_fits = match kind {
        Kind::Positions => data_type == DataType::F32 && dimensions == Dimensions::Vec3,
        Kind::Indices => {
            matches!(data_type, DataType::U8 | DataType::U16 | DataType::U32)
                && dimensions == Dimensions::Scalar
        }
        Kind::TexCoords => {
            matches!(data_type, DataType::U8 | DataType::U16 | DataType::F32)
                && dimensions == Dimensions::Vec2
        }
    };
    if !layout_fits {
        return Access::Unreadable;
    }
    let size = accessor.size();
    let count = accessor.count();
    let mut ranges = Vec::new();
    match accessor.view() {
        Some(view) => ranges.push((view, accessor.offset(), count, size)),
        None => {
            if accessor.sparse().is_none() {
                return Access::Absent;
            }
        }
    }
    if let Some(sparse) = accessor.sparse() {
        let indices = sparse.indices();
        let index_size = indices.index_type().size();
        ranges.push((indices.view(), indices.offset(), sparse.count(), index_size));
        let values = sparse.values();
        ranges.push((values.view(), values.offset(), sparse.count(), size));
    }
    if count == 0 {
        return Access::Unreadable;
    }
    let mut access = Access::Readable;
    for (view, offset, count, size) in ranges {
        match check_range(&view, offset, count, size, buffers) {
            Access::Readable => {}
            Access::Absent => access = Access::Absent,
            refused => return refused,
        }
    }
    if access == Access::Readable && accessor.view().is_none() && !unbacked.take(count) {
        return Access::TooLarge;
    }
    access
}

/// `count` elements of `size` bytes from `offset` into `view`.
fn check_range(
    view: &buffer::View,
    offset: usize,
    count: usize,
    size: usize,
    buffers: &[Option<Vec<u8>>],
) -> Access {
    let stride = view.stride().unwrap_or(size);
    if stride < size || count == 0 {
        return Access::Unreadable;
    }
    let (Some(view_end), Some(end)) = (
        view.offset().checked_add(view.length()),
        stride
            .checked_mul(count - 1)
            .and_then(|n| n.checked_add(offset))
            .and_then(|n| n.checked_add(size)),
    ) else {
        return Access::Unreadable;
    };
    let held = buffers
        .get(view.buffer().index())
        .and_then(Option::as_deref)
        .map_or(0, <[u8]>::len);
    if view_end <= held && end <= view.length() {
        Access::Readable
    } else {
        Access::Absent
    }
}
