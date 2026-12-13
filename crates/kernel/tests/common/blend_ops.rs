//! The uneven-chamfer fuzz ops shared by `document_fuzz` and
//! `session_fuzz`: the one kind of blend whose two sides differ, so its
//! record carries a side for every edge and its file the `blend_sides` key.
//! A chamfer may also be made with a pick, so its record keeps one and its
//! file can carry the `blend_picks` key.

use kernel::{
    BlendKind, BlendPick, BlendProfile, BlendSpec, CornerStyle, Document, DocumentError, ObjectId,
};
use proptest::prelude::*;

/// Selectors and sizes of one uneven chamfer.
#[derive(Debug, Clone)]
pub struct UnevenChamfer {
    /// The `pick`-th sharp edge.
    pub pick: usize,
    /// Setback A is `size_frac × 0.3 ×` the shortest edge at either end.
    pub size_frac: f64,
    /// Setback B over setback A (or the reverse, with `flip`); below 1.
    pub ratio: f64,
    /// Swap the two setbacks.
    pub flip: bool,
    /// Side A: 0 the engine's own choice, 1 or 2 one of the edge's faces.
    pub side: u8,
    /// Expand the pick to its logical edge, as the tool picks.
    pub logical: bool,
    /// The pick the spec carries: 0 none, 1 the clicked edge picked with
    /// following on, 2 the clicked edge picked exactly.
    pub picked: u8,
}

pub fn arb_uneven_chamfer() -> impl Strategy<Value = UnevenChamfer> {
    (
        any::<usize>(),
        0.05..1.0f64,
        0.3..0.9f64,
        any::<bool>(),
        0u8..3,
        any::<bool>(),
        0u8..3,
    )
        .prop_map(
            |(pick, size_frac, ratio, flip, side, logical, picked)| UnevenChamfer {
                pick,
                size_frac,
                ratio,
                flip,
                side,
                logical,
                picked,
            },
        )
}

fn profile(size: f64, ratio: f64, flip: bool) -> BlendProfile {
    let (setback_a, setback_b) = if flip {
        (size * ratio, size)
    } else {
        (size, size * ratio)
    };
    BlendProfile::Chamfer {
        setback_a,
        setback_b,
    }
}

/// A typed refusal is a legal answer; `BlendDegenerate` is the engine
/// building a patch that did not stitch, and is a defect.
fn refusal(r: Result<(), DocumentError>) -> Result<(), String> {
    match r {
        Err(e @ DocumentError::Blend(kernel::BlendError::BlendDegenerate)) => {
            Err(format!("the chamfer built invalid topology: {e:?}"))
        }
        _ => Ok(()),
    }
}

/// Chamfers a sharp edge of `object` with unequal setbacks.
pub fn apply_uneven_chamfer(
    doc: &mut Document,
    object: ObjectId,
    op: &UnevenChamfer,
) -> Result<(), String> {
    let Some(obj) = doc.object(object) else {
        return Ok(());
    };
    let sharp = obj.sharp_edges();
    if sharp.is_empty() {
        return Ok(());
    }
    let edge = sharp[op.pick % sharp.len()];
    let Some((a, b)) = obj.edge_endpoints(edge) else {
        return Ok(());
    };
    let shortest = obj
        .edges()
        .keys()
        .filter_map(|e| obj.edge_endpoints(e))
        .filter(|(p, q)| {
            [*p, *q]
                .iter()
                .any(|x| x.approx_eq(a, 1e-12) || x.approx_eq(b, 1e-12))
        })
        .map(|(p, q)| (q - p).length())
        .fold(f64::INFINITY, f64::min);
    let primary = match (op.side, obj.edge_faces_for_test(edge)) {
        (1, Some((f, _))) => Some(f),
        (2, Some((_, f))) => Some(f),
        _ => None,
    };
    let edges = if op.logical {
        obj.logical_edge(edge, true)
    } else {
        vec![edge]
    };
    let pick = match op.picked {
        1 => Some(BlendPick {
            follow: vec![edge],
            exact: Vec::new(),
        }),
        2 => Some(BlendPick {
            follow: Vec::new(),
            exact: vec![edge],
        }),
        _ => None,
    };
    let spec = BlendSpec {
        pick,
        edges,
        profile: profile(op.size_frac * 0.3 * shortest, op.ratio, op.flip),
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    refusal(doc.blend_edges(object, &spec).map(|_| ()))
}

/// Resizes the `pick`-th blend of `object`, if it is an intact chamfer or
/// round, to an uneven chamfer of `factor ×` its size.
pub fn apply_resize_uneven(
    doc: &mut Document,
    object: ObjectId,
    pick: usize,
    factor: f64,
    ratio: f64,
    flip: bool,
) -> Result<(), String> {
    let Ok(feats) = doc.blend_features(object) else {
        return Ok(());
    };
    if feats.is_empty() {
        return Ok(());
    }
    let f = &feats[pick % feats.len()];
    let (Some(size), true, BlendKind::Chamfer | BlendKind::Fillet) = (f.size, f.intact, f.kind)
    else {
        return Ok(());
    };
    let id = f.id;
    refusal(
        doc.resize_blend(object, id, &profile(size * factor, ratio, flip))
            .map(|_| ()),
    )
}
