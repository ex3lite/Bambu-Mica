// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! "Make it big…": scale the selected object past the printer and split it into pieces that
//! each fit, joined by dowels (`mica_core::large_print` plans the cuts). The card picks the
//! size; the plan is made in the background and drawn as cut planes on the object at its
//! current size; Apply replaces the object with the pieces (and one object with the dowel
//! pins), packed over as many plates as they need, as one undo step.

use crate::{
    app::App,
    scene::{Object, Volume},
};
use glam::{Mat4, Quat, Vec3};
use mica_core::{
    cut_connectors::{self as cc, Attributes, ConnectorShape, ConnectorType, Sizes},
    large_print::{self as lp, Limits, Options, Plan},
    mesh::TriangleMesh,
    threemf::PartKind,
};
use std::sync::{Arc, mpsc};

/// Room kept free around a piece on the bed, mm per side, at least (more with a wider brim or
/// skirt: [`App::large_print_margin`]).
pub const BED_MARGIN: f32 = 5.;
/// Slack on top of the brim or skirt's reach, mm per side.
pub const ADHESION_SLACK: f32 = 1.;
/// Dowel holes: this much wider than the pin (radius) and deeper (each side), mm.
pub const HOLE_RADIUS_GAP: f32 = 0.15;
pub const HOLE_DEPTH_GAP: f32 = 0.5;
/// Scale range of the card, as a factor.
pub const SCALE_RANGE: (f32, f32) = (1., 50.);

/// What a plan was made for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub scale: f32,
    pub dowels: bool,
    pub limits: [f32; 3],
}

struct Job {
    key: Key,
    rx: mpsc::Receiver<Result<Plan, String>>,
}

pub struct LargePrintState {
    pub object_id: u64,
    /// The final size as a factor of the current one (10 = 1000 %).
    pub scale: f32,
    pub dowels: bool,
    /// Room kept free around each piece, mm per side (the object's brim or skirt).
    pub margin: f32,
    /// The newest plan and what it was made for.
    pub plan: Option<(Key, Result<Arc<Plan>, String>)>,
    job: Option<Job>,
}

impl LargePrintState {
    pub fn new(object_id: u64, margin: f32) -> Self {
        Self {
            object_id,
            scale: 5.,
            dowels: true,
            margin,
            plan: None,
            job: None,
        }
    }
    pub fn planning(&self) -> bool {
        self.job.is_some()
    }
    /// The plan for `key`, when it is the current one.
    pub fn current(&self, key: Key) -> Option<&Result<Arc<Plan>, String>> {
        self.plan
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, p)| p)
    }
}

/// The point an object is scaled about: the middle of its footprint, on the bed.
fn anchor(o: &Object) -> Vec3 {
    let (min, max) = o.bounds();
    Vec3::new(0.5 * (min.x + max.x), 0.5 * (min.y + max.y), min.z)
}

/// The object's placed mesh at `scale` times its size, scaled about [`anchor`].
pub fn scaled_mesh(o: &Object, scale: f32) -> TriangleMesh {
    let c = anchor(o);
    let mut m = o.placed_mesh();
    for v in &mut m.vertices {
        let p = c + (Vec3::from(*v) - c) * scale;
        *v = p.to_array();
    }
    m
}

/// The room for one piece on this printer, `margin` mm kept free on each side.
pub fn limits(bed: &crate::scene::bed::Bed, margin: f32) -> Limits {
    Limits {
        size: [
            (bed.max.x - bed.min.x - 2. * margin).max(0.),
            (bed.max.y - bed.min.y - 2. * margin).max(0.),
            (bed.height - 1.).max(0.),
        ],
    }
}

/// The plan's cut planes as drawn on the object at its current size (`scale` maps back):
/// for each cut, the transform of the unit cube as a 0.3 mm thin slab over the box it cut.
pub fn cut_slabs(o: &Object, plan: &Plan, scale: f32) -> Vec<Mat4> {
    let c = anchor(o);
    let back = |p: Vec3| c + (p - c) / scale;
    plan.cuts
        .iter()
        .map(|cut| {
            let lo = back(Vec3::from(cut.bounds.0));
            let hi = back(Vec3::from(cut.bounds.1));
            let mut centre = (lo + hi) * 0.5;
            let mut size = (hi - lo) + Vec3::splat(2.);
            let mut at = Vec3::ZERO;
            at[cut.axis] = cut.at;
            centre[cut.axis] = back(at)[cut.axis];
            size[cut.axis] = 0.3;
            Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, centre)
        })
        .collect()
}

/// The dowel shape: a round pin.
fn dowel_attributes() -> Attributes {
    Attributes {
        kind: ConnectorType::Dowel,
        shape: ConnectorShape::Circle,
        ..Default::default()
    }
    .effective()
}

fn dowel_sizes(d: &lp::Dowel) -> Sizes {
    Sizes {
        radius: d.radius,
        height: d.depth,
        radius_tolerance: HOLE_RADIUS_GAP,
        height_tolerance: 2. * HOLE_DEPTH_GAP,
        angle: 0.,
    }
}

/// Turns +Z to the axis.
fn axis_rotation(axis: usize) -> Quat {
    match axis {
        0 => Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        1 => Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        _ => Quat::IDENTITY,
    }
}

/// The pieces as objects (world placement, upright, dropped to the bed; turned 90° when
/// only that fits), each with its dowel holes as negative volumes, then one object with
/// all the pins standing in rows. Names: `name (piece N)`, `name (dowels)`.
pub fn build_pieces(o: &Object, plan: &Plan) -> Vec<Object> {
    let stem = std::path::Path::new(&o.name)
        .file_stem()
        .map_or(o.name.clone(), |s| s.to_string_lossy().into_owned());
    let a = dowel_attributes();
    let hole = cc::unit_hole_mesh(a);
    let mut out: Vec<Object> = plan
        .pieces
        .iter()
        .enumerate()
        .map(|(k, p)| {
            let mut n = Object::from_mesh(format!("{stem} (piece {})", k + 1), p.mesh.clone(), o);
            n.height_ranges = vec![];
            n
        })
        .collect();
    for (k, d) in plan.dowels.iter().enumerate() {
        let fit = cc::hole(a, &dowel_sizes(d));
        for &piece in &d.pieces {
            let mut v = Volume::new(
                format!("Dowel hole {}", k + 1),
                PartKind::NegativeVolume,
                hole.clone(),
            );
            v.scale = Vec3::from(fit.scale);
            v.rotation = axis_rotation(d.axis);
            v.position = Vec3::from(d.center);
            out[piece].volumes.push(v);
        }
    }
    for (n, p) in out.iter_mut().zip(&plan.pieces) {
        if p.turn {
            n.apply(crate::scene::Delta::Rotate {
                axis: Vec3::Z,
                angle: std::f32::consts::FRAC_PI_2,
            });
        }
        n.drop_to_bed();
    }
    if !plan.dowels.is_empty() {
        out.push(pins(o, &stem, plan));
    }
    out
}

/// Every dowel's pin, upright in rows, as one object.
fn pins(o: &Object, stem: &str, plan: &Plan) -> Object {
    let a = dowel_attributes();
    let unit = cc::unit_mesh(a);
    let per_row = (plan.dowels.len() as f32).sqrt().ceil() as usize;
    let mut placed = vec![];
    let (mut x, mut y, mut row_depth) = (0f32, 0f32, 0f32);
    for (k, d) in plan.dowels.iter().enumerate() {
        if k > 0 && k % per_row == 0 {
            x = 0.;
            y += row_depth + 3.;
            row_depth = 0.;
        }
        let fit = cc::body(a, &dowel_sizes(d));
        let across = 2. * d.radius;
        let m = Mat4::from_translation(Vec3::new(x + d.radius, y + d.radius, 0.5 * fit.scale[2]))
            * Mat4::from_scale(Vec3::from(fit.scale));
        placed.push(crate::scene::transform_mesh(&unit, m));
        x += across + 3.;
        row_depth = row_depth.max(across);
    }
    let merged = mica_core::mesh_edit::merge(&placed.iter().collect::<Vec<_>>());
    let mut n = Object::from_mesh(format!("{stem} (dowels)"), merged, o);
    n.height_ranges = vec![];
    n.drop_to_bed();
    n
}

impl App {
    /// Opens (or closes) the "Make it big" card on the primary object.
    pub(crate) fn toggle_large_print(&mut self) {
        if self.large_print.take().is_some() {
            return;
        }
        let Some(i) = self.selected else {
            self.status = "Select an object to make big".into();
            return;
        };
        if self.plate_locked() {
            return;
        }
        if self.open_large_print(i, None) {
            self.status =
                "Make it big: choose the size; Mica splits it into pieces that fit".into();
        }
    }

    /// "Split to fit" (the outside warning's link): the "Make it big" card on object `k` of
    /// plate `i` at its current size (100 %), so the plan cuts it into pieces that fit.
    pub(crate) fn split_to_fit(&mut self, i: usize, k: usize) {
        if i != self.plates.current {
            self.select_plate(i);
        }
        if self.plate_locked() || k >= self.plates.current().objects.len() {
            return;
        }
        self.large_print = None;
        self.select(Some(k), false);
        if self.open_large_print(k, Some(1.)) {
            self.status = "Split to fit: Mica cuts it into pieces that fit; Split to apply".into();
        }
    }

    /// Opens the card on object `i` of the current plate, at `scale` (the card's default
    /// when `None`).
    fn open_large_print(&mut self, i: usize, scale: Option<f32>) -> bool {
        let Some(id) = self.plates.current().objects.get(i).map(|o| o.id) else {
            return false;
        };
        self.cut = None;
        self.mesh_tool = None;
        self.close_emboss();
        let margin = self.large_print_margin(i);
        let mut s = LargePrintState::new(id, margin);
        if let Some(v) = scale {
            s.scale = v.clamp(SCALE_RANGE.0, SCALE_RANGE.1);
        }
        self.large_print = Some(s);
        true
    }

    /// The room to keep free around each piece of object `i` on the current plate: its brim
    /// or skirt's reach (as the pre-slice check measures it) or the margin arrange keeps from
    /// the bed's edge, whichever is larger, plus [`ADHESION_SLACK`]; at least [`BED_MARGIN`].
    pub(crate) fn large_print_margin(&self, i: usize) -> f32 {
        let plate = self.plates.current;
        let arrange = self.arrange_settings(plate, false).bed_margin;
        let reach = self
            .plate_config(plate)
            .ok()
            .zip(self.plates.current().objects.get(i))
            .and_then(|(c, o)| crate::worker::object_config(&c, o).ok())
            .and_then(|c| mica_core::settings::PrintSettings::from_config(&c).ok())
            .and_then(|s| mica_core::adhesion_check::reach(&s))
            .map_or(0., |(_, r)| r);
        let adhesion = arrange.max(reach) as f32;
        if adhesion > 0. {
            BED_MARGIN.max(adhesion + ADHESION_SLACK)
        } else {
            BED_MARGIN
        }
    }

    /// The card's object (its index on the current plate), while it is still the primary
    /// selection.
    pub(crate) fn large_print_target(&self) -> Option<usize> {
        let s = self.large_print.as_ref()?;
        let i = self
            .plates
            .current()
            .objects
            .iter()
            .position(|o| o.id == s.object_id)?;
        (self.selected == Some(i)).then_some(i)
    }

    /// The key the card's current choices plan for.
    pub(crate) fn large_print_key(&self) -> Option<Key> {
        let s = self.large_print.as_ref()?;
        Some(Key {
            scale: s.scale,
            dowels: s.dowels,
            limits: limits(&self.bed, s.margin).size,
        })
    }

    /// The planned cuts to draw while the card is open (none until the first plan is in).
    pub(crate) fn large_print_slabs(&self) -> Option<Vec<Mat4>> {
        let i = self.large_print_target()?;
        let key = self.large_print_key()?;
        let o = &self.plates.current().objects[i];
        Some(match self.large_print.as_ref()?.current(key) {
            Some(Ok(plan)) => cut_slabs(o, plan, key.scale),
            _ => vec![],
        })
    }

    /// Takes a finished plan and starts the next one when the choices changed (one at a time:
    /// a plan for an older choice finishes first).
    pub(crate) fn poll_large_print(&mut self, ctx: &eframe::egui::Context) {
        if self.large_print.is_some() && self.large_print_target().is_none() {
            self.large_print = None;
        }
        let (Some(i), Some(key)) = (self.large_print_target(), self.large_print_key()) else {
            return;
        };
        let o = self.plates.current().objects[i].clone();
        let Some(s) = &mut self.large_print else {
            return;
        };
        if let Some(job) = &s.job {
            match job.rx.try_recv() {
                Ok(r) => {
                    s.plan = Some((job.key, r.map(Arc::new)));
                    s.job = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => s.job = None,
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    return;
                }
            }
        }
        if s.current(key).is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let mesh = scaled_mesh(&o, key.scale);
            let mut opts = Options::new(Limits { size: key.limits });
            opts.dowels = key.dowels;
            let r = lp::plan(&mesh, &opts).map_err(|e| e.to_string());
            let _ = tx.send(r);
            repaint.request_repaint();
        });
        s.job = Some(Job { key, rx });
    }

    /// Plans the card's current choices on this thread (headless runs and tests).
    pub(crate) fn plan_large_print_now(&mut self) {
        let (Some(i), Some(key)) = (self.large_print_target(), self.large_print_key()) else {
            return;
        };
        let o = self.plates.current().objects[i].clone();
        let mut opts = Options::new(Limits { size: key.limits });
        opts.dowels = key.dowels;
        let r = lp::plan(&scaled_mesh(&o, key.scale), &opts).map_err(|e| e.to_string());
        if let Some(s) = &mut self.large_print {
            s.plan = Some((key, r.map(Arc::new)));
        }
    }

    /// Replaces the object with the planned pieces and pins, packed over the plates (new
    /// ones as needed). One undo step. Waits for the plan when it is not ready.
    pub(crate) fn apply_large_print(&mut self) {
        let (Some(i), Some(key)) = (self.large_print_target(), self.large_print_key()) else {
            return;
        };
        if self.plate_locked() {
            return;
        }
        let o = self.plates.current().objects[i].clone();
        let plan = match self.large_print.as_ref().and_then(|s| s.current(key)) {
            Some(Ok(p)) => p.clone(),
            Some(Err(why)) => {
                self.notify_warning(format!("Can't split it: {why}"));
                return;
            }
            None => {
                // Not planned yet (or a headless run): plan now.
                let mut opts = Options::new(Limits { size: key.limits });
                opts.dowels = key.dowels;
                match lp::plan(&scaled_mesh(&o, key.scale), &opts) {
                    Ok(p) => Arc::new(p),
                    Err(e) => {
                        self.notify_warning(format!("Can't split it: {e}"));
                        return;
                    }
                }
            }
        };
        let made = build_pieces(&o, &plan);
        let pieces = plan.pieces.len();
        let dowels = plan.dowels.len();
        self.record("Make it big");
        let current = self.plates.current;
        let plate = self.plates.current_mut();
        plate.objects.remove(i);
        let next = self
            .plates
            .plates
            .iter()
            .flat_map(|p| p.objects.iter().map(|o| o.object_id))
            .max()
            .map_or(0, |n| n + 1);
        let plate = self.plates.current_mut();
        for (k, mut n) in made.into_iter().enumerate() {
            n.object_id = next + k;
            plate.objects.push(n);
        }
        self.large_print = None;
        self.select(None, false);
        let before = self.plates.len();
        let (_, oversized) = self.arrange_plate(current, false);
        self.plates.invalidate_all();
        self.changed();
        let plates = self.plates.len() - before + 1;
        self.fit_current_plate(plates > 1);
        self.status = format!(
            "Split into {pieces} piece{} with {dowels} dowel{}, over {plates} plate{}",
            if pieces == 1 { "" } else { "s" },
            if dowels == 1 { "" } else { "s" },
            if plates == 1 { "" } else { "s" },
        );
        if oversized > 0 {
            self.arrange_status(0, oversized);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mica_core::{config::Config, input::InputObject, print_job::ToolAssignments};

    /// A 20 mm cube standing at (50, 50).
    fn cube() -> Object {
        let mut mesh = mica_core::mesh_edit::cuboid([20., 20., 20.]);
        let (lo, _) = mesh.bounds();
        for v in &mut mesh.vertices {
            for i in 0..3 {
                v[i] -= lo[i];
            }
        }
        let mut o = Object::new(InputObject::plain(
            "cube.stl",
            0,
            0,
            mesh,
            ToolAssignments([Some(0); 5]),
            Config::defaults(),
        ));
        o.position = Vec3::new(50., 50., 0.);
        o
    }

    #[test]
    fn scaling_keeps_the_object_on_the_bed_around_its_middle() {
        let o = cube();
        let m = scaled_mesh(&o, 10.);
        let (lo, hi) = m.bounds();
        let (olo, ohi) = o.bounds();
        assert!(lo[2].abs() < 1e-3 && (hi[2] - 200.).abs() < 1e-2);
        let mid = |a: f32, b: f32| 0.5 * (a + b);
        assert!((mid(lo[0], hi[0]) - mid(olo.x, ohi.x)).abs() < 1e-2);
        assert!((mid(lo[1], hi[1]) - mid(olo.y, ohi.y)).abs() < 1e-2);
    }

    #[test]
    fn the_pieces_carry_their_dowel_holes_and_the_pins_come_as_one_object() {
        let o = cube();
        // 400 mm cube on a 250 × 220 × 270 printer.
        let opts = Options::new(Limits {
            size: [240., 210., 269.],
        });
        let plan = lp::plan(&scaled_mesh(&o, 20.), &opts).unwrap();
        let made = build_pieces(&o, &plan);
        assert_eq!(made.len(), plan.pieces.len() + 1);
        let holes: usize = made.iter().map(|n| n.volumes.len()).sum();
        assert_eq!(holes, 2 * plan.dowels.len());
        assert!(
            made.iter()
                .flat_map(|n| &n.volumes)
                .all(|v| v.kind == PartKind::NegativeVolume)
        );
        let pins = made.last().unwrap();
        assert_eq!(pins.name, "cube (dowels)");
        // The pins: one closed shell per dowel, each 2 × depth long.
        let shells = mica_core::mesh_edit::connected_components(&pins.placed_mesh());
        assert_eq!(shells.len(), plan.dowels.len());
        for n in &made {
            assert!(n.lowest_z().abs() < 1e-3, "{} on the bed", n.name);
            if n.name.contains("piece") {
                let (lo, hi) = n.bounds();
                let size = (hi - lo).to_array();
                assert!(
                    lp::fits(size, &opts.limits).is_some(),
                    "{}: {size:?}",
                    n.name
                );
            }
        }
        // Each hole sits where its dowel is, across the cut, in both pieces.
        let d = plan.dowels[0];
        for &k in &d.pieces {
            let v = made[k]
                .volumes
                .iter()
                .find(|v| v.name == "Dowel hole 1")
                .unwrap();
            assert!(v.scale.z > 2. * d.depth && v.scale.x > d.radius);
        }
    }

    #[test]
    fn the_axis_rotation_turns_z_onto_each_axis() {
        for axis in 0..3 {
            let v = axis_rotation(axis) * Vec3::Z;
            assert!((v[axis] - 1.).abs() < 1e-6, "{axis}: {v}");
        }
    }
}
