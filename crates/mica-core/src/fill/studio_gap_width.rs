// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: ported
// Source: bambustudio@23a3375893 src/libslic3r/VariableWidth.cpp :: thick_polyline_to_extrusion_paths_2
// Changes: Use Rust's ThickPolyline and Flow, converting Mica nanometres to Studio's integer grid for subdivision.

use crate::{
    flow::Flow,
    geometry::{
        Point,
        medial_axis::{ThickLine, ThickPolyline},
        studio_grid,
    },
    toolpath::{ExtrusionPath, Role},
};

// In Studio integer units, matching append_monotonic_route's 0.05 mm
// tolerance and the 0.0001 mm EPSILON from libslic3r.h.
const TOLERANCE: f64 = 0.05 / studio_grid::COORD_MM;
const EPSILON: f64 = 0.0001 / studio_grid::COORD_MM;

/// The medial-axis widths are spacings. Studio groups a contiguous run by
/// width range, then uses its length-weighted spacing for extrusion and E.
pub(crate) fn paths(polyline: &ThickPolyline, flow: Flow) -> Vec<ExtrusionPath> {
    let mut lines = polyline.thicklines();
    for line in &mut lines {
        line.a = studio_grid::from_mica(line.a);
        line.b = studio_grid::from_mica(line.b);
        line.a_width /= studio_grid::MICA_UNITS as f64;
        line.b_width /= studio_grid::MICA_UNITS as f64;
    }
    let Some(first) = lines.first() else {
        return Vec::new();
    };
    let (mut low, mut high) = (first.a_width, first.a_width);
    let mut paths = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let length = line.a.distance_to(line.b);
        if length >= EPSILON {
            let span = (high - line.b_width).abs().max((low - line.b_width).abs());
            if span > TOLERANCE {
                append_run(&mut paths, &lines[start..i], flow);
                start = i;
                low = line.a_width;
                high = line.a_width;
                let delta = (line.b_width - line.a_width).abs();
                if delta > TOLERANCE {
                    let count = (delta / TOLERANCE).ceil() as usize;
                    lines.splice(i..=i, subdivide(line, length, count));
                    // Upstream also revisits the first new segment before extending the run.
                    continue;
                }
            } else {
                low = low.min(line.a_width).min(line.b_width);
                high = high.max(line.a_width).max(line.b_width);
            }
        }
        i += 1;
    }
    append_run(&mut paths, &lines[start..], flow);
    paths
}

fn subdivide(line: ThickLine, length: f64, count: usize) -> Vec<ThickLine> {
    let step = length / count as f64;
    let dx = (line.b.x - line.a.x) as f64 / length;
    let dy = (line.b.y - line.a.y) as f64 / length;
    let mut segments = Vec::with_capacity(count);
    let (mut a, mut a_width) = (line.a, line.a_width);
    for j in 1..=count {
        let (b, b_width) = if j == count {
            (line.b, line.b_width)
        } else {
            let distance = j as f64 * step;
            // Eigen casts to coord_t by truncating on the 10 nm Studio grid.
            let point = Point::new(
                (line.a.x as f64 + dx * distance) as i64,
                (line.a.y as f64 + dy * distance) as i64,
            );
            let width = line.a_width + distance * (line.b_width - line.a_width) / length;
            (point, width)
        };
        segments.push(ThickLine {
            a,
            b,
            a_width,
            b_width,
        });
        (a, a_width) = (b, b_width);
    }
    segments
}

fn append_run(paths: &mut Vec<ExtrusionPath>, lines: &[ThickLine], flow: Flow) {
    let Some(last) = lines.last() else { return };
    let (mut length, mut area) = (0., 0.);
    for line in lines {
        let seg = line.a.distance_to(line.b);
        length += seg;
        area += seg * 0.5 * (line.a_width + line.b_width);
    }
    if length <= EPSILON {
        return;
    }
    let spacing = (area / length) as f32 * studio_grid::COORD_MM as f32;
    let height = flow.height as f32;
    let width = spacing + height * (1. - std::f64::consts::FRAC_PI_4) as f32;
    let points = lines
        .iter()
        .map(|line| line.a)
        .chain([last.b])
        .map(studio_grid::to_mica)
        .collect();
    paths.push(ExtrusionPath {
        role: Role::GapFill,
        points,
        flow: Flow {
            width: width.into(),
            height: height.into(),
        },
        seam: None,
        overhang: None,
        perimeter_index: None,
        brick: None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::SCALE;

    fn axis(points: &[(f64, f64)], widths: &[f64]) -> ThickPolyline {
        ThickPolyline {
            points: points.iter().map(|&(x, y)| Point::from_mm(x, y)).collect(),
            width: widths.iter().map(|width| width * SCALE).collect(),
            endpoints: (true, true),
        }
    }

    #[test]
    fn spacing_is_length_weighted_within_each_width_band() {
        let line = axis(
            &[(0., 0.), (1., 0.), (1., 3.), (2., 3.)],
            &[0.20, 0.22, 0.22, 0.24, 0.24, 0.28],
        );
        let paths = paths(&line, Flow::new(0.42, 0.2));
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0].points, line.points[..3]);
        assert_eq!(paths[1].points, line.points[2..]);
        assert!(paths.iter().all(|p| p.role == Role::GapFill));
        assert!((paths[0].flow.mm3_per_mm() - 0.225 * 0.2).abs() < 1e-8);
        assert!((paths[1].flow.mm3_per_mm() - 0.260 * 0.2).abs() < 1e-8);
    }

    #[test]
    fn wide_taper_splits_on_the_studio_grid_in_the_traversal_direction() {
        let mut line = axis(&[(-0.2, -0.1), (0.80001, 0.4)], &[0.1, 0.239]);
        let flow = Flow::new(0.62, 0.3);
        let forward = paths(&line, flow);
        assert_eq!(forward.len(), 3);
        assert_eq!(
            forward[0].points,
            [line.first_point(), Point::from_mm(0.13333, 0.06666)]
        );
        assert_eq!(forward[2].points.last(), Some(&line.last_point()));
        line.reverse();
        let backward = paths(&line, flow);
        assert_eq!(backward.len(), 3);
        assert_eq!(backward[0].points.first(), Some(&line.first_point()));
        for (f, b) in forward.iter().zip(backward.iter().rev()) {
            assert_eq!(f.flow.width, b.flow.width);
        }
    }

    #[test]
    fn epsilon_applies_to_the_whole_run_including_short_edges() {
        let flow = Flow::new(0.42, 0.2);
        assert!(paths(&ThickPolyline::default(), flow).is_empty());
        let dot = axis(&[(0., 0.), (0.0001, 0.)], &[0.2, 0.21]);
        assert!(paths(&dot, flow).is_empty());
        let joined = axis(
            &[(0., 0.), (0.00005, 0.), (0.2, 0.)],
            &[0.2, 0.21, 0.21, 0.22],
        );
        assert_eq!(paths(&joined, flow)[0].points, joined.points);
    }
}
