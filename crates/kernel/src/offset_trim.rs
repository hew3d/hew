//! Offsetting a loop past the distance where one of its edges runs out.
//!
//! [`crate::offset::offset_loop`] keeps every source edge, so it has no
//! result once an edge has shrunk to nothing: the joins at its two ends have
//! passed each other. Here the outline is followed as the distance grows
//! from zero. Whenever an edge or arc runs out it leaves the outline, and
//! the two beside it join each other from there on.
//!
//! The sides move as [`crate::offset`] describes: a straight edge along its
//! outward normal, an arc by its radius. A corner is the crossing of its two
//! sides' lines or circles. Where an arc's end opens away from its neighbor,
//! the arc is carried on by its tangent, so the corner exists at every
//! distance.
//!
//! Two parts of the outline that are not neighbors can also meet: a shape
//! falls in two at a narrow place, or a notch's mouth closes on a hollow.
//! From there on each part is followed by itself, and there is a result
//! once only one is left. Two outlines at the distance asked for are
//! reported as no result.

use crate::geom2d::{plane_axes, point_near_segment, segments_cross_properly};
use crate::math::{Point3, Vec3};
use crate::offset::OffsetLoop;
use crate::sketch::CurveGeom;
use crate::tol;
use crate::trig;

/// A point or direction in the loop's plane.
#[derive(Debug, Clone, Copy, PartialEq)]
struct P2 {
    x: f64,
    y: f64,
}

impl P2 {
    fn new(x: f64, y: f64) -> P2 {
        P2 { x, y }
    }
    fn plus(self, d: P2, t: f64) -> P2 {
        P2::new(self.x + d.x * t, self.y + d.y * t)
    }
    fn minus(self, o: P2) -> P2 {
        P2::new(self.x - o.x, self.y - o.y)
    }
    fn dot(self, o: P2) -> f64 {
        self.x * o.x + self.y * o.y
    }
    fn cross(self, o: P2) -> f64 {
        self.x * o.y - self.y * o.x
    }
    fn len(self) -> f64 {
        self.dot(self).sqrt()
    }
    fn unit(self) -> Option<P2> {
        let l = self.len();
        (l > tol::NORMALIZE_MIN_LENGTH).then(|| P2::new(self.x / l, self.y / l))
    }
    /// Quarter turn left.
    fn left(self) -> P2 {
        P2::new(-self.y, self.x)
    }
    fn angle(self) -> f64 {
        trig::atan2(self.y, self.x)
    }
}

/// One side of the outline, by the distance `t` it has moved.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
    /// Through `p + step·t`, running along `dir` (unit).
    Line { p: P2, dir: P2, step: P2 },
    /// The circle about `c` of radius `r + rate·t`, run through
    /// counter-clockwise (`turn` 1) or clockwise (−1).
    Arc { c: P2, r: f64, rate: f64, turn: f64 },
}

impl Side {
    fn radius(&self, t: f64) -> f64 {
        match *self {
            Side::Arc { r, rate, .. } => r + rate * t,
            Side::Line { .. } => 0.0,
        }
    }

    /// The direction the side runs at `p`, a point on it.
    fn heading(&self, p: P2) -> Option<P2> {
        match *self {
            Side::Line { dir, .. } => Some(dir),
            Side::Arc { c, turn, .. } => {
                let l = p.minus(c).unit()?.left();
                Some(P2::new(l.x * turn, l.y * turn))
            }
        }
    }

    /// The straight side that carries this one on past `p`, a point on it
    /// at distance `t`.
    fn tangent(&self, p: P2, t: f64, sign: f64) -> Option<Side> {
        let dir = self.heading(p)?;
        let step = outward(dir, sign);
        Some(Side::Line {
            p: p.plus(step, -t),
            dir,
            step,
        })
    }
}

/// How far a side running along `dir` moves per unit of distance: to its
/// right, away from the material, when growing (`sign` 1).
fn outward(dir: P2, sign: f64) -> P2 {
    P2::new(dir.y * sign, -dir.x * sign)
}

/// Which crossing of its two sides a corner is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pick {
    /// The sides touch without crossing, and go on touching as they move.
    Touch,
    /// Two crossings: the one on this side (±1) of the middle one.
    Of(f64),
}

/// The corner between a side and the next one, met at `born`.
#[derive(Debug, Clone, Copy)]
struct Corner {
    pick: Pick,
    born: P2,
}

/// A side with the corner at its start and the source vertices strictly
/// inside it, which are the stations of an arc.
#[derive(Debug, Clone)]
struct Run {
    side: Side,
    start: Corner,
    stations: Vec<usize>,
}

/// Where two sides cross at distance `t`, by `pick`; `None` when they do
/// not.
fn crossing(a: &Side, b: &Side, pick: Pick, t: f64) -> Option<P2> {
    // Half the distance between the two crossings, from its square.
    let half = |sq: f64, scale: f64| -> Option<f64> {
        if sq >= 0.0 {
            Some(sq.sqrt())
        } else {
            (sq >= -scale * tol::POINT_MERGE).then_some(0.0)
        }
    };
    match (*a, *b) {
        (
            Side::Line { p, dir, step },
            Side::Line {
                p: q,
                dir: e,
                step: qs,
            },
        ) => {
            let den = dir.cross(e);
            if den.abs() <= tol::NORMAL_DIRECTION {
                return None;
            }
            let p = p.plus(step, t);
            Some(p.plus(dir, q.plus(qs, t).minus(p).cross(e) / den))
        }
        (Side::Line { p, dir, step }, Side::Arc { c, .. })
        | (Side::Arc { c, .. }, Side::Line { p, dir, step }) => {
            let r = a.radius(t).max(b.radius(t));
            let p = p.plus(step, t);
            let foot = p.plus(dir, c.minus(p).dot(dir));
            let off = foot.minus(c);
            match pick {
                // On the circle, to the last bit the claim is checked to.
                Pick::Touch => Some(c.plus(off.unit()?, r)),
                Pick::Of(s) => Some(foot.plus(dir, s * half(r * r - off.dot(off), r)?)),
            }
        }
        (Side::Arc { c, .. }, Side::Arc { c: e, .. }) => {
            let (r, q) = (a.radius(t), b.radius(t));
            let gap = e.minus(c);
            let dist = gap.len();
            let along = gap.unit()?;
            let x = (dist * dist + r * r - q * q) / (2.0 * dist);
            let mid = c.plus(along, x);
            match pick {
                Pick::Touch => Some(mid),
                Pick::Of(s) => Some(mid.plus(along.left(), s * half(r * r - x * x, r)?)),
            }
        }
    }
}

/// The corner of two sides that both pass through `p`. `goal` is the
/// distance the outline moves in all, `sign` 1 when the material grows.
fn corner(a: &Side, b: &Side, p: P2, goal: f64, sign: f64) -> Option<Corner> {
    let at = |pick| Corner { pick, born: p };
    let past_middle = match (a, b) {
        (Side::Line { .. }, Side::Line { .. }) => return Some(at(Pick::Of(1.0))),
        (Side::Arc { c, .. }, Side::Arc { c: e, .. }) => {
            p.minus(*c).dot(e.minus(*c).unit()?.left())
        }
        (Side::Line { dir, .. }, Side::Arc { c, .. })
        | (Side::Arc { c, .. }, Side::Line { dir, .. }) => p.minus(*c).dot(*dir),
    };
    // Sides that leave `p` the same way, to a point of the result, touch
    // for good.
    let (ha, hb) = (a.heading(p)?, b.heading(p)?);
    if ha.dot(hb) > 0.0 && ha.cross(hb).abs() * goal <= tol::POINT_MERGE {
        return Some(at(Pick::Touch));
    }
    // Where the two crossings are still one, take the one at which the sides
    // cut each other short. (Where they part, a tangent stands between.)
    if past_middle.abs() <= tol::MAKING {
        match (a, b) {
            (Side::Line { .. }, Side::Arc { turn, .. }) => {
                return Some(at(Pick::Of(-turn * sign)));
            }
            (Side::Arc { turn, .. }, Side::Line { .. }) => {
                return Some(at(Pick::Of(turn * sign)));
            }
            _ => {}
        }
    }
    Some(at(Pick::Of(if past_middle < 0.0 { -1.0 } else { 1.0 })))
}

/// The outline at some distance, as its sides in order.
#[derive(Clone)]
struct Front {
    runs: Vec<Run>,
    /// 1 when the material grows, −1 when it shrinks.
    sign: f64,
    /// The distance the caller asked for, unsigned.
    goal: f64,
}

impl Front {
    /// The corner `run` starts at, at distance `t`.
    fn start_of(&self, i: usize, t: f64) -> Option<P2> {
        let n = self.runs.len();
        let before = &self.runs[(i + n - 1) % n].side;
        crossing(before, &self.runs[i].side, self.runs[i].start.pick, t)
    }

    /// Joins `a` to `b` at `p`: the sides to put between them (tangents
    /// carrying an arc on where the corner opens) and every corner from the
    /// one after `a` to the one before `b`.
    fn join(&self, a: &Side, b: &Side, p: P2, t: f64) -> Option<(Vec<Run>, Corner)> {
        let first = corner(a, b, p, self.goal, self.sign)?;
        let (ha, hb) = (a.heading(p)?, b.heading(p)?);
        // An edge can run out just where a line beside it comes to touch an
        // arc. The two then run opposite ways, to rounding, and cut into
        // each other from there on.
        let r = a.radius(t).max(b.radius(t));
        let touching = t > 0.0 && ha.dot(hb) < 0.0 && ha.cross(hb).abs() * r <= tol::MAKING;
        let opens = ha.cross(hb) * self.sign > 0.0 && !(r > 0.0 && touching);
        let still = self.goal - t > tol::POINT_MERGE;
        if first.pick == Pick::Touch || !opens || !still {
            return Some((Vec::new(), first));
        }
        let mut sides = vec![*a];
        for s in [a, b] {
            if matches!(s, Side::Arc { .. }) {
                sides.push(s.tangent(p, t, self.sign)?);
            }
        }
        sides.push(*b);
        let mut corners: Vec<Corner> = sides
            .windows(2)
            .map(|w| corner(&w[0], &w[1], p, self.goal, self.sign))
            .collect::<Option<_>>()?;
        let last = corners.pop()?;
        let runs = sides[1..sides.len() - 1]
            .iter()
            .zip(corners)
            .map(|(&side, start)| Run {
                side,
                start,
                stations: Vec::new(),
            })
            .collect();
        Some((runs, last))
    }

    /// The angle an arc side covers at `t`, in `[0, 2π)`.
    fn sweep(&self, i: usize, t: f64) -> Option<f64> {
        let Side::Arc { c, turn, .. } = self.runs[i].side else {
            return None;
        };
        let (a, b) = (
            self.start_of(i, t)?,
            self.start_of((i + 1) % self.runs.len(), t)?,
        );
        Some(progress(b.minus(c).angle(), a.minus(c).angle(), turn))
    }

    /// The signed length of a straight side at `t`: negative once its ends
    /// have passed each other.
    fn length(&self, i: usize, t: f64) -> Option<f64> {
        let Side::Line { dir, .. } = self.runs[i].side else {
            return None;
        };
        let (a, b) = (
            self.start_of(i, t)?,
            self.start_of((i + 1) % self.runs.len(), t)?,
        );
        Some(b.minus(a).dot(dir))
    }

    /// The first distance in `[from, goal]` at which side `i` has run out,
    /// or a corner of it is lost.
    fn runs_out(&self, i: usize, from: f64) -> Option<f64> {
        let n = self.runs.len();
        let side = |k: usize| self.runs[k % n].side;
        let flat = |s: Side| matches!(s, Side::Line { .. });
        if flat(side(i)) && flat(side(i + n - 1)) && flat(side(i + 1)) {
            // Both ends move evenly, so two readings give the length.
            let (Some(l0), Some(l1)) = (self.length(i, from), self.length(i, self.goal)) else {
                return Some(from);
            };
            return if l1 > tol::POINT_MERGE {
                None
            } else if l0 <= tol::POINT_MERGE || l1 >= l0 {
                Some(from)
            } else {
                Some((from + (self.goal - from) * (l0 / (l0 - l1))).min(self.goal))
            };
        }
        // The length changes smoothly: step along it, then halve down to
        // where it is gone. An arc's sweep is followed from step to step, so
        // that passing zero is not read as a full turn.
        let mut held = from;
        let mut sweep = self.sweep(i, from);
        let mut alive = |t: f64, commit: bool| -> bool {
            match side(i) {
                Side::Line { .. } => self.length(i, t).is_some_and(|l| l > 0.0),
                Side::Arc { .. } => {
                    if side(i).radius(t) <= tol::POINT_MERGE {
                        return false;
                    }
                    let Some(now) = self.sweep(i, t) else {
                        return false;
                    };
                    let was = sweep.unwrap_or(now);
                    let turn = std::f64::consts::TAU;
                    let now = now + turn * ((was - now) / turn).round();
                    if commit {
                        sweep = Some(now);
                    }
                    now > 0.0
                }
            }
        };
        for k in 1..=STEPS {
            let t = from + (self.goal - from) * k as f64 / STEPS as f64;
            if alive(t, true) {
                held = t;
                continue;
            }
            let (mut lo, mut hi) = (held, t);
            for _ in 0..HALVINGS {
                let mid = 0.5 * (lo + hi);
                if alive(mid, false) {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            return Some(hi);
        }
        None
    }

    /// Takes side `i` out at distance `t` and joins the two beside it.
    /// `Some(false)` when nothing is left of the outline; `None` when the
    /// two do not meet.
    fn drop_side(&mut self, i: usize, t: f64) -> Option<bool> {
        let n = self.runs.len();
        if n < 3 {
            return Some(false);
        }
        let (p, q) = (self.start_of(i, t), self.start_of((i + 1) % n, t));
        let p = match (p, q) {
            (Some(p), Some(q)) => p.plus(q.minus(p), 0.5),
            (p, q) => p.or(q)?,
        };
        // Start the list after the dropped side, so its neighbors are the
        // last and the first.
        self.runs.rotate_left(i);
        self.runs.remove(0);
        self.close(p, t)
    }

    /// Whether the whole outline has shrunk to one place at `t`; `before` is
    /// a distance just short of that.
    fn is_a_point(&self, t: f64, before: f64) -> bool {
        let n = self.runs.len();
        let starts: Vec<P2> = (0..n).filter_map(|i| self.start_of(i, t)).collect();
        starts
            .iter()
            .all(|p| p.minus(starts[0]).len() <= tol::MAKING)
            // Corners this close with an arc going the long way round
            // between two of them hold a whole disc. Read before the end:
            // there a sweep of nothing may read as a full turn.
            && !(0..n).any(|i| self.sweep(i, before).is_some_and(|s| s > std::f64::consts::PI))
    }

    /// Joins the last side to the first at `p`, answering as
    /// [`Front::drop_side`].
    fn close(&mut self, p: P2, t: f64) -> Option<bool> {
        let m = self.runs.len();
        if m < 2 {
            return Some(false);
        }
        let (a, b) = (self.runs[m - 1].side, self.runs[0].side);
        match meeting(&a, &b, t) {
            Meeting::Same => {
                // One side again: it takes both sides' stations and the
                // second's far corner.
                let gone = self.runs.remove(0);
                self.runs[m - 2].stations.extend(gone.stations);
                Some(m > 2)
            }
            Meeting::Spike => {
                // The two run back along each other with nothing between
                // them, so the shorter one goes too.
                if m < 3 {
                    return Some(false);
                }
                let (near, far) = (self.start_of(m - 1, t)?, self.start_of(1, t)?);
                if near.minus(p).len() <= far.minus(p).len() {
                    self.runs.pop();
                    self.close(near, t)
                } else {
                    self.runs.remove(0);
                    self.close(far, t)
                }
            }
            Meeting::Corner => {
                let (between, last) = self.join(&a, &b, p, t)?;
                self.runs[0].start = last;
                self.runs.extend(between);
                Some(true)
            }
        }
    }

    /// The outline's points at `t`, each with the side that starts there.
    /// `pts` are the source vertices; a station closer than `near` to its
    /// arc's ends is left out.
    fn outline(&self, pts: &[P2], t: f64, near: f64) -> Option<Vec<(P2, usize)>> {
        let n = self.runs.len();
        let starts: Vec<P2> = (0..n).map(|i| self.start_of(i, t)).collect::<Option<_>>()?;
        let mut out = Vec::new();
        for (i, run) in self.runs.iter().enumerate() {
            let (a, b) = (starts[i], starts[(i + 1) % n]);
            out.push((a, i));
            let Side::Arc { c, turn, .. } = run.side else {
                continue;
            };
            let from = a.minus(c).angle();
            let sweep = progress(b.minus(c).angle(), from, turn);
            for &k in &run.stations {
                let ray = pts[k].minus(c).unit()?;
                let p = c.plus(ray, run.side.radius(t));
                let at = progress(ray.angle(), from, turn);
                if at > 0.0 && at < sweep && p.minus(a).len() > near && p.minus(b).len() > near {
                    out.push((p, i));
                }
            }
        }
        Some(out)
    }

    /// Whether `p`, on side `i`'s line or circle, is strictly between the
    /// side's two ends.
    fn within(&self, i: usize, ends: (P2, P2), p: P2) -> bool {
        let (a, b) = ends;
        let apart = |q: P2| p.minus(q).len() > tol::POINT_MERGE;
        apart(a)
            && apart(b)
            && match self.runs[i].side {
                Side::Line { dir, .. } => p.minus(a).dot(dir) > 0.0 && b.minus(p).dot(dir) > 0.0,
                Side::Arc { c, turn, .. } => {
                    let from = a.minus(c).angle();
                    progress(p.minus(c).angle(), from, turn)
                        < progress(b.minus(c).angle(), from, turn)
                }
            }
    }

    /// Where sides `i` and `j` (`i < j`) cross at `t` other than at their
    /// corner, or lie along each other. `starts` holds the point each side
    /// starts at.
    fn meet(&self, i: usize, j: usize, starts: &[P2], t: f64) -> Option<P2> {
        #[cfg(test)]
        PAIRS_TESTED.with(|c| c.set(c.get() + 1));
        let n = self.runs.len();
        let ends = |i: usize| (starts[i], starts[(i + 1) % n]);
        let (a, b) = (&self.runs[i].side, &self.runs[j].side);
        // Sides that touch at their corner go on touching there.
        if (j == i + 1 && self.runs[j].start.pick == Pick::Touch)
            || (i == 0 && j == n - 1 && self.runs[0].start.pick == Pick::Touch)
        {
            return None;
        }
        if let (Side::Line { dir, p, step }, Side::Line { p: q, step: qs, .. }) = (a, b)
            && matches!(meeting(a, b, t), Meeting::Same)
        {
            let gap = q.plus(*qs, t).minus(p.plus(*step, t)).cross(*dir);
            let (e, f) = (ends(i), ends(j));
            let along = |r: P2| r.minus(e.0).dot(*dir);
            let (lo, hi) = (along(f.0).max(0.0), along(e.1).min(along(f.1)));
            return (gap.abs() <= tol::POINT_MERGE && hi - lo > tol::POINT_MERGE)
                .then(|| e.0.plus(*dir, 0.5 * (lo + hi)));
        }
        [1.0, -1.0].into_iter().find_map(|pick| {
            crossing(a, b, Pick::Of(pick), t)
                .filter(|&p| self.within(i, ends(i), p) && self.within(j, ends(j), p))
        })
    }

    /// The first two sides, in order, that [`Front::meet`] finds meeting at
    /// `t`, and where; `None` when a corner is lost.
    fn first_crossing(&self, t: f64) -> Option<Option<(usize, usize, P2)>> {
        let n = self.runs.len();
        let starts: Vec<P2> = (0..n).map(|i| self.start_of(i, t)).collect::<Option<_>>()?;
        let first = self.first_crossing_in_reach(&starts, t);
        #[cfg(test)]
        HELD_TO_ALL.with(|c| {
            if let Some(held) = c.get() {
                assert_eq!(first, self.first_crossing_of_all(&starts, t));
                c.set(Some(held + 1));
            }
        });
        Some(first)
    }

    /// The first two sides in order that meet, trying only those near each
    /// other: each side lies in an upright box, and two sides whose boxes
    /// are apart do not meet.
    fn first_crossing_in_reach(&self, starts: &[P2], t: f64) -> Option<(usize, usize, P2)> {
        let n = self.runs.len();
        // Upright along the longest straight side, so that a row of long
        // parallel sides has narrow boxes however the outline is turned.
        let mut axis = (0.0, P2::new(1.0, 0.0));
        for (i, run) in self.runs.iter().enumerate() {
            if let Side::Line { dir, .. } = run.side {
                let along = starts[(i + 1) % n].minus(starts[i]);
                axis = if along.dot(along) > axis.0 {
                    (along.dot(along), dir)
                } else {
                    axis
                };
            }
        }
        let mut boxes: Vec<(Extent, usize)> = (0..n)
            .map(|i| (self.extent(i, starts, t, axis.1), i))
            .collect();
        // What `meet` lets a crossing be off its side by: a point's width,
        // the turn between two directions taken for one, over the size of
        // the outline, and where two circles just miss each other, what
        // `crossing` makes of that.
        let size = boxes.iter().fold(0.0, |m: f64, (b, _)| m.max(b.size()));
        let radius = self.runs.iter().map(|r| r.side.radius(t).abs());
        let radius = radius.fold(0.0, f64::max);
        let slack = 4.0 * (tol::POINT_MERGE + tol::NORMAL_DIRECTION * size)
            + 2.0 * (tol::POINT_MERGE * radius).sqrt();
        if !boxes.iter().all(|(b, _)| b.size().is_finite()) || !slack.is_finite() {
            return self.first_crossing_of_all(starts, t);
        }
        boxes.sort_by(|a, b| a.0.lo.x.total_cmp(&b.0.lo.x));
        let mut first: Option<(usize, usize, P2)> = None;
        for (k, (a, i)) in boxes.iter().enumerate() {
            for (b, j) in &boxes[k + 1..] {
                if b.lo.x > a.hi.x + slack {
                    break;
                }
                if b.lo.y > a.hi.y + slack || a.lo.y > b.hi.y + slack {
                    continue;
                }
                let (i, j) = (*i.min(j), *i.max(j));
                if first.is_none_or(|(p, q, _)| (i, j) < (p, q))
                    && let Some(p) = self.meet(i, j, starts, t)
                {
                    first = Some((i, j, p));
                }
            }
        }
        first
    }

    /// The box side `i` lies in at `t`, upright along `axis`.
    fn extent(&self, i: usize, starts: &[P2], t: f64, axis: P2) -> Extent {
        let (a, b) = (starts[i], starts[(i + 1) % starts.len()]);
        let mut e = Extent::NONE;
        // The two ends, and where they stand on the side itself: a corner
        // that touches may be a little off it.
        e.take(a, axis);
        e.take(b, axis);
        match self.runs[i].side {
            Side::Line { p, dir, step } => {
                let p = p.plus(step, t);
                e.take(p.plus(dir, a.minus(p).dot(dir)), axis);
                e.take(p.plus(dir, b.minus(p).dot(dir)), axis);
            }
            Side::Arc { c, turn, .. } => {
                let r = self.runs[i].side.radius(t);
                let from = a.minus(c).angle();
                let sweep = progress(b.minus(c).angle(), from, turn);
                for q in [a, b] {
                    if let Some(ray) = q.minus(c).unit() {
                        e.take(c.plus(ray, r), axis);
                    }
                }
                // The farthest points of the circle each way.
                for ray in [axis, axis.left()] {
                    for r in [r, -r] {
                        let far = P2::new(ray.x * r, ray.y * r);
                        if r.abs() <= tol::MAKING || progress(far.angle(), from, turn) <= sweep {
                            e.take(c.plus(far, 1.0), axis);
                        }
                    }
                }
            }
        }
        e
    }

    /// [`Front::first_crossing`] by trying every two sides: what any quicker
    /// search must answer.
    fn first_crossing_of_all(&self, starts: &[P2], t: f64) -> Option<(usize, usize, P2)> {
        let n = self.runs.len();
        (0..n)
            .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
            .find_map(|(i, j)| Some((i, j, self.meet(i, j, starts, t)?)))
    }

    /// The outline at `t` cut wherever it crosses itself into loops that do
    /// not; just itself when it does not.
    fn cut_apart(&self, t: f64) -> Option<Vec<Front>> {
        let mut todo = vec![self.clone()];
        let mut done = Vec::new();
        while let Some(front) = todo.pop() {
            let Some((i, j, p)) = front.first_crossing(t)? else {
                done.push(front);
                continue;
            };
            if todo.len() + done.len() > self.runs.len() {
                return None;
            }
            // From the crossing on along `i` and back to it along `j`; and
            // the rest, on along `j` and back along `i`.
            let inner = front.runs[i..=j].to_vec();
            let rest = [&front.runs[j..], &front.runs[..=i]].concat();
            for mut runs in [inner, rest] {
                let (first, last) = (runs[0].side, runs[runs.len() - 1].side);
                if matches!(meeting(&last, &first, t), Meeting::Same) {
                    let gone = runs.pop()?;
                    runs[0].start = gone.start;
                    runs[0].stations.extend(gone.stations);
                } else {
                    runs[0].start = corner(&last, &first, p, self.goal, self.sign)?;
                }
                if runs.len() >= 2 {
                    todo.push(Front { runs, ..*self });
                }
            }
        }
        Some(done)
    }

    /// The area inside the outline at `t`, positive when it runs
    /// counter-clockwise.
    fn area(&self, t: f64) -> Option<f64> {
        let n = self.runs.len();
        let starts: Vec<P2> = (0..n).map(|i| self.start_of(i, t)).collect::<Option<_>>()?;
        let mut twice = 0.0;
        for (i, run) in self.runs.iter().enumerate() {
            let (a, b) = (starts[i], starts[(i + 1) % n]);
            twice += a.cross(b);
            if let Side::Arc { turn, .. } = run.side {
                let (sweep, r) = (self.sweep(i, t)?, run.side.radius(t));
                twice += turn * r * r * (sweep - trig::sin(sweep));
            }
        }
        Some(0.5 * twice)
    }

    /// Follows the outline from distance `t` to the end and adds what is
    /// left of it, which may be nothing or several loops, to `left`. It runs
    /// counter-clockwise when `ccw`. `None` when it cannot be followed.
    fn follow(mut self, mut t: f64, ccw: bool, left: &mut Vec<(Front, bool)>) -> Option<()> {
        // A loop whose inside grows stays one loop, and may close around
        // hollows. One whose inside shrinks falls into loops like itself.
        let shrinks = ccw == (self.sign < 0.0);
        // Each event takes a side out for good and puts in two tangents at
        // the most, so only a loop that makes no headway runs out of these.
        for _ in 0..4 * self.runs.len() + 4 {
            if self.goal - t <= tol::POINT_MERGE {
                break;
            }
            let next = (0..self.runs.len())
                .filter_map(|i| self.runs_out(i, t).map(|at| (at, i)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            // Just short of the event nothing has zero length yet.
            let seen = next.map_or(self.goal, |(at, _)| t + (at - t) * JUST_BEFORE);
            if seen - t > tol::POINT_MERGE && self.first_crossing(seen)?.is_some() {
                let mut same = Vec::new();
                for piece in self.cut_apart(seen)? {
                    let area = piece.area(seen)?;
                    if (area > 0.0) == ccw {
                        same.push((area.abs(), piece));
                    } else if !shrinks {
                        piece.follow(seen, !ccw, left)?;
                    }
                }
                if !shrinks {
                    // Where two parts ran into each other the material is
                    // counted twice; the outline is the loop around it all.
                    same.sort_by(|a, b| b.0.total_cmp(&a.0));
                    same.truncate(1);
                }
                for (_, piece) in same {
                    piece.follow(seen, ccw, left)?;
                }
                return Some(());
            }
            let Some((at, i)) = next else { break };
            if self.is_a_point(at, seen) || !self.drop_side(i, at)? {
                return Some(());
            }
            t = at;
        }
        left.push((self, ccw));
        Some(())
    }

    /// Takes out, at the full distance, whatever is too short to be made.
    fn drop_slivers(&mut self) {
        let mut i = 0;
        while i < self.runs.len() {
            let n = self.runs.len();
            let ends = self
                .start_of(i, self.goal)
                .zip(self.start_of((i + 1) % n, self.goal));
            let short = ends.is_some_and(|(a, b)| {
                b.minus(a).len() <= tol::MAKING
                    && match self.runs[i].side {
                        Side::Line { .. } => true,
                        Side::Arc { .. } => self
                            .sweep(i, self.goal)
                            .is_some_and(|s| s < std::f64::consts::PI),
                    }
            });
            if short {
                let mut less = Front {
                    runs: self.runs.clone(),
                    ..*self
                };
                let held = less.drop_side(i, self.goal) == Some(true)
                    && (0..less.runs.len()).all(|k| less.start_of(k, self.goal).is_some());
                if held && less.runs.len() < n {
                    *self = less;
                    i = 0;
                    continue;
                }
            }
            i += 1;
        }
    }
}

/// The least box, upright along some axis, that holds some points.
#[derive(Debug, Clone, Copy)]
struct Extent {
    lo: P2,
    hi: P2,
}

impl Extent {
    const NONE: Extent = Extent {
        lo: P2 {
            x: f64::INFINITY,
            y: f64::INFINITY,
        },
        hi: P2 {
            x: f64::NEG_INFINITY,
            y: f64::NEG_INFINITY,
        },
    };

    fn take(&mut self, p: P2, axis: P2) {
        let p = P2::new(p.dot(axis), p.dot(axis.left()));
        self.lo = P2::new(self.lo.x.min(p.x), self.lo.y.min(p.y));
        self.hi = P2::new(self.hi.x.max(p.x), self.hi.y.max(p.y));
    }

    /// The largest coordinate in it.
    fn size(&self) -> f64 {
        let (lo, hi) = (self.lo, self.hi);
        lo.x.abs().max(lo.y.abs()).max(hi.x.abs()).max(hi.y.abs())
    }
}

/// How two sides that both reach one point go on from it.
enum Meeting {
    /// They are the same line or circle, run the same way.
    Same,
    /// The same line run the opposite ways.
    Spike,
    Corner,
}

fn meeting(a: &Side, b: &Side, t: f64) -> Meeting {
    match (a, b) {
        (Side::Line { dir, .. }, Side::Line { dir: e, .. })
            if dir.cross(*e).abs() <= tol::NORMAL_DIRECTION =>
        {
            if dir.dot(*e) > 0.0 {
                Meeting::Same
            } else {
                Meeting::Spike
            }
        }
        (Side::Arc { c, turn, .. }, Side::Arc { c: e, turn: u, .. })
            if c.minus(*e).len() <= tol::POINT_MERGE
                && (a.radius(t) - b.radius(t)).abs() <= tol::POINT_MERGE
                && turn == u =>
        {
            Meeting::Same
        }
        _ => Meeting::Corner,
    }
}

/// How far `theta` is past `from` in direction `turn`, in `[0, 2π)`.
fn progress(theta: f64, from: f64, turn: f64) -> f64 {
    let x = (turn * (theta - from)) % std::f64::consts::TAU;
    if x < 0.0 {
        x + std::f64::consts::TAU
    } else {
        x
    }
}

/// Readings of a curved corner's motion between two events, and the
/// halvings that then place an event to the last bit of a distance.
const STEPS: usize = 64;
const HALVINGS: usize = 60;

#[cfg(test)]
thread_local! {
    /// How many pairs of sides this thread tried for a crossing.
    static PAIRS_TESTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Whether each [`Front::first_crossing`] is held to
    /// [`Front::first_crossing_of_all`]; how many were.
    static HELD_TO_ALL: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// How far along to the next event the outline is checked for crossing
/// itself.
const JUST_BEFORE: f64 = 0.9999;

/// Offsets one loop as [`crate::offset::offset_loop`] does, letting edges
/// run out. `None` when no single outline is left at that distance, or the
/// loop is one circle all round and has no edge to lose.
pub(crate) fn offset_loop_trimmed(
    pts: &[Point3],
    curves: &[Option<CurveGeom>],
    normal: Vec3,
    d: f64,
) -> Option<OffsetLoop> {
    let n = pts.len();
    let goal = d.abs();
    if n < 3 || !d.is_finite() || goal <= tol::POINT_MERGE {
        return None;
    }
    let sign = d.signum();
    // Work about the first vertex, at the loop's mean height, so neither the
    // model's size nor one vertex's rounding reaches the result.
    let (u, v) = plane_axes(normal);
    let base = pts[0];
    let height = pts.iter().map(|&p| (p - base).dot(normal)).sum::<f64>() / n as f64;
    let flat = |p: Point3| P2::new((p - base).dot(u), (p - base).dot(v));
    let lift = |p: P2| base + u * p.x + v * p.y + normal * height;
    let src: Vec<P2> = pts.iter().map(|&p| flat(p)).collect();

    let mut sides = Vec::with_capacity(n);
    for k in 0..n {
        let (a, b) = (src[k], src[(k + 1) % n]);
        let dir = b.minus(a).unit()?;
        sides.push(match curves[k] {
            None => Side::Line {
                p: a,
                dir,
                step: outward(dir, sign),
            },
            Some(g) => {
                let c = flat(g.center);
                let ray = a.plus(b.minus(a), 0.5).minus(c);
                // Half a turn in one facet: its material side is unreadable
                // (see `offset_loop`).
                if ray.len() <= tol::POINT_MERGE {
                    return None;
                }
                let turn = if ray.dot(outward(dir, 1.0)) >= 0.0 {
                    1.0
                } else {
                    -1.0
                };
                Side::Arc {
                    c,
                    r: g.radius,
                    rate: turn * sign,
                    turn,
                }
            }
        });
    }

    // One run per side: the facets of one arc, the pieces of one line.
    let same = |k: usize| {
        matches!(
            meeting(&sides[(k + n - 1) % n], &sides[k], 0.0),
            Meeting::Same
        )
    };
    let first = (0..n).find(|&k| !same(k))?;
    let mut front = Front {
        runs: Vec::new(),
        sign,
        goal,
    };
    let mut begins = Vec::new();
    for k in (0..n).map(|j| (first + j) % n) {
        if k != first && same(k) {
            front.runs.last_mut()?.stations.push(k);
            continue;
        }
        begins.push(k);
        front.runs.push(Run {
            side: sides[k],
            start: Corner {
                pick: Pick::Touch,
                born: src[k],
            },
            stations: Vec::new(),
        });
    }
    let plain = std::mem::take(&mut front.runs);
    if plain.len() < 2 {
        return None;
    }
    for (i, &k) in begins.iter().enumerate() {
        let before = &plain[(i + plain.len() - 1) % plain.len()].side;
        let (between, last) = front.join(before, &plain[i].side, src[k], 0.0)?;
        front.runs.extend(between);
        front.runs.push(Run {
            start: last,
            ..plain[i].clone()
        });
    }

    let ccw = front.area(0.0)? > 0.0;
    let mut left = Vec::new();
    front.follow(0.0, ccw, &mut left)?;
    let (mut front, way) = left.pop()?;
    if !left.is_empty() || way != ccw {
        return None;
    }
    front.drop_slivers();

    for i in 0..front.runs.len() {
        let moved = front.start_of(i, goal)?.minus(front.runs[i].start.born);
        if moved.len() > tol::OFFSET_MITER_LIMIT * goal {
            return None;
        }
    }
    let outline = front.outline(&src, goal, tol::MAKING)?;
    if outline.len() < 3 {
        return None;
    }
    Some(OffsetLoop {
        points: outline.iter().map(|&(p, _)| lift(p)).collect(),
        curves: outline
            .iter()
            .map(|&(_, i)| match front.runs[i].side {
                Side::Line { .. } => None,
                Side::Arc { c, .. } => Some(CurveGeom {
                    center: lift(c),
                    radius: front.runs[i].side.radius(goal),
                }),
            })
            .collect(),
    })
}

/// Whether every edge of `off` keeps `d` from every edge of `src`, less
/// what the chords of arcs cut off. An outline that passed itself while it
/// moved ends up closer than that.
pub(crate) fn keeps_its_distance(
    src: &[(&[Point3], Vec<Option<CurveGeom>>)],
    off: &[&OffsetLoop],
    d: f64,
) -> bool {
    // How far inside its circle a chord runs.
    let cut = |a: Point3, b: Point3, g: Option<CurveGeom>| {
        g.map_or(0.0, |g| {
            let along = b - a;
            let to = g.center - a;
            let foot = to - along * (to.dot(along) / along.length_squared());
            (g.radius - foot.length()).max(0.0)
        })
    };
    let edges: Vec<(Point3, Point3)> = src
        .iter()
        .flat_map(|(pts, _)| (0..pts.len()).map(|k| (pts[k], pts[(k + 1) % pts.len()])))
        .collect();
    let slack = src
        .iter()
        .flat_map(|(pts, curves)| {
            (0..pts.len()).map(|k| cut(pts[k], pts[(k + 1) % pts.len()], curves[k]))
        })
        .fold(tol::MAKING, |m, c| m.max(tol::MAKING + c));
    off.iter().all(|lp| {
        (0..lp.points.len()).all(|k| {
            let (a, b) = (lp.points[k], lp.points[(k + 1) % lp.points.len()]);
            let reach = d.abs() - slack - cut(a, b, lp.curves[k]);
            reach <= 0.0
                || !edges.iter().any(|&(p, q)| {
                    point_near_segment(a, p, q, reach)
                        || point_near_segment(b, p, q, reach)
                        || point_near_segment(p, a, b, reach)
                        || point_near_segment(q, a, b, reach)
                        || segments_cross_properly(a, b, p, q)
                })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    /// Numbers in `[-1, 1)`, the same ones every run.
    struct Noise(u64);

    impl Noise {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as f64 / f64::from(1_u32 << 31) * 2.0 - 1.0
        }
    }

    fn on_circle(c: Point3, r: f64, a: f64) -> Point3 {
        c + Vec3::new(r * trig::cos(a), r * trig::sin(a), 0.0)
    }

    fn trimmed(pts: &[Point3], curves: &[Option<CurveGeom>], d: f64) -> Option<OffsetLoop> {
        offset_loop_trimmed(pts, curves, Vec3::new(0.0, 0.0, 1.0), d)
    }

    /// `n` straight edges about the unit circle, each corner up to 20 mm off
    /// it.
    fn jagged(n: usize) -> Vec<Point3> {
        let mut noise = Noise(7);
        (0..n)
            .map(|i| {
                let a = TAU * i as f64 / n as f64;
                on_circle(Point3::ORIGIN, 1.0 + 0.02 * noise.next(), a)
            })
            .collect()
    }

    /// A many-sided outline is offset past the distances its edges run out
    /// at without trying every two sides at every one of them: the Offset
    /// tool asks at each pointer move. (Trying them all takes 26 to 41
    /// million here, about a second.)
    #[test]
    fn an_offset_of_a_jagged_outline_tries_few_pairs_of_sides() {
        let n = 500;
        let pts = jagged(n);
        for d in [-0.05, -0.5, 0.05] {
            PAIRS_TESTED.with(|c| c.set(0));
            let off = trimmed(&pts, &vec![None; n], d);
            let sides = off.map_or(0, |o| o.points.len());
            assert!(sides < n && (sides > 0 || d == -0.5), "{d}: {sides} sides");
            let tried = PAIRS_TESTED.with(std::cell::Cell::get);
            assert!(tried < 10 * n * n, "{d}: tried {tried} pairs");
        }
    }

    /// The quick search answers what trying every two sides answers, at
    /// every state the offsets of these outlines go through.
    #[test]
    fn the_quick_search_finds_the_same_first_crossing() {
        let mut noise = Noise(11);
        let mut loops: Vec<(Vec<Point3>, Vec<Option<CurveGeom>>)> = Vec::new();
        // Stars, half of them with round bites or bumps at some corners.
        for k in 0..600 {
            let n = 5 + k % 23;
            let (mut pts, mut curves) = (Vec::new(), Vec::new());
            for i in 0..n {
                let a = TAU * i as f64 / n as f64;
                let c = on_circle(Point3::ORIGIN, 1.0 + 0.5 * noise.next(), a);
                if k % 2 == 0 || i % 3 != 0 {
                    pts.push(c);
                    curves.push(None);
                    continue;
                }
                let radius = 0.06 + 0.04 * noise.next();
                let turn = if k % 4 == 1 { 1.0 } else { -1.0 };
                for j in 0..=8 {
                    let at = a + turn * (PI * f64::from(j) / 8.0 - FRAC_PI_2);
                    pts.push(on_circle(c, radius, at));
                    curves.push((j < 8).then_some(CurveGeom { center: c, radius }));
                }
            }
            loops.push((pts, curves));
        }
        // Teeth on a grid: many sides along one line, or square to it.
        for k in 0..60 {
            let mut pts = vec![Point3::new(0.0, -1.0, 0.0), Point3::new(2.0, -1.0, 0.0)];
            for i in (0..10).rev() {
                let x = f64::from(i) * 0.2;
                let height = |v: f64| 0.1 * (v * 4.0).round();
                let (low, high) = (height(noise.next()), 1.0 + height(noise.next()));
                let wide = 0.1 + 0.05 * (noise.next() * 1.4).round();
                for (x, y) in [(x + 0.2, low), (x + wide, low), (x + wide, high), (x, high)] {
                    pts.push(Point3::new(x, y, 0.0));
                }
            }
            if k % 2 == 1 {
                let a = 0.7 * f64::from(k);
                let (sin, cos) = (trig::sin(a), trig::cos(a));
                for p in &mut pts {
                    *p = Point3::new(
                        50.0 + p.x * cos - p.y * sin,
                        p.x * sin + p.y * cos - 20.0,
                        0.0,
                    );
                }
            }
            pts.dedup_by(|a, b| (*a - *b).length() < 1e-6);
            let straight = vec![None; pts.len()];
            loops.push((pts, straight));
        }
        HELD_TO_ALL.with(|c| c.set(Some(0)));
        let mut made = 0;
        for (pts, curves) in &loops {
            for d in [-0.03, -0.05, -0.1, -0.25, -0.5, 0.04, 0.05, 0.2, 0.7] {
                made += usize::from(trimmed(pts, curves, d).is_some());
            }
        }
        let held = HELD_TO_ALL.with(|c| c.replace(None)).unwrap();
        assert!(made > 2_000, "{made} offsets made");
        assert!(held > 20_000, "{held} searches held");
    }
}
