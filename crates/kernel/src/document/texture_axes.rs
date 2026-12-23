//! A document's side of [`TextureAxes`]: which Objects show a texture
//! through them, what a paint does to them, and how they reach and leave a
//! file.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::ids::{ComponentId, FaceId, InstanceId, MaterialId, ObjectId};
use crate::material::{FaceMaterial, UvFrame};
use crate::ops::BooleanOp;
use crate::texture_axes::TextureAxes;
use crate::topo::Object;
use crate::transform::Transform;

use super::{DocAction, Document, ObjectOwner, SessionFrame};

/// The definitions some placement passes a textured material down to:
/// `placements` is each placement's definition, the definition that owns it
/// (`None` for a world placement) and its own material.
pub(crate) fn textured_definitions(
    placements: &[(ComponentId, Option<ComponentId>, FaceMaterial)],
    textured: &BTreeSet<MaterialId>,
) -> BTreeSet<ComponentId> {
    let mut out: BTreeSet<ComponentId> = placements
        .iter()
        .filter(|(_, _, m)| m.is_some_and(|m| textured.contains(&m)))
        .map(|&(def, ..)| def)
        .collect();
    // A placement without a material passes on what its owner was given.
    loop {
        let before = out.len();
        for &(def, owner, m) in placements {
            if m.is_none() && owner.is_some_and(|o| out.contains(&o)) {
                out.insert(def);
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// Whether `obj` shows a texture through its texture axes: a face without a
/// frame of its own whose front or back resolves to a material of
/// `textured`, or to one a placement passes down (`inherits`).
pub(crate) fn shows_axes(obj: &Object, textured: &BTreeSet<MaterialId>, inherits: bool) -> bool {
    if textured.is_empty() {
        return false;
    }
    let base = match obj.default_material {
        Some(m) => textured.contains(&m),
        None => inherits,
    };
    obj.faces.values().any(|f| {
        f.uv_frame.is_none()
            && (f.material.map_or(base, |m| textured.contains(&m))
                || f.back_material.is_some_and(|m| textured.contains(&m)))
    })
}

/// The textures an Object shows through its axes, face by face: the front's
/// own or base material, the back's, and whether a placement's shows.
type Look = BTreeSet<(FaceId, bool, FaceMaterial)>;

/// Each textured material with the definitions placements pass it to.
type Given = Vec<(MaterialId, BTreeSet<ComponentId>)>;

/// What the Objects a paint may change looked like before it
/// ([`Document::texture_looks`]).
pub(super) struct TextureLooks(BTreeMap<ObjectId, Look>);

impl Document {
    fn textured_materials(&self) -> BTreeSet<MaterialId> {
        self.materials
            .iter()
            .filter(|(_, m)| m.texture.is_some())
            .map(|(id, _)| id)
            .collect()
    }

    /// The definitions given a textured material by a placement. A
    /// placement an open session hid counts.
    fn definitions_given_texture(&self, textured: &BTreeSet<MaterialId>) -> BTreeSet<ComponentId> {
        let session_hid: BTreeSet<_> = self
            .sessions
            .iter()
            .filter_map(|f| match f {
                SessionFrame::Component(s) => Some(s.hidden_instances.iter().copied()),
                SessionFrame::Group(_) => None,
            })
            .flatten()
            .collect();
        textured_definitions(&self.placements(&session_hid), textured)
    }

    /// Every live placement as [`textured_definitions`] reads it.
    fn placements(
        &self,
        session_hid: &BTreeSet<InstanceId>,
    ) -> Vec<(ComponentId, Option<ComponentId>, FaceMaterial)> {
        self.instances
            .iter()
            .filter(|(i, r)| !r.hidden || session_hid.contains(i))
            .map(|(_, r)| (r.def, r.owner_def, r.material))
            .collect()
    }

    /// The definition `object` belongs to, also while a session has its
    /// members on loan to the world.
    fn definition_of_object(&self, object: ObjectId) -> Option<ComponentId> {
        if let ObjectOwner::Definition { def, .. } = self.objects.get(object)?.owner {
            return Some(def);
        }
        self.sessions.iter().find_map(|f| match f {
            SessionFrame::Component(s) if s.members.contains(&object) => Some(s.component),
            _ => None,
        })
    }

    /// The definitions each textured material is passed down to, so a look
    /// tells one placement's paint from another's.
    fn definitions_given_each(&self, textured: &BTreeSet<MaterialId>) -> Given {
        textured
            .iter()
            .map(|&m| (m, self.definitions_given_texture(&BTreeSet::from([m]))))
            .collect()
    }

    fn texture_look(
        &self,
        object: ObjectId,
        textured: &BTreeSet<MaterialId>,
        given: &Given,
    ) -> Look {
        let obj = &self.objects[object].object;
        let definition = self.definition_of_object(object);
        let passed: Vec<MaterialId> = given
            .iter()
            .filter(|(_, defs)| definition.is_some_and(|d| defs.contains(&d)))
            .map(|&(m, _)| m)
            .collect();
        let mut look = Look::new();
        for (id, f) in obj.faces.iter().filter(|(_, f)| f.uv_frame.is_none()) {
            match f.material.or(obj.default_material) {
                Some(m) if textured.contains(&m) => {
                    look.insert((id, false, Some(m)));
                }
                None => {
                    look.extend(passed.iter().map(|&m| (id, false, Some(m))));
                }
                _ => {}
            }
            if let Some(m) = f.back_material.filter(|m| textured.contains(m)) {
                look.insert((id, true, Some(m)));
            }
        }
        look
    }

    /// The looks of those of `objects` whose axes a paint could renew:
    /// taken before the paint, handed to [`Self::renew_texture_axes`] after
    /// it. An Object on the model's own axes needs no renewing and is left
    /// out, so this costs nothing in the common case.
    pub(super) fn texture_looks(
        &self,
        objects: impl IntoIterator<Item = ObjectId>,
    ) -> TextureLooks {
        let moved: Vec<ObjectId> = objects
            .into_iter()
            .filter(|&o| {
                self.objects
                    .get(o)
                    .is_some_and(|r| r.object.texture_axes != TextureAxes::default())
            })
            .collect();
        if moved.is_empty() {
            return TextureLooks(BTreeMap::new());
        }
        let textured = self.textured_materials();
        let given = self.definitions_given_each(&textured);
        TextureLooks(
            moved
                .into_iter()
                .map(|o| (o, self.texture_look(o, &textured, &given)))
                .collect(),
        )
    }

    /// Starts the axes afresh, in the model's own, on every Object of
    /// `before` that the paint just made gave a texture it has no history
    /// with: one that showed no texture, or one on the old rule that keeps
    /// none of the textures it showed. Returns the undo records.
    pub(super) fn renew_texture_axes(&mut self, before: TextureLooks) -> Vec<DocAction> {
        if before.0.is_empty() {
            return Vec::new();
        }
        let textured = self.textured_materials();
        let given = self.definitions_given_each(&textured);
        let mut out = Vec::new();
        for (object, was) in before.0 {
            let now = self.texture_look(object, &textured, &given);
            let prev = self.objects[object].object.texture_axes;
            let fresh =
                !now.is_empty() && (was.is_empty() || (prev.is_legacy() && now.is_disjoint(&was)));
            if fresh {
                let next = TextureAxes::default();
                self.objects[object].object.texture_axes = next;
                out.push(DocAction::SetTextureAxes { object, prev, next });
            }
        }
        out
    }

    /// Gives every Object of a document just loaded its texture axes: what
    /// the file holds (`read`, by stable id), else the old rule where the
    /// Object shows a texture through them, so an older file looks as it
    /// did, else the model's own.
    pub(super) fn settle_texture_axes(&mut self, read: Vec<(u64, TextureAxes)>) {
        let index = crate::carry::SidObjects::of(self);
        let read: BTreeMap<ObjectId, TextureAxes> = read
            .into_iter()
            .filter_map(|(sid, a)| Some((index.id(sid)?, a)))
            .collect();
        let textured = self.textured_materials();
        let given = self.definitions_given_texture(&textured);
        for (id, rec) in self.objects.iter_mut() {
            let inherits = match rec.owner {
                ObjectOwner::Definition { def, .. } => given.contains(&def),
                ObjectOwner::World { .. } => false,
            };
            rec.object.texture_axes = match read.get(&id) {
                Some(&a) => a,
                None if shows_axes(&rec.object, &textured, inherits) => TextureAxes::legacy(),
                None => TextureAxes::default(),
            };
        }
    }

    /// `b` as an operand of a combine whose result takes `a`'s texture
    /// axes: each painted face whose picture would turn round under them
    /// gets a frame that holds it where it is. A face the axes only shift
    /// is left alone, so its pattern joins `a`'s and flush faces still
    /// merge. `turned_over` is a subtraction, which shows `b`'s faces from
    /// their other side: a frame is laid for the side that will be seen, so
    /// the picture does not read mirrored. One frame serves both sides of a
    /// face, so it takes the front's tile size; a face textured only on its
    /// back takes the back's, unless its front may show paint the Object
    /// passes down.
    pub(super) fn keeping_textures<'a>(
        &self,
        a: &Object,
        b: &'a Object,
        b_to_a: &Transform,
        turned_over: bool,
    ) -> Cow<'a, Object> {
        let theirs = b.texture_axes.moved(b_to_a);
        if theirs == a.texture_axes {
            return Cow::Borrowed(b);
        }
        let mut frames: Vec<(FaceId, UvFrame)> = Vec::new();
        for (id, f) in b.faces.iter().filter(|(_, f)| f.uv_frame.is_none()) {
            let size_of =
                |m: FaceMaterial| Some(self.materials.get(m?)?.texture.as_ref()?.world_size);
            let front_is_its_own = f.material.is_some()
                || (a.default_material.is_none() && b.default_material.is_none());
            let back = || size_of(f.back_material).filter(|_| front_is_its_own);
            let Some(size) = size_of(f.material).or_else(back) else {
                continue;
            };
            let n = if turned_over {
                -f.plane.normal()
            } else {
                f.plane.normal()
            };
            let Ok(placed) = b_to_a.apply_normal(n).normalized() else {
                continue;
            };
            let kept = theirs
                .projection(placed)
                .same_directions(&a.texture_axes.projection(placed));
            let frame = b.texture_axes.projection(n).frame(size);
            if !kept && frame.is_valid() {
                frames.push((id, frame));
            }
        }
        if frames.is_empty() {
            return Cow::Borrowed(b);
        }
        let mut out = b.clone();
        for (id, frame) in frames {
            out.faces[id].uv_frame = Some(frame);
        }
        Cow::Owned(out)
    }

    /// [`Self::keeping_textures`] for several operands in one frame, whose
    /// result takes the first one's axes.
    pub(super) fn keeping_textures_of_first<'a>(
        &self,
        operands: &[&'a Object],
        op: BooleanOp,
    ) -> Vec<Cow<'a, Object>> {
        operands
            .iter()
            .enumerate()
            .map(|(i, &o)| {
                let turned_over = i > 0 && op == BooleanOp::Subtract;
                self.keeping_textures(operands[0], o, &Transform::IDENTITY, turned_over)
            })
            .collect()
    }

    /// The Objects a material on `instance` can show on: the members of its
    /// definition, and of every definition placed inside that one.
    pub(super) fn objects_given_material_by(&self, instance: InstanceId) -> Vec<ObjectId> {
        let mut defs: BTreeSet<ComponentId> = BTreeSet::new();
        let mut stack: Vec<ComponentId> = self
            .instances
            .get(instance)
            .map(|r| r.def)
            .into_iter()
            .collect();
        while let Some(def) = stack.pop() {
            if defs.insert(def) {
                stack.extend(
                    self.instances
                        .values()
                        .filter(|r| r.owner_def == Some(def))
                        .map(|r| r.def),
                );
            }
        }
        self.objects
            .keys()
            .filter(|&o| {
                self.definition_of_object(o)
                    .is_some_and(|d| defs.contains(&d))
            })
            .collect()
    }

    /// The frame that draws a texture of `world_size` meters on `face` just
    /// as the face shows it without a frame of its own: where the Position
    /// Texture tool starts. `None` if `object` or `face` is unknown, or
    /// `world_size` is not positive.
    pub fn face_default_uv_frame(
        &self,
        object: ObjectId,
        face: FaceId,
        world_size: [f64; 2],
    ) -> Option<UvFrame> {
        if !world_size.iter().all(|w| w.is_finite() && *w > 0.0) {
            return None;
        }
        let rec = self.objects.get(object).filter(|r| !r.hidden)?;
        let n = rec.object.faces().get(face)?.plane.normal();
        Some(rec.object.texture_axes.projection(n).frame(world_size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{ImageFormat, Material, Rgba8, Texture};
    use crate::{Plane, Point3, Vec3};

    /// Back paint comes only from an import, so it is set by hand here.
    #[test]
    fn a_back_only_texture_keeps_its_lay_through_a_combine() {
        let mut doc = Document::new();
        let ground = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
            .expect("a ground plane");
        let sketch = doc.add_sketch(ground);
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        for i in 0..4 {
            let ((ax, ay), (bx, by)) = (corners[i], corners[(i + 1) % 4]);
            doc.sketch_mut(sketch)
                .unwrap()
                .add_segment(Point3::new(ax, ay, 0.0), Point3::new(bx, by, 0.0))
                .unwrap();
        }
        let region = doc.extrudable_regions(sketch).unwrap()[0];
        let id = doc.extrude_region(sketch, region, 1.0).unwrap().0;
        let brick = doc.add_material(Material::textured(
            "brick",
            Rgba8::rgb(255, 255, 255),
            Texture {
                image: vec![1, 2, 3],
                format: ImageFormat::Png,
                world_size: [0.4, 0.2],
            },
        ));
        let a = doc.objects[id].object.clone();
        let mut b = a.clone();
        let top = b
            .faces
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.5)
            .map(|(id, _)| id)
            .expect("a top");
        b.faces[top].back_material = Some(brick);
        b.texture_axes = TextureAxes::default()
            .moved(&Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 1.0).unwrap());
        let kept = doc.keeping_textures(&a, &b, &Transform::IDENTITY, false);
        let n = b.faces[top].plane.normal();
        assert_eq!(
            kept.faces[top].uv_frame,
            Some(b.texture_axes.projection(n).frame([0.4, 0.2]))
        );
    }
}
