//! How a built blend's edges should read, from the geometry alone: the
//! check the curves scoreboard and the single-edge table judge a result by.

use kernel::Point3;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

// -------------------------------------------------------- edge classes

/// How one edge should read, from the geometry alone: the kernel's
/// `edge_smoothness` must agree with it on every edge of every model and
/// every built result (the structure lines draw exactly the `Tangent`
/// class, true-curves finish plan W4).
///
/// - `Seam`: a facet seam of one smooth surface. Both faces claim the same
///   surface, or neither claims one and the edge is marked soft (a facet
///   seam of a faceted surface the engine knows only as facets).
/// - `Tangent`: a joint between two different surfaces, at least one of
///   them claimed, whose true normals agree at both ends: a fillet's rail, a
///   corner patch's border, two strips of one blend meeting smoothly, a
///   slot's flat wall against its round end.
/// - A soft edge between two different surfaces reads `Seam` unless both
///   faces belong to one blend and are tangent: a blend marks the joints
///   inside it soft, but anywhere else the mark is the user's Soften.
/// - `Hard`: everything else, which must be a real crease: two different
///   surfaces whose true normals part by at least [`CREASE_MIN`] at an end
///   (a strip's end against an end face, a miter, two strips meeting over
///   a sharp edge), or two unclaimed faces with no soft mark.
///
/// Between a true normal gap of [`TANGENT_MAX`] and [`CREASE_MIN`] the edge
/// is neither, and that is a failure in itself. An unclaimed strip facet
/// of a fillet against a face of no blend (a swept strip's rail) has no
/// true normal to read; it is judged against the strip's own turn
/// ([`swept_rail_reading`]). Any other unclaimed fillet facet against a
/// face of no blend fails.
///
/// An unclaimed fillet strip facet against a claimed strip of a different
/// blend has no true normal either: it is judged by the surface its own
/// strip claims beside it ([`borrowed_claim_reading`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EdgeReads {
    Hard,
    Seam,
    Tangent,
}

/// The largest gap between two unit normals (a chord) that reads as
/// tangent: far looser than the kernel's own, so float noise never fails
/// the check, and far tighter than any facet.
const TANGENT_MAX: f64 = 1e-6;
/// The smallest gap between two unit normals (a chord, about 1°) that
/// reads as a crease.
const CREASE_MIN: f64 = 0.0175;
/// The smallest gap between two unit normals (a chord, 60°) at which a
/// strip facet against a face of no blend reads as the strip's end, a
/// crease, rather than its rail.
const STRIP_END_MIN: f64 = 1.0;

/// The deepest a bridge's fill may lie past its ball, over the radius:
/// measured 0.149 (the upright valley's valley seam, 0.5745 mm from a 0.5 mm
/// ball's center) and 0.061 (the plinth's seam beside its x = y seam), with
/// a tenth over.
pub const BRIDGE_FILL_MAX: f64 = 0.165;

/// How far off the corner ball's own points a bridge rail's ends may lie:
/// what the kernel's specs compare vertex sets at.
const BRIDGE_POINT: f64 = 1e-6;

/// How far apart two planes' unit normals (a chord) and offsets may be for
/// them to be one face's plane before and after a blend cut it.
const SAME_PLANE: f64 = 1e-7;

/// The face across `rail` from `f`.
pub fn across_rail(
    obj: &kernel::topo::Object,
    f: kernel::ids::FaceId,
    rail: kernel::ids::EdgeId,
) -> Option<kernel::ids::FaceId> {
    let e = &obj.edges()[rail];
    let face_of = |h: kernel::ids::HalfEdgeId| obj.loops()[obj.half_edges()[h].loop_id].face;
    let (a, b) = (face_of(e.half_edge), face_of(e.twin_half_edge?));
    Some(if a == f { b } else { a })
}

/// How far a strip facet `f` turns across its strip from its rail edge
/// `rail`, whether that took the hop, and the normal of the facet it was
/// read to; `n` is `f`'s normal. The kernel's own reading
/// ([`kernel::topo::Object::swept_rail_gap`]), so the scoreboard and the
/// kernel judge a rail's tangency by one measure: the smallest gap (a
/// chord) between `n` and a strip facet of the same blend across an edge of
/// `f` that touches neither end of the rail, or, for a triangle, one facet
/// further on. `None` when neither finds one.
pub fn rail_turn(
    obj: &kernel::topo::Object,
    f: kernel::ids::FaceId,
    n: kernel::Vec3,
    rail: kernel::ids::EdgeId,
) -> Option<(f64, bool, kernel::Vec3)> {
    let wall = across_rail(obj, f, rail)?;
    let g = obj.swept_rail_gap(f, n, rail, wall)?;
    Some((g.turn, g.hop, g.next))
}

/// How the rail edge `rail` between an unclaimed strip facet `f` of a
/// fillet and `wall`, a face of no blend, should read. The strip only
/// approximates a round, so the rail's tangency is judged against the
/// strip's own turn across its section: `g` is how far `f`'s normal parts
/// from the wall's true normal (a chord, the larger at the rail's two
/// ends), and `t` how far the strip turns from `f` to the next facet in
/// from the rail ([`rail_turn`]: across an edge of `f` that touches
/// neither end of the rail, or, for a triangle, one facet further on; the
/// smallest such turn, so a doubtful rail fails rather than passes). Both
/// are the kernel's own reading ([`kernel::RailGap`]), so the line between
/// tangent and creased is drawn in one place. A
/// rail whose gap is no more than that turn is tangent; a gap of
/// [`STRIP_END_MIN`] or more is the strip ending square against the face
/// it stops at, a crease.
///
/// A rail whose gap is more than that turn but short of a square end reads
/// as a crease where the ball rode a convex seam of the solid the strip was
/// cut from (`before`, when given; [`rides_a_seam`]): the rail lies on that
/// seam, and the strip leaves it with a normal within the seam's own fan.
/// Anywhere else such a rail is neither, and fails.
///
/// Fails on a rail with nothing to judge it by: a soft rail (a strip's
/// joint is never a facet seam of its side), a facet with no strip facet
/// in from its rail, or a turn of [`STRIP_END_MIN`] or more, or less than
/// [`CREASE_MIN`]. Limit: a rail farther than [`STRIP_END_MIN`] off its
/// tangent passes as a crease.
pub fn swept_rail_reading(
    obj: &kernel::topo::Object,
    f: kernel::ids::FaceId,
    wall: &kernel::topo::Face,
    rail: kernel::ids::EdgeId,
    ends: [Point3; 2],
    before: Option<&kernel::topo::Object>,
) -> Result<Option<EdgeReads>, String> {
    rail_reading(
        obj,
        f,
        obj.faces()[f].plane.normal(),
        wall,
        rail,
        ends,
        before,
    )
}

/// [`swept_rail_reading`] with `n` as the strip facet's normal.
///
/// An edge the rail rules cannot read may belong to a plane cut across the
/// strip, and is then read by the cut ([`plane_cut_reading`]).
pub fn rail_reading(
    obj: &kernel::topo::Object,
    f: kernel::ids::FaceId,
    n: kernel::Vec3,
    wall: &kernel::topo::Face,
    rail: kernel::ids::EdgeId,
    ends: [Point3; 2],
    before: Option<&kernel::topo::Object>,
) -> Result<Option<EdgeReads>, String> {
    rail_reading_of(
        obj,
        f,
        n,
        wall,
        rail,
        ends,
        before,
        None,
        &Strips::default(),
    )
}

/// [`rail_reading`] of a blend asked for at `radius`, where it is a round.
#[allow(clippy::too_many_arguments)]
fn rail_reading_of(
    obj: &kernel::topo::Object,
    f: kernel::ids::FaceId,
    n: kernel::Vec3,
    wall: &kernel::topo::Face,
    rail: kernel::ids::EdgeId,
    ends: [Point3; 2],
    before: Option<&kernel::topo::Object>,
    radius: Option<f64>,
    strips: &Strips,
) -> Result<Option<EdgeReads>, String> {
    let mut unsound = false;
    let read = side_rail_reading(
        obj,
        f,
        n,
        wall,
        rail,
        ends,
        before,
        radius,
        strips,
        &mut unsound,
    );
    // Only a facet taken as it stands can be on a cut of the solid. An
    // unsound bridge is wrong whatever else its edge could be read as.
    if read.is_err()
        && !unsound
        && !obj.edges()[rail].soft
        && n == obj.faces()[f].plane.normal()
        && let Some(cut) = plane_cut_reading(obj, f, wall, rail)
    {
        return Ok(Some(cut));
    }
    read
}

/// [`rail_reading`] of an edge taken as a rail along one of the strip's
/// side faces. Sets `unsound` where the edge is an unsound bridge's.
#[allow(clippy::too_many_arguments)]
fn side_rail_reading(
    obj: &kernel::topo::Object,
    f: kernel::ids::FaceId,
    n: kernel::Vec3,
    wall: &kernel::topo::Face,
    rail: kernel::ids::EdgeId,
    ends: [Point3; 2],
    before: Option<&kernel::topo::Object>,
    radius: Option<f64>,
    strips: &Strips,
    unsound: &mut bool,
) -> Result<Option<EdgeReads>, String> {
    if obj.edges()[rail].soft {
        return Err("a soft rail between a strip facet and a face of no blend".into());
    }
    let Some(w) = across_rail(obj, f, rail) else {
        return Err("a rail with one face".into());
    };
    if !std::ptr::eq(&obj.faces()[w], wall) {
        return Err("a rail judged against a face it does not border".into());
    }
    // An edge that runs from a corner ball's seam point to its contact is a
    // bridge's, and is judged as one before the readings below, which would
    // otherwise pass it whatever its facet does: an unsound one is wrong,
    // and a sound one reads as they say, or as the crease of the fill where
    // none of them does.
    let bridge = before
        .zip(radius)
        .and_then(|(b, r)| bridge_at(b, obj, f, wall, ends, r, strips));
    *unsound = bridge == Some(false);
    let Some(gap) = obj.swept_rail_gap(f, n, rail, w) else {
        return Err("a strip facet with no neighbor across the strip to judge its rail by".into());
    };
    let t = gap.turn;
    if t >= STRIP_END_MIN {
        return Err(format!(
            "a strip facet that turns {} to its neighbor across the strip",
            sig(t, "")
        ));
    }
    if t < CREASE_MIN {
        return Err("a strip facet with no turn to judge its rail by".into());
    }
    let g = gap.lean;
    let neither = |inner: f64| {
        format!(
            "strip facet neither on its rail's tangent, ending square nor riding a seam (normals {} apart, the strip turns {} inside)",
            sig(g, ""),
            sig(inner, "")
        )
    };
    if bridge == Some(false) {
        Err(neither(interior_turn(obj, f, gap.next).unwrap_or(t)))
    } else if gap.tangent() {
        Ok(Some(EdgeReads::Tangent))
    } else if g >= STRIP_END_MIN || bridge == Some(true) {
        Ok(Some(EdgeReads::Hard))
    } else if let Some(b) = before {
        // The ball rode a convex seam of the solid it was cut from: the
        // rail lies on that seam and the strip leaves it inside the seam's
        // fan, to within the strip's own turn read inside the strip (not off
        // this facet, whose turn moves with it), so the rail is that seam's
        // crease, carried on.
        let Some(inner) = interior_turn(obj, f, gap.next) else {
            return Err("no interior turn to judge a seam ride by".into());
        };
        // A concave seam is ridden, and a bridge spans a convex one, only
        // under a convex round, whose ball is inside the solid.
        if rides_a_seam(b, ends, n, inner, false)
            || (round_is_convex(&blended_edges(b, obj, f, strips), ends)
                && rides_a_seam(b, ends, n, inner, true))
        {
            Ok(Some(EdgeReads::Hard))
        } else {
            Err(neither(inner))
        }
    } else {
        Err(format!(
            "strip facet neither on its rail's tangent nor ending square (normals {} apart, the strip turns {})",
            sig(g, ""),
            sig(t, "")
        ))
    }
}

/// How `edge`, between facet `f` of an unclaimed fillet strip and `wall`,
/// reads where a round runs down onto a face it meets at a slant and is cut
/// off by that face's plane. `None` where the geometry shows no such cut.
///
/// - A piece of the cut ([`plane_cut`]) whose facet leans off the cutting
///   face by more than the strip turns where the cut leaves it is a crease;
///   one that leans no more is the facets' approximation of that tangency.
/// - The last piece of a side rail, ending at the foot where the cut runs
///   onto that rail, is tangent where its facet leans off the side face by
///   no more than the strip turns at the rail's piece before it. The cut
///   leaves that piece no strip facet of its own to read a turn from.
pub fn plane_cut_reading(
    obj: &kernel::topo::Object,
    f: kernel::ids::FaceId,
    wall: &kernel::topo::Face,
    edge: kernel::ids::EdgeId,
) -> Option<EdgeReads> {
    let tag = obj.faces()[f].blend?;
    let w = across_rail(obj, f, edge)?;
    if tag.kind != kernel::topo::BlendKind::Fillet || !std::ptr::eq(&obj.faces()[w], wall) {
        return None;
    }
    let lean = (obj.faces()[f].plane.normal() - wall.plane.normal()).length();
    if let Some(cut) = plane_cut(obj, tag.id, w, edge) {
        return Some(if lean > cut.turn {
            EdgeReads::Hard
        } else {
            EdgeReads::Tangent
        });
    }
    // The side rail's last piece: one end of `edge` is the square end of a
    // cut across the strip on another face, and the rail's third face there
    // is `wall`.
    let ends = edge_verts(obj, edge)?;
    for (foot, back) in [(ends[0], ends[1]), (ends[1], ends[0])] {
        let on_a_cut = obj.edges().keys().any(|e| {
            if e == edge || !edge_verts(obj, e).is_some_and(|v| v.contains(&foot)) {
                return false;
            }
            let Some((p, q)) = obj.edge_faces_for_test(e) else {
                return false;
            };
            [p, q].into_iter().any(|c| {
                c != w
                    && plane_cut(obj, tag.id, c, e)
                        .is_some_and(|cut| cut.square == foot && cut.square_rail == w)
            })
        });
        if !on_a_cut {
            continue;
        }
        // The rail's piece before it, on the same face.
        let before = obj.edges().keys().find_map(|e| {
            if e == edge || !edge_verts(obj, e)?.contains(&back) {
                return None;
            }
            let (p, q) = obj.edge_faces_for_test(e)?;
            let g = if p == w {
                q
            } else if q == w {
                p
            } else {
                return None;
            };
            obj.faces()[g]
                .blend
                .is_some_and(|b| b.id == tag.id && b.role == kernel::topo::BlendRole::Strip)
                .then_some((g, e))
        });
        let (g, e) = before?;
        let gap = obj.swept_rail_gap(g, obj.faces()[g].plane.normal(), e, w)?;
        return (gap.tangent() && gap.turn < STRIP_END_MIN && lean <= gap.turn)
            .then_some(EdgeReads::Tangent);
    }
    None
}

fn edge_verts(
    obj: &kernel::topo::Object,
    e: kernel::ids::EdgeId,
) -> Option<[kernel::ids::VertexId; 2]> {
    let h = &obj.half_edges()[obj.edges().get(e)?.half_edge];
    Some([h.origin, obj.half_edges()[h.next].origin])
}

/// Whether `g` is an unclaimed strip facet of blend `id`.
fn strip_facet(
    obj: &kernel::topo::Object,
    id: kernel::topo::BlendId,
    g: kernel::ids::FaceId,
) -> bool {
    let face = &obj.faces()[g];
    face.surface.is_none()
        && face
            .blend
            .is_some_and(|b| b.id == id && b.role == kernel::topo::BlendRole::Strip)
}

/// A plane cut across a strip, as [`plane_cut`] finds one.
pub struct PlaneCut {
    /// How far the strip turns from one facet to the next where the cut
    /// leaves it (a chord).
    pub turn: f64,
    /// The end of the cut where the strip meets the cutting face square.
    pub square: kernel::ids::VertexId,
    /// The side face whose rail the cut meets there.
    pub square_rail: kernel::ids::FaceId,
}

/// The cut of blend `id`'s strip by the plane of face `w` that `edge` is a
/// piece of: the whole connected run of edges between unclaimed facets of
/// the strip and `w`. `None` unless the run shows all of this:
///
/// - `w` is flat and unclaimed, of no blend, and the run is an open path
///   from one rail of the strip to another: at each end the blend has an
///   edge onto a third face, one of neither this blend nor `w`;
/// - at one end the cut leaves the surface: that third face is tangent to
///   `w` there, and the run's facet leans off `w` by no more than the strip
///   turns across it (read at the first facet of the run that has a turn to
///   read);
/// - at the other end the strip meets `w` square: the run's facet leans off
///   it by [`STRIP_END_MIN`] or more, and the third face creases against
///   it;
/// - from the first end to the second the facets lean off `w` never less
///   than the one before, and each is the same facet as the next or joined
///   to it by soft seams of the strip around the point where their pieces
///   meet, so the run is one cut across one surface.
///
/// A rail along a side face never passes: it does not run from a face
/// tangent to its own to a lean of [`STRIP_END_MIN`].
pub fn plane_cut(
    obj: &kernel::topo::Object,
    id: kernel::topo::BlendId,
    w: kernel::ids::FaceId,
    edge: kernel::ids::EdgeId,
) -> Option<PlaneCut> {
    use kernel::ids::{EdgeId, FaceId, VertexId};
    let wall = &obj.faces()[w];
    if wall.blend.is_some() || wall.surface.is_some() {
        return None;
    }
    // Any facet of the blend, claimed or not, is part of its surface.
    let of_blend = |g: FaceId| obj.faces()[g].blend.is_some_and(|b| b.id == id);
    // The facet of `e` that is a strip facet against `w`, if it is one.
    let cut_facet = |e: EdgeId| -> Option<FaceId> {
        let (a, b) = obj.edge_faces_for_test(e)?;
        match (a == w, b == w) {
            (false, true) if strip_facet(obj, id, a) => Some(a),
            (true, false) if strip_facet(obj, id, b) => Some(b),
            _ => None,
        }
    };
    cut_facet(edge)?;
    let mut at: std::collections::BTreeMap<VertexId, Vec<EdgeId>> = Default::default();
    for e in obj.edges().keys().filter(|&e| cut_facet(e).is_some()) {
        for v in edge_verts(obj, e)? {
            at.entry(v).or_default().push(e);
        }
    }
    // The run through `edge`, from one end to the other.
    let walk = |from: VertexId| -> Option<(Vec<EdgeId>, VertexId)> {
        let (mut e, mut v, mut run) = (edge, from, Vec::new());
        loop {
            match at.get(&v)?.as_slice() {
                [_] => return Some((run, v)),
                &[a, b] => e = if a == e { b } else { a },
                _ => return None,
            }
            if e == edge {
                return None;
            }
            run.push(e);
            v = edge_verts(obj, e)?.into_iter().find(|&x| x != v)?;
        }
    };
    let [a, b] = edge_verts(obj, edge)?;
    let (mut run, first) = walk(a)?;
    let (rest, last) = walk(b)?;
    run.reverse();
    run.push(edge);
    run.extend(rest);
    let mut ends = [first, last];

    let m = wall.plane.normal();
    let lean = |g: FaceId| (obj.faces()[g].plane.normal() - m).length();
    // The third face a rail of the strip runs on at `v`, of neither this
    // blend nor `w`, and how far its true normal there parts from `w`'s.
    let third = |v: VertexId| -> Option<(FaceId, f64)> {
        let x = obj.vertices().get(v)?.position;
        obj.edges().keys().find_map(|e| {
            if !edge_verts(obj, e)?.contains(&v) {
                return None;
            }
            let (p, q) = obj.edge_faces_for_test(e)?;
            let other = match (of_blend(p), of_blend(q)) {
                (true, false) => q,
                (false, true) => p,
                _ => return None,
            };
            if other == w {
                return None;
            }
            let face = &obj.faces()[other];
            let n = face.plane.normal();
            let n = match face.surface.and_then(|s| s.normal_at(x)) {
                Some(t) if t.dot(n) < 0.0 => -t,
                Some(t) => t,
                None => n,
            };
            Some((other, (n - m).length()))
        })
    };
    if lean(cut_facet(run[0])?) > lean(cut_facet(*run.last()?)?) {
        run.reverse();
        ends.reverse();
    }
    let facets = run
        .iter()
        .map(|&e| cut_facet(e))
        .collect::<Option<Vec<_>>>()?;
    let (low, high) = (facets[0], *facets.last()?);
    let turn = run.iter().zip(&facets).find_map(|(&e, &g)| {
        obj.swept_rail_gap(g, obj.faces()[g].plane.normal(), e, w)
            .map(|gap| gap.turn)
    })?;
    if third(ends[0])?.1 > TANGENT_MAX || lean(low) > turn || turn >= STRIP_END_MIN {
        return None;
    }
    let (square_rail, parts) = third(ends[1])?;
    if lean(high) < STRIP_END_MIN || parts < CREASE_MIN {
        return None;
    }
    // Whether the facets `g` and `h` of two pieces meeting at `v` are one,
    // or are joined around `v` by soft seams between facets of the blend.
    let joined = |g: FaceId, h: FaceId, v: VertexId| {
        let mut seen = vec![g];
        let mut i = 0;
        while let Some(&x) = seen.get(i) {
            i += 1;
            for e in obj.edges().keys() {
                if !obj.edges()[e].soft || !edge_verts(obj, e).is_some_and(|x| x.contains(&v)) {
                    continue;
                }
                let Some((p, q)) = obj.edge_faces_for_test(e) else {
                    continue;
                };
                for (from, to) in [(p, q), (q, p)] {
                    if from == x && of_blend(to) && !seen.contains(&to) {
                        seen.push(to);
                    }
                }
            }
        }
        seen.contains(&h)
    };
    for i in 1..run.len() {
        let v = edge_verts(obj, run[i - 1])?
            .into_iter()
            .find(|x| edge_verts(obj, run[i]).is_some_and(|y| y.contains(x)))?;
        if lean(facets[i]) < lean(facets[i - 1]) - TANGENT_MAX
            || !joined(facets[i - 1], facets[i], v)
        {
            return None;
        }
    }
    Some(PlaneCut {
        turn,
        square: ends[1],
        square_rail,
    })
}

/// The strip's own turn one step in from rail facet `f`: from the facet the
/// rail's turn was read to (the one whose plane normal is `next`, across the
/// strip from `f`, or through the hop), to the facet past it, read as the
/// kernel reads a rail's turn with the edge toward `f` as the rail. A
/// measure of the strip that does not move with `f`'s own normal. `None`
/// where the strip has no such pair.
pub fn interior_turn(
    obj: &kernel::topo::Object,
    f: kernel::ids::FaceId,
    next: kernel::Vec3,
) -> Option<f64> {
    let tag = obj.faces()[f].blend?;
    let face_of = |h: kernel::ids::HalfEdgeId| obj.loops()[obj.half_edges()[h].loop_id].face;
    let strip = |g: kernel::ids::FaceId| {
        obj.faces()[g]
            .blend
            .is_some_and(|b| b.id == tag.id && b.role == kernel::topo::BlendRole::Strip)
    };
    // The faces across each edge of `g`, with the edge.
    let across = |g: kernel::ids::FaceId| -> Vec<(kernel::ids::FaceId, kernel::ids::EdgeId)> {
        obj.loop_half_edges(obj.faces()[g].outer_loop)
            .filter_map(|h| {
                let twin = obj.half_edges()[h].twin?;
                Some((face_of(twin), obj.half_edges()[h].edge))
            })
            .collect()
    };
    // The facet the rail's turn was read to: across from `f`, or one facet
    // further on (the hop); with the edge it shares with `f` or with the
    // facet between.
    let mut found = None;
    'search: for (g, e) in across(f) {
        if !strip(g) {
            continue;
        }
        if obj.faces()[g].plane.normal() == next {
            found = Some((g, e));
            break;
        }
        for (h, e2) in across(g) {
            if h != f && strip(h) && obj.faces()[h].plane.normal() == next {
                found = Some((h, e2));
                break 'search;
            }
        }
    }
    let (inner, edge) = found?;
    let toward = obj
        .edge_faces_for_test(edge)
        .map(|(a, b)| if a == inner { b } else { a })?;
    obj.swept_rail_gap(inner, next, edge, toward)
        .map(|g| g.turn)
}

/// How far off a line a rail end may lie and still lie on it: the walk puts
/// a rail point on its seam exactly, so only float noise.
pub const ON_SEAM: f64 = 1e-9;

/// Whether the rail from `ends[0]` to `ends[1]` lies on a convex edge of
/// `before`, or under a convex round (`convex_round`) a concave one (both ends on the edge's line, to [`ON_SEAM`], and within its
/// extent), and the strip facet's normal `n` lies within that edge's
/// normal fan, the arc of normals between its two faces' planes, to within
/// `t` (a chord: the turn the tangency check allows).
pub fn rides_a_seam(
    before: &kernel::topo::Object,
    ends: [Point3; 2],
    n: kernel::Vec3,
    t: f64,
    convex_round: bool,
) -> bool {
    before.edges().keys().any(|e| {
        let Some((a, b)) = before.edge_endpoints(e) else {
            return false;
        };
        if (b - a).length() <= ON_SEAM {
            return false;
        }
        let on = ends
            .iter()
            .all(|&x| off_line(a, b, x) <= ON_SEAM && within_seam(a, b, x));
        on && seam_fan(before, e, convex_round).is_some_and(|(n1, n2)| fan_gap(n, n1, n2) <= t)
    })
}

/// The plane normals of `e`'s two faces where `e` is a convex edge of
/// `obj` ([`convex_edge`]),
/// or under a convex round (`convex_round`) a concave one too: the ball is
/// inside the solid and rides it as a ridge.
pub fn seam_fan(
    obj: &kernel::topo::Object,
    e: kernel::ids::EdgeId,
    convex_round: bool,
) -> Option<(kernel::Vec3, kernel::Vec3)> {
    let edge = &obj.edges()[e];
    let face_of = |h: kernel::ids::HalfEdgeId| obj.loops()[obj.half_edges()[h].loop_id].face;
    let (f1, f2) = (face_of(edge.half_edge), face_of(edge.twin_half_edge?));
    let (p1, p2) = (obj.faces()[f1].plane, obj.faces()[f2].plane);
    let ridden = match convex_edge(obj, e) {
        Some(convex) => convex || convex_round,
        None => false,
    };
    ridden.then(|| (p1.normal(), p2.normal()))
}

/// Whether the solid is convex at edge `e`, by its two faces' normals and
/// the way the edge runs in the first one's loop, so a soft edge is signed
/// as a hard one is. `None` where the two planes are one.
fn convex_edge(obj: &kernel::topo::Object, e: kernel::ids::EdgeId) -> Option<bool> {
    let edge = &obj.edges()[e];
    let face_of = |h: kernel::ids::HalfEdgeId| obj.loops()[obj.half_edges()[h].loop_id].face;
    let normal = |h| obj.faces()[face_of(h)].plane.normal();
    let (a, b) = obj.edge_endpoints(e)?;
    let lean = normal(edge.half_edge).cross(normal(edge.twin_half_edge?));
    let along = lean.dot((b - a).normalized().ok()?);
    let start = obj.vertices()[obj.half_edges()[edge.half_edge].origin].position;
    // `edge_endpoints` may name the ends either way round.
    let along = if start == a { along } else { -along };
    (along.abs() > ON_SEAM).then_some(along > 0.0)
}

// ------------------------------------------- the solid's side of a blend

/// An edge of the solid before a blend that the blend's strip replaced.
struct Blended {
    ends: [kernel::ids::VertexId; 2],
    points: [Point3; 2],
    faces: [kernel::ids::FaceId; 2],
    convex: bool,
}

/// Whether `a` and `b` are one face's plane.
fn same_plane(a: kernel::Plane, b: kernel::Plane) -> bool {
    let origin = Point3::new(0.0, 0.0, 0.0);
    (a.normal() - b.normal()).length() <= SAME_PLANE
        && (a.signed_distance(origin) - b.signed_distance(origin)).abs() <= SAME_PLANE
}

/// The facets of facet `f`'s strip, and the planes of the faces each of its
/// rails lies on, one list to a rail. The strip is the facets reached from `f` across soft edges
/// between strip facets of its blend: a command gives all its chains one
/// blend id, and they are not one strip. A rail is a connected run of its
/// edges onto faces of no blend; an edge where a facet meets such a face
/// square ([`STRIP_END_MIN`]) is the strip's end, not part of a rail.
fn strip_rails(
    obj: &kernel::topo::Object,
    f: kernel::ids::FaceId,
) -> (BTreeSet<kernel::ids::FaceId>, Vec<Vec<kernel::Plane>>) {
    let Some(tag) = obj.faces()[f].blend else {
        return Default::default();
    };
    let strip = |g: kernel::ids::FaceId| {
        obj.faces()[g]
            .blend
            .is_some_and(|b| b.id == tag.id && b.role == kernel::topo::BlendRole::Strip)
    };
    let face_of = |h: kernel::ids::HalfEdgeId| obj.loops()[obj.half_edges()[h].loop_id].face;
    let mut facets = BTreeSet::from([f]);
    let mut stack = vec![f];
    // Each rail edge: its two vertices and the face it lies on.
    let mut edges: Vec<([kernel::ids::VertexId; 2], kernel::ids::FaceId)> = Vec::new();
    while let Some(x) = stack.pop() {
        for h in obj.loop_half_edges(obj.faces()[x].outer_loop) {
            let half = &obj.half_edges()[h];
            let Some(twin) = half.twin else {
                continue;
            };
            let g = face_of(twin);
            if strip(g) {
                if obj.edges()[half.edge].soft && facets.insert(g) {
                    stack.push(g);
                }
            } else if obj.faces()[g].blend.is_none()
                && (obj.faces()[x].plane.normal() - obj.faces()[g].plane.normal()).length()
                    < STRIP_END_MIN
                && let Some(ends) = edge_verts(obj, half.edge)
            {
                edges.push((ends, g));
            }
        }
    }
    let mut rails = Vec::new();
    while let Some(first) = edges.pop() {
        let mut run = vec![first];
        let mut i = 0;
        while let Some(&(ends, _)) = run.get(i) {
            i += 1;
            let (joined, rest): (Vec<_>, Vec<_>) = edges
                .into_iter()
                .partition(|(other, _)| other.iter().any(|v| ends.contains(v)));
            run.extend(joined);
            edges = rest;
        }
        rails.push(run.iter().map(|&(_, g)| obj.faces()[g].plane).collect());
    }
    (facets, rails)
}

/// The blended edges of each strip read so far, by the strip's facets: the
/// same for every facet of a strip, and costly to find on a large solid. For
/// one solid and the one it was made from.
#[derive(Default)]
struct Strips(RefCell<Vec<Strip>>);

/// The facets of a strip and the edges it replaced.
type Strip = (BTreeSet<kernel::ids::FaceId>, Rc<[Blended]>);

/// The edges of `before` that the strip of facet `f` of `after` replaced,
/// found once per strip.
fn blended_edges(
    before: &kernel::topo::Object,
    after: &kernel::topo::Object,
    f: kernel::ids::FaceId,
    strips: &Strips,
) -> Rc<[Blended]> {
    // Only from a strip facet is the walk the same from every facet reached.
    let strip = after.faces()[f]
        .blend
        .is_some_and(|b| b.role == kernel::topo::BlendRole::Strip);
    if strip && let Some((_, found)) = strips.0.borrow().iter().find(|(s, _)| s.contains(&f)) {
        return found.clone();
    }
    let (facets, rails) = strip_rails(after, f);
    let found: Rc<[Blended]> = edges_replaced(before, after, &rails).into();
    if strip {
        strips.0.borrow_mut().push((facets, found.clone()));
    }
    found
}

/// The edges of `before` that the strip with `rails` replaced:
/// those whose two faces carry the strip's two rails, one each (by their
/// planes), and neither of whose ends is left.
fn edges_replaced(
    before: &kernel::topo::Object,
    after: &kernel::topo::Object,
    rails: &[Vec<kernel::Plane>],
) -> Vec<Blended> {
    // Which rails a face of `before` carries.
    let carries = |g: kernel::ids::FaceId| -> Vec<usize> {
        let plane = before.faces()[g].plane;
        (0..rails.len())
            .filter(|&i| rails[i].iter().any(|&c| same_plane(c, plane)))
            .collect()
    };
    let left = |x: Point3| {
        after
            .vertices()
            .values()
            .any(|v| (v.position - x).length() <= ON_SEAM)
    };
    before
        .edges()
        .keys()
        .filter_map(|e| {
            let ends = edge_verts(before, e)?;
            let (a, b) = before.edge_endpoints(e)?;
            let (p, q) = before.edge_faces_for_test(e)?;
            let (on_p, on_q) = (carries(p), carries(q));
            if on_p.is_empty()
                || on_q.is_empty()
                || on_p.iter().any(|i| on_q.contains(i))
                || left(a)
                || left(b)
            {
                return None;
            }
            Some(Blended {
                ends,
                points: [a, b],
                faces: [p, q],
                convex: convex_edge(before, e)?,
            })
        })
        .collect()
}

/// Whether the round is convex at the rail from `ends[0]` to `ends[1]`: the
/// blended edge nearest the rail's middle is. `false` with none to read.
fn round_is_convex(blended: &[Blended], ends: [Point3; 2]) -> bool {
    let mid = ends[0] + (ends[1] - ends[0]) * 0.5;
    let distance = |e: &Blended| {
        let [a, b] = e.points;
        let d = b - a;
        let s = ((mid - a).dot(d) / d.dot(d)).clamp(0.0, 1.0);
        (mid - (a + d * s)).length()
    };
    blended
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .is_some_and(|e| e.convex)
}

/// Whether the rail of strip facet `f` from `ends[0]` to `ends[1]`
/// and lying in face `wall`, is a bridge of a convex round of `radius`, and
/// a sound one. `None` where it is no bridge's edge: its ends are not the
/// seam point and the contact on the face it lies in of the ball resting in
/// a convex seam of `before` that reaches a blended edge and the third face
/// there. `Some(true)` where, further, the seam point is within the seam's
/// ends, the contact within that wall face of `before`, every other corner
/// of `f` lies on the ball, and the fill the bridge spans is no deeper than
/// [`BRIDGE_FILL_MAX`].
fn bridge_at(
    before: &kernel::topo::Object,
    after: &kernel::topo::Object,
    f: kernel::ids::FaceId,
    wall: &kernel::topo::Face,
    ends: [Point3; 2],
    radius: f64,
    strips: &Strips,
) -> Option<bool> {
    let mut blended = None;
    let mut found = None;
    for seam in before.edges().keys() {
        let (Some(verts), Some((p, q)), Some((a, b))) = (
            edge_verts(before, seam),
            before.edge_endpoints(seam),
            before.edge_faces_for_test(seam),
        ) else {
            continue;
        };
        // Cheap first: the seam's face is the rail's, and the rail reaches
        // the seam's line.
        let walls = [before.faces()[a].plane, before.faces()[b].plane];
        let Some(lies_in) = walls.iter().position(|&w| same_plane(w, wall.plane)) else {
            continue;
        };
        if !ends.iter().any(|&x| off_line(p, q, x) <= BRIDGE_POINT)
            || convex_edge(before, seam) != Some(true)
        {
            continue;
        }
        let blended = blended.get_or_insert_with(|| blended_edges(before, after, f, strips));
        if !round_is_convex(blended, ends) {
            return None;
        }
        for end in verts {
            // The third face: the one every blended edge at this end of the
            // seam shares, other than the seam's own two.
            let mut at = blended.iter().filter(|e| e.ends.contains(&end));
            let Some(first) = at.next() else {
                continue;
            };
            let mut shared = first.faces.to_vec();
            for e in at {
                shared.retain(|g| e.faces.contains(g));
            }
            shared.retain(|&g| g != a && g != b);
            let &[third] = shared.as_slice() else {
                continue;
            };
            let planes = [walls[0], walls[1], before.faces()[third].plane];
            let Some(ball) = corner_ball(planes, radius) else {
                continue;
            };
            let near = |x: Point3, y: Point3| (x - y).length() <= BRIDGE_POINT;
            let contact = ball.contacts[lies_in];
            if ![(ends[0], ends[1]), (ends[1], ends[0])]
                .into_iter()
                .any(|(x, y)| near(x, ball.seam_point) && near(y, contact))
            {
                continue;
            }
            let on_ball = after
                .loop_positions(after.faces()[f].outer_loop)
                .filter(|&x| !near(x, ball.seam_point))
                .all(|x| ((x - ball.center).length() - radius).abs() <= BRIDGE_POINT);
            let sound = on_ball
                && ball.fill <= BRIDGE_FILL_MAX
                && within_seam(p, q, ball.seam_point)
                && within_face(before, [a, b][lies_in], contact);
            if sound {
                return Some(true);
            }
            found = Some(false);
        }
    }
    found
}

/// How far `x` lies from the line through `a` and `b`.
fn off_line(a: Point3, b: Point3, x: Point3) -> f64 {
    let d = b - a;
    ((x - a) - d * ((x - a).dot(d) / d.dot(d))).length()
}

/// Whether `x` projects within the ends of the segment from `a` to `b`, to
/// [`ON_SEAM`] as [`rides_a_seam`] takes a seam's extent; `x` need not lie
/// on the line.
pub fn within_seam(a: Point3, b: Point3, x: Point3) -> bool {
    let Ok(u) = (b - a).normalized() else {
        return false;
    };
    let s = (x - a).dot(u);
    s >= -ON_SEAM && s <= (b - a).length() + ON_SEAM
}

/// Whether `x` lies inside face `f`'s outer loop and outside its holes, the
/// boundary included to 1e-6 m.
pub fn within_face(obj: &kernel::topo::Object, f: kernel::ids::FaceId, x: Point3) -> bool {
    let n = obj.faces()[f].plane.normal();
    let helper = if n.x.abs() < 0.9 {
        kernel::Vec3::new(1.0, 0.0, 0.0)
    } else {
        kernel::Vec3::new(0.0, 1.0, 0.0)
    };
    let Ok(u) = n.cross(helper).normalized() else {
        return false;
    };
    let v = n.cross(u);
    let origin = Point3::new(0.0, 0.0, 0.0);
    let flat = |p: Point3| ((p - origin).dot(u), (p - origin).dot(v));
    let (px, py) = flat(x);
    // Even-odd over every loop at once: a hole's crossing takes its inside
    // back out.
    let mut inside = false;
    let face = &obj.faces()[f];
    for &l in std::iter::once(&face.outer_loop).chain(&face.inner_loops) {
        let ring: Vec<Point3> = obj.loop_positions(l).collect();
        for (i, &a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            let ((ax, ay), (bx, by)) = (flat(a), flat(b));
            let (dx, dy) = (bx - ax, by - ay);
            let len = dx * dx + dy * dy;
            let t = if len > 0.0 {
                (((px - ax) * dx + (py - ay) * dy) / len).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (ox, oy) = (px - ax - dx * t, py - ay - dy * t);
            if ox * ox + oy * oy <= BRIDGE_POINT * BRIDGE_POINT {
                return true;
            }
            if (ay > py) != (by > py) && px < ax + dx * (py - ay) / dy {
                inside = !inside;
            }
        }
    }
    inside
}

/// How far (a chord) unit normal `n` lies from the arc of unit normals
/// running the short way from `n1` to `n2`.
pub fn fan_gap(n: kernel::Vec3, n1: kernel::Vec3, n2: kernel::Vec3) -> f64 {
    let ends = (n - n1).length().min((n - n2).length());
    let Ok(axis) = n1.cross(n2).normalized() else {
        return ends;
    };
    // `n` with its part along the arc's axis removed, if it falls between
    // the arc's ends.
    let Ok(m) = (n - axis * n.dot(axis)).normalized() else {
        return ends;
    };
    if n1.cross(m).dot(axis) >= 0.0 && m.cross(n2).dot(axis) >= 0.0 {
        (n - m).length()
    } else {
        ends
    }
}

/// How far off a claimed surface a rail end may lie and still lie on it:
/// the rail's ends are stations of both surfaces, so only float noise.
const ON_SURFACE: f64 = 1e-9;

/// How the edge from `ends[0]` to `ends[1]` should read between `bare`, a
/// fillet strip facet with no claim, and `claimed`, a claimed strip facet of
/// a different blend. `None` where the two faces are not of that shape.
///
/// A facet loses its claim when a cut gives it a corner off its strip's
/// surface, but it still approximates that surface. So the surface is
/// borrowed from the facet's claimed siblings: those reached from it across
/// soft seams between strip facets of its blend, walking on through
/// unclaimed ones only, whose surface carries both ends of the edge. The
/// edge then reads by the two analytic surfaces alone: tangent where their
/// normals agree at both ends, a crease where they part.
///
/// Fails where there is nothing to judge by: no sibling's surface carries
/// the edge, or two that do disagree on how it reads.
///
/// Limit: this judges the surfaces that meet at the edge, not how far the
/// unclaimed facet itself has been tipped off its own.
pub fn borrowed_claim_reading(
    obj: &kernel::topo::Object,
    bare: kernel::ids::FaceId,
    claimed: kernel::ids::FaceId,
    ends: [Point3; 2],
) -> Option<Result<EdgeReads, String>> {
    use kernel::topo::{BlendKind, BlendRole};
    let (face, other) = (&obj.faces()[bare], &obj.faces()[claimed]);
    let (tag, across) = (face.blend?, other.blend?);
    if tag.id == across.id
        || tag.kind != BlendKind::Fillet
        || tag.role != BlendRole::Strip
        || across.role != BlendRole::Strip
    {
        return None;
    }
    let theirs = other.surface?;
    let face_of = |h: kernel::ids::HalfEdgeId| obj.loops()[obj.half_edges()[h].loop_id].face;
    let mut seen = vec![bare];
    let mut surfaces = Vec::new();
    let mut i = 0;
    while let Some(&x) = seen.get(i) {
        i += 1;
        for h in obj.loop_half_edges(obj.faces()[x].outer_loop) {
            let half = &obj.half_edges()[h];
            let Some(twin) = half.twin else {
                continue;
            };
            let g = face_of(twin);
            let sibling = obj.faces()[g]
                .blend
                .is_some_and(|b| b.id == tag.id && b.role == BlendRole::Strip);
            if !obj.edges()[half.edge].soft || !sibling || seen.contains(&g) {
                continue;
            }
            match obj.faces()[g].surface {
                None => seen.push(g),
                Some(s) => surfaces.push(s),
            }
        }
    }
    let n = face.plane.normal();
    let mut read: Option<EdgeReads> = None;
    for own in surfaces {
        if ends.iter().any(|&x| own.distance(x).abs() > ON_SURFACE) {
            continue;
        }
        let mut gap = 0.0_f64;
        for x in ends {
            let (Some(a), Some(b)) = (own.normal_at(x), theirs.normal_at(x)) else {
                return Some(Err("a rail where a surface has no normal".into()));
            };
            let a = if a.dot(n) < 0.0 { -a } else { a };
            let b = if b.dot(other.plane.normal()) < 0.0 {
                -b
            } else {
                b
            };
            gap = gap.max((a - b).length());
        }
        let this = if gap <= TANGENT_MAX {
            EdgeReads::Tangent
        } else if gap >= CREASE_MIN {
            EdgeReads::Hard
        } else {
            return Some(Err(format!(
                "two surfaces neither tangent nor creased (normals {} apart)",
                sig(gap, "")
            )));
        };
        if read.is_some_and(|first| first != this) {
            return Some(Err(
                "an unclaimed strip facet whose claimed siblings disagree on its edge".into(),
            ));
        }
        read = Some(this);
    }
    Some(read.ok_or_else(|| {
        "cannot judge: no claimed sibling of an unclaimed strip facet carries its edge".into()
    }))
}

pub fn expected_reading(
    obj: &kernel::topo::Object,
    edge: kernel::ids::EdgeId,
    before: Option<&kernel::topo::Object>,
) -> Result<Option<EdgeReads>, String> {
    expected_reading_of(obj, edge, before, None, &Strips::default())
}

/// [`expected_reading`] of a blend asked for at `radius`, where it is a
/// round.
fn expected_reading_of(
    obj: &kernel::topo::Object,
    edge: kernel::ids::EdgeId,
    before: Option<&kernel::topo::Object>,
    radius: Option<f64>,
    strips: &Strips,
) -> Result<Option<EdgeReads>, String> {
    let e = &obj.edges()[edge];
    let Some(twin) = e.twin_half_edge else {
        return Ok(None);
    };
    if e.crease {
        // A crease the user set reads hard whatever the geometry.
        return Ok(Some(EdgeReads::Hard));
    }
    let face_id = |h: kernel::ids::HalfEdgeId| obj.loops()[obj.half_edges()[h].loop_id].face;
    let face_of = |h: kernel::ids::HalfEdgeId| &obj.faces()[face_id(h)];
    let (fa, fb) = (face_of(e.half_edge), face_of(twin));
    let true_normal = |f: &kernel::topo::Face, x: Point3| {
        let n = f.plane.normal();
        match f.surface.and_then(|s| s.normal_at(x)) {
            Some(a) if a.dot(n) < 0.0 => -a,
            Some(a) => a,
            None => n,
        }
    };
    let (p, q) = obj
        .edge_endpoints(edge)
        .ok_or_else(|| "an edge without endpoints".to_string())?;
    match (fa.surface, fb.surface) {
        (Some(a), Some(b)) if a.same_surface(&b) => return Ok(Some(EdgeReads::Seam)),
        (None, None) => {
            if fa.blend.is_some() != fb.blend.is_some() {
                let (strip_h, wall) = if fa.blend.is_some() {
                    (e.half_edge, fb)
                } else {
                    (twin, fa)
                };
                let tag = obj.faces()[face_id(strip_h)].blend.expect("one blend face");
                if tag.kind == kernel::topo::BlendKind::Fillet {
                    if tag.role != kernel::topo::BlendRole::Strip {
                        return Err("an unclaimed fillet facet against a face of no blend".into());
                    }
                    let f = face_id(strip_h);
                    let n = obj.faces()[f].plane.normal();
                    return rail_reading_of(obj, f, n, wall, edge, [p, q], before, radius, strips);
                }
            }
            return Ok(Some(if e.soft {
                EdgeReads::Seam
            } else {
                EdgeReads::Hard
            }));
        }
        (Some(_), None) | (None, Some(_)) if !e.soft => {
            let (claimed_h, bare_h) = if fa.surface.is_some() {
                (e.half_edge, twin)
            } else {
                (twin, e.half_edge)
            };
            if let Some(read) =
                borrowed_claim_reading(obj, face_id(bare_h), face_id(claimed_h), [p, q])
            {
                return read.map(Some);
            }
        }
        _ => {}
    }
    // At least one claim, two different surfaces: tangent or a crease.
    let gap = [p, q]
        .into_iter()
        .map(|x| (true_normal(fa, x) - true_normal(fb, x)).length())
        .fold(0.0, f64::max);
    let one_blend = fa.blend.zip(fb.blend).is_some_and(|(a, b)| a.id == b.id);
    if e.soft && !one_blend {
        // Softened on purpose (Soften): hidden like a facet seam.
        Ok(Some(EdgeReads::Seam))
    } else if gap <= TANGENT_MAX {
        Ok(Some(EdgeReads::Tangent))
    } else if e.soft {
        Ok(Some(EdgeReads::Seam))
    } else if gap >= CREASE_MIN {
        Ok(Some(EdgeReads::Hard))
    } else {
        Err(format!(
            "two surfaces neither tangent nor creased (normals {} apart)",
            sig(gap, "")
        ))
    }
}

/// What is wrong with an edge the kernel reads `got` where the geometry
/// says `want`; `None` when nothing is.
pub fn reading_problem(got: EdgeReads, want: Result<Option<EdgeReads>, String>) -> Option<String> {
    match want {
        Ok(None) => None,
        Ok(Some(want)) if want == got => None,
        Ok(Some(want)) => Some(format!("{got:?} where {want:?} is right")),
        Err(why) => Some(why),
    }
}

/// Checks every interior edge of `obj`, made from `before` where that is
/// known. `radius` is the radius asked for, when the blend under test is a
/// round. `None` is a pass; `Some` names the first edge that reads wrong,
/// and how many do.
pub fn check_edge_classes(
    obj: &kernel::topo::Object,
    before: Option<&kernel::topo::Object>,
    radius: Option<f64>,
) -> Option<String> {
    let all = edge_problems(obj, before, radius);
    let count = all.len();
    all.first()
        .map(|f| format!("{count} edges read wrong; first, {f}"))
}

/// [`edge_problem`] of every edge of `obj` that reads wrong, in the order the
/// object holds its edges.
pub fn edge_problems(
    obj: &kernel::topo::Object,
    before: Option<&kernel::topo::Object>,
    radius: Option<f64>,
) -> Vec<String> {
    let strips = Strips::default();
    obj.edges()
        .keys()
        .filter_map(|edge| edge_problem_of(obj, edge, before, radius, &strips))
        .collect()
}

/// [`check_edge_classes`] of the one edge `edge`: `None` when it reads as
/// its geometry says, else where it is and what is wrong with it.
pub fn edge_problem(
    obj: &kernel::topo::Object,
    edge: kernel::ids::EdgeId,
    before: Option<&kernel::topo::Object>,
    radius: Option<f64>,
) -> Option<String> {
    edge_problem_of(obj, edge, before, radius, &Strips::default())
}

/// [`edge_problem`] with the strips already read of the same two solids.
fn edge_problem_of(
    obj: &kernel::topo::Object,
    edge: kernel::ids::EdgeId,
    before: Option<&kernel::topo::Object>,
    radius: Option<f64>,
    strips: &Strips,
) -> Option<String> {
    let got = match obj.edge_smoothness(edge) {
        kernel::EdgeSmoothness::Hard => EdgeReads::Hard,
        kernel::EdgeSmoothness::Seam => EdgeReads::Seam,
        kernel::EdgeSmoothness::Tangent => EdgeReads::Tangent,
    };
    let problem = reading_problem(got, expected_reading_of(obj, edge, before, radius, strips))?;
    let at = obj
        .edge_endpoints(edge)
        .map(|(p, q)| {
            let mid = p + (q - p) * 0.5;
            point(&json!([mid.x, mid.y, mid.z]))
        })
        .unwrap_or_default();
    Some(format!("edge at {at}: {problem}"))
}

// ------------------------------------------------------------ corner ball

/// A ball resting inside three planes: two walls that share a seam, and a
/// third face.
#[derive(Clone, Copy, Debug)]
pub struct CornerBall {
    pub center: Point3,
    /// Where the ball touches each plane, in the order the planes were given.
    pub contacts: [Point3; 3],
    /// The point of the two walls' seam nearest the center.
    pub seam_point: Point3,
    /// How far the seam point lies past the ball, over the radius.
    pub fill: f64,
}

/// The ball of `radius` inside all of `planes` (wall A, wall B, third face;
/// outward normals as on the solid's faces) and touching each. `None` where
/// the planes do not meet in a point.
pub fn corner_ball(planes: [kernel::Plane; 3], radius: f64) -> Option<CornerBall> {
    let origin = Point3::new(0.0, 0.0, 0.0);
    let [n1, n2, n3] = planes.map(|p| p.normal());
    // The center `c` lies `radius` behind each plane: n · c = k.
    let [k1, k2, k3] = planes.map(|p| -p.signed_distance(origin) - radius);
    let det = n1.dot(n2.cross(n3));
    if det.abs() < 1e-9 {
        return None;
    }
    let center = origin + (n2.cross(n3) * k1 + n3.cross(n1) * k2 + n1.cross(n2) * k3) / det;
    // The seam's nearest point is off the center across the seam, `radius`
    // out along both walls' normals.
    let seam_point = center + (n1 + n2) * (radius / (1.0 + n1.dot(n2)));
    Some(CornerBall {
        center,
        contacts: [n1, n2, n3].map(|n| center + n * radius),
        seam_point,
        fill: (seam_point - center).length() / radius - 1.0,
    })
}

/// Three significant digits: enough to read, and steady across platforms.
// `log10` only counts the digits to print. The platform's rounding of it can
// differ only where `v` is within an ulp of a power of ten, and there the one
// extra digit printed is a zero, which the trim below removes, so the text is
// the same everywhere.
#[allow(clippy::disallowed_methods)]
pub fn sig(v: f64, unit: &str) -> String {
    if v == 0.0 {
        return format!("0{unit}");
    }
    if !v.is_finite() {
        return format!("{v}{unit}");
    }
    let digits = (2 - v.abs().log10().floor() as i32).max(0) as usize;
    let s = format!("{v:.digits$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    format!("{s}{unit}")
}

pub fn point(v: &Value) -> String {
    // Below a nanometer a coordinate is zero: noise there would print
    // differently from one machine to the next.
    let c = |i: usize| {
        let mm = v[i].as_f64().unwrap_or(f64::NAN) * 1e3;
        sig(if mm.abs() < 1e-6 { 0.0 } else { mm }, "")
    };
    format!("({}, {}, {})mm", c(0), c(1), c(2))
}
