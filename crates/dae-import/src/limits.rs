//! What one import builds at most, and where it may lie.
//!
//! A small file can ask for far more than it holds: one shape placed by many
//! nodes, or library parts that place each other. Every geometry the file
//! places is built once, whatever its size. Further copies are built whole
//! while they fit, in the order the file places them; the rest are counted,
//! without being built, and the import says how much it left out.

use std::collections::HashSet;

use kernel::{Point3, Transform};

/// The most pieces one import places. A component placement counts each
/// piece of its definition, so the kernel's own limit on expanded
/// placements is never passed. A copy that splits into more pieces than
/// there is room for is left out whole.
pub const MAX_PLACEMENTS: usize = kernel::MAX_EXPANDED_PLACEMENTS;

/// The most triangles copies of geometry may bring an import to, counted on
/// the file's own faces before any repair. The first use of each geometry
/// counts toward it and is built even past it.
pub const MAX_TRIANGLES: u64 = 4_000_000;

/// How far from the origin, in meters, geometry may lie. Much farther out, a
/// saved file no longer reopens.
pub const MAX_DISTANCE_M: f64 = 1.0e7;

/// The most steps taken through library parts that place each other.
pub(crate) const MAX_WALK_STEPS: usize = 8_000_000;

/// The budget of one import. [`Limits::default`] is what the app uses.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// See [`MAX_PLACEMENTS`].
    pub placements: usize,
    /// See [`MAX_TRIANGLES`].
    pub triangles: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            placements: MAX_PLACEMENTS,
            triangles: MAX_TRIANGLES,
        }
    }
}

/// Copies of parts, and their triangles, that did not fit.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Missing {
    pub copies: u64,
    pub triangles: u64,
}

impl Missing {
    pub fn add(&mut self, other: Missing) {
        self.copies = self.copies.saturating_add(other.copies);
        self.triangles = self.triangles.saturating_add(other.triangles);
    }

    pub fn warning(&self) -> Option<String> {
        let Missing { copies, triangles } = *self;
        (copies > 0).then(|| {
            format!(
                "Left out {copies} cop{} of repeated parts ({triangles} triangle{}). \
                 This file holds more than Hew can build.",
                if copies == 1 { "y" } else { "ies" },
                if triangles == 1 { "" } else { "s" },
            )
        })
    }
}

/// An axis-aligned box around a set of points.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    min: [f64; 3],
    max: [f64; 3],
}

impl Bounds {
    pub fn of<'a>(points: impl IntoIterator<Item = &'a Point3>) -> Option<Bounds> {
        let mut out: Option<Bounds> = None;
        for p in points {
            let p = [p.x, p.y, p.z];
            let b = out.get_or_insert(Bounds { min: p, max: p });
            for (i, v) in p.into_iter().enumerate() {
                b.min[i] = b.min[i].min(v);
                b.max[i] = b.max[i].max(v);
            }
        }
        out
    }

    /// Whether this box, placed by `pose` into meters, reaches too far out.
    pub fn placed_too_far(&self, pose: &Transform) -> bool {
        (0..8).any(|corner| {
            let pick = |i: usize| {
                if corner & (1 << i) == 0 {
                    self.min[i]
                } else {
                    self.max[i]
                }
            };
            too_far(
                pose.apply_point(Point3::new(pick(0), pick(1), pick(2))),
                1.0,
            )
        })
    }
}

/// Whether `p`, in units of `unit_meter` meters, is too far from the origin
/// or is no position at all.
pub(crate) fn too_far(p: Point3, unit_meter: f64) -> bool {
    let d = (p.x * p.x + p.y * p.y + p.z * p.z).sqrt() * unit_meter;
    d.is_nan() || d > MAX_DISTANCE_M
}

/// The pieces left out for lying too far away.
#[derive(Default)]
pub(crate) struct FarPieces {
    /// Distinct names, in the order met.
    names: Vec<String>,
    seen: HashSet<String>,
    pieces: u64,
}

impl FarPieces {
    const NAMED: usize = 8;

    pub fn note(&mut self, name: &str) {
        self.pieces += 1;
        let name = if name.is_empty() {
            "unnamed mesh"
        } else {
            name
        };
        if self.seen.insert(name.to_string()) {
            self.names.push(name.to_string());
        }
    }

    pub fn warning(&self) -> Option<String> {
        if self.pieces == 0 {
            return None;
        }
        let mut names: Vec<String> = self
            .names
            .iter()
            .take(Self::NAMED)
            .map(|n| format!("'{n}'"))
            .collect();
        if self.names.len() > Self::NAMED {
            names
                .last_mut()
                .expect("eight are listed")
                .push_str(&format!(" and {} more", self.names.len() - Self::NAMED));
        }
        Some(format!(
            "{} piece{} more than 10,000 km from the origin {} left out: {}",
            self.pieces,
            if self.pieces == 1 { "" } else { "s" },
            if self.pieces == 1 { "was" } else { "were" },
            names.join(", "),
        ))
    }
}
