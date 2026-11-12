// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: orca@8500fcdcca src/slic3r/GUI/GUI_ObjectList.cpp :: ObjectList::merge
// Source: orca@8500fcdcca src/libslic3r/Format/bbs_3mf.cpp :: _BBS_3MF_Importer::_handle_start_assemble_item
// Changes: Orca's Assemble (merge to a multi-part object: every volume keeps its placement and
// Changes: its extruder, object settings merge first-wins, the result lands on the bed) is taken,
// Changes: but the pieces go to their assembly-view placement (`<assemble_item>`) instead of
// Changes: staying where they lie on the plates, so a project split for gluing is put together
// Changes: in one step. Which pieces belong together (touching in the assembly, across plates)
// Changes: and where the result goes (the place of its biggest piece) are Mica's own. Original Rust.

//! Assemble: the pieces of a Bambu Studio / OrcaSlicer project, put together where the
//! project's assembly view has them, as one object with a part per piece (each keeping its
//! tool). See `docs/assembly.md`.
//!
//! A piece knows its assembly placement as `Object::assembly`: the transform from its mesh
//! coordinates to the assembly's, taken from the file at load (`from_source`) and written
//! back when an Orca project is saved (`saved`).

use crate::app::App;
use crate::scene::{self, Object};
use glam::{Mat4, Vec3};
use mica_core::threemf::{PartKind, Transform};
use std::sync::Arc;

/// Pieces whose assembly boxes are this close (mm) belong together.
const TOUCH: f32 = 0.5;

fn to_mat4(t: Transform) -> Mat4 {
    let r = t.0;
    Mat4::from_cols_array_2d(&std::array::from_fn(|c| {
        std::array::from_fn(|k| {
            if k < 3 {
                r[k][c] as f32
            } else {
                f32::from(u8::from(c == 3))
            }
        })
    }))
}

/// A loaded piece's assembly placement: `A · B⁻¹` for the instance's assembly transform `A`
/// and its build transform `B` (the mesh was placed by `B`).
pub fn from_source(
    source: Option<&(Arc<mica_core::threemf::Object>, Transform)>,
    instance: usize,
) -> Option<Mat4> {
    let (object, build) = source?;
    let a = object.instances.get(instance)?.assembly?;
    Some(to_mat4(a.compose(build.inverse()?)))
}

/// The assembly transform to save for `o` with the instance transform `saved` (object
/// coordinates of the saved file → bed, shifted by the plate grid's `origin`):
/// `assembly · G⁻¹ · T(−origin) · saved`, with `G` the object's placement.
pub fn saved(o: &Object, saved: Transform, origin: [f64; 2]) -> Option<Transform> {
    let m = scene::to_threemf(o.assembly?);
    let g = scene::to_threemf(o.transform()).inverse()?;
    let mut back = Transform::IDENTITY;
    back.0[0][3] = -origin[0];
    back.0[1][3] = -origin[1];
    Some(m.compose(g).compose(back).compose(saved))
}

/// The piece's box in the assembly.
fn assembled_bounds(o: &Object) -> Option<(Vec3, Vec3)> {
    let m = o.assembly?;
    let (lo, hi) = o.local_bounds;
    let (lo, hi) = (Vec3::from(lo), Vec3::from(hi));
    let mut out = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for i in 0..8 {
        let c = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        let p = m.transform_point3(c);
        out = (out.0.min(p), out.1.max(p));
    }
    Some(out)
}

/// Groups of pieces (indices into `boxes`) that touch in the assembly, each in input order;
/// pieces without a box are left out.
pub fn groups(boxes: &[Option<(Vec3, Vec3)>]) -> Vec<Vec<usize>> {
    let n = boxes.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for a in 0..n {
        for b in a + 1..n {
            let (Some(x), Some(y)) = (boxes[a], boxes[b]) else {
                continue;
            };
            let apart = (x.0 - y.1).max(y.0 - x.1);
            if apart.max_element() <= TOUCH {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[ra.max(rb)] = ra.min(rb);
            }
        }
    }
    let mut out: Vec<Vec<usize>> = vec![];
    let mut at = vec![usize::MAX; n];
    for i in (0..n).filter(|&i| boxes[i].is_some()) {
        let r = root(&mut parent, i);
        if at[r] == usize::MAX {
            at[r] = out.len();
            out.push(vec![]);
        }
        out[at[r]].push(i);
    }
    out
}

fn stem(name: &str) -> String {
    std::path::Path::new(name)
        .file_stem()
        .map_or(name.to_string(), |s| s.to_string_lossy().into_owned())
}

/// A piece's name as a part's: without the model file's extension that Bambu Studio and Orca
/// keep in object names (`Dale R01.stl_5` → `Dale R01 · 5`, `Hat.STL` → `Hat`).
pub fn tidy_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    for ext in [".stl", ".obj", ".3mf", ".step", ".stp", ".amf"] {
        if let Some(at) = lower.rfind(ext) {
            let (stem, rest) = (&name[..at], &name[at + ext.len()..]);
            if rest.is_empty() {
                return stem.trim_end().to_string();
            }
            if let Some(n) = rest.strip_prefix('_')
                && !n.is_empty()
                && n.chars().all(|c| c.is_ascii_digit())
            {
                return format!("{} · {n}", stem.trim_end());
            }
        }
    }
    name.to_string()
}

/// The pieces as one object in assembly coordinates (position zero), the first piece's
/// settings first (Orca's merge). The first piece is the object's body (its model parts, tools
/// and painting as they were); every other model part of every other piece becomes a part of
/// it (a model volume) that can be selected and moved on its own, printing with its piece's
/// tool. The pieces' modifiers, negative and support volumes come along. Height ranges, a
/// variable layer height, brim ears, the other pieces' painting (say painted supports for
/// printing them flat) and the assembly placement do not carry over (their frames or meshes were the pieces'). The second value says what was
/// dropped.
pub fn combine(pieces: &[&Object]) -> (Object, Vec<&'static str>) {
    let first = pieces[0];
    let body_m = first.assembly.unwrap_or(Mat4::IDENTITY);
    let mut dropped = vec![];
    let mut overrides = std::collections::BTreeMap::new();
    let mut volumes = vec![];
    for (k, p) in pieces.iter().enumerate() {
        let m = p.assembly.unwrap_or(Mat4::IDENTITY);
        if k > 0 {
            let tool = p.tools.0[0].map_or(1, |t| t + 1).to_string();
            let parts: Vec<(&mica_core::mesh::TriangleMesh, Option<String>, String)> =
                match &p.region {
                    Some(r) => r
                        .volumes
                        .iter()
                        .filter(|v| v.kind == PartKind::Model)
                        .enumerate()
                        .map(|(j, v)| {
                            let name = match (r.volumes.len() > 1, p.parts.get(j)) {
                                (true, Some((n, _))) => {
                                    format!("{} · {}", tidy_name(&p.name), tidy_name(n))
                                }
                                _ => tidy_name(&p.name),
                            };
                            (&v.mesh, v.config.raw("extruder"), name)
                        })
                        .collect(),
                    None => vec![(&*p.mesh, None, tidy_name(&p.name))],
                };
            for (mesh, own, name) in parts {
                let placed = scene::transform_mesh(mesh, m);
                let (a, b) = placed.bounds();
                let centre = (Vec3::from(a) + Vec3::from(b)) * 0.5;
                let mut v = scene::Volume::new(
                    name,
                    PartKind::Model,
                    scene::transform_mesh(&placed, Mat4::from_translation(-centre)),
                );
                v.position = centre;
                v.overrides
                    .insert("extruder".into(), own.unwrap_or_else(|| tool.clone()));
                volumes.push(v);
            }
            // Parts carry no painting (`Volume`): say which kind the piece loses.
            for kind in p.painting.kinds() {
                use mica_core::painting::PaintKind;
                dropped.push(match kind {
                    PaintKind::Supports => "painted supports",
                    PaintKind::Seam => "painted seams",
                    PaintKind::Material => "colour painting",
                    PaintKind::Fuzzy => "fuzzy skin painting",
                    PaintKind::Texture => "texture painting",
                });
            }
        }
        for v in &p.volumes {
            let mut v = v.fresh();
            let (s, r, t) = (m * v.local_transform()).to_scale_rotation_translation();
            (v.scale, v.rotation, v.position) = (s, r, t);
            volumes.push(v);
        }
        if !p.height_ranges.is_empty() {
            dropped.push("height ranges");
        }
        if !p.layer_profile.is_empty() {
            dropped.push("variable layer height");
        }
        if !p.brim_ears.is_empty() {
            dropped.push("brim ears");
        }
        for (k, v) in &p.overrides {
            overrides.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    dropped.sort();
    dropped.dedup();
    let mut n = Object::from_mesh(
        format!("{} assembly", stem(&first.name)),
        scene::transform_mesh(&first.mesh, body_m),
        first,
    );
    n.parts = first.parts.clone();
    n.region = first.region.as_ref().map(|r| {
        let mut r = (**r).clone();
        for v in &mut r.volumes {
            v.mesh = scene::transform_mesh(&v.mesh, body_m);
        }
        Arc::new(r)
    });
    n.painting = first.painting.clone();
    n.painting_edited = first.painting_edited;
    n.volumes = volumes;
    n.overrides = overrides;
    (n, dropped)
}

/// A model part's own tool (its `extruder`, one based), zero based; `None`: the object's.
pub fn volume_tool(v: &scene::Volume) -> Option<usize> {
    if v.kind != PartKind::Model {
        return None;
    }
    v.overrides
        .get("extruder")
        .and_then(|t| t.trim().parse::<usize>().ok())
        .filter(|&t| t >= 1)
        .map(|t| t - 1)
}

impl App {
    /// Pieces (plate, object id) with an assembly placement, every plate.
    fn assembly_pieces(&self) -> Vec<(usize, u64)> {
        self.plates
            .plates
            .iter()
            .enumerate()
            .flat_map(|(pi, p)| {
                p.objects
                    .iter()
                    .filter(|o| o.assembly.is_some())
                    .map(move |o| (pi, o.id))
            })
            .collect()
    }

    fn piece(&self, (plate, id): (usize, u64)) -> Option<&Object> {
        self.plates
            .plates
            .get(plate)?
            .objects
            .iter()
            .find(|o| o.id == id)
    }

    /// The groups Assemble would put together (each two pieces or more): with two or more
    /// selected pieces, those; with one, its group; with none, every group.
    pub(crate) fn assembly_groups(&self) -> Vec<Vec<(usize, u64)>> {
        let current = self.plates.current;
        let selected: Vec<(usize, u64)> = self
            .selection()
            .iter()
            .filter_map(|&i| self.plates.current().objects.get(i))
            .filter(|o| o.assembly.is_some())
            .map(|o| (current, o.id))
            .collect();
        if selected.len() >= 2 {
            return vec![selected];
        }
        self.all_assembly_groups()
            .into_iter()
            .filter(|g| selected.is_empty() || g.contains(&selected[0]))
            .collect()
    }

    /// Every group of two or more pieces that touch in the assembly, all plates.
    fn all_assembly_groups(&self) -> Vec<Vec<(usize, u64)>> {
        let all = self.assembly_pieces();
        let boxes: Vec<_> = all
            .iter()
            .map(|&k| self.piece(k).and_then(assembled_bounds))
            .collect();
        groups(&boxes)
            .into_iter()
            .map(|g| g.into_iter().map(|i| all[i]).collect::<Vec<_>>())
            .filter(|g| g.len() >= 2)
            .collect()
    }

    /// After opening a project whose pieces can be assembled: a notice that says so, with
    /// Assemble. It stays until used or closed, and goes with the project.
    pub(crate) fn offer_assembly(&mut self) {
        let groups = self.all_assembly_groups();
        let pieces: usize = groups.iter().map(Vec::len).sum();
        if pieces < 2 {
            return;
        }
        let objects = if groups.len() == 1 {
            "one object".to_string()
        } else {
            format!("{} objects", groups.len())
        };
        let mut n = crate::notifications::Notification::new(
            crate::notifications::Level::Info,
            format!("{pieces} pieces can be assembled"),
            format!(
                "This project keeps where its pieces go in the assembled model. Assemble puts \
                 them together as {objects}, each piece a part with its own tool, to print in one go."
            ),
        )
        // Not keyed: keyed notices are state-derived and rebuilt every frame (`sync`).
        .of_project()
        .action("Assemble", crate::notifications::Action::Assemble);
        n.life = None;
        self.notify(n);
    }

    /// Assemble: each group becomes one object in place of its biggest piece (on that piece's
    /// plate), the pieces themselves go. One undo step.
    pub(crate) fn assemble(&mut self) {
        let groups = self.assembly_groups();
        if groups.is_empty() {
            self.status = if self.assembly_pieces().is_empty() {
                "Nothing to assemble: no object has an assembly placement (from a Bambu Studio or OrcaSlicer project)".into()
            } else {
                "Nothing to assemble: no two pieces touch in the project's assembly".into()
            };
            return;
        }
        if let Some(&(p, _)) = groups
            .iter()
            .flatten()
            .find(|&&(p, _)| self.plates.plates[p].locked)
        {
            self.status = format!(
                "Plate {} is locked; unlock it to assemble its pieces",
                p + 1
            );
            return;
        }
        self.record("Assemble");
        let mut next_id = self.next_object_id();
        let mut made = vec![];
        let mut notes: Vec<&str> = vec![];
        let mut pieces_total = 0;
        for group in &groups {
            let mut pieces: Vec<(usize, &Object)> = group
                .iter()
                .filter_map(|&k| Some((k.0, self.piece(k)?)))
                .collect();
            // The biggest piece first: its settings win, the result takes its place.
            pieces.sort_by_key(|a| std::cmp::Reverse(a.1.mesh.faces.len()));
            let Some(&(plate, big)) = pieces.first() else {
                continue;
            };
            let (lo, hi) = big.bounds();
            let at = (lo + hi) * 0.5;
            let (mut n, dropped) = combine(&pieces.iter().map(|p| p.1).collect::<Vec<_>>());
            notes.extend(dropped);
            n.object_id = next_id;
            next_id += 1;
            let (a, b) = n.mesh.bounds();
            let centre = (Vec3::from(a) + Vec3::from(b)) * 0.5;
            n.position = Vec3::new(at.x - centre.x, at.y - centre.y, 0.);
            n.drop_to_bed();
            pieces_total += pieces.len();
            made.push((plate, n));
        }
        let gone: Vec<u64> = groups.iter().flatten().map(|k| k.1).collect();
        let mut touched = std::collections::BTreeSet::new();
        for (pi, p) in self.plates.plates.iter_mut().enumerate() {
            let before = p.objects.len();
            p.objects.retain(|o| !gone.contains(&o.id));
            if p.objects.len() != before {
                touched.insert(pi);
            }
        }
        let target = made.first().map_or(self.plates.current, |m| m.0);
        let mut ids = vec![];
        for (plate, n) in made {
            ids.push(n.id);
            self.plates.plates[plate].objects.push(n);
            touched.insert(plate);
        }
        for p in touched {
            self.plates.plates[p].invalidate();
        }
        if target != self.plates.current {
            self.select_plate(target);
        }
        let indices: Vec<usize> = self
            .plates
            .current()
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| ids.contains(&o.id))
            .map(|(i, _)| i)
            .collect();
        self.select_many(&indices, false);
        // The import's offer is done.
        self.notifications
            .list
            .retain(|n| !n.title.ends_with("pieces can be assembled"));
        self.changed();
        notes.sort();
        notes.dedup();
        // A card, not the hint line: it says what was lost and can be undone; with losses it
        // stays until closed.
        let title = format!(
            "Assembled {pieces_total} pieces into {} {}",
            ids.len(),
            if ids.len() == 1 { "object" } else { "objects" },
        );
        use crate::notifications::{Action, Level, Notification};
        let n = if notes.is_empty() {
            Notification::new(Level::Info, title.clone(), title)
        } else {
            Notification::new(
                Level::Warning,
                title,
                format!("Not carried over: {}.", notes.join(", ")),
            )
        };
        self.notify(n.action("Undo", Action::Undo));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(lo: [f32; 3], hi: [f32; 3]) -> Option<(Vec3, Vec3)> {
        Some((Vec3::from(lo), Vec3::from(hi)))
    }

    #[test]
    fn touching_pieces_group_and_far_ones_do_not() {
        let boxes = [
            b([0., 0., 0.], [10., 10., 10.]),
            None,
            b([10.3, 0., 0.], [20., 10., 10.]),
            b([500., 0., 0.], [510., 10., 10.]),
            b([510.2, 0., 0.], [515., 5., 5.]),
            b([5., 5., 30.], [6., 6., 31.]),
        ];
        assert_eq!(groups(&boxes), vec![vec![0, 2], vec![3, 4], vec![5]]);
    }

    #[test]
    fn placement_maps_the_mesh_to_the_assembly() {
        // Built at x = 100 (B), assembled at z = 50 turned a quarter about Z (A).
        let mut b = Transform::IDENTITY;
        b.0[0][3] = 100.;
        let mut a = Transform::IDENTITY;
        a.0 = [[0., -1., 0., 0.], [1., 0., 0., 0.], [0., 0., 1., 50.]];
        let object = mica_core::threemf::Object {
            height_ranges: vec![],
            layer_height_profile: vec![],
            brim_points: vec![],
            name: "piece".into(),
            source: mica_core::threemf::ResourceId {
                path: "3D/3dmodel.model".into(),
                id: 1,
            },
            parts: vec![],
            instances: vec![mica_core::threemf::Instance {
                transform: b,
                printable: true,
                plate: None,
                assembly: Some(a),
            }],
            settings: Default::default(),
            metadata: Default::default(),
        };
        let m = from_source(Some(&(Arc::new(object), b)), 0).unwrap();
        // The mesh point (101, 0, 0) is object point (1, 0, 0): assembled at (0, 1, 50).
        let p = m.transform_point3(Vec3::new(101., 0., 0.));
        assert!((p - Vec3::new(0., 1., 50.)).length() < 1e-4, "{p}");
    }
}
