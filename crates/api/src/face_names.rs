//! Which `$face` tokens still name their face after a later command of the
//! same transaction (docs/agents/HEW_API.md §5.2).
//!
//! A face id is only good inside the mesh it was read from. A command that
//! builds the solid's mesh anew hands the same ids out again, to other faces,
//! and a command that splits a face leaves the id on one of the parts. Either
//! would let a token land on a face its command never made, so
//! [`Watched::forget_reshaped`] compares each named face before and after and
//! forgets the token (`face_token_stale`) unless the face is plainly the one
//! it was.

use crate::commands::solid::face_through_path;
use crate::commands::{Ctx, FaceTokens};
use crate::geom::{self, API_SURFACE_TOL};
use crate::locate::{self, FaceRef};
use kernel::{FaceId, Object, ObjectId, Point3, Vec3};
use std::collections::BTreeMap;

/// The solids the tokens name, as they stood before a command, and what is
/// known of how the command moves faces.
pub(crate) struct Watched {
    before: BTreeMap<ObjectId, Object>,
    /// The command places whole solids and never changes a mesh's faces.
    places: bool,
    /// The face a Push/Pull moves, and how far along its normal.
    pushed: Option<(FaceRef, f64)>,
}

impl Watched {
    /// Before `method` runs with `params`. The solids are copy-on-write, so
    /// holding them costs no mesh copy until the command writes one.
    pub(crate) fn new(ctx: &Ctx, method: &str, params: &serde_json::Value) -> Watched {
        let mut before = BTreeMap::new();
        for &(object, _) in ctx.face_tokens.values().flat_map(|keys| keys.values()) {
            if let Some(o) = ctx.doc.object(object) {
                before.entry(object).or_insert_with(|| o.clone());
            }
        }
        let pushed = (!before.is_empty() && method == "hew.solid.push_pull")
            .then(|| {
                let face = face_through_path(ctx, params.get("face")?).ok()?;
                let face = locate::resolve_face(ctx, &face).ok()?;
                Some((face, params.get("distance")?.as_f64()?))
            })
            .flatten();
        Watched {
            before,
            places: method.starts_with("hew.entity.") || method.starts_with("hew.component."),
            pushed,
        }
    }

    /// After the command: a token whose face was split, or whose id now
    /// belongs to another face, names no face any more. Tokens the command
    /// itself minted sit under `minted_under` and are left alone.
    pub(crate) fn forget_reshaped(
        &self,
        doc: &kernel::Document,
        tokens: &mut FaceTokens,
        minted_under: Option<&str>,
    ) {
        if self.places {
            return;
        }
        for (label, keys) in tokens.iter_mut() {
            if Some(label.as_str()) == minted_under {
                continue;
            }
            for (object, face) in keys.values_mut() {
                let (Some(was), Some(is)) = (self.before.get(object), doc.object(*object)) else {
                    continue;
                };
                if same_rings(was, is) || !is.faces().contains_key(*face) {
                    continue;
                }
                let moved = self
                    .pushed
                    .filter(|(p, _)| p.object == *object && p.face == *face)
                    .map(|(_, d)| d);
                if !same_face(was, is, *face, moved) {
                    // The null id: never live, so the token answers stale.
                    *face = FaceId::default();
                }
            }
        }
    }
}

/// The command wrote none of the tables a face's outline is read from (a
/// paint, say). A written table is always a new one while `was` is held.
fn same_rings(was: &Object, is: &Object) -> bool {
    std::ptr::eq(was.vertices(), is.vertices())
        && std::ptr::eq(was.half_edges(), is.half_edges())
        && std::ptr::eq(was.loops(), is.loops())
}

/// A face's outline, with its normal.
struct Outline {
    normal: Vec3,
    outer: Vec<Point3>,
    holes: Vec<Vec<Point3>>,
}

impl Outline {
    fn of(obj: &Object, face: FaceId) -> Option<Outline> {
        let f = obj.faces().get(face)?;
        Some(Outline {
            normal: f.plane.normal(),
            outer: obj.loop_positions(f.outer_loop).collect(),
            holes: f
                .inner_loops
                .iter()
                .map(|&l| obj.loop_positions(l).collect())
                .collect(),
        })
    }

    fn shifted(mut self, by: Vec3) -> Outline {
        for p in self.outer.iter_mut().chain(self.holes.iter_mut().flatten()) {
            *p = *p + by;
        }
        self
    }

    /// `other` lies in this outline's plane, facing the same way.
    fn coplanar(&self, other: &Outline) -> bool {
        self.normal.dot(other.normal) > 0.0
            && self.outer.first().is_some_and(|&o| {
                other
                    .outer
                    .iter()
                    .all(|&p| (p - o).dot(self.normal).abs() <= API_SURFACE_TOL)
            })
    }

    /// The inside of one holds a point well inside the other. For outlines
    /// in one plane.
    fn overlaps(&self, other: &Outline) -> bool {
        let holds = |a: &Outline, b: &Outline| {
            geom::interior_point_of_loops(&b.outer, &b.holes, b.normal)
                .is_some_and(|p| geom::face_contains(&a.outer, &a.holes, a.normal, p))
        };
        holds(self, other) || holds(other, self)
    }

    /// `other` has the same outer ring, wherever each starts.
    fn same_outer(&self, other: &Outline) -> bool {
        let (a, b) = (&self.outer, &other.outer);
        a.len() == b.len()
            && (0..b.len()).any(|start| {
                a.iter()
                    .zip(b.iter().cycle().skip(start))
                    .all(|(&p, &q)| (p - q).length() <= API_SURFACE_TOL)
            })
    }

    /// How many faces of `obj` lie in this outline's plane within its outer
    /// ring, whether in its holes or not.
    fn faces_within(&self, obj: &Object) -> usize {
        obj.faces()
            .keys()
            .filter_map(|f| Outline::of(obj, f))
            .filter(|o| {
                self.coplanar(o)
                    && geom::interior_point_of_loops(&o.outer, &o.holes, o.normal)
                        .is_some_and(|p| geom::ring_contains(&self.outer, self.normal, p))
            })
            .count()
    }
}

/// `face` of `is` is the face it was in `was`: it lies where it lay, larger
/// or smaller where a neighbor moved, and no other face took part of its
/// place. A shape that moved or changed size within the face took none of it:
/// the face's outer ring is as it was, with no more faces inside than before.
/// `moved` is how far the command itself pushed it.
fn same_face(was: &Object, is: &Object, face: FaceId, moved: Option<f64>) -> bool {
    let (Some(old), Some(new)) = (Outline::of(was, face), Outline::of(is, face)) else {
        return false;
    };
    if old.outer == new.outer && old.holes == new.holes {
        return true;
    }
    if old.coplanar(&new) && old.same_outer(&new) && new.faces_within(is) <= old.faces_within(was) {
        return true;
    }
    let by = old.normal * moved.unwrap_or(0.0);
    let old = old.shifted(by);
    old.coplanar(&new)
        && old.overlaps(&new)
        && !is.faces().keys().filter(|&f| f != face).any(|f| {
            Outline::of(is, f).is_some_and(|other| old.coplanar(&other) && old.overlaps(&other))
        })
}
