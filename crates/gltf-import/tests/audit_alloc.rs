//! Failing tests for audit findings about memory and repeated work; each is
//! ignored until its finding is fixed. Run with `--ignored`.
//!
//! The global allocator counts what each thread asks for, so a blow-up is
//! seen with inputs far too small to trouble the machine.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use gltf_import::import;

struct Counting;

thread_local! {
    static TOTAL: Cell<usize> = const { Cell::new(0) };
    static LARGEST: Cell<usize> = const { Cell::new(0) };
}

fn count(added: usize, block: usize) {
    let _ = TOTAL.try_with(|t| t.set(t.get().saturating_add(added)));
    let _ = LARGEST.try_with(|l| l.set(l.get().max(block)));
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size(), layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size.saturating_sub(layout.size()), size);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// `(total bytes allocated, largest single block)` while importing.
fn cost(bytes: &[u8]) -> (usize, usize) {
    TOTAL.set(0);
    LARGEST.set(0);
    let _ = import(bytes);
    (TOTAL.get(), LARGEST.get())
}

fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn list(items: impl Iterator<Item = String>) -> String {
    items.collect::<Vec<_>>().join(",")
}

#[test]
#[ignore = "audit2-import F13"]
fn one_picture_under_many_tints_is_not_copied_for_each() {
    const IMAGE: usize = 200_000;
    let materials = list((0..100).map(|i| {
        format!(
            "{{\"pbrMetallicRoughness\":{{\"baseColorFactor\":[{},0,0,1],\
             \"baseColorTexture\":{{\"index\":0}}}}}}",
            f64::from(i) / 100.0
        )
    }));
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\
         \"images\":[{{\"uri\":\"data:image/png;base64,{}\"}}],\"textures\":[{{\"source\":0}}],\
         \"materials\":[{materials}]}}",
        b64(&vec![0; IMAGE])
    );
    let (total, _) = cost(json.as_bytes());
    assert!(
        total < 20 * IMAGE,
        "one {IMAGE}-byte picture cost {total} bytes of allocation"
    );
}

#[test]
fn a_sparse_accessor_does_not_reserve_memory_for_a_count_the_file_cannot_back() {
    // One sparse value (index 0, then one VEC3) and no base buffer view.
    let data = b64(&[0u8; 16]);
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\
         \"buffers\":[{{\"byteLength\":16,\"uri\":\"data:application/octet-stream;base64,{data}\"}}],\
         \"bufferViews\":[{{\"buffer\":0,\"byteLength\":4}},\
         {{\"buffer\":0,\"byteOffset\":4,\"byteLength\":12}}],\
         \"accessors\":[{{\"componentType\":5126,\"count\":3000000,\"type\":\"VEC3\",\
         \"min\":[0,0,0],\"max\":[0,0,0],\"sparse\":{{\"count\":1,\
         \"indices\":{{\"bufferView\":0,\"componentType\":5125}},\"values\":{{\"bufferView\":1}}}}}}],\
         \"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0}},\"mode\":4}}]}}],\
         \"nodes\":[{{\"mesh\":0}}],\"scenes\":[{{\"nodes\":[0]}}]}}"
    );
    // Without indices the count also becomes an index list; three million
    // keeps the whole run to a few hundred megabytes.
    let (_, largest) = cost(json.as_bytes());
    assert!(
        largest < 16 << 20,
        "a {}-byte file asked for one block of {largest} bytes",
        json.len()
    );
}

#[test]
fn the_binary_chunk_is_not_copied_for_every_buffer() {
    const CHUNK: usize = 1 << 20;
    let buffers = list((0..100).map(|_| "{\"byteLength\":1}".to_string()));
    let mut json =
        format!("{{\"asset\":{{\"version\":\"2.0\"}},\"buffers\":[{buffers}]}}").into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + CHUNK;
    let mut glb = b"glTF".to_vec();
    glb.extend(2u32.to_le_bytes());
    glb.extend((total as u32).to_le_bytes());
    glb.extend((json.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(&json);
    glb.extend((CHUNK as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.resize(total, 0);
    let (spent, _) = cost(&glb);
    assert!(
        spent < 8 * CHUNK,
        "a {total}-byte GLB cost {spent} bytes of allocation"
    );
}

/// `vertices` positions and one triangle, under `meshes`, `nodes`, `roots`.
fn shared(positions: &[f32], indices: &[u16], meshes: &str, nodes: &str, roots: &str) -> Vec<u8> {
    let mut bin: Vec<u8> = positions.iter().flat_map(|v| v.to_le_bytes()).collect();
    let split = bin.len();
    bin.extend(indices.iter().flat_map(|i| i.to_le_bytes()));
    format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\
         \"buffers\":[{{\"byteLength\":{},\"uri\":\"data:application/octet-stream;base64,{}\"}}],\
         \"bufferViews\":[{{\"buffer\":0,\"byteLength\":{split}}},\
         {{\"buffer\":0,\"byteOffset\":{split},\"byteLength\":{}}}],\
         \"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":{},\"type\":\"VEC3\",\
         \"min\":[0,0,0],\"max\":[2,1,0]}},\
         {{\"bufferView\":1,\"componentType\":5123,\"count\":{},\"type\":\"SCALAR\"}}],\
         \"meshes\":[{meshes}],\"nodes\":[{nodes}],\"scenes\":[{{\"nodes\":[{roots}]}}]}}",
        bin.len(),
        b64(&bin),
        bin.len() - split,
        positions.len() / 3,
        indices.len(),
    )
    .into_bytes()
}

const PRIMITIVE: &str = "{\"attributes\":{\"POSITION\":0},\"indices\":1}";

#[test]
#[ignore = "audit2-import F45"]
fn a_shared_mesh_that_heals_to_nothing_is_not_healed_for_every_node() {
    // Two thousand collinear triangles.
    let positions = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0];
    let indices: Vec<u16> = [0, 1, 2].repeat(2000);
    let mesh = format!("{{\"primitives\":[{PRIMITIVE}]}}");
    let file = |nodes: usize| {
        shared(
            &positions,
            &indices,
            &mesh,
            &list((0..nodes).map(|_| "{\"mesh\":0}".to_string())),
            &list((0..nodes).map(|n| n.to_string())),
        )
    };
    let (two, _) = cost(&file(2));
    let (many, _) = cost(&file(200));
    assert!(
        many < 10 * two,
        "2 placements cost {two} bytes, 200 cost {many}"
    );
}

#[test]
#[ignore = "audit2-import F53"]
fn primitives_sharing_an_accessor_do_not_each_copy_it() {
    let mut positions = vec![0.0f32; 3 * 20_000];
    positions[3] = 1.0;
    positions[7] = 1.0;
    let file = |primitives: usize| {
        let mesh = format!(
            "{{\"primitives\":[{}]}}",
            list((0..primitives).map(|_| PRIMITIVE.to_string()))
        );
        shared(&positions, &[0, 1, 2], &mesh, "{\"mesh\":0}", "0")
    };
    let (one, _) = cost(&file(1));
    let (many, _) = cost(&file(100));
    assert!(
        many < 4 * one,
        "1 primitive cost {one} bytes, 100 sharing its vertices cost {many}"
    );
}
