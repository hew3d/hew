//! A mesh with a great many triangles in one connected shell must import
//! without exhausting the stack: nothing on the import path may recurse
//! once per vertex or face.
//!
//! A stack overflow kills the whole process, so the import runs in a child
//! copy of this test binary, on a thread with a small explicit stack. The
//! parent then reports an ordinary assertion failure.

use std::process::Command;

const CHILD_ENV: &str = "STL_IMPORT_LARGE_MESH_CHILD";
const SIDES: usize = 16_000;
/// Far below what a recursion once per vertex of the prism needs, far
/// above what the iterative pipeline uses.
const STACK: usize = 256 * 1024;

/// Binary STL of a closed prism: two triangles per side, then a triangle
/// fan on each cap.
fn prism(sides: usize) -> Vec<u8> {
    let corner = |i: usize, z: f32| {
        let a = (i % sides) as f64 / sides as f64 * std::f64::consts::TAU;
        let (sin, cos) = kernel::trig::sin_cos(a);
        [(1000.0 * cos) as f32, (1000.0 * sin) as f32, z]
    };
    let (bottom, top) = (0.0f32, 100.0f32);
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::with_capacity(4 * sides);
    for i in 0..sides {
        let (a, b) = (corner(i, bottom), corner(i + 1, bottom));
        let (c, d) = (corner(i + 1, top), corner(i, top));
        tris.push([a, b, c]);
        tris.push([a, c, d]);
    }
    for i in 0..sides {
        tris.push([[0.0, 0.0, bottom], corner(i + 1, bottom), corner(i, bottom)]);
        tris.push([[0.0, 0.0, top], corner(i, top), corner(i + 1, top)]);
    }
    let mut out = vec![0u8; 80];
    out.extend((tris.len() as u32).to_le_bytes());
    for t in tris {
        out.extend([0u8; 12]);
        for v in t {
            for x in v {
                out.extend(x.to_le_bytes());
            }
        }
        out.extend([0u8; 2]);
    }
    out
}

#[test]
fn a_prism_with_very_many_sides_imports_on_a_small_stack() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let bytes = prism(SIDES);
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn(move || {
                let s = stl_import::import(&bytes, 0.001, Some("prism")).expect("import failed");
                let mut doc = kernel::Document::new();
                let (report, _) = doc.ingest(s.scene, s.missing).expect("ingest failed");
                assert_eq!((report.objects_created, report.watertight), (1, 1));
            })
            .expect("spawn")
            .join()
            .expect("import panicked");
        return;
    }
    let out = Command::new(std::env::current_exe().expect("test binary path"))
        .args([
            "--exact",
            "a_prism_with_very_many_sides_imports_on_a_small_stack",
            "--nocapture",
        ])
        .env(CHILD_ENV, "1")
        .output()
        .expect("run child");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "import in the child process failed: {}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    // A test name that selects nothing exits 0 too ("running 0 tests").
    assert!(
        stdout.contains("running 1 test\n") && stdout.contains("test result: ok. 1 passed"),
        "the child did not run exactly one test:\n{stdout}"
    );
}
