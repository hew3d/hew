//! Triangles merge into one face where they are flat to the precision the
//! file is written in, and a part repaired only in part says so.

use kernel::{ImportNode, MeshRecipe};
use stl_import::{StlScene, import};

type P = [f64; 3];

fn ascii(tris: &[[P; 3]], number: impl Fn(f64) -> String) -> Vec<u8> {
    let mut out = String::from("solid part\n");
    for t in tris {
        out += "facet normal 0 0 0\nouter loop\n";
        for v in t {
            let [x, y, z] = v.map(&number);
            out += &format!("vertex {x} {y} {z}\n");
        }
        out += "endloop\nendfacet\n";
    }
    out += "endsolid part\n";
    out.into_bytes()
}

fn recipes(scene: &StlScene) -> Vec<&MeshRecipe> {
    let roots = scene.scene.roots.iter();
    roots
        .map(|n| match n {
            ImportNode::Mesh(r) => r,
            _ => panic!("STL makes meshes only"),
        })
        .collect()
}

/// A slab turned off every axis, each side a grid of `n` by `n` squares.
fn tilted_slab(n: usize) -> Vec<[P; 3]> {
    let size = [90.0, 70.0, 8.0];
    // An orthonormal frame, columns u, v, w.
    let (u, v, w) = (
        [2.0 / 3.0, 2.0 / 3.0, 1.0 / 3.0],
        [-2.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0],
        [1.0 / 3.0, -2.0 / 3.0, 2.0 / 3.0],
    );
    let place = |c: P| -> P { [0, 1, 2].map(|k| c[0] * u[k] + c[1] * v[k] + c[2] * w[k]) };
    let mut tris = Vec::new();
    for axis in 0..3 {
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        for (end, high) in [(0.0, false), (size[axis], true)] {
            for i in 0..n {
                for j in 0..n {
                    let at = |i: usize, j: usize| {
                        let mut c = [0.0; 3];
                        c[axis] = end;
                        c[a] = size[a] * i as f64 / n as f64;
                        c[b] = size[b] * j as f64 / n as f64;
                        place(c)
                    };
                    let mut q = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                    if !high {
                        q.reverse();
                    }
                    tris.push([q[0], q[1], q[2]]);
                    tris.push([q[0], q[2], q[3]]);
                }
            }
        }
    }
    tris
}

/// Six digits put the corners of a flat side microns off its plane; they
/// are still one side.
#[test]
fn flat_sides_written_in_few_digits_come_in_whole() {
    let tris = tilted_slab(6);
    let written: [fn(f64) -> String; 3] = [
        |v| format!("{v:.5e}"),
        |v| format!("{v:.3}"),
        |v| (v as f32).to_string(),
    ];
    for number in written {
        let bytes = ascii(&tris, number);
        let scene = import(&bytes, 0.001, None).expect("import");
        let faces: Vec<usize> = recipes(&scene).iter().map(|r| r.faces.len()).collect();
        assert_eq!(faces, [6], "written like {}", number(12.345678901));
        assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
    }
}

#[test]
fn a_part_joined_only_in_part_says_so() {
    let tris: Vec<[P; 3]> = (1..=1000)
        .map(|i| [[0.0; 3], [f64::from(i) * 0.02, 0.0, 0.0], [0.0, 1.0, 0.0]])
        .collect();
    let scene = import(&ascii(&tris, |v| v.to_string()), 0.001, None).expect("import");
    let faces: usize = recipes(&scene).iter().map(|r| r.faces.len()).sum();
    assert!(faces > 0);
    let said: Vec<&String> = scene
        .warnings
        .iter()
        .filter(|w| {
            w.ends_with(
                " faces were not joined to every point along their edges because the file has \
                 too many of them, so a part may have gaps",
            )
        })
        .collect();
    assert_eq!(said.len(), 1, "{:?}", scene.warnings);
}
