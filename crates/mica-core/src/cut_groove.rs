// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: ported
// Source: prusaslicer@b028299c77 src/libslic3r/CutUtils.cpp :: Cut::perform_with_groove
// Source: prusaslicer@b028299c77 src/libslic3r/CutUtils.hpp :: Cut::Groove
// Source: prusaslicer@b028299c77 src/slic3r/GUI/Gizmos/GLGizmoCut.cpp :: GLGizmoCut3D::its_make_groove_plane, GLGizmoCut3D::has_valid_groove, GLGizmoCut3D::update_bb
// Changes: Meshes instead of ModelObjects: the same sequence of plane cuts (upper and lower planes, the two flank planes, then the tongue trimmed by the tolerances) runs on one placed mesh with `mesh_cut::cut_mesh`, and each half is its capped pieces concatenated (upstream's merge_solid_parts_inside_object). The flank planes are written out as point + normal in the cut frame (upstream composes translation · cut matrix · rotation_transform(0, ∓flaps_angle, ∓angle)); the right flank's tolerance cut keeps the inner side like the left one. Validity: upstream raycasts the groove's four edge lines against the volumes; here the cut itself reports whether the tongue and both flanks exist (`GrooveCut::fits`). The preview is a thin closed strip along the profile instead of upstream's plane with an under-side. Defaults follow update_bb (depth = max(1, half the grabber size), width = 4 × depth, flaps 60°, no taper, tolerances 0.1 mm).
// Upstream attribution (CutUtils.cpp, GLGizmoCut.cpp):
// Copyright (c) Prusa Research 2022 - 2023 Oleksandra Iushchenko @YuSanka
//
// PrusaSlicer is released under the terms of the AGPLv3 or higher
//

//! A dovetail (PrusaSlicer's "tongue and groove") cut: instead of one flat plane, the cut
//! steps down into a channel, so the upper half gets a tongue that slides into a groove in
//! the lower half. With flanks leaning in (a flap angle under 90°) the tongue is wider at its
//! foot than at its top, so it locks and can only slide out along the groove; a taper narrows
//! it along the groove so it wedges tight.
//!
//! The cut frame: `origin` on the plane, `z` its normal (the upper half's side), the groove
//! runs along `y`, and `x` goes across it.

use crate::{
    mesh::TriangleMesh,
    mesh_cut::{CutPlane, cut_mesh},
    mesh_edit::merge,
};

/// The dovetail's shape (upstream `Cut::Groove`). Lengths in mm, angles in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Groove {
    /// How far the tongue reaches into the lower half.
    pub depth: f32,
    /// The tongue's width at the top (where it leaves the upper half).
    pub width: f32,
    /// The flanks' angle from the cut plane: under 90° they lean in (a locking dovetail),
    /// 90° is a square tongue, over 90° a tongue that narrows towards its foot.
    pub flaps_angle: f32,
    /// Taper along the groove: each flank turns in by this much.
    pub angle: f32,
    /// Gap under the tongue's foot.
    pub depth_tolerance: f32,
    /// Total gap across the tongue (half on each flank).
    pub width_tolerance: f32,
}

impl Groove {
    /// Flap angle range of the card (upstream: 30–120°).
    pub const FLAPS_RANGE: (f32, f32) = (30., 120.);
    /// Taper range of the card (upstream: 0–15°).
    pub const TAPER_RANGE: (f32, f32) = (0., 15.);

    /// The defaults for an object of this size (upstream `update_bb`).
    pub fn for_size(size: [f32; 3]) -> Self {
        let grabber = (size[0] + size[1] + size[2]) / 30.;
        let depth = (0.5 * grabber).max(1.);
        Self {
            depth,
            width: 4. * depth,
            flaps_angle: 60f32.to_radians(),
            angle: 0.,
            depth_tolerance: 0.1,
            width_tolerance: 0.1,
        }
    }

    /// Whether the shape is possible: the tongue keeps some width at its foot (upstream
    /// `has_valid_groove`'s flaps test), and the gaps leave a tongue.
    pub fn is_valid(&self) -> bool {
        self.depth > 0.
            && self.width > 0.
            && self.foot_width() > 0.
            && self.depth_tolerance >= 0.
            && self.width_tolerance >= 0.
            && self.depth_tolerance < self.depth
            && self.width_tolerance < self.width.min(self.foot_width())
    }

    /// The tongue's width at its foot (without taper and tolerances).
    pub fn foot_width(&self) -> f32 {
        self.width + 2. * self.depth / self.flaps_angle.tan()
    }

    /// Half the distance between the flank planes' reference points on the cut plane
    /// (upstream `h_side_shift`).
    fn side_shift(&self) -> f32 {
        0.5 * (self.width + self.depth / self.flaps_angle.tan())
    }

    /// A flank's x (cut frame) at `y` along the groove and height `z`; `left` is −x.
    pub fn flank_x(&self, left: bool, y: f32, z: f32) -> f32 {
        let s = self.side_shift();
        let along = y * self.angle.tan();
        let up = z / (self.flaps_angle.tan() * self.angle.cos());
        if left {
            -s + along + up
        } else {
            s - along - up
        }
    }
}

/// The cut frame (orthonormal; see the module docs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub origin: [f32; 3],
    pub x: [f32; 3],
    pub y: [f32; 3],
    pub z: [f32; 3],
}

impl Frame {
    /// A world point from frame coordinates.
    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| {
            self.origin[i] + self.x[i] * p[0] + self.y[i] * p[1] + self.z[i] * p[2]
        })
    }
    /// A world direction from frame coordinates.
    pub fn dir(&self, d: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| self.x[i] * d[0] + self.y[i] * d[1] + self.z[i] * d[2])
    }
}

/// The two halves of a dovetail cut.
#[derive(Clone, Debug, Default)]
pub struct GrooveCut {
    /// Above the cut, with the tongue.
    pub upper: Option<TriangleMesh>,
    /// Below the cut, with the groove between its flanks.
    pub lower: Option<TriangleMesh>,
    /// The tongue and both flanks exist: the groove crosses the object (upstream
    /// `has_valid_groove`). When not, the halves don't lock together.
    pub fits: bool,
}

/// The flank plane (`left`: −x), shifted towards the tongue's middle by `inset` mm. Its
/// normal points out of the tongue, so the flap lies on its upper side.
fn flank_plane(f: &Frame, g: &Groove, left: bool, inset: f32) -> CutPlane {
    let (s, c) = g.flaps_angle.sin_cos();
    let (sa, ca) = g.angle.sin_cos();
    let shift = g.side_shift() - inset;
    let (x, nx) = if left {
        (-shift, -s * ca)
    } else {
        (shift, s * ca)
    };
    CutPlane {
        point: f.point([x, 0., 0.]),
        normal: f.dir([nx, s * sa, c]),
    }
}

fn level_plane(f: &Frame, z: f32) -> CutPlane {
    CutPlane {
        point: f.point([0., 0., z]),
        normal: f.z,
    }
}

/// A half's capped pieces as one mesh (upstream `merge_solid_parts_inside_object`). They
/// touch along the cut faces and stay separate closed shells; the slicer unions each layer,
/// as it does for a part's volumes. (Joining them with a mesh union instead was seconds on a
/// Benchy, and rounding its new points to f32 left µm cracks.)
fn joined(pieces: &[Option<TriangleMesh>]) -> Option<TriangleMesh> {
    let present: Vec<&TriangleMesh> = pieces.iter().flatten().collect();
    (!present.is_empty()).then(|| merge(&present))
}

/// Cuts `mesh` (placed, world coordinates) with the dovetail `g` in frame `f` (upstream
/// `perform_with_groove`): the plane at +depth/2 and the one at −depth/2 bound a slab; the
/// flank planes split the slab into the flaps (lower half) and the tongue (upper half), and
/// the tongue is trimmed by the tolerances. Each half is its capped pieces in one mesh.
pub fn cut_with_groove(mesh: &TriangleMesh, f: &Frame, g: &Groove) -> GrooveCut {
    let half = 0.5 * g.depth;
    // Above the slab: the upper half's body.
    let top = cut_mesh(mesh, &level_plane(f, half), true);
    let Some(rest) = top.lower else {
        return GrooveCut {
            upper: top.upper,
            lower: None,
            fits: false,
        };
    };
    // Below the slab: the lower half's body.
    let bottom = cut_mesh(&rest, &level_plane(f, -half), true);
    let mut flaps = [None, None];
    let mut tongue = bottom.upper;
    for (k, left) in [true, false].into_iter().enumerate() {
        if let Some(slab) = tongue.take() {
            let r = cut_mesh(&slab, &flank_plane(f, g, left, 0.), true);
            flaps[k] = r.upper;
            tongue = r.lower;
        }
    }
    // The gaps: the tongue's foot raised by the depth tolerance, each flank moved in by
    // half the width tolerance.
    if let Some(t) = tongue.take() {
        tongue = cut_mesh(&t, &level_plane(f, -half + g.depth_tolerance), true).upper;
    }
    for left in [true, false] {
        if let Some(t) = tongue.take() {
            tongue = cut_mesh(&t, &flank_plane(f, g, left, 0.5 * g.width_tolerance), true).lower;
        }
    }
    let fits = tongue.is_some() && flaps.iter().all(Option::is_some);
    GrooveCut {
        upper: joined(&[top.upper, tongue]),
        lower: joined(&[bottom.lower, flaps[0].take(), flaps[1].take()]),
        fits,
    }
}

/// The dovetail surface for drawing, in frame coordinates: a strip `thickness` thin along
/// the profile, `half_x` to each side and `half_y` along the groove (upstream
/// `its_make_groove_plane`, without the tolerances).
pub fn surface_mesh(g: &Groove, half_x: f32, half_y: f32, thickness: f32) -> TriangleMesh {
    let half = 0.5 * g.depth;
    let t = 0.5 * thickness;
    // The profile at `y`, left to right: outside at the top, the tongue's foot at the bottom.
    let profile = |y: f32| -> [[f32; 2]; 6] {
        let lt = g.flank_x(true, y, half);
        let lb = g.flank_x(true, y, -half);
        let rb = g.flank_x(false, y, -half);
        let rt = g.flank_x(false, y, half);
        [
            [-half_x.max(lt.abs() + 1.), half],
            [lt, half],
            [lb, -half],
            [rb, -half],
            [rt, half],
            [half_x.max(rt.abs() + 1.), half],
        ]
    };
    let mut vertices = vec![];
    // Per end (front, back), 6 points above the profile then 6 below.
    for y in [-half_y, half_y] {
        let p = profile(y);
        for dz in [t, -t] {
            vertices.extend(p.iter().map(|q| [q[0], y, q[1] + dz]));
        }
    }
    // Vertex index: end e (0 front, 1 back), side s (0 above, 1 below), point i.
    let v = |e: u32, s: u32, i: u32| e * 12 + s * 6 + i;
    let mut faces = vec![];
    let mut quad = |a: u32, b: u32, c: u32, d: u32| {
        faces.push([a, b, c]);
        faces.push([a, c, d]);
    };
    for i in 0..5 {
        // Above and below the strip.
        quad(v(0, 0, i), v(0, 0, i + 1), v(1, 0, i + 1), v(1, 0, i));
        quad(v(0, 1, i), v(1, 1, i), v(1, 1, i + 1), v(0, 1, i + 1));
        // The two ends.
        quad(v(0, 0, i), v(0, 1, i), v(0, 1, i + 1), v(0, 0, i + 1));
        quad(v(1, 0, i), v(1, 0, i + 1), v(1, 1, i + 1), v(1, 1, i));
    }
    // The strip's two long edges.
    quad(v(0, 0, 0), v(1, 0, 0), v(1, 1, 0), v(0, 1, 0));
    quad(v(0, 0, 5), v(0, 1, 5), v(1, 1, 5), v(1, 0, 5));
    TriangleMesh { vertices, faces }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_edit::cuboid;

    fn frame(origin: [f32; 3]) -> Frame {
        Frame {
            origin,
            x: [1., 0., 0.],
            y: [0., 1., 0.],
            z: [0., 0., 1.],
        }
    }

    /// A 40 × 30 × 20 mm box from the origin.
    fn block() -> TriangleMesh {
        let mut m = cuboid([40., 30., 20.]);
        let (min, _) = m.bounds();
        for v in &mut m.vertices {
            for i in 0..3 {
                v[i] -= min[i];
            }
        }
        m
    }

    /// No holes: every edge has as many faces running one way as the other (a thin wall
    /// may make the half touch itself along an edge, which slices fine).
    fn closed(m: &TriangleMesh) -> bool {
        let mut e: std::collections::HashMap<(u32, u32), i32> = Default::default();
        for f in &m.faces {
            for k in 0..3 {
                let (a, b) = (f[k], f[(k + 1) % 3]);
                *e.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        !m.faces.is_empty() && e.values().all(|&c| c == 0)
    }

    fn groove() -> Groove {
        Groove {
            depth: 4.,
            width: 12.,
            flaps_angle: 60f32.to_radians(),
            angle: 0.,
            depth_tolerance: 0.1,
            width_tolerance: 0.2,
        }
    }

    #[test]
    fn defaults_follow_the_object_size() {
        let g = Groove::for_size([30., 30., 30.]);
        assert_eq!(g.depth, 1.5);
        assert_eq!(g.width, 6.);
        assert!((g.flaps_angle.to_degrees() - 60.).abs() < 1e-4);
        // Small objects still get a 1 mm deep groove.
        assert_eq!(Groove::for_size([5., 5., 5.]).depth, 1.);
        assert!(g.is_valid());
    }

    #[test]
    fn flanks_leaning_out_too_far_leave_no_tongue() {
        let mut g = groove();
        g.flaps_angle = 120f32.to_radians();
        // Foot: 12 − 2 · 4 / tan 60° ≈ 7.4 mm.
        assert!((g.foot_width() - 7.381).abs() < 0.01);
        assert!(g.is_valid());
        g.width = 4.;
        assert!(g.foot_width() < 0.);
        assert!(!g.is_valid());
    }

    #[test]
    fn the_flanks_meet_the_planes_where_the_profile_says() {
        let g = groove();
        // Top of the tongue: its width; foot: wider by 2 · depth / tan 60°.
        assert!((g.flank_x(true, 0., 2.) + 6.).abs() < 1e-4);
        assert!((g.flank_x(false, 0., 2.) - 6.).abs() < 1e-4);
        let foot = 6. + 4. / 60f32.to_radians().tan();
        assert!((g.flank_x(true, 0., -2.) + foot).abs() < 1e-4);
        // A taper narrows the tongue towards +y on both sides.
        let tapered = Groove {
            angle: 5f32.to_radians(),
            ..g
        };
        assert!(tapered.flank_x(true, 10., 0.) > g.flank_x(true, 10., 0.));
        assert!(tapered.flank_x(false, 10., 0.) < g.flank_x(false, 10., 0.));
        assert!(tapered.flank_x(true, -10., 0.) < g.flank_x(true, -10., 0.));
    }

    #[test]
    fn a_dovetail_cut_splits_the_volume_between_the_halves() {
        let m = block();
        let g = groove();
        let f = frame([20., 15., 10.]);
        let cut = cut_with_groove(&m, &f, &g);
        assert!(cut.fits);
        let upper = cut.upper.expect("upper");
        let lower = cut.lower.expect("lower");
        // The tongue's cross-section is a trapezoid (12 at the top, the foot at the
        // bottom) trimmed by the gaps; the gaps are the only volume lost.
        let foot = g.foot_width();
        let tongue = 0.5 * (g.width + foot) * g.depth * 30.;
        let upper_v = upper.volume();
        let lower_v = lower.volume();
        let above = 40. * 30. * 8.;
        assert!(upper_v > above + 0.9 * tongue as f64 && upper_v < above + tongue as f64);
        let below = 40. * 30. * 8. + (40. * 4. - 0.5 * (g.width + foot) * 4.) * 30.;
        assert!((lower_v - below as f64).abs() < 1.);
        let lost = 40. * 30. * 20. - upper_v - lower_v;
        assert!(lost > 0. && lost < 0.1 * tongue as f64, "lost {lost}");
        // The tongue reaches down to the gap above the groove's floor.
        // Body and tongue above, body and two flaps below: each a closed shell.
        assert!(closed(&upper) && closed(&lower));
        let (umin, _) = upper.bounds();
        assert!((umin[2] - (8. + g.depth_tolerance)).abs() < 1e-3);
        let (_, lmax) = lower.bounds();
        assert!((lmax[2] - 12.).abs() < 1e-3);
    }

    #[test]
    fn the_slicer_sees_solid_layers_through_the_joint() {
        let m = block();
        let cut = cut_with_groove(&m, &frame([20., 15., 10.]), &groove());
        let (upper, lower) = (cut.upper.unwrap(), cut.lower.unwrap());
        // In the slab: the two flaps below, the tongue above; at the slab's edges (where
        // the pieces' faces meet) and outside it: one island each.
        let zs = [7., 8., 9., 10., 11., 12., 13.];
        let count = |m: &TriangleMesh| -> Vec<usize> {
            crate::slice::slice_mesh(m, &zs, 0.0)
                .iter()
                .map(|l| l.islands.len())
                .collect()
        };
        assert_eq!(count(&lower), [1, 1, 2, 2, 2, 2, 0]);
        assert_eq!(count(&upper), [0, 0, 1, 1, 1, 1, 1]);
        let area = |m: &TriangleMesh, z: f64| -> f64 {
            crate::slice::slice_mesh(m, &[z], 0.0)[0]
                .islands
                .iter()
                .map(|e| e.area_mm2())
                .sum()
        };
        // Outside the slab a whole layer is one solid area, not two shells' worth.
        assert!((area(&upper, 13.) - 40. * 30.).abs() < 1e-3 * 1200.);
        assert!((area(&lower, 7.) - 40. * 30.).abs() < 1e-3 * 1200.);
    }

    #[test]
    fn a_groove_beside_the_object_does_not_fit() {
        let m = block();
        // The plane's origin far to the side: the tongue misses the block.
        let cut = cut_with_groove(&m, &frame([80., 15., 10.]), &groove());
        assert!(!cut.fits);
        // A groove wider than the block has no flaps.
        let wide = Groove {
            width: 60.,
            ..groove()
        };
        assert!(!cut_with_groove(&m, &frame([20., 15., 10.]), &wide).fits);
    }

    #[test]
    fn a_dovetail_through_the_benchy_gives_two_closed_halves() {
        let m = crate::builtin_models::BuiltinModel::Benchy.mesh().unwrap();
        let (min, max) = m.bounds();
        let size = std::array::from_fn(|i| max[i] - min[i]);
        let g = Groove::for_size(size);
        let mid = std::array::from_fn(|i| 0.5 * (min[i] + max[i]));
        let t = std::time::Instant::now();
        let cut = cut_with_groove(&m, &frame(mid), &g);
        let took = t.elapsed();
        assert!(cut.fits);
        let (upper, lower) = (cut.upper.unwrap(), cut.lower.unwrap());
        assert!(closed(&upper) && closed(&lower));
        let lost = m.volume() - upper.volume() - lower.volume();
        assert!(lost > 0. && lost < 0.02 * m.volume(), "lost {lost}");
        eprintln!(
            "benchy dovetail: {} + {} faces in {took:?}",
            upper.faces.len(),
            lower.faces.len()
        );
    }

    #[test]
    fn the_surface_preview_is_closed() {
        let s = surface_mesh(&groove(), 30., 20., 0.2);
        assert_eq!(s.vertices.len(), 24);
        assert!(crate::mesh_cut::is_watertight(&s));
        assert!(s.volume() > 0.);
    }
}
