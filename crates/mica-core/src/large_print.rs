// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! Large prints: splitting a model that is bigger than the printer into pieces that each fit,
//! with dowels between them.
//!
//! The split is a tree of straight cuts (a BSP), in the spirit of Chopper (Luo, Baran,
//! Rusinkiewicz and Matusik, "Chopper: Partitioning Models into 3D-Printable Parts", SIGGRAPH
//! Asia 2012): a piece that doesn't fit is cut in two, and each half is split again until every
//! piece fits. This first version only cuts along the X, Y and Z axes and decides each cut on
//! its own (no search over whole plans):
//!
//! - **Which axis**: the one the piece overflows most, after turning it 90° on the bed when
//!   that fits better.
//! - **Where**: a piece `s` long on an axis with room `L` needs `n = ⌈s / L⌉` pieces along it.
//!   The first cut must leave a piece that fits (at most `L` from the start) and a rest that
//!   `n − 1` pieces can cover (at least `s − (n − 1)·L` from the start); inside that window
//!   the cut goes where the model is thinnest (the smallest cross-section, so cuts land on
//!   necks: a wrist, a waist, a stand), with a small pull towards an even split.
//!
//! Dowels are placed afterwards, per pair of pieces that meet on a cut: on the face they
//! share, clear of its edges (which include the later cuts on either side), so no dowel hole
//! crosses another cut.

use crate::{
    cut_connectors::{AUTO_MARGIN, Section},
    mesh::TriangleMesh,
    mesh_cut::{CutPlane, cut_mesh},
};

/// What one piece may measure, mm (the printable box, less a margin for the brim).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub size: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub limits: Limits,
    /// No piece thinner than this along a cut axis (mm), so no slivers.
    pub min_piece: f32,
    /// Place dowels between the pieces.
    pub dowels: bool,
}

impl Options {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            min_piece: 10.,
            dowels: true,
        }
    }
}

/// A finished piece.
#[derive(Clone, Debug)]
pub struct Piece {
    /// Where it is in the model (world coordinates, uncut placement).
    pub mesh: TriangleMesh,
    /// It fits only turned 90° on the bed.
    pub turn: bool,
}

/// One cut of the plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    /// 0 = X, 1 = Y, 2 = Z: the plane is `axis = at`.
    pub axis: usize,
    pub at: f32,
    /// The box of the piece it cut (the drawn plane spans it).
    pub bounds: ([f32; 3], [f32; 3]),
    /// The cross-section area there, mm².
    pub area: f64,
    /// The finished pieces on each side of it (indices into [`Plan::pieces`]).
    pub lower: Vec<usize>,
    pub upper: Vec<usize>,
}

/// A dowel across a cut: a pin `2 × depth` long, half in each piece.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dowel {
    /// On the cut plane.
    pub center: [f32; 3],
    /// The cut's axis (the dowel's direction).
    pub axis: usize,
    pub radius: f32,
    /// How far it reaches into each piece.
    pub depth: f32,
    /// The pieces below and above the cut.
    pub pieces: [usize; 2],
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub pieces: Vec<Piece>,
    pub cuts: Vec<Cut>,
    pub dowels: Vec<Dowel>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlanError {
    Empty,
    /// The plan would need more pieces than [`MAX_PIECES`].
    TooManyPieces,
    /// The room left for a piece is too small to plan with.
    NoRoom,
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PlanError::Empty => "the model is empty",
            PlanError::TooManyPieces => {
                "it would take more than 300 pieces: choose a smaller size or a bigger printer"
            }
            PlanError::NoRoom => "the printer has no room for a piece",
        })
    }
}

impl std::error::Error for PlanError {}

/// A plan never has more pieces than this.
pub const MAX_PIECES: usize = 300;
/// Positions tried for each cut.
const SAMPLES: usize = 32;
/// Weight of the pull towards an even split, against the cross-section (0..1 each).
const BALANCE: f64 = 0.15;

/// The box of a mesh.
fn bounds(m: &TriangleMesh) -> ([f32; 3], [f32; 3]) {
    m.bounds()
}

fn size_of(b: &([f32; 3], [f32; 3])) -> [f32; 3] {
    std::array::from_fn(|i| b.1[i] - b.0[i])
}

/// Whether a box of `size` fits `limits`: `Some(turn)` with `turn` when only turned 90° on
/// the bed, `None` when it doesn't fit either way.
pub fn fits(size: [f32; 3], limits: &Limits) -> Option<bool> {
    let l = limits.size;
    if size[2] > l[2] {
        return None;
    }
    if size[0] <= l[0] && size[1] <= l[1] {
        Some(false)
    } else if size[0] <= l[1] && size[1] <= l[0] {
        Some(true)
    } else {
        None
    }
}

/// The room along each axis for a piece of `size`: X and Y as the piece lies best (turned
/// when its longer side matches the bed's longer side better).
fn room(size: [f32; 3], limits: &Limits) -> [f32; 3] {
    let l = limits.size;
    let straight = (size[0] / l[0]).max(size[1] / l[1]);
    let turned = (size[0] / l[1]).max(size[1] / l[0]);
    if turned < straight {
        [l[1], l[0], l[2]]
    } else {
        [l[0], l[1], l[2]]
    }
}

/// The mesh with `axis` turned to Z (a cyclic swap, so faces keep their winding).
fn axis_to_z(m: &TriangleMesh, axis: usize) -> TriangleMesh {
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    TriangleMesh {
        vertices: m.vertices.iter().map(|v| [v[a], v[b], v[axis]]).collect(),
        faces: m.faces.clone(),
    }
}

/// Cross-section areas of `m` at `ats` along `axis`, mm².
pub fn section_areas(m: &TriangleMesh, axis: usize, ats: &[f32]) -> Vec<f64> {
    let turned = axis_to_z(m, axis);
    let zs: Vec<f64> = ats.iter().map(|&z| f64::from(z)).collect();
    crate::slice::slice_mesh(&turned, &zs, 0.)
        .iter()
        .map(|l| l.islands.iter().map(|e| e.area_mm2()).sum())
        .collect()
}

/// Where to cut a piece spanning `lo..lo + s` along an axis with room `room`: the window
/// of cuts that leave a fitting first piece and a rest `n − 1` pieces can cover, kept
/// `min_piece` from both ends. `None` when the piece fits.
fn window(lo: f32, s: f32, room: f32, min_piece: f32) -> Option<(f32, f32, usize)> {
    if s <= room {
        return None;
    }
    let n = (s / room - 1e-4).ceil().max(2.) as usize;
    let mut a = lo + s - (n - 1) as f32 * room;
    let mut b = lo + room;
    a = a.max(lo + min_piece.min(0.5 * s));
    b = b.min(lo + s - min_piece.min(0.5 * s));
    if a > b {
        let mid = lo + s / n as f32;
        return Some((mid, mid, n));
    }
    Some((a, b, n))
}

/// Chooses a cut in `a..=b` along `axis` of `m` (a piece starting at `lo`, `s` long, in `n`
/// pieces): the thinnest cross-section, pulled a little towards the even split.
fn choose(m: &TriangleMesh, axis: usize, lo: f32, s: f32, n: usize, a: f32, b: f32) -> (f32, f64) {
    let ats: Vec<f32> = if b - a < 1e-3 {
        vec![a]
    } else {
        (0..SAMPLES)
            .map(|k| a + (b - a) * (k as f32 + 0.5) / SAMPLES as f32)
            .collect()
    };
    let areas = section_areas(m, axis, &ats);
    let most = areas.iter().copied().fold(0., f64::max).max(1e-9);
    let even = (lo + s / n as f32).clamp(a, b);
    let span = f64::from((b - a).max(1e-3));
    ats.iter()
        .zip(&areas)
        .map(|(&at, &area)| {
            let score = area / most + BALANCE * f64::from((at - even).abs()) / span;
            (score, at, area)
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, at, area)| (at, area))
        .unwrap_or((even, 0.))
}

struct Planner<'a> {
    opts: &'a Options,
    pieces: Vec<Piece>,
    cuts: Vec<Cut>,
}

impl Planner<'_> {
    /// Splits `m` until every piece fits; returns the finished pieces' indices.
    fn split(&mut self, m: TriangleMesh) -> Result<Vec<usize>, PlanError> {
        let b = bounds(&m);
        let size = size_of(&b);
        if let Some(turn) = fits(size, &self.opts.limits) {
            self.pieces.push(Piece { mesh: m, turn });
            return Ok(vec![self.pieces.len() - 1]);
        }
        if self.pieces.len() + self.cuts.len() >= 2 * MAX_PIECES {
            return Err(PlanError::TooManyPieces);
        }
        let room = room(size, &self.opts.limits);
        // The axis it overflows most.
        let axis = (0..3)
            .max_by(|&i, &j| (size[i] / room[i]).total_cmp(&(size[j] / room[j])))
            .unwrap_or(2);
        let Some((a, z, n)) = window(b.0[axis], size[axis], room[axis], self.opts.min_piece) else {
            // Overflowing, yet within room on its worst axis: rounding. Keep it.
            self.pieces.push(Piece {
                mesh: m,
                turn: false,
            });
            return Ok(vec![self.pieces.len() - 1]);
        };
        let (at, area) = choose(&m, axis, b.0[axis], size[axis], n, a, z);
        let mut normal = [0.; 3];
        normal[axis] = 1.;
        let mut point = [0.; 3];
        point[axis] = at;
        let halves = cut_mesh(&m, &CutPlane { point, normal }, true);
        drop(m);
        let index = self.cuts.len();
        self.cuts.push(Cut {
            axis,
            at,
            bounds: b,
            area,
            lower: vec![],
            upper: vec![],
        });
        let lower = match halves.lower {
            Some(h) => self.split(h)?,
            None => vec![],
        };
        let upper = match halves.upper {
            Some(h) => self.split(h)?,
            None => vec![],
        };
        if self.pieces.len() > MAX_PIECES {
            return Err(PlanError::TooManyPieces);
        }
        let mut all = lower.clone();
        all.extend(&upper);
        self.cuts[index].lower = lower;
        self.cuts[index].upper = upper;
        Ok(all)
    }
}

/// Plans the pieces of `mesh` (placed, at its final size).
pub fn plan(mesh: &TriangleMesh, opts: &Options) -> Result<Plan, PlanError> {
    if mesh.faces.is_empty() {
        return Err(PlanError::Empty);
    }
    if opts.limits.size.iter().any(|&l| l < 1.) {
        return Err(PlanError::NoRoom);
    }
    let mut p = Planner {
        opts,
        pieces: vec![],
        cuts: vec![],
    };
    p.split(mesh.clone())?;
    let dowels = if opts.dowels {
        place_dowels(&p.pieces, &p.cuts)
    } else {
        vec![]
    };
    Ok(Plan {
        pieces: p.pieces,
        cuts: p.cuts,
        dowels,
    })
}

/// A dowel's radius and depth for a cut face of `area` mm²: about a tenth of the face's
/// width across (5–12 mm), as deep as 1.5 × that (8–20 mm).
pub fn dowel_size(area: f64) -> (f32, f32) {
    let across = (0.1 * area.max(0.).sqrt()).clamp(5., 12.) as f32;
    (0.5 * across, (1.5 * across).clamp(8., 20.))
}

/// The plane's own X, Y and normal for an axis cut.
fn plane_axes(axis: usize) -> [[f32; 3]; 3] {
    let e = |i: usize| {
        let mut v = [0.; 3];
        v[i] = 1.;
        v
    };
    [e((axis + 1) % 3), e((axis + 2) % 3), e(axis)]
}

/// Dowels for every pair of pieces that meet on a cut: spread over the lower piece's face
/// (`Section::auto_place`), kept where both pieces surround the dowel's whole length (clear
/// of the outline at the face, halfway and at the hole's end on each side, so a wall that
/// curves away doesn't leave the hole open), and only as deep as both pieces allow.
fn place_dowels(pieces: &[Piece], cuts: &[Cut]) -> Vec<Dowel> {
    // Just inside each piece, so the section is its face, not the plane itself.
    const INSET: f32 = 0.05;
    // The hole ends this far past the pin (the GUI's depth gap, and a little more).
    const HOLE_END: f32 = 1.;
    let mut out = vec![];
    for c in cuts {
        let axes = plane_axes(c.axis);
        let (radius, depth) = dowel_size(c.area);
        let at = |d: f32| {
            let mut p = [0.; 3];
            p[c.axis] = c.at + d;
            p
        };
        // A piece's sections at the face and along the dowel's length into it (`side` −1
        // below the cut, +1 above), so a dowel stays inside where the wall curves away.
        let sections = |piece: usize, side: f32, depth: f32| -> Vec<Section> {
            [INSET, 0.5 * depth, depth + HOLE_END]
                .iter()
                .map(|&d| Section::new(&pieces[piece].mesh, at(side * d), axes))
                .collect()
        };
        let clear = |ss: &[Section], x: f32, y: f32| {
            ss.iter()
                .all(|s| s.contains(x, y) && s.distance_to_outline(x, y) >= radius + AUTO_MARGIN)
        };
        for &l in &c.lower {
            let lb = bounds(&pieces[l].mesh);
            let face = Section::new(&pieces[l].mesh, at(-INSET), axes);
            if face.is_empty() {
                continue;
            }
            for &u in &c.upper {
                let ub = bounds(&pieces[u].mesh);
                // As deep as both pieces allow, leaving 2 mm.
                let room = (c.at - lb.0[c.axis]).min(ub.1[c.axis] - c.at) - 2.;
                let depth = depth.min(room);
                if depth < 2. * radius {
                    continue;
                }
                let below = sections(l, -1., depth);
                let above = sections(u, 1., depth);
                if above[0].is_empty() {
                    continue;
                }
                for [x, y] in face.auto_place(radius, &[]).points {
                    if !clear(&below, x, y) || !clear(&above, x, y) {
                        continue;
                    }
                    let center = std::array::from_fn(|i| {
                        axes[0][i] * x + axes[1][i] * y + axes[2][i] * c.at
                    });
                    out.push(Dowel {
                        center,
                        axis: c.axis,
                        radius,
                        depth,
                        pieces: [l, u],
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_edit::{cuboid, merge};

    /// A box from `min` to `max`.
    fn boxed(min: [f32; 3], max: [f32; 3]) -> TriangleMesh {
        let size = std::array::from_fn(|i| max[i] - min[i]);
        let mut m = cuboid(size);
        let (lo, _) = m.bounds();
        for v in &mut m.vertices {
            for i in 0..3 {
                v[i] += min[i] - lo[i];
            }
        }
        m
    }

    fn opts(x: f32, y: f32, z: f32) -> Options {
        Options::new(Limits { size: [x, y, z] })
    }

    #[test]
    fn a_model_that_fits_is_one_piece() {
        let m = boxed([0.; 3], [100., 100., 100.]);
        let p = plan(&m, &opts(200., 200., 200.)).unwrap();
        assert_eq!(p.pieces.len(), 1);
        assert!(p.cuts.is_empty() && p.dowels.is_empty());
        // Turned when only that fits.
        let long = boxed([0.; 3], [180., 90., 50.]);
        let p = plan(&long, &opts(100., 200., 200.)).unwrap();
        assert_eq!(p.pieces.len(), 1);
        assert!(p.pieces[0].turn);
    }

    #[test]
    fn a_big_block_splits_into_the_fewest_pieces_that_fit() {
        // 600 × 300 × 400 on 250 × 210 × 260: 3 × 2 × 2.
        let m = boxed([0.; 3], [600., 300., 400.]);
        let o = opts(250., 210., 260.);
        let p = plan(&m, &o).unwrap();
        assert_eq!(p.pieces.len(), 12);
        let volume: f64 = p.pieces.iter().map(|q| q.mesh.volume()).sum();
        assert!((volume - 600. * 300. * 400.).abs() < 1.);
        for q in &p.pieces {
            let (lo, hi) = q.mesh.bounds();
            let size = std::array::from_fn(|i| hi[i] - lo[i]);
            assert!(fits(size, &o.limits).is_some(), "{size:?}");
            assert!(crate::mesh_cut::is_watertight(&q.mesh));
        }
        assert_eq!(p.cuts.len(), 11);
    }

    #[test]
    fn cuts_land_on_the_neck() {
        // Two 100 mm blocks joined by a 10 × 10 bar: 300 long on a 250 bed.
        let m = merge(&[
            &boxed([0., 0., 0.], [100., 100., 100.]),
            &boxed([100., 45., 45.], [200., 55., 55.]),
            &boxed([200., 0., 0.], [300., 100., 100.]),
        ]);
        let p = plan(&m, &opts(250., 250., 250.)).unwrap();
        assert_eq!(p.cuts.len(), 1);
        let c = &p.cuts[0];
        assert_eq!(c.axis, 0);
        assert!(c.at > 100. && c.at < 200., "cut at {}", c.at);
        assert!((c.area - 100.).abs() < 1., "area {}", c.area);
        // Near the even split within the bar.
        assert!((c.at - 150.).abs() < 30., "cut at {}", c.at);
    }

    #[test]
    fn dowels_join_every_pair_of_pieces_and_stay_inside_both() {
        let m = boxed([0.; 3], [400., 150., 100.]);
        let p = plan(&m, &opts(250., 250., 250.)).unwrap();
        assert_eq!(p.pieces.len(), 2);
        assert!(!p.dowels.is_empty());
        for d in &p.dowels {
            assert_eq!(d.axis, 0);
            assert_eq!(d.pieces, [0, 1]);
            assert!(d.radius >= 2.5 && d.radius <= 6.);
            // Inside the face, clear of the edges.
            let r = d.radius + AUTO_MARGIN;
            assert!(
                d.center[1] >= r && d.center[1] <= 150. - r,
                "{:?}",
                d.center
            );
            assert!(
                d.center[2] >= r && d.center[2] <= 100. - r,
                "{:?}",
                d.center
            );
        }
        // Face of 150 × 100: 12 mm dowels, 18 mm deep.
        let (radius, depth) = dowel_size(150. * 100.);
        assert_eq!((radius, depth), (6., 18.));
    }

    #[test]
    fn dowels_keep_clear_of_the_later_cuts() {
        // 400 × 400 × 100 on 250 × 250: cut along X, then each half along Y; the X cut's
        // face is shared by two pairs of pieces, split at the Y cut.
        let m = boxed([0.; 3], [400., 400., 100.]);
        let p = plan(&m, &opts(250., 250., 250.)).unwrap();
        assert_eq!(p.pieces.len(), 4);
        for d in &p.dowels {
            for (i, &q) in d.pieces.iter().enumerate() {
                let (lo, hi) = p.pieces[q].mesh.bounds();
                for k in 0..3 {
                    if k == d.axis {
                        // The pin reaches `depth` into each piece, which holds it.
                        let reach = if i == 0 {
                            d.center[k] - d.depth
                        } else {
                            d.center[k] + d.depth
                        };
                        assert!(reach >= lo[k] && reach <= hi[k]);
                    } else {
                        assert!(d.center[k] - d.radius >= lo[k] && d.center[k] + d.radius <= hi[k]);
                    }
                }
            }
        }
    }

    #[test]
    fn dowels_stay_inside_a_wall_that_slants_away() {
        // A 300 mm long slab, 16 mm thick, with a step: past x = 160 it continues 30 mm
        // higher, so a dowel across the cut near the bottom of the upper piece would run out
        // of it. Every dowel must be surrounded by both pieces along its whole length.
        let m = merge(&[
            &boxed([0., 0., 0.], [160., 100., 16.]),
            &boxed([160., 0., 30.], [300., 100., 46.]),
            &boxed([140., 0., 0.], [180., 100., 46.]),
        ]);
        let p = plan(&m, &opts(170., 250., 250.)).unwrap();
        for d in &p.dowels {
            for (i, &q) in d.pieces.iter().enumerate() {
                let side = if i == 0 { -1. } else { 1. };
                for t in [0.1, 0.5, 1.] {
                    let mut c = d.center;
                    c[d.axis] += side * t * d.depth;
                    let mut lo = c;
                    let mut hi = c;
                    let other = (0..3).filter(|&k| k != d.axis);
                    for k in other {
                        lo[k] -= d.radius;
                        hi[k] += d.radius;
                    }
                    let (plo, phi) = p.pieces[q].mesh.bounds();
                    assert!((0..3).all(|k| lo[k] >= plo[k] - 1e-3 && hi[k] <= phi[k] + 1e-3));
                }
            }
        }
    }

    #[test]
    fn a_huge_model_on_a_tiny_printer_gives_up() {
        let m = boxed([0.; 3], [2000., 2000., 2000.]);
        assert_eq!(
            plan(&m, &opts(50., 50., 50.)).unwrap_err(),
            PlanError::TooManyPieces
        );
    }

    #[test]
    fn the_benchy_at_ten_times_its_size() {
        let mut m = crate::builtin_models::BuiltinModel::Benchy.mesh().unwrap();
        for v in &mut m.vertices {
            for c in v.iter_mut() {
                *c *= 10.;
            }
        }
        let o = opts(240., 210., 260.);
        let t = std::time::Instant::now();
        let p = plan(&m, &o).unwrap();
        let took = t.elapsed();
        for q in &p.pieces {
            let (lo, hi) = q.mesh.bounds();
            assert!(fits(std::array::from_fn(|i| hi[i] - lo[i]), &o.limits).is_some());
        }
        let volume: f64 = p.pieces.iter().map(|q| q.mesh.volume()).sum();
        assert!((volume / m.volume() - 1.).abs() < 1e-4);
        eprintln!(
            "benchy ×10: {} pieces, {} dowels in {took:?}",
            p.pieces.len(),
            p.dowels.len()
        );
    }
}
