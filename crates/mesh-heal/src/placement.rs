//! Placements an importer cannot use: a pose that is not a number (a
//! document holding one saves as a file that cannot be opened) and one that
//! shrinks everything to a point (nothing to see, and no way to edit it).

use kernel::Transform;

/// How many placements an import left out, by reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LostPlacements {
    /// The pose holds an infinity or a NaN.
    pub not_finite: usize,
    /// The pose scales every direction by zero.
    pub no_size: usize,
}

impl LostPlacements {
    /// Whether `pose` can be used; one that cannot is counted.
    pub fn keeps(&mut self, pose: &Transform) -> bool {
        let m = pose.to_affine();
        if !m.iter().all(|v| v.is_finite()) {
            self.not_finite += 1;
            return false;
        }
        // Row-major 3x4: every fourth entry is translation.
        if m.iter().enumerate().all(|(i, v)| i % 4 == 3 || *v == 0.0) {
            self.no_size += 1;
            return false;
        }
        true
    }

    /// One import warning per reason (DEVELOPMENT.md rule 4).
    pub fn warnings(&self) -> Vec<String> {
        let line = |n: usize, why: &str| {
            (n > 0).then(|| {
                format!(
                    "{n} placement{} with {why} {} left out",
                    if n == 1 { "" } else { "s" },
                    if n == 1 { "was" } else { "were" },
                )
            })
        };
        [
            line(self.not_finite, "a position that is not a number"),
            line(self.no_size, "a scale of zero"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}
