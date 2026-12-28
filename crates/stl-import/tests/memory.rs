//! How much memory an import takes, as a multiple of the file's size. An
//! allocator that counts live bytes needs a test binary of its own.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grow(by: usize) {
    let live = LIVE.fetch_add(by, Ordering::Relaxed) + by;
    PEAK.fetch_max(live, Ordering::Relaxed);
}

// SAFETY: every call goes to the system allocator unchanged; the counters
// only read the sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        // SAFETY: the caller's contract, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: the caller's contract, passed on.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Binary STL of a wavy closed sheet pair (a curved slab), so that nothing
/// merges and every triangle reaches the scene: `4 * n * n` triangles and a rim.
fn slab(n: usize) -> Vec<u8> {
    let at = |i: usize, j: usize, base: f32| -> [f32; 3] {
        let (x, y) = (i as f64 / n as f64, j as f64 / n as f64);
        let wave = kernel::trig::sin_cos(9.0 * x).0 * kernel::trig::sin_cos(7.0 * y).0;
        [
            (100.0 * x) as f32,
            (100.0 * y) as f32,
            base + (10.0 * wave) as f32,
        ]
    };
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::new();
    let mut quad = |a, b, c, d| tris.extend([[a, b, c], [a, c, d]]);
    for i in 0..n {
        for j in 0..n {
            let ring = |z| {
                [
                    at(i, j, z),
                    at(i + 1, j, z),
                    at(i + 1, j + 1, z),
                    at(i, j + 1, z),
                ]
            };
            let [a, b, c, d] = ring(20.0);
            quad(a, b, c, d);
            let [a, b, c, d] = ring(0.0);
            quad(d, c, b, a);
        }
        quad(
            at(i, 0, 0.0),
            at(i + 1, 0, 0.0),
            at(i + 1, 0, 20.0),
            at(i, 0, 20.0),
        );
        quad(
            at(i + 1, n, 0.0),
            at(i, n, 0.0),
            at(i, n, 20.0),
            at(i + 1, n, 20.0),
        );
        quad(
            at(0, i + 1, 0.0),
            at(0, i, 0.0),
            at(0, i, 20.0),
            at(0, i + 1, 20.0),
        );
        quad(
            at(n, i, 0.0),
            at(n, i + 1, 0.0),
            at(n, i + 1, 20.0),
            at(n, i, 20.0),
        );
    }
    let mut out = vec![0u8; 80];
    out.extend((tris.len() as u32).to_le_bytes());
    for t in tris {
        out.extend([0u8; 12]);
        for x in t.iter().flatten() {
            out.extend(x.to_le_bytes());
        }
        out.extend([0u8; 2]);
    }
    out
}

#[test]
fn importing_holds_a_bounded_multiple_of_the_file_in_memory() {
    let bytes = slab(250);
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let scene = stl_import::import(&bytes, 0.001, None).expect("import");
    let size = bytes.len() as f64;
    let peak = (PEAK.load(Ordering::Relaxed) - before) as f64 / size;
    let kept = (LIVE.load(Ordering::Relaxed) - before) as f64 / size;
    assert_eq!(scene.scene.roots.len(), 1);
    // About 12.7 when written; each pass holds the mesh it reads and the one
    // it makes, and no more.
    assert!(peak < 16.0, "peak {peak:.1} times the file, {kept:.1} kept");
}
