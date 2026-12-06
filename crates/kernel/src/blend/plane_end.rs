//! A convex strip that dips under its end face's plane before it reaches
//! the end vertex: the vertical round of a boss corner run down the flat
//! end of a base round, whose torus sections drop below the plate while the
//! rail on the base round's strip still lands on the plate's edge.
//!
//! Nothing runs out here. The strip keeps its stations, the end station
//! included, and the end face's plane cuts it: facets wholly under the
//! plane go, facets across it are clipped, and the end face grows over the
//! cut. The rail that dips (on the wall) ends where it meets the plane, the
//! wall loses its outline points below it, and the wall's edge with the
//! end face is shortened to that foot. The rail that stays up (on the
//! other side face) ends on the end face's edge, which is shortened to it.

use std::collections::{BTreeMap, BTreeSet};

use super::plan::{Ctx, Out, PlanFail, Pts, Strip, StripEnd, cut};
use super::{BlendError, Convexity};
use crate::ids::{FaceId, VertexId};
use crate::math::Plane;
use crate::patch::{EdgeMeta, PatchFace};
use crate::tol;

/// One strip end cut by a plane: the strip, the plane (the end face's,
/// outward), the points the plane cut made on strip edges, and the cut's
/// edges, which the clipped facets must reproduce exactly.
pub(crate) struct PlaneEnd {
    pub strip: usize,
    plane: Plane,
    cuts: BTreeMap<(usize, usize), usize>,
    path_edges: BTreeSet<(usize, usize)>,
    /// Where the dipping rail meets the plane, and that rail's station
    /// points.
    foot: usize,
    rail: BTreeSet<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Above,
    On,
    Below,
}

fn side(plane: &Plane, pts: &Pts, i: usize) -> Side {
    let d = plane.signed_distance(pts.pos(i));
    if d > tol::PLANE_DIST {
        Side::Above
    } else if d < -tol::PLANE_DIST {
        Side::Below
    } else {
        Side::On
    }
}

/// The point where the plane crosses the strip edge `a`–`b`, made once per
/// edge so every facet on it shares it.
fn crossing(
    plane: &Plane,
    pts: &mut Pts,
    cuts: &mut BTreeMap<(usize, usize), usize>,
    a: usize,
    b: usize,
) -> usize {
    let key = (a.min(b), a.max(b));
    if let Some(&x) = cuts.get(&key) {
        return x;
    }
    let (pa, pb) = (pts.pos(a), pts.pos(b));
    let (da, db) = (plane.signed_distance(pa), plane.signed_distance(pb));
    let p = pa + (pb - pa) * (da / (da - db));
    let p = p - plane.normal() * plane.signed_distance(p);
    let x = pts.add(p);
    cuts.insert(key, x);
    x
}

/// The part of `ring` on or above the plane, in ring order; empty when
/// nothing with area is left.
fn clip_ring(
    ring: &[usize],
    plane: &Plane,
    pts: &mut Pts,
    cuts: &mut BTreeMap<(usize, usize), usize>,
) -> Vec<usize> {
    let n = ring.len();
    let mut kept: Vec<usize> = Vec::with_capacity(n + 2);
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let (sa, sb) = (side(plane, pts, a), side(plane, pts, b));
        if sa != Side::Below {
            kept.push(a);
        }
        if (sa == Side::Above && sb == Side::Below) || (sa == Side::Below && sb == Side::Above) {
            kept.push(crossing(plane, pts, cuts, a, b));
        }
    }
    let mut dedup: Vec<usize> = Vec::with_capacity(kept.len());
    for x in kept {
        if dedup.last() != Some(&x) && !dedup.contains(&x) {
            dedup.push(x);
        }
    }
    let all_on = dedup.iter().all(|&x| side(plane, pts, x) != Side::Above);
    if dedup.len() < 3 || all_on {
        return Vec::new();
    }
    dedup
}

/// The directed edges of the clipped rings that lie in the plane and have
/// no clipped facet on their other side: the cut along the end face.
fn cut_edges(rings: &[Vec<usize>], plane: &Plane, pts: &Pts) -> Vec<(usize, usize)> {
    let mut all: BTreeSet<(usize, usize)> = BTreeSet::new();
    for r in rings {
        for i in 0..r.len() {
            all.insert((r[i], r[(i + 1) % r.len()]));
        }
    }
    all.iter()
        .copied()
        .filter(|&(a, b)| {
            !all.contains(&(b, a))
                && side(plane, pts, a) == Side::On
                && side(plane, pts, b) == Side::On
        })
        .collect()
}

/// Tries the plane-cut end at `v` for end `which` of strip `si`. `None`
/// when the end does not dip under its end face (the ordinary
/// constructions take it); `Some` when built, to be finished by
/// [`clip_strip_faces`] once the strip's facets exist.
pub(crate) fn plane_end(
    ctx: &Ctx,
    v: VertexId,
    si: usize,
    which: usize,
    strips: &mut [Strip],
    pts: &mut Pts,
    out: &mut Out,
) -> Result<Option<PlaneEnd>, PlanFail> {
    let obj = ctx.obj;
    let s = &strips[si];
    if s.convexity != Convexity::Convex
        || s.chain.closed
        || s.pole.is_some()
        || s.trimmed_b.is_some()
        || s.stop[which].is_some()
        || s.mids.iter().any(|m| !m.is_empty())
        || s.inserts
            .iter()
            .any(|i| !i[0].is_empty() || !i[1].is_empty())
    {
        return Ok(None);
    }
    let edges = ctx.edges_at(v);
    let faces = ctx.faces_at(v);
    if edges.len() != 3 || faces.len() != 3 {
        return Ok(None);
    }
    if edges.iter().filter(|e| ctx.picked.contains(e)).count() != 1 {
        return Ok(None);
    }
    let info = s.end_info(which).clone();
    let [c] = faces
        .iter()
        .copied()
        .filter(|&f| f != info.a && f != info.b)
        .collect::<Vec<FaceId>>()[..]
    else {
        return Ok(None);
    };
    let (Some(e_a), Some(e_b)) = (
        ctx.edge_between_faces(v, info.a, c),
        ctx.edge_between_faces(v, info.b, c),
    ) else {
        return Ok(None);
    };
    let plane = obj.faces()[c].plane;
    let n = s.n;
    let m = s.chain.verts.len();
    let end = s.end_index(which);
    let q = s.qs[end];
    let end_pts: Vec<_> = s.end_sec(which).offsets.iter().map(|&o| q + o).collect();
    let dist = |p| plane.signed_distance(p);
    let on = |d: f64| d.abs() <= tol::PLANE_DIST;
    // One rail lands on the end face's edge; the other dips under the plane.
    let (up, down) = if on(dist(end_pts[0])) && dist(end_pts[n]) < -tol::PLANE_DIST {
        (0, n)
    } else if on(dist(end_pts[n])) && dist(end_pts[0]) < -tol::PLANE_DIST {
        (n, 0)
    } else {
        return Ok(None);
    };
    let (f_up, e_up, f_down, e_down) = if up == 0 {
        (info.a, e_a, info.b, e_b)
    } else {
        (info.b, e_b, info.a, e_a)
    };
    // The far end stays clear of the plane, and the rail that lands keeps
    // above it all the way.
    let far = s.end_index(1 - which);
    let station_pts = |i: usize| -> Option<Vec<crate::math::Point3>> {
        if i == end {
            Some(end_pts.clone())
        } else if i == far {
            Some(s.secs[i].offsets.iter().map(|&o| s.qs[i] + o).collect())
        } else {
            s.stations[i]
                .as_ref()
                .map(|st| st.iter().map(|&x| pts.pos(x)).collect())
        }
    };
    // The far end's construction may not have run yet, so the segment
    // beside it must stay wholly above the plane: it is left as built.
    if m < 3 {
        return Ok(None);
    }
    let far_seg = if far == 0 { 0 } else { m - 2 };
    let near_far = if far == 0 { 1 } else { m - 2 };
    for i in [far, near_far] {
        let sp = station_pts(i).ok_or(PlanFail::Hard(BlendError::BlendDegenerate))?;
        if sp.iter().any(|&p| dist(p) <= tol::PLANE_DIST) {
            return Ok(None);
        }
    }
    for i in 0..m {
        let Some(sp) = station_pts(i) else {
            return Ok(None);
        };
        if dist(sp[up]) < -tol::PLANE_DIST {
            return Ok(None);
        }
    }
    // Interior stations whose dipping rail point is under the plane: the
    // dipping side must be one face through them.
    let mut dropped: Vec<VertexId> = Vec::new();
    for i in 1..m - 1 {
        let st = s.stations[i].as_ref().expect("checked");
        if side(&plane, pts, st[down]) != Side::Below {
            continue;
        }
        let (e_in, e_out) = (&s.chain.edges[i - 1], &s.chain.edges[i]);
        let (g_in, g_out) = if down == 0 {
            (e_in.a, e_out.a)
        } else {
            (e_in.b, e_out.b)
        };
        if g_in != f_down || g_out != f_down {
            return Ok(None);
        }
        dropped.push(s.chain.verts[i]);
    }

    // C must be a face the strip ends against, not one that carries a side
    // face on: where C meets one side face smoothly and folds sharply the
    // strip's own way against the other (the straight wall past a slot's
    // round end), cutting by its plane would carve into C itself. Refuse.
    // A C that folds the other way against that side face (the plate past
    // a base round's end, under a boss's upright) is an end face.
    let smooth = |e: crate::ids::EdgeId| {
        matches!(
            obj.edge_smoothness(e),
            crate::surface::EdgeSmoothness::Tangent | crate::surface::EdgeSmoothness::Seam
        )
    };
    let goes_on = |e: crate::ids::EdgeId| {
        !smooth(e) && super::vertex::fold(obj, e).flatten() == Some(s.convexity)
    };
    if (smooth(e_a) && goes_on(e_b)) || (smooth(e_b) && goes_on(e_a)) {
        let at = obj.vertices()[v].position;
        return Err(PlanFail::Hard(BlendError::UnsupportedVertex { at }));
    }

    // The end station stands as it is.
    let end_idx: Vec<usize> = end_pts.iter().map(|&p| pts.add(p)).collect();
    strips[si].ends[which] = StripEnd {
        ruling_cut: end_idx.iter().copied().map(Some).collect(),
        facet_extra: vec![Vec::new(); n],
    };
    let s = &strips[si];

    // The grid's facets, clipped, give the cut.
    let mut cuts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut rings: Vec<Vec<usize>> = Vec::new();
    for i in (0..m - 1).filter(|&i| i != far_seg) {
        for k in 0..n {
            let quad = [
                cut(s, i, k),
                cut(s, i + 1, k),
                cut(s, i + 1, k + 1),
                cut(s, i, k + 1),
            ];
            let r = clip_ring(&quad, &plane, pts, &mut cuts);
            if !r.is_empty() {
                rings.push(r);
            }
        }
    }
    let edges_cut = cut_edges(&rings, &plane, pts);
    let mut next: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(a, b) in &edges_cut {
        next.entry(a).or_default().push(b);
        next.entry(b).or_default().push(a);
    }
    let degenerate = PlanFail::Hard(BlendError::BlendDegenerate);
    let start = end_idx[up];
    let mut path = vec![start];
    let mut prev: Option<usize> = None;
    let mut cur = start;
    loop {
        let nb: Vec<usize> = next
            .get(&cur)
            .map(|v| v.iter().copied().filter(|&x| Some(x) != prev).collect())
            .unwrap_or_default();
        match nb.as_slice() {
            [] => break,
            [x] => {
                prev = Some(cur);
                cur = *x;
                if path.contains(&cur) {
                    return Err(degenerate);
                }
                path.push(cur);
            }
            _ => return Err(degenerate),
        }
    }
    if path.len() < 2 || path.len() != edges_cut.len() + 1 {
        return Err(degenerate);
    }
    let foot = *path.last().expect("non-empty");
    // The foot lies on the dipping rail: a station point on the plane, or a
    // crossing of one of the rail's segments.
    let on_rail = (0..m)
        .filter(|&i| i != far)
        .any(|i| cut(s, i, down) == foot)
        || (0..m - 1)
            .filter(|&i| i != far_seg)
            .any(|i| cuts.get(&key(cut(s, i, down), cut(s, i + 1, down))) == Some(&foot));
    if !on_rail {
        return Err(degenerate);
    }

    for &u in &dropped {
        out.face_runs.insert((f_down, u), Vec::new());
    }
    out.face_runs.insert((f_down, v), vec![foot]);
    out.face_runs.insert((f_up, v), vec![start]);
    out.shortened.entry(e_up).or_default().push((v, start));
    out.shortened.entry(e_down).or_default().push((v, foot));
    let arrives_on_up = ctx.prev_in_face(c, v)
        == obj
            .edge_vertex_ids(e_up)
            .map(|(a, b)| if a == v { b } else { a });
    let mut run_c = path.clone();
    if !arrives_on_up {
        run_c.reverse();
    }
    for &p in &path {
        out.face_fill_points.insert((c, p));
    }
    out.face_runs.insert((c, v), run_c);
    let path_edges = path.windows(2).map(|w| key(w[0], w[1])).collect();
    let rail = (0..m)
        .filter(|&i| i != far)
        .map(|i| cut(s, i, down))
        .collect();
    Ok(Some(PlaneEnd {
        strip: si,
        plane,
        cuts,
        path_edges,
        foot,
        rail,
    }))
}

fn key(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

/// Clips the facets of a plane-cut strip (`faces`, as built): facets under
/// the plane go, facets across it lose their part under it, and the cut
/// they leave must be the one the end face was grown along.
pub(crate) fn clip_strip_faces(
    pe: &mut PlaneEnd,
    faces: &mut Vec<PatchFace>,
    pts: &mut Pts,
    out: &mut Out,
) -> Result<(), PlanFail> {
    let degenerate = PlanFail::Hard(BlendError::BlendDegenerate);
    let mut kept: Vec<PatchFace> = Vec::with_capacity(faces.len());
    let mut rings: Vec<Vec<usize>> = Vec::new();
    for mut f in faces.drain(..) {
        if !f.holes.is_empty() {
            return Err(degenerate);
        }
        let r = clip_ring(&f.outer, &pe.plane, pts, &mut pe.cuts);
        if r.is_empty() {
            continue;
        }
        if r != f.outer {
            // A clipped facet's new edges keep the seam softness of the
            // edges they are cut from; its corners off the strip's surface
            // drop the claim.
            let n = f.outer.len();
            for i in 0..n {
                let (a, b) = (f.outer[i], f.outer[(i + 1) % n]);
                let Some(&x) = pe.cuts.get(&key(a, b)) else {
                    continue;
                };
                if let Some(meta) = out.edge_meta.get(&key(a, b)).copied()
                    && meta.soft
                {
                    let keep = if side(&pe.plane, pts, a) == Side::Below {
                        b
                    } else {
                        a
                    };
                    out.edge_meta.entry(key(keep, x)).or_insert(EdgeMeta {
                        soft: true,
                        ..EdgeMeta::default()
                    });
                }
            }
            if let (Some(claim), Some(plane)) = (f.attrs.surface, f.plane) {
                let ps: Vec<_> = r.iter().map(|&x| pts.pos(x)).collect();
                if !claim.holds_on(&ps, &plane, tol::PLANE_DIST) {
                    f.attrs.surface = None;
                }
            }
            if let Some((rail_piece, rest, diagonal)) = split_at_foot(&r, pe) {
                out.meta(
                    diagonal,
                    pe.foot,
                    EdgeMeta {
                        soft: true,
                        ..EdgeMeta::default()
                    },
                );
                let mut g = f.clone();
                g.outer = rest.clone();
                rings.push(rest);
                kept.push(g);
                f.outer = rail_piece.clone();
                rings.push(rail_piece);
                kept.push(f);
                continue;
            }
            f.outer = r.clone();
        }
        rings.push(r);
        kept.push(f);
    }
    let got: BTreeSet<(usize, usize)> = cut_edges(&rings, &pe.plane, pts)
        .into_iter()
        .map(|(a, b)| key(a, b))
        .collect();
    if got != pe.path_edges {
        return Err(degenerate);
    }
    *faces = kept;
    Ok(())
}

/// Splits a clipped facet that carries the dipping rail's last piece (from
/// a station point to the foot) along the diagonal from the foot to the
/// last of its original corners: the rail's piece then meets the strip
/// only across the facet's own edges, as every other rail facet does, so
/// its tangency reads against the next facet in from the rail and not
/// against the sliver the cut leaves beside it. The two pieces are
/// coplanar. Returns the rail's piece, the rest, and the diagonal's other
/// end.
fn split_at_foot(ring: &[usize], pe: &PlaneEnd) -> Option<(Vec<usize>, Vec<usize>, usize)> {
    let n = ring.len();
    let at = ring.iter().position(|&x| x == pe.foot)?;
    let after = ring[(at + 1) % n];
    let before = ring[(at + n - 1) % n];
    let original = |x: usize| !pe.cuts.values().any(|&c| c == x);
    // Walk away from the foot along the rail's station point.
    let forward = if pe.rail.contains(&after) && after != pe.foot {
        true
    } else if pe.rail.contains(&before) && before != pe.foot {
        false
    } else {
        return None;
    };
    let walk: Vec<usize> = (0..n)
        .map(|i| {
            if forward {
                ring[(at + i) % n]
            } else {
                ring[(at + n - i) % n]
            }
        })
        .collect();
    let mut j = 1;
    while j + 1 < n && original(walk[j + 1]) {
        j += 1;
    }
    if j < 2 || j + 1 >= n {
        return None;
    }
    let mut piece: Vec<usize> = walk[..=j].to_vec();
    let mut rest: Vec<usize> = walk[j..].to_vec();
    rest.push(pe.foot);
    if !forward {
        // Back to the facet's own winding.
        piece.reverse();
        rest.reverse();
    }
    Some((piece, rest, walk[j]))
}
