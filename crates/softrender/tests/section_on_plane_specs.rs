//! A face that lies ON the section plane is kept, as `hlr` keeps it: the
//! mesh positions are `f32` while the plane is `f64`, so without an on-plane
//! band the face is kept or dropped by rounding.
use kernel::{Point3, Transform, Vec3};
use softrender::{Camera, Projection, RenderItem};
use tessellate::{MaterialGroup, RenderMesh};

fn quad_at(z: f64) -> RenderMesh {
    let z = z as f32;
    RenderMesh {
        positions: vec![-1.0, -1.0, z, 1.0, -1.0, z, 1.0, 1.0, z, -1.0, 1.0, z],
        normals: [0.0, 0.0, 1.0].repeat(4),
        colors: [0.5, 0.5, 0.5].repeat(4),
        uvs: vec![0.0; 8],
        indices: vec![0, 1, 2, 0, 2, 3],
        groups: vec![MaterialGroup {
            material: None,
            back: false,
            start: 0,
            count: 6,
        }],
        ..Default::default()
    }
}

/// Whether the centre pixel shows the quad, with the plane at `plane_z`.
fn centre_kept(quad_z: f64, plane_z: f64) -> bool {
    let mesh = quad_at(quad_z);
    let item = RenderItem {
        mesh: &mesh,
        pose: Transform::IDENTITY,
        sid: 1,
        textures: None,
    };
    let cam = Camera {
        eye: Point3::new(0.0, 0.0, quad_z + 5.0),
        target: Point3::new(0.0, 0.0, quad_z),
        up: Vec3::new(0.0, 1.0, 0.0),
        projection: Projection::Parallel { half_height: 2.0 },
    };
    let r = softrender::render_section(
        &[item],
        &cam,
        32,
        32,
        softrender::BACKGROUND_RGBA,
        Some((Point3::new(0.0, 0.0, plane_z), Vec3::new(0.0, 0.0, 1.0))),
        None,
    )
    .unwrap();
    r.ids[16 * 32 + 16] != 0
}

#[test]
fn a_face_on_the_plane_is_kept_at_any_height() {
    for z in [10.0, 10.1, 10.3, 100.1, 0.1, 1000.7] {
        assert!(
            centre_kept(z, z),
            "face at z={z} lying on the plane dropped"
        );
    }
}

#[test]
fn a_face_above_the_plane_is_removed() {
    assert!(!centre_kept(10.7, 10.0));
}
