// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original
// Idea: OrcaSlicer's / Bambu Studio's Assemble tool, "Face and face assembly"
// (orca src/slic3r/GUI/Gizmos/GLGizmoAssembly.cpp): pick two flat faces, the second piece moves
// onto the first. No code is taken; the flat-region search and the placement are Mica's own.

//! Snap to face: click a flat face of the piece to move, then the flat face it goes against;
//! the piece turns so the two faces meet face to face, centred on each other. The piece is a
//! part of an object (an assembled piece, a dropped part) or a whole object; a whole object, or
//! a part snapped onto another object, becomes a part of the object it snaps to (an object on
//! its own always rests on the bed, a part can sit anywhere). Afterwards the part can be turned
//! about the shared axis in quarter turns (the notice's buttons), the one thing two faces leave
//! open. See `docs/assembly.md`.

use crate::app::App;
use crate::scene::{self, Object, Volume, picking};
use glam::{Mat4, Quat, Vec3};
use mica_core::mesh::TriangleMesh;
use mica_core::threemf::PartKind;
use std::collections::HashMap;
use std::sync::Arc;

/// Faces within this angle (degrees) of the clicked one, and this close to its plane (mm),
/// belong to its flat region.
const ANGLE: f32 = 1.;
const PLANE: f32 = 0.02;
/// Highlighting stops at this many triangles (a huge flat region still snaps).
pub const DRAW_LIMIT: usize = 6000;

/// A flat face picked for snapping, in world coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// The scene object (`Object::id`) and, when the face is on one of its parts, the part.
    pub object: u64,
    pub volume: Option<u64>,
    /// Outward unit normal and the area-weighted centre of the flat region.
    pub normal: Vec3,
    pub centre: Vec3,
    pub triangles: Arc<Vec<[Vec3; 3]>>,
}

impl Face {
    fn same_piece(&self, other: &Face) -> bool {
        self.object == other.object && self.volume == other.volume
    }
}

/// Edge adjacency of a mesh (vertices merged by position), cached per mesh.
pub struct Adjacency {
    /// For each face, its neighbours across its three edges.
    neighbours: Vec<Vec<u32>>,
}

impl Adjacency {
    pub fn new(mesh: &TriangleMesh) -> Self {
        let key = |i: u32| {
            let v = mesh.vertices[i as usize];
            v.map(|c| (c * 1e4).round() as i64)
        };
        let mut edges: HashMap<([i64; 3], [i64; 3]), Vec<u32>> = HashMap::new();
        for (f, face) in mesh.faces.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (key(face[k]), key(face[(k + 1) % 3]));
                let e = if a < b { (a, b) } else { (b, a) };
                edges.entry(e).or_default().push(f as u32);
            }
        }
        let mut neighbours = vec![vec![]; mesh.faces.len()];
        for faces in edges.values() {
            for &a in faces {
                for &b in faces {
                    if a != b {
                        neighbours[a as usize].push(b);
                    }
                }
            }
        }
        Self { neighbours }
    }
}

/// Adjacency per mesh (by its `Arc`), kept while the mesh lives in the scene.
#[derive(Default)]
pub struct Cache {
    entries: HashMap<usize, (Arc<TriangleMesh>, Arc<Adjacency>)>,
}

impl Cache {
    fn get(&mut self, mesh: &Arc<TriangleMesh>) -> Arc<Adjacency> {
        let key = Arc::as_ptr(mesh) as usize;
        if let Some((m, a)) = self.entries.get(&key)
            && Arc::ptr_eq(m, mesh)
        {
            return a.clone();
        }
        let a = Arc::new(Adjacency::new(mesh));
        self.entries.insert(key, (mesh.clone(), a.clone()));
        a
    }
    /// Drops meshes no longer in `objects`.
    pub fn retain(&mut self, objects: &[Object]) {
        self.entries.retain(|_, (m, _)| {
            objects.iter().any(|o| {
                Arc::ptr_eq(&o.mesh, m) || o.volumes.iter().any(|v| Arc::ptr_eq(&v.mesh, m))
            })
        });
    }
}

/// The flat region around `face` of `mesh` placed by `m`: outward normal, area-weighted centre
/// and its triangles, in world coordinates.
pub fn flat_region(
    mesh: &TriangleMesh,
    adjacency: &Adjacency,
    m: Mat4,
    face: usize,
) -> (Vec3, Vec3, Vec<[Vec3; 3]>) {
    let flip = m.determinant() < 0.;
    let world =
        |f: usize| mesh.faces[f].map(|i| m.transform_point3(Vec3::from(mesh.vertices[i as usize])));
    let normal_of = |t: &[Vec3; 3]| {
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        if flip { -n } else { n }
    };
    let seed = world(face);
    let n0 = normal_of(&seed).normalize_or_zero();
    let cos = ANGLE.to_radians().cos();
    let mut seen = vec![false; mesh.faces.len()];
    let mut stack = vec![face];
    seen[face] = true;
    let mut tris = vec![];
    let (mut area, mut centre, mut normal) = (0f32, Vec3::ZERO, Vec3::ZERO);
    while let Some(f) = stack.pop() {
        let t = world(f);
        let n = normal_of(&t);
        let a = n.length() * 0.5;
        area += a;
        centre += (t[0] + t[1] + t[2]) / 3. * a;
        normal += n;
        tris.push(t);
        for &g in &adjacency.neighbours[f] {
            let g = g as usize;
            if seen[g] {
                continue;
            }
            let u = world(g);
            let ng = normal_of(&u).normalize_or_zero();
            if ng.dot(n0) >= cos && u.iter().all(|p| n0.dot(*p - seed[0]).abs() <= PLANE) {
                seen[g] = true;
                stack.push(g);
            }
        }
    }
    let centre = if area > 0. { centre / area } else { seed[0] };
    (normal.normalize_or(n0), centre, tris)
}

/// The flat face under the ray: on an object's body or one of its model parts, the nearest.
pub fn face_under(objects: &[Object], cache: &mut Cache, origin: Vec3, dir: Vec3) -> Option<Face> {
    let mut best: Option<(f32, usize, Option<usize>, usize)> = None;
    for (i, o) in objects.iter().enumerate() {
        if let Some((f, d)) =
            picking::pick_mesh(&o.mesh, o.local_bounds, o.transform(), origin, dir)
            && best.is_none_or(|b| d < b.0)
        {
            best = Some((d, i, None, f));
        }
        for (k, v) in o.volumes.iter().enumerate() {
            if v.kind != PartKind::Model {
                continue;
            }
            if let Some((f, d)) =
                picking::pick_mesh(&v.mesh, v.local_bounds, o.volume_transform(v), origin, dir)
                && best.is_none_or(|b| d < b.0)
            {
                best = Some((d, i, Some(k), f));
            }
        }
    }
    let (_, i, k, f) = best?;
    let o = &objects[i];
    let (mesh, m, volume) = match k {
        Some(k) => (
            &o.volumes[k].mesh,
            o.volume_transform(&o.volumes[k]),
            Some(o.volumes[k].id),
        ),
        None => (&o.mesh, o.transform(), None),
    };
    let adjacency = cache.get(mesh);
    let (normal, centre, triangles) = flat_region(mesh, &adjacency, m, f);
    Some(Face {
        object: o.id,
        volume,
        normal,
        centre,
        triangles: Arc::new(triangles),
    })
}

/// The world transform that puts face `a` against face `b`: `a`'s normal turned to oppose
/// `b`'s, `a`'s centre on `b`'s.
pub fn snap_transform(a: &Face, b: &Face) -> Mat4 {
    let r = Quat::from_rotation_arc(a.normal, -b.normal);
    Mat4::from_translation(b.centre) * Mat4::from_quat(r) * Mat4::from_translation(-a.centre)
}

/// A part placed by the world transform `world` in object `o`: its local placement.
fn place(v: &mut Volume, o: &Object, world: Mat4) {
    let local = o.transform().inverse() * world;
    let (s, r, t) = local.to_scale_rotation_translation();
    (v.scale, v.rotation, v.position) = (s, r, t);
}

/// The last snap, for the quarter turns: the part, and the axis through the faces' centre.
#[derive(Clone, Debug)]
pub struct Last {
    pub object: u64,
    pub volume: u64,
    pub axis: Vec3,
    pub point: Vec3,
}

impl App {
    fn index_of(&self, id: u64) -> Option<usize> {
        self.plates
            .current()
            .objects
            .iter()
            .position(|o| o.id == id)
    }

    /// Puts face `a`'s piece against face `b` (see the module notes). One undo step.
    pub(crate) fn snap(&mut self, mut a: Face, mut b: Face) {
        // The viewport shows each plate shifted by its offset (`App::scene_objects`): the
        // faces come in that frame, the plate's objects are in their own.
        let offset = self.plates.offset(self.plates.current);
        a.centre -= offset;
        b.centre -= offset;
        if a.same_piece(&b) {
            self.status = "Snap to face: pick a face of another piece".into();
            return;
        }
        if self.plate_locked() {
            return;
        }
        let (Some(ai), Some(bi)) = (self.index_of(a.object), self.index_of(b.object)) else {
            return;
        };
        if ai == bi && a.volume.is_none() {
            self.status =
                "Snap to face: the body stays; pick the part to move first, then where it goes"
                    .into();
            return;
        }
        let s = snap_transform(&a, &b);
        self.record("Snap to face");
        let objects = &mut self.plates.current_mut().objects;
        let moved_id;
        if ai == bi {
            // A part onto its own object: it moves.
            let o = objects[ai].clone();
            let id = a.volume.unwrap_or_default();
            let Some(v) = objects[ai].volumes.iter_mut().find(|v| v.id == id) else {
                return;
            };
            let world = s * o.volume_transform(v);
            place(v, &o, world);
            moved_id = id;
        } else {
            // Onto another object: the piece becomes a part of it.
            let target = objects[bi].clone();
            let source = objects[ai].clone();
            let mut parts: Vec<Volume> = vec![];
            let mut name_tool =
                |name: String, mesh: TriangleMesh, world: Mat4, tool: Option<usize>| {
                    let placed = scene::transform_mesh(&mesh, s * world);
                    let local = scene::transform_mesh(&placed, target.transform().inverse());
                    let (lo, hi) = local.bounds();
                    let centre = (Vec3::from(lo) + Vec3::from(hi)) * 0.5;
                    let mut v = Volume::new(
                        name,
                        PartKind::Model,
                        scene::transform_mesh(&local, Mat4::from_translation(-centre)),
                    );
                    v.position = centre;
                    if let Some(t) = tool {
                        v.overrides.insert("extruder".into(), (t + 1).to_string());
                    }
                    parts.push(v);
                };
            let own = source.tools.0[0].unwrap_or(0);
            match a.volume {
                Some(id) => {
                    let Some(v) = source.volumes.iter().find(|v| v.id == id) else {
                        return;
                    };
                    let tool = crate::assembly::volume_tool(v).unwrap_or(own);
                    name_tool(
                        v.name.clone(),
                        (*v.mesh).clone(),
                        source.volume_transform(v),
                        Some(tool),
                    );
                    objects[ai].volumes.retain(|w| w.id != id);
                }
                None => {
                    name_tool(
                        source.name.clone(),
                        (*source.mesh).clone(),
                        source.transform(),
                        Some(own),
                    );
                    for v in source.model_parts() {
                        let tool = crate::assembly::volume_tool(v).unwrap_or(own);
                        name_tool(
                            v.name.clone(),
                            (*v.mesh).clone(),
                            source.volume_transform(v),
                            Some(tool),
                        );
                    }
                }
            }
            moved_id = parts[0].id;
            objects[bi].volumes.extend(parts);
            if a.volume.is_none() {
                objects.remove(ai);
            }
        }
        let Some(bi) = self.index_of(b.object) else {
            return;
        };
        self.select(Some(bi), false);
        self.sub = Some(crate::scene::Sub::Volume(moved_id));
        self.editor.object_mode = true;
        self.snap_last = Some(Last {
            object: b.object,
            volume: moved_id,
            axis: b.normal,
            point: b.centre,
        });
        self.changed();
        self.status = "Snapped. Turn it about the faces with the notice's buttons if it sits the wrong way round".into();
        let mut n = crate::notifications::Notification::new(
            crate::notifications::Level::Info,
            "Snapped face to face",
            "The part sits face to face, centred. Turn it about the faces in quarter turns if it is the wrong way round; move it like any part.",
        )
        .action("Turn 90° left", crate::notifications::Action::SnapTurn(1))
        .action("Turn 90° right", crate::notifications::Action::SnapTurn(-1));
        n.life = None;
        if let Some(id) = self.snap_notice.take() {
            self.notifications.dismiss(id);
        }
        self.snap_notice = Some(self.notify(n));
    }

    /// Turns the last snapped part a quarter turn (`quarters`, counter-clockwise looking at
    /// the face it sits on) about the axis through the faces' centre. One undo step.
    pub(crate) fn snap_turn(&mut self, quarters: i32) {
        let Some(last) = self.snap_last.clone() else {
            return;
        };
        let Some(i) = self.index_of(last.object) else {
            return;
        };
        if self.plate_locked() {
            return;
        }
        self.record("Turn snapped part");
        let o = self.plates.current().objects[i].clone();
        let Some(v) = self.plates.current_mut().objects[i]
            .volumes
            .iter_mut()
            .find(|v| v.id == last.volume)
        else {
            return;
        };
        let turn = Mat4::from_translation(last.point)
            * Mat4::from_axis_angle(last.axis, quarters as f32 * std::f32::consts::FRAC_PI_2)
            * Mat4::from_translation(-last.point);
        let world = turn * o.volume_transform(v);
        place(v, &o, world);
        self.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flat_region_is_the_whole_side_and_its_centre() {
        let mesh = mica_core::mesh_edit::cuboid([10., 20., 30.]);
        let adjacency = Adjacency::new(&mesh);
        // A face of the +z side.
        let top = mesh
            .faces
            .iter()
            .position(|f| f.iter().all(|&i| mesh.vertices[i as usize][2] > 14.))
            .unwrap();
        let m = Mat4::from_translation(Vec3::new(100., 0., 0.));
        let (n, c, tris) = flat_region(&mesh, &adjacency, m, top);
        assert!((n - Vec3::Z).length() < 1e-5, "{n}");
        assert!((c - Vec3::new(100., 0., 15.)).length() < 1e-4, "{c}");
        assert_eq!(tris.len(), 2, "both triangles of the side, nothing else");
    }

    #[test]
    fn snapping_puts_the_faces_together_opposite() {
        let face = |normal: Vec3, centre: Vec3| Face {
            object: 0,
            volume: None,
            normal,
            centre,
            triangles: Arc::new(vec![]),
        };
        // A face pointing +x at (5, 0, 0) onto one pointing +z at (0, 0, 20).
        let a = face(Vec3::X, Vec3::new(5., 0., 0.));
        let b = face(Vec3::Z, Vec3::new(0., 0., 20.));
        let s = snap_transform(&a, &b);
        assert!((s.transform_point3(a.centre) - b.centre).length() < 1e-5);
        assert!((s.transform_vector3(a.normal) + b.normal).length() < 1e-5);
    }
}
