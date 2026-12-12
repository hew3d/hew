//! Face shapes for the triangulation equality and work-ratio tests. Shared
//! by `tests/triangulate_equality_specs.rs` and the unit tests inside
//! `src/triangulate.rs` (through `#[path]`), so it names no kernel items.
//!
//! Every shape lies on z = 0 with a CCW outer ring and CW holes, so its
//! normal is +Z, and takes the approximate total vertex count.

#![allow(dead_code)] // each of the two users takes a different subset

use std::f64::consts::TAU;

pub type Ring = Vec<[f64; 3]>;

#[derive(Debug, Clone)]
pub struct Face {
    pub outer: Ring,
    pub holes: Vec<Ring>,
}

impl Face {
    fn solid(outer: Ring) -> Face {
        Face {
            outer,
            holes: Vec::new(),
        }
    }

    pub fn vertex_count(&self) -> usize {
        self.outer.len() + self.holes.iter().map(Vec::len).sum::<usize>()
    }

    /// Turns every loop by `angle` about the origin (exactly-collinear runs
    /// become oblique and only nearly collinear).
    pub fn rotated(&self, angle: f64) -> Face {
        let (c, s) = (libm::cos(angle), libm::sin(angle));
        let turn = |r: &Ring| -> Ring {
            r.iter()
                .map(|&[x, y, z]| [x * c - y * s, x * s + y * c, z])
                .collect()
        };
        Face {
            outer: turn(&self.outer),
            holes: self.holes.iter().map(turn).collect(),
        }
    }
}

fn ring(n: usize, r: f64, ccw: bool) -> Ring {
    let dir = if ccw { 1.0 } else { -1.0 };
    (0..n)
        .map(|i| {
            let a = dir * TAU * i as f64 / n as f64;
            [r * libm::cos(a), r * libm::sin(a), 0.0]
        })
        .collect()
}

pub fn circle(n: usize) -> Face {
    Face::solid(ring(n, 10.0, true))
}

/// A zigzag star: every other vertex at 0.8 of the radius.
pub fn star(n: usize) -> Face {
    let n = n & !1;
    Face::solid(
        (0..n)
            .map(|i| {
                let a = TAU * i as f64 / n as f64;
                let r = if i % 2 == 0 { 10.0 } else { 8.0 };
                [r * libm::cos(a), r * libm::sin(a), 0.0]
            })
            .collect(),
    )
}

/// A bar with `n / 4` rectangular teeth; the tooth roots are exactly
/// collinear.
pub fn comb(n: usize) -> Face {
    let teeth = (n / 4).max(1);
    let w = 0.04;
    let mut p = vec![[0.0, -1.0, 0.0], [teeth as f64 * w, -1.0, 0.0]];
    for k in (0..teeth).rev() {
        let x = k as f64 * w;
        p.push([x + 0.75 * w, 0.0, 0.0]);
        p.push([x + 0.75 * w, 0.5, 0.0]);
        p.push([x + 0.25 * w, 0.5, 0.0]);
        p.push([x + 0.25 * w, 0.0, 0.0]);
    }
    Face::solid(p)
}

/// Three quarters of an annulus, listed from the inner arc: every inner
/// vertex is reflex and comes before the first ear in ring order, so a
/// search that restarts at the ring's first vertex walks them all again
/// after each clip.
pub fn crescent(n: usize) -> Face {
    let half = (n / 2).max(3);
    let sweep = 0.75 * TAU;
    let arc = |r: f64, i: usize| {
        let a = sweep * i as f64 / (half - 1) as f64;
        [r * libm::cos(a), r * libm::sin(a), 0.0]
    };
    Face::solid(
        (0..half)
            .rev()
            .map(|i| arc(5.0, i))
            .chain((0..half).map(|i| arc(10.0, i)))
            .collect(),
    )
}

/// A strip whose bottom edge bows out so gently that the ears along it are
/// slivers: each apex is about 1e-10 m off its chord, inside
/// `POINT_MERGE`. The ring starts one step along the bottom, so a sliver is
/// the first candidate.
pub fn flat_arc(n: usize) -> Face {
    let count = n.saturating_sub(2).max(4);
    let (step, bow) = (0.01, 1e-6);
    let length = step * (count - 1) as f64;
    let bottom = |i: usize| {
        let x = step * i as f64;
        [x, -bow * x * (length - x), 0.0]
    };
    let mut ring: Ring = (1..count).map(bottom).collect();
    ring.extend([[length, 1.0, 0.0], [0.0, 1.0, 0.0], bottom(0)]);
    Face::solid(ring)
}

/// A square with one large circular hole.
pub fn rect_with_hole(n: usize) -> Face {
    Face {
        outer: vec![
            [-20.0, -20.0, 0.0],
            [20.0, -20.0, 0.0],
            [20.0, 20.0, 0.0],
            [-20.0, 20.0, 0.0],
        ],
        holes: vec![ring(n.saturating_sub(4).max(3), 10.0, false)],
    }
}

/// A circle of radius `r` with a concentric circular hole of half that,
/// `n / 2` vertices each.
pub fn circle_with_hole(n: usize, r: f64) -> Face {
    let half = (n / 2).max(3);
    Face {
        outer: ring(half, r, true),
        holes: vec![ring(half, r / 2.0, false)],
    }
}

/// A square wall with `(n - 4) / 4` small square holes in a grid.
pub fn hole_grid(n: usize) -> Face {
    wall_with_square_holes((n.saturating_sub(4) / 4).max(1))
}

/// A square wall with exactly `count` small square holes in a grid.
pub fn wall_with_square_holes(count: usize) -> Face {
    let side = (count as f64).sqrt().ceil() as usize;
    let w = side as f64 + 1.0;
    let s = 0.4;
    Face {
        outer: vec![[0.0, 0.0, 0.0], [w, 0.0, 0.0], [w, w, 0.0], [0.0, w, 0.0]],
        holes: (0..count)
            .map(|k| {
                let (x, y) = (1.0 + (k % side) as f64, 1.0 + (k / side) as f64);
                vec![
                    [x, y, 0.0],
                    [x, y + s, 0.0],
                    [x + s, y + s, 0.0],
                    [x + s, y, 0.0],
                ]
            })
            .collect(),
    }
}

/// A wall of rectangular holes snapped to a 0.3 grid, one per 3×3 cell, in
/// rows of `cols` cells. Each entry of `cells` picks the hole's two grid
/// columns and rows in `1..=8`.
pub fn lattice_wall(cells: &[(u32, u32, u32, u32)], cols: usize) -> Face {
    let cols = cols.max(1).min(cells.len().max(1));
    let rows = cells.len().div_ceil(cols).max(1);
    let (w, h) = (3.0 * cols as f64, 3.0 * rows as f64);
    let holes = cells
        .iter()
        .enumerate()
        .map(|(i, &(a, b, c, d))| {
            let (ox, oy) = (3.0 * (i % cols) as f64, 3.0 * (i / cols) as f64);
            let (x0, x1) = (0.3 * a.min(b) as f64 + ox, 0.3 * (a.max(b) + 1) as f64 + ox);
            let (y0, y1) = (0.3 * c.min(d) as f64 + oy, 0.3 * (c.max(d) + 1) as f64 + oy);
            vec![[x0, y0, 0.0], [x0, y1, 0.0], [x1, y1, 0.0], [x1, y0, 0.0]]
        })
        .collect();
    Face {
        outer: vec![[0.0, 0.0, 0.0], [w, 0.0, 0.0], [w, h, 0.0], [0.0, h, 0.0]],
        holes,
    }
}

/// `cells` lattice holes picked by a fixed linear-congruential sequence, so
/// a fixed-size case needs no generator.
pub fn lattice_wall_seeded(n: usize, mut seed: u64) -> Face {
    let count = (n.saturating_sub(4) / 4).max(1);
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        1 + ((seed >> 33) % 8) as u32
    };
    let cells: Vec<_> = (0..count)
        .map(|_| (next(), next(), next(), next()))
        .collect();
    lattice_wall(&cells, (count as f64).sqrt().ceil() as usize)
}

/// Square holes in a checkerboard: each touches its diagonal neighbours at
/// single corners.
pub fn touching_holes(n: usize) -> Face {
    let count = (n.saturating_sub(4) / 4).max(2);
    let side = (2.0 * count as f64).sqrt().ceil() as usize;
    let w = side as f64 + 2.0;
    let mut holes = Vec::with_capacity(count);
    'rows: for j in 0..side + 1 {
        for i in 0..side {
            if (i + j) % 2 != 0 {
                continue;
            }
            if holes.len() == count {
                break 'rows;
            }
            let (x, y) = (1.0 + i as f64, 1.0 + j as f64);
            holes.push(vec![
                [x, y, 0.0],
                [x, y + 1.0, 0.0],
                [x + 1.0, y + 1.0, 0.0],
                [x + 1.0, y, 0.0],
            ]);
        }
    }
    let top = 2.0 + (side + 1) as f64;
    Face {
        outer: vec![
            [0.0, 0.0, 0.0],
            [w, 0.0, 0.0],
            [w, top, 0.0],
            [0.0, top, 0.0],
        ],
        holes,
    }
}
