//! Volume sums are origin-stable: orienting closed islands (capping an open
//! mesh) and building lofts / twisted sweeps stay right side out far from the
//! world origin.

mod cap {

    use kernel::{
        Document, ImportNode, ImportScene, MeshRecipe, NodeId, Object, ObjectId, Point3, Transform,
        Vec3,
    };

    fn open_box(at: Point3, s: f64) -> (Vec<Point3>, Vec<Vec<usize>>) {
        let p = |x: f64, y: f64, z: f64| Point3::new(at.x + x * s, at.y + y * s, at.z + z * s);
        let v = vec![
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(1., 1., 0.),
            p(0., 1., 0.),
            p(0., 0., 1.),
            p(1., 0., 1.),
            p(1., 1., 1.),
            p(0., 1., 1.),
        ];
        // top (4,5,6,7) left out
        let f = vec![
            vec![0, 3, 2, 1],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        (v, f)
    }

    fn import(doc: &mut Document, at: Point3, s: f64) -> ObjectId {
        let (positions, faces) = open_box(at, s);
        let n = faces.len();
        let m = MeshRecipe {
            name: "open".into(),
            positions,
            faces,
            face_materials: vec![kernel::NO_MATERIAL; n],
            face_uv_frames: vec![None; n],
            face_holes: vec![Vec::new(); n],
            base_material: kernel::NO_MATERIAL,
            tags: Vec::new(),
            extra: Default::default(),
        };
        let scene = ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(m)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new()).expect("ingest");
        doc.visible_object_ids_for_scratch()
    }

    trait Only {
        fn visible_object_ids_for_scratch(&self) -> ObjectId;
    }
    impl Only for Document {
        fn visible_object_ids_for_scratch(&self) -> ObjectId {
            match self.top_level_nodes()[..] {
                [NodeId::Object(o)] => o,
                ref other => panic!("unexpected {other:?}"),
            }
        }
    }

    /// Sign judged about a vertex of the solid (independent of the kernel).
    fn local_volume(o: &Object) -> f64 {
        let r = o.vertices().values().next().unwrap().position;
        let mut six = 0.0;
        for f in o.faces().values() {
            let p: Vec<Vec3> = o.loop_positions(f.outer_loop).map(|q| q - r).collect();
            for i in 1..p.len() - 1 {
                six += p[0].dot(p[i].cross(p[i + 1]));
            }
        }
        six / 6.0
    }

    /// Public Document path: import an open box at the origin, move it out,
    /// cap it.
    #[test]
    fn cap_after_move_stays_right_side_out() {
        let mut wrong = Vec::new();
        for s in [0.001, 0.003, 0.005, 0.01, 0.02, 0.05, 0.1, 1.0] {
            for d in [0.0, 100.0, 1e3, 1e4, 1e5] {
                let mut bad = 0;
                for k in 0..20 {
                    let d = if d == 0.0 {
                        0.0
                    } else {
                        d + k as f64 * 2.59 * s
                    };
                    let mut doc = Document::new();
                    let o = import(&mut doc, Point3::new(0., 0., 0.), s);
                    if d != 0.0 {
                        doc.transform_object(
                            o,
                            &Transform::translation(Vec3::new(d, d * 1.3, d * 0.7)),
                        )
                        .unwrap();
                    }
                    let rep = match doc.cap_rims(o, None) {
                        Ok((r, _)) => r,
                        Err(e) => {
                            if k == 0 {
                                println!("s={s} d={d}: cap refused {e:?}");
                            }
                            continue;
                        }
                    };
                    let obj = doc.object(o).unwrap();
                    if rep.reversed || local_volume(obj) <= 0.0 {
                        bad += 1;
                        if bad == 1 {
                            println!(
                                "s={s} d={d}: reversed={} local={:e} signed={:e}",
                                rep.reversed,
                                local_volume(obj),
                                obj.signed_volume()
                            );
                        }
                    }
                }
                if bad > 0 {
                    wrong.push((s, d, bad));
                }
            }
        }
        println!("(side, distance, inside-out of 20): {wrong:?}");
        assert!(wrong.is_empty(), "capped inside out: {wrong:?}");
    }
}

mod skin {
    use kernel::loft::{LoftProfile, LoftSpec};
    use kernel::math::{Plane, Point3, Vec3};
    use kernel::sketch::Profile;
    use kernel::{Object, SweepOptions, WatertightState};

    fn square(o: Point3, s: f64, z: f64) -> Vec<Point3> {
        vec![
            Point3::new(o.x, o.y, o.z + z),
            Point3::new(o.x + s, o.y, o.z + z),
            Point3::new(o.x + s, o.y + s, o.z + z),
            Point3::new(o.x, o.y + s, o.z + z),
        ]
    }

    fn lp(points: Vec<Point3>) -> LoftProfile {
        LoftProfile {
            points,
            curves: vec![],
            smooth: vec![],
            through: vec![],
            start_offset: 0,
        }
    }

    fn origin(base: f64, k: usize, s: f64) -> Point3 {
        let d = base + k as f64 * 2.59 * s;
        Point3::new(d, d * 1.3, d * 0.7)
    }

    fn loft(o: Point3, s: f64) -> Result<Object, String> {
        Object::from_loft(&LoftSpec {
            profiles: vec![lp(square(o, s, 0.0)), lp(square(o, s, s))],
            apex: None,
            rails: vec![],
            stations: None,
        })
        .map_err(|e| format!("{e:?}"))
    }

    fn sweep(o: Point3, s: f64, twist: f64, scale: f64) -> Result<Object, String> {
        let plane = Plane::from_point_normal(o, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let profile =
            Profile::new(plane, square(o, s, 0.0), vec![]).map_err(|e| format!("{e:?}"))?;
        let c = Point3::new(o.x + s / 2.0, o.y + s / 2.0, o.z);
        let path = [c, Point3::new(c.x, c.y, c.z + 4.0 * s)];
        Object::from_follow_me_with(
            &profile,
            &path,
            false,
            &[],
            None,
            SweepOptions {
                twist,
                end_scale: scale,
                stations: None,
            },
        )
        .map_err(|e| format!("{e:?}"))
    }

    type Build = fn(Point3, f64) -> Result<Object, String>;

    #[test]
    fn skins_are_right_side_out_far_from_origin() {
        let builds: [(&str, Build); 3] = [
            ("loft", loft),
            ("scaled sweep", |o, s| sweep(o, s, 0.0, 0.5)),
            ("twisted sweep", |o, s| sweep(o, s, 0.5, 1.0)),
        ];
        let mut bad_total = Vec::new();
        for (name, build) in builds {
            for s in [0.001, 0.005, 0.01, 0.05, 0.1, 1.0] {
                for base in [0.0, 10.0, 100.0, 1e3, 3e3, 1e4, 1e5] {
                    let (mut ok, mut inverted, mut err) = (0, 0, Vec::new());
                    for k in 0..40 {
                        match build(origin(base, k, s), s) {
                            Ok(o) => {
                                ok += 1;
                                assert_eq!(o.watertight(), WatertightState::Watertight);
                                if o.signed_volume() <= 0.0 {
                                    inverted += 1;
                                }
                            }
                            Err(e) => err.push(e),
                        }
                    }
                    if inverted > 0 || !err.is_empty() {
                        let line = format!(
                            "{name} side {s} at {base}: ok {ok}, inside out {inverted}, err {} {:?}",
                            err.len(),
                            err.first()
                        );
                        println!("{line}");
                        if inverted > 0 {
                            bad_total.push(line);
                        }
                    }
                }
            }
        }
        assert!(
            bad_total.is_empty(),
            "inside-out solids returned as Ok:\n{}",
            bad_total.join("\n")
        );
    }

    /// The same through the Document: a 5 mm loft between two drawn squares
    /// 3 km out is stored inside out, and survives a save and load that way.
    #[test]
    fn document_loft_is_right_side_out_far_from_origin() {
        use kernel::Document;
        use kernel::document::LoftSource;
        let s = 0.005;
        let (mut inverted, mut after_load, mut n) = (0, 0, 0);
        for k in 0..40 {
            let o = origin(3e3, k, s);
            let mut doc = Document::new();
            let mut sources = Vec::new();
            for z in [0.0, s] {
                let at = Point3::new(o.x, o.y, o.z + z);
                let sk =
                    doc.add_sketch(Plane::from_point_normal(at, Vec3::new(0.0, 0.0, 1.0)).unwrap());
                let c = square(o, s, z);
                doc.begin_sketch_gesture(sk).unwrap();
                for i in 0..4 {
                    doc.sketch_mut(sk)
                        .unwrap()
                        .add_segment(c[i], c[(i + 1) % 4])
                        .unwrap();
                }
                doc.end_sketch_gesture(sk).unwrap();
                let region = doc.extrudable_regions(sk).unwrap()[0];
                sources.push(LoftSource::Region { sketch: sk, region });
            }
            let (id, _) = doc.loft(&sources, &[], &[], None).expect("loft");
            n += 1;
            if doc.object(id).unwrap().signed_volume() <= 0.0 {
                inverted += 1;
            }
            let back = Document::load(&doc.save()).expect("load");
            if back
                .visible_object_ids()
                .into_iter()
                .any(|i| back.object(i).unwrap().signed_volume() <= 0.0)
            {
                after_load += 1;
            }
        }
        println!("document loft: {inverted}/{n} inside out, {after_load} still so after save+load");
        assert_eq!(inverted, 0, "inside-out lofts committed to the Document");
    }
}
