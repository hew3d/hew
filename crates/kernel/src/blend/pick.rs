//! The chains a click on an edge offers.
//!
//! A tangent chain can run round the flat end an earlier blend left on a
//! face: the end's outline is smooth into the edges either side of it. The
//! outline's bend limits how large a ball rolls along the whole chain, so
//! such a click also offers shorter chains, cut just before an outline, and
//! the size asked decides among them. A blend takes exactly the edges of the
//! chain chosen; what was clicked is stored apart from them, as the blend's
//! pick ([`super::BlendSpec::pick`]), and the limits here are searched with
//! the pick the caller's `like` carries.

use super::{BlendProfile, BlendSpec, PickCandidate};
use crate::ids::EdgeId;
use crate::tol;
use crate::topo::Object;
use crate::trig;

/// How much above a longer chain's largest size a shorter chain's must be
/// to be worth offering, as a fraction of it: two searches of one limit
/// differ by less.
const SAME_LIMIT_REL: f64 = 1e-6;

impl Object {
    /// The chains a click on `clicked` can take, longest first; the size
    /// asked decides among them: the first whose largest size reaches it,
    /// and the last where none does. `like` supplies the profile, primary
    /// face, corner style and pick the limits are searched with; its edges,
    /// stops and radius handles are ignored.
    ///
    /// With `propagate` false, where the chain [`Object::picked_edge`] gives
    /// runs along no blend's end, or where the clicked edge is itself on
    /// one, that chain is the one candidate, with no limit searched (`max`
    /// is `None`; [`Object::max_blend_size`] answers). It is also the answer
    /// where no candidate blends at any size, so that blending it names why.
    ///
    /// Otherwise the candidates are the tangent chain and the chain cut
    /// before the nearest blend end on one side of the clicked edge, on the
    /// other, and on both, each with its largest size. Those sizes depend on
    /// the shape and on `like`'s kind of profile and proportions, never on
    /// the size `like` asks: the last candidate's is the largest the click
    /// takes. A candidate that blends at no size is left out, as is one
    /// whose largest size is not above a longer candidate's. A bullnose has
    /// no size to choose by; its `max` is the radius the chain gives it.
    pub fn pick_candidates(
        &self,
        clicked: EdgeId,
        propagate: bool,
        like: &BlendSpec,
    ) -> Vec<PickCandidate> {
        let whole = self.picked_edge(clicked, propagate);
        let cuts = if propagate {
            self.cuts_at_blend_ends(&whole, clicked)
        } else {
            Vec::new()
        };
        let plain = PickCandidate {
            edges: whole.clone(),
            max: None,
        };
        if cuts.is_empty() {
            return vec![plain];
        }
        let mut chains = vec![whole];
        for cut in cuts {
            if !chains.contains(&cut) {
                chains.push(cut);
            }
        }
        chains.sort_by_key(|c| std::cmp::Reverse(c.len()));
        let start = self.size_past_any(clicked, &like.profile);
        let mut out: Vec<PickCandidate> = Vec::new();
        for edges in chains {
            // The click as the commit records it, so the limit is the
            // commit's.
            let spec = BlendSpec {
                pick: like.pick.clone(),
                edges,
                profile: like.profile.clone(),
                primary: like.primary,
                corners: like.corners,
                stops: None,
                handles: Vec::new(),
            };
            let max = match spec.profile.size() {
                Some(_) => {
                    self.largest_blend_size(&super::Sided::fresh(self, &spec.at_size(start)))
                }
                // Sizeless: the chain's own radius, where it blends at all.
                None => self
                    .blend_edges(&spec)
                    .ok()
                    .and_then(|_| self.max_blend_size(&spec).ok())
                    .map(|l| l.max),
            };
            let Some(max) = max else {
                continue;
            };
            let longer = out.last().and_then(|c| c.max);
            if longer.is_none_or(|m| max > m * (1.0 + SAME_LIMIT_REL)) {
                out.push(PickCandidate {
                    edges: spec.edges,
                    max: Some(max),
                });
            }
        }
        if out.is_empty() { vec![plain] } else { out }
    }

    /// `chain` (ordered end to end) cut before the nearest run of edges
    /// along a blend's end on either side of `clicked`, and on both: empty
    /// where there is no such run, or `clicked` is on one.
    fn cuts_at_blend_ends(&self, chain: &[EdgeId], clicked: EdgeId) -> Vec<Vec<EdgeId>> {
        let on_end: Vec<bool> = chain
            .iter()
            .map(|&e| {
                self.edge_faces(e).is_some_and(|(a, b)| {
                    self.blend_of_face(a).is_some() || self.blend_of_face(b).is_some()
                })
            })
            .collect();
        let Some(at) = chain.iter().position(|&e| e == clicked) else {
            return Vec::new();
        };
        if on_end[at] || !on_end.contains(&true) {
            return Vec::new();
        }
        let n = chain.len();
        let closed = n > 2 && self.edges_meet(chain[0], chain[n - 1]);
        // The chain's positions outward from the clicked edge, each way: to
        // the chain's end, or all the way round a closed one.
        let ahead: Vec<usize> = if closed {
            (1..n).map(|k| (at + k) % n).collect()
        } else {
            (at + 1..n).collect()
        };
        let behind: Vec<usize> = if closed {
            ahead.iter().rev().copied().collect()
        } else {
            (0..at).rev().collect()
        };
        // The nearest run each way, as positions.
        let run = |way: &[usize]| -> Vec<usize> {
            way.iter()
                .copied()
                .skip_while(|&i| !on_end[i])
                .take_while(|&i| on_end[i])
                .collect()
        };
        let (front, back) = (run(&ahead), run(&behind));
        // The chain without the runs cut: on an open chain all that lies
        // past a run goes with it; round a closed one only the run itself
        // can be left out of one side's cut, the rest being reached the
        // other way.
        let without = |cut_front: bool, cut_back: bool| -> Vec<EdgeId> {
            let mut keep = vec![true; n];
            if closed {
                if cut_front && cut_back {
                    keep = vec![false; n];
                    keep[at] = true;
                    for way in [&ahead, &behind] {
                        for &i in way.iter().take_while(|&&i| !on_end[i]) {
                            keep[i] = true;
                        }
                    }
                } else {
                    for &i in if cut_front { &front } else { &back } {
                        keep[i] = false;
                    }
                }
            } else {
                if cut_front && let Some(&first) = front.first() {
                    keep[first..].fill(false);
                }
                if cut_back && let Some(&first) = back.first() {
                    keep[..=first].fill(false);
                }
            }
            // In order from one end to the other: a closed chain with a gap
            // starts after the gap.
            let from = match keep.iter().position(|&k| !k) {
                Some(gap) if closed => gap,
                _ => 0,
            };
            (0..n)
                .map(|k| (from + k) % n)
                .filter(|&i| keep[i])
                .map(|i| chain[i])
                .collect()
        };
        let mut cuts = Vec::new();
        if !front.is_empty() {
            cuts.push(without(true, false));
        }
        if !back.is_empty() {
            cuts.push(without(false, true));
        }
        if !front.is_empty() && !back.is_empty() {
            cuts.push(without(true, true));
        }
        cuts
    }

    /// Whether two edges share a vertex.
    fn edges_meet(&self, a: EdgeId, b: EdgeId) -> bool {
        match (self.edge_vertex_ids(a), self.edge_vertex_ids(b)) {
            (Some((p, q)), Some((r, s))) => p == r || p == s || q == r || q == s,
            _ => false,
        }
    }

    /// A size of `profile` past anything a blend on `edge` can take: the
    /// diagonal of the object's bounds, and for a round on a shallow edge
    /// the radius whose setback is that diagonal.
    fn size_past_any(&self, edge: EdgeId, profile: &BlendProfile) -> f64 {
        let mut points = self.vertices().values().map(|v| v.position);
        let Some(first) = points.next() else {
            return tol::POINT_MERGE;
        };
        let (lo, hi) = points.fold((first, first), |(mut lo, mut hi), p| {
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            lo.z = lo.z.min(p.z);
            hi.x = hi.x.max(p.x);
            hi.y = hi.y.max(p.y);
            hi.z = hi.z.max(p.z);
            (lo, hi)
        });
        let diagonal = (hi - lo).length();
        let spread = match (profile, self.edge_dihedral(edge)) {
            (BlendProfile::Round { .. }, Some(theta)) => {
                (trig::sin(0.5 * theta) / trig::cos(0.5 * theta)).max(1.0)
            }
            _ => 1.0,
        };
        diagonal * spread
    }
}
