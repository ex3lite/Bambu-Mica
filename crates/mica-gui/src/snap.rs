// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original
// Idea: OrcaSlicer's / Bambu Studio's Assemble tool, "Face and face assembly"
// (orca src/slic3r/GUI/Gizmos/GLGizmoAssembly.cpp): pick two flat faces, the second piece moves
// onto the first. No code is taken; the flat-region search and the placement are Mica's own.

//! Snap to face: click a flat face of the piece to move, then the flat face it goes against;
//! the piece turns so the two faces meet face to face, centred on each other. The piece is a
//! part of an object (an assembled piece, a dropped part) or a whole object; a whole object, or
//! a part snapped onto another object, becomes a part of the object it snaps to (an object on
//! its own always rests on the bed, a part can sit anywhere). The turn about the shared axis,
//! the one thing two faces leave open, is the one where the faces' outlines match best (the two
//! sides of a cut have the same outline); the notice's quarter turns change it. After the first
//! click the face it most likely goes against (the free face of another piece with the same
//! outline, [`find_mate`]) is lit, and Enter snaps there. See `docs/assembly.md`.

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
    /// The clicked triangle (its index in the body's or the part's mesh).
    pub seed: usize,
}

impl Face {
    fn same_piece(&self, other: &Face) -> bool {
        self.object == other.object && self.volume == other.volume
    }
}

/// Corner adjacency of a mesh (vertices merged by position), cached per mesh: faces that share
/// a corner, not only an edge, so a flat side with T-junctions (a corner on a neighbour's
/// edge, common in sculpted exports) is still one region.
pub struct Adjacency {
    /// For each face, the faces sharing one of its corners.
    neighbours: Vec<Vec<u32>>,
}

impl Adjacency {
    pub fn new(mesh: &TriangleMesh) -> Self {
        let key = |i: u32| {
            let v = mesh.vertices[i as usize];
            v.map(|c| (c * 1e4).round() as i64)
        };
        let mut corners: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
        for (f, face) in mesh.faces.iter().enumerate() {
            for &i in face {
                corners.entry(key(i)).or_default().push(f as u32);
            }
        }
        let neighbours = mesh
            .faces
            .iter()
            .enumerate()
            .map(|(f, face)| {
                let mut n: Vec<u32> = face
                    .iter()
                    .flat_map(|&i| corners[&key(i)].iter().copied())
                    .filter(|&g| g as usize != f)
                    .collect();
                n.sort_unstable();
                n.dedup();
                n
            })
            .collect();
        Self { neighbours }
    }
}

/// A flat region of a mesh in its own coordinates (see [`Cache::regions`]).
pub struct LocalRegion {
    seed: usize,
    triangles: Vec<[Vec3; 3]>,
}

impl LocalRegion {
    /// The region placed by `m` as a face of `object` (and its part `volume`).
    fn placed(&self, m: Mat4, object: u64, volume: Option<u64>) -> Face {
        let flip = m.determinant() < 0.;
        let triangles: Vec<[Vec3; 3]> = self
            .triangles
            .iter()
            .map(|t| t.map(|p| m.transform_point3(p)))
            .collect();
        let (mut sum, mut centre, mut normal) = (0f32, Vec3::ZERO, Vec3::ZERO);
        for t in &triangles {
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            let n = if flip { -n } else { n };
            let a = n.length() * 0.5;
            sum += a;
            centre += (t[0] + t[1] + t[2]) / 3. * a;
            normal += n;
        }
        Face {
            object,
            volume,
            normal: normal.normalize_or_zero(),
            centre: if sum > 0. { centre / sum } else { Vec3::ZERO },
            triangles: Arc::new(triangles),
            seed: self.seed,
        }
    }
}

/// Flat regions smaller than this (mm²) are not offered as matches, and a click on one picks
/// nothing: on a sculpted surface every triangle is its own "flat region", and snapping one
/// of those turns the piece at random. The tool tints the regions that are large enough.
const MIN_MATCH_AREA: f32 = 5.;

/// Whether `f` is large enough to snap with (see [`MIN_MATCH_AREA`]).
pub fn pickable(f: &Face) -> bool {
    area(&f.triangles) >= MIN_MATCH_AREA
}

/// The area of a picked face, mm².
pub fn face_area(f: &Face) -> f32 {
    area(&f.triangles)
}

/// Every flat region large enough to snap with ([`pickable`]) of the objects' bodies and
/// model parts, placed in the world. The tool tints these while it is on.
pub fn flat_faces(objects: &[Object], cache: &mut Cache) -> Vec<Face> {
    let mut faces: Vec<Face> = vec![];
    for o in objects {
        let mut pieces = vec![(&o.mesh, o.transform(), None)];
        for v in o.volumes.iter().filter(|v| v.kind == PartKind::Model) {
            pieces.push((&v.mesh, o.volume_transform(v), Some(v.id)));
        }
        for (mesh, m, volume) in pieces {
            for r in cache.regions(mesh).iter() {
                faces.push(r.placed(m, o.id, volume));
            }
        }
    }
    faces
}

/// Adjacency and flat regions per mesh (by its `Arc`), kept while the mesh lives in the scene.
#[derive(Default)]
pub struct Cache {
    entries: HashMap<usize, (Arc<TriangleMesh>, Arc<Adjacency>)>,
    regions: HashMap<usize, (Arc<TriangleMesh>, Arc<Vec<LocalRegion>>)>,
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
    /// Every flat region of `mesh` of at least [`MIN_MATCH_AREA`], in its own coordinates.
    fn regions(&mut self, mesh: &Arc<TriangleMesh>) -> Arc<Vec<LocalRegion>> {
        let key = Arc::as_ptr(mesh) as usize;
        if let Some((m, r)) = self.regions.get(&key)
            && Arc::ptr_eq(m, mesh)
        {
            return r.clone();
        }
        let adjacency = self.get(mesh);
        let mut seen = vec![false; mesh.faces.len()];
        let mut out = vec![];
        for f in 0..mesh.faces.len() {
            if !seen[f] {
                let r = flood(mesh, &adjacency, Mat4::IDENTITY, f, &mut seen);
                if r.area >= MIN_MATCH_AREA {
                    out.push(LocalRegion {
                        seed: f,
                        triangles: r.triangles,
                    });
                }
            }
        }
        let out = Arc::new(out);
        self.regions.insert(key, (mesh.clone(), out.clone()));
        out
    }
    /// Drops meshes no longer in `objects`.
    pub fn retain(&mut self, objects: &[Object]) {
        let live = |m: &Arc<TriangleMesh>| {
            objects.iter().any(|o| {
                Arc::ptr_eq(&o.mesh, m) || o.volumes.iter().any(|v| Arc::ptr_eq(&v.mesh, m))
            })
        };
        self.entries.retain(|_, (m, _)| live(m));
        self.regions.retain(|_, (m, _)| live(m));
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
    let mut seen = vec![false; mesh.faces.len()];
    let r = flood(mesh, adjacency, m, face, &mut seen);
    (r.normal, r.centre, r.triangles)
}

/// A flat region found by [`flood`].
struct Region {
    normal: Vec3,
    centre: Vec3,
    area: f32,
    triangles: Vec<[Vec3; 3]>,
}

/// The flat region around `face` (see [`flat_region`]); marks its faces in `seen`, which the
/// flood does not cross, so one buffer walks every region of a mesh once ([`Cache::regions`]).
fn flood(
    mesh: &TriangleMesh,
    adjacency: &Adjacency,
    m: Mat4,
    face: usize,
    seen: &mut [bool],
) -> Region {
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
    Region {
        normal: normal.normalize_or(n0),
        centre: if area > 0. { centre / area } else { seed[0] },
        area,
        triangles: tris,
    }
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
        seed: f,
    })
}

fn area(triangles: &[[Vec3; 3]]) -> f32 {
    triangles
        .iter()
        .map(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5)
        .sum()
}

/// Points along a flat region's outline (the edges only one of its triangles has), relative to
/// `centre`; every corner when the region has no open edge.
fn outline(triangles: &[[Vec3; 3]], centre: Vec3) -> Vec<Vec3> {
    let key = |p: Vec3| (p * 1000.).round().as_ivec3();
    let mut edges: HashMap<(glam::IVec3, glam::IVec3), (Vec3, Vec3, u32)> = HashMap::new();
    for t in triangles {
        for k in 0..3 {
            let (p, q) = (t[k], t[(k + 1) % 3]);
            let (kp, kq) = (key(p), key(q));
            let id = if (kp.x, kp.y, kp.z) <= (kq.x, kq.y, kq.z) {
                (kp, kq)
            } else {
                (kq, kp)
            };
            edges.entry(id).or_insert((p, q, 0)).2 += 1;
        }
    }
    let open: Vec<(Vec3, Vec3)> = edges
        .values()
        .filter(|e| e.2 == 1)
        .map(|e| (e.0, e.1))
        .collect();
    let mut out = vec![];
    if open.is_empty() {
        out.extend(triangles.iter().flatten().map(|p| *p - centre));
    }
    // About 400 points along the outline, at least its corners.
    let length: f32 = open.iter().map(|(p, q)| p.distance(*q)).sum();
    let step = (length / 400.).max(1e-3);
    for (p, q) in open {
        let n = (p.distance(q) / step).ceil().max(1.) as usize;
        out.extend((0..n).map(|i| p.lerp(q, i as f32 / n as f32) - centre));
    }
    out
}

/// The turn (radians) about `axis` that best lays outline `a` onto outline `b` (both about
/// their centres, in the plane across `axis`): the smallest mean distance from each point of
/// `a` to the nearest of `b`, searched in 2° steps, then refined to 0.1°.
fn best_turn(a: &[Vec3], b: &[Vec3], axis: Vec3) -> (f32, f32) {
    if a.is_empty() || b.is_empty() {
        return (0., f32::INFINITY);
    }
    // At most ~200 points each: the search stays a few milliseconds.
    let thin = |v: &[Vec3]| -> Vec<Vec3> {
        let k = v.len().div_ceil(200);
        v.iter().step_by(k).copied().collect()
    };
    let (a, b) = (thin(a), thin(b));
    let cost = |angle: f32| -> f32 {
        let r = Quat::from_axis_angle(axis, angle);
        a.iter()
            .map(|p| {
                let p = r * *p;
                b.iter()
                    .map(|q| p.distance_squared(*q))
                    .fold(f32::INFINITY, f32::min)
                    .sqrt()
            })
            .sum::<f32>()
    };
    let search = |from: f32, to: f32, step: f32, best: (f32, f32)| {
        let mut best = best;
        let mut t = from;
        while t <= to {
            let c = cost(t);
            if c < best.1 {
                best = (t, c);
            }
            t += step;
        }
        best
    };
    let coarse = search(0., 358f32.to_radians(), 2f32.to_radians(), (0., cost(0.)));
    let (angle, total) = search(
        coarse.0 - 2f32.to_radians(),
        coarse.0 + 2f32.to_radians(),
        0.1f32.to_radians(),
        coarse,
    );
    (angle, total / a.len() as f32)
}

/// [`snap_transform`] turned about the shared axis so the faces' outlines match best.
pub fn fitted_transform(a: &Face, b: &Face) -> Mat4 {
    fit(a, b).0
}

/// [`fitted_transform`] and how well the outlines then match: the mean distance (mm) from a
/// point of `a`'s outline to the nearest of `b`'s.
fn fit(a: &Face, b: &Face) -> (Mat4, f32) {
    let s = snap_transform(a, b);
    let r = Quat::from_rotation_arc(a.normal, -b.normal);
    let pa: Vec<Vec3> = outline(&a.triangles, a.centre)
        .into_iter()
        .map(|p| r * p)
        .collect();
    let pb = outline(&b.triangles, b.centre);
    let (turn, error) = best_turn(&pa, &pb, b.normal);
    let m = Mat4::from_translation(b.centre)
        * Mat4::from_axis_angle(b.normal, turn)
        * Mat4::from_translation(-b.centre)
        * s;
    (m, error)
}

/// A face whose outline matches within this mean distance (mm) is a match.
const MATCH: f32 = 0.5;
/// Faces smaller than this (mm²) get no suggested match.
const MIN_FACE_FOR_MATCH: f32 = 10.;

/// The face `a` most likely goes against: a free flat face of another piece (one no other
/// piece already sits on) of a similar area whose outline matches `a`'s best. The two sides
/// of a cut share their outline, so this finds the socket a split piece came out of.
pub fn find_mate(objects: &[Object], cache: &mut Cache, a: &Face) -> Option<Face> {
    let faces = flat_faces(objects, cache);
    let area_a = area(&a.triangles);
    // A small facet's outline matches too many others to mean anything.
    if area_a < MIN_FACE_FOR_MATCH {
        return None;
    }
    // Taken: another piece's face lies on it, opposite.
    let taken = |f: &Face| {
        faces.iter().any(|g| {
            !g.same_piece(f) && g.centre.distance(f.centre) < 0.3 && g.normal.dot(f.normal) < -0.98
        })
    };
    let mut best: Option<(f32, &Face)> = None;
    for b in &faces {
        if b.same_piece(a) {
            continue;
        }
        let ratio = area(&b.triangles) / area_a;
        if !(0.5..=2.).contains(&ratio) || taken(b) {
            continue;
        }
        let (_, error) = fit(a, b);
        if error > MATCH {
            continue;
        }
        let score = error * (1. + ratio.ln().abs());
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, b));
        }
    }
    best.map(|(_, f)| f.clone())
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

/// The name of the piece a face is on: its part's, else its object's.
fn piece_name(objects: &[Object], f: &Face) -> Option<String> {
    let o = objects.iter().find(|o| o.id == f.object)?;
    Some(match f.volume.and_then(|v| o.volume(v)) {
        Some(v) => v.name.clone(),
        None => crate::panels::tree::short_name(&o.name),
    })
}

/// What the Snap to face card shows: step ① (the face to move) and step ② (where it goes),
/// as plain lines, so it can be tested without widgets.
pub(crate) fn card_lines(
    objects: &[Object],
    first: Option<&Face>,
    mate: Option<&Face>,
) -> (String, String) {
    let one = match first {
        Some(f) => format!(
            "{} · {:.0} mm²",
            piece_name(objects, f).unwrap_or_else(|| "Face".into()),
            face_area(f)
        ),
        None => "Click a tinted flat face of the piece to move".into(),
    };
    let two = match (first, mate) {
        (None, _) => "Then the face it goes against".into(),
        (Some(_), Some(m)) => format!(
            "Click one, or snap onto the lit match on {}",
            piece_name(objects, m).unwrap_or_else(|| "another piece".into())
        ),
        (Some(_), None) => "Click the face it goes against (no match found)".into(),
    };
    (one, two)
}

impl App {
    /// The tool card while Snap to face is on (in place of the Move card): the two steps,
    /// Redo for the first face, Snap here for the suggested match, and a close button.
    pub(crate) fn snap_card(&mut self, ctx: &eframe::egui::Context) {
        use crate::panels::widgets;
        use crate::theme;
        use eframe::egui;
        let first = self.viewport.snap_first.clone();
        let mate = self.viewport.snap_match.clone();
        let (one, two) = card_lines(
            &self.plates.current().objects,
            first.as_ref(),
            mate.as_ref(),
        );
        let (mut close, mut redo, mut go) = (false, false, false);
        let width = 300.;
        egui::Area::new(egui::Id::unique("snap-card"))
            .order(egui::Order::Middle)
            .fixed_pos(self.viewport_rect.right_top() + egui::vec2(-14. - width, 14.))
            .show(ctx, |ui| {
                let p = theme::of(ui);
                theme::overlay_frame(ui)
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(width - 24.);
                        ui.spacing_mut().item_spacing = egui::vec2(6., 6.);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(widgets::spaced_upper("Snap to face"))
                                    .font(theme::semibold(11.))
                                    .color(p.muted),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if widgets::icon_button(
                                        ui,
                                        widgets::Glyph::Close,
                                        "Leave Snap to face (Esc)",
                                        true,
                                    )
                                    .clicked()
                                    {
                                        close = true;
                                    }
                                },
                            );
                        });
                        let step =
                            |ui: &mut egui::Ui, n: &str, title: &str, text: &str, on: bool| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!("{n} {title}"))
                                            .font(theme::medium(12.))
                                            .color(if on { p.text } else { p.muted }),
                                    );
                                });
                                ui.label(
                                    egui::RichText::new(text)
                                        .font(theme::sans(12.))
                                        .color(if on { p.label } else { p.muted }),
                                );
                            };
                        step(ui, "①", "Face to move", &one, first.is_none());
                        if first.is_some()
                            && widgets::styled_button(ui, "Pick again", true, false, 24.)
                                .on_hover_text("Pick another face to move (Esc)")
                                .clicked()
                        {
                            redo = true;
                        }
                        step(ui, "②", "Face it goes against", &two, first.is_some());
                        if mate.is_some()
                            && widgets::styled_button(ui, "Snap here  ⏎", true, true, 26.)
                                .on_hover_text("Snap onto the lit match (Enter)")
                                .clicked()
                        {
                            go = true;
                        }
                        ui.label(
                            egui::RichText::new(
                                "Tinted: flat faces you can pick. Curved areas can't be snapped.",
                            )
                            .font(theme::sans(11.))
                            .color(p.muted),
                        );
                    });
            });
        if close {
            self.viewport.snap = false;
            self.viewport.snap_first = None;
            self.viewport.snap_match = None;
        } else if redo {
            self.viewport.snap_first = None;
            self.viewport.snap_match = None;
        } else if go && let (Some(a), Some(b)) = (first, mate) {
            self.viewport.snap = false;
            self.viewport.snap_first = None;
            self.viewport.snap_match = None;
            self.snap(a, b);
            self.end_gesture();
        }
    }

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
        for f in [&mut a, &mut b] {
            f.centre -= offset;
            f.triangles = Arc::new(f.triangles.iter().map(|t| t.map(|p| p - offset)).collect());
        }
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
        let s = fitted_transform(&a, &b);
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
            "The part sits face to face, turned so the outlines match best. Turn it in quarter turns if it is still the wrong way round; move it like any part.",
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

    /// The two sides of a cut: the same lopsided outline, one piece turned and moved away.
    /// The snap lays the outlines onto each other, not just the centres.
    #[test]
    fn the_snap_turns_the_piece_so_the_outlines_match() {
        // An L in the plane z = 0, facing +z (the face it goes against).
        let l = [
            [0., 0.],
            [30., 0.],
            [30., 8.],
            [8., 8.],
            [8., 20.],
            [0., 20.],
        ]
        .map(|[x, y]| Vec3::new(x, y, 0.));
        let tris = |p: &[Vec3; 6]| {
            vec![
                [p[0], p[1], p[2]],
                [p[0], p[2], p[3]],
                [p[0], p[3], p[4]],
                [p[0], p[4], p[5]],
            ]
        };
        let face = |tris: Vec<[Vec3; 3]>| {
            let (mut area, mut centre) = (0., Vec3::ZERO);
            for t in &tris {
                let a = (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5;
                area += a;
                centre += (t[0] + t[1] + t[2]) / 3. * a;
            }
            let n = (tris[0][1] - tris[0][0])
                .cross(tris[0][2] - tris[0][0])
                .normalize();
            Face {
                object: 0,
                volume: None,
                normal: n,
                centre: centre / area,
                triangles: Arc::new(tris),
                seed: 0,
            }
        };
        let b = face(tris(&l));
        // The other side of the cut: the same L facing -z (reversed winding), then the piece
        // turned and moved away.
        let pose = Mat4::from_translation(Vec3::new(50., -20., 30.))
            * Mat4::from_rotation_y(0.4)
            * Mat4::from_rotation_z(1.1);
        let other: Vec<[Vec3; 3]> = tris(&l)
            .into_iter()
            .map(|[p, q, r]| [p, r, q].map(|v| pose.transform_point3(v)))
            .collect();
        let a = face(other);
        let s = fitted_transform(&a, &b);
        for t in a.triangles.iter() {
            for p in t {
                let q = s.transform_point3(*p);
                let d = l
                    .iter()
                    .map(|c| c.distance(q))
                    .fold(f32::INFINITY, f32::min);
                assert!(d < 0.05, "corner {q} is {d} mm from the L's corners");
            }
        }
    }

    #[test]
    fn snapping_puts_the_faces_together_opposite() {
        let face = |normal: Vec3, centre: Vec3| Face {
            object: 0,
            volume: None,
            normal,
            centre,
            triangles: Arc::new(vec![]),
            seed: 0,
        };
        // A face pointing +x at (5, 0, 0) onto one pointing +z at (0, 0, 20).
        let a = face(Vec3::X, Vec3::new(5., 0., 0.));
        let b = face(Vec3::Z, Vec3::new(0., 0., 20.));
        let s = snap_transform(&a, &b);
        assert!((s.transform_point3(a.centre) - b.centre).length() < 1e-5);
        assert!((s.transform_vector3(a.normal) + b.normal).length() < 1e-5);
    }

    /// A sphere's facets are each their own tiny "flat face": none can be picked or is
    /// tinted. A box's sides can, and are.
    #[test]
    fn only_real_flat_faces_are_offered() {
        let ball = Object::new(mica_core::input::InputObject::plain(
            "ball",
            0,
            0,
            mica_core::mesh_edit::sphere(10., 24, 48),
            mica_core::print_job::ToolAssignments([Some(0); 5]),
            mica_core::config::Config::defaults(),
        ));
        let block = Object::new(mica_core::input::InputObject::plain(
            "block",
            1,
            0,
            mica_core::mesh_edit::cuboid([20., 20., 20.]),
            mica_core::print_job::ToolAssignments([Some(0); 5]),
            mica_core::config::Config::defaults(),
        ));
        let mut cache = Cache::default();
        assert!(flat_faces(std::slice::from_ref(&ball), &mut cache).is_empty());
        let sides = flat_faces(std::slice::from_ref(&block), &mut cache);
        assert_eq!(sides.len(), 6);
        assert!(sides.iter().all(pickable));
        assert!(sides.iter().all(|f| (face_area(f) - 400.).abs() < 0.1));
        // A ray straight down onto the ball finds a facet, which is not pickable.
        let objects = [ball];
        let hit = face_under(&objects, &mut cache, Vec3::new(0.3, 0.2, 100.), -Vec3::Z)
            .expect("the ball is hit");
        assert!(!pickable(&hit));
    }
}
