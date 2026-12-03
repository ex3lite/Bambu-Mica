// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/libslic3r/ArcFitter.cpp :: ArcFitter::do_arc_fitting, ArcFitter::do_arc_fitting_and_simplify
// Source: bambustudio@23a3375893 src/libslic3r/Circle.cpp :: Circle::try_create_circle, Circle::is_over_deviation, Circle::get_deviation_sum_squared, ArcSegment::try_create_arc, ArcSegment::are_points_within_slice, ArcSegment::ray_intersects_segment
// Changes: Studio integer geometry with a radius path for Mica cooling and saved centers and lengths for the Bambu writer.

use super::{
    Point, SCALE,
    arc_welder::{Path, Segment},
    polyline_length,
    simplify::douglas_peucker,
    studio_grid,
};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy)]
pub struct ArcMove {
    /// Index of the arc endpoint in the returned path.
    pub end: usize,
    pub ij_mm: (f64, f64),
    pub length_mm: f64,
}

#[derive(Clone, Copy)]
struct Circle {
    center: Point,
    radius: f64,
}

fn delta(a: Point, b: Point) -> (f64, f64) {
    ((a.x - b.x) as f64, (a.y - b.y) as f64)
}

impl Circle {
    fn through(a: Point, b: Point, c: Point) -> Option<Self> {
        let (bx, by) = delta(b, a);
        let (cx, cy) = delta(c, a);
        let cross = bx * cy - by * cx;
        if cross.abs() <= 0.0001 / studio_grid::COORD_MM.powi(2) {
            return None;
        }
        let b2 = bx * bx + by * by;
        let c2 = cx * cx + cy * cy;
        let x = (b2 * cy - c2 * by) / (2. * cross);
        let y = (bx * c2 - cx * b2) / (2. * cross);
        let radius = x.hypot(y);
        (radius <= 2000. / studio_grid::COORD_MM).then(|| Self {
            // Studio's Point(double,double) uses lrint, the radius remains unrounded.
            center: Point::new(
                (a.x as f64 + x).round_ties_even() as i64,
                (a.y as f64 + y).round_ties_even() as i64,
            ),
            radius,
        })
    }

    fn deviation(&self, points: &[Point], tolerance: f64) -> Option<f64> {
        let mut squared = 0.;
        let mut check = |point| {
            let distance = self.center.distance_to(point) - self.radius;
            squared += distance * distance;
            (distance.abs() <= tolerance).then_some(())
        };
        for &p in &points[1..points.len() - 1] {
            check(p)?;
        }
        for edge in points.windows(2) {
            let (dx, dy) = delta(edge[1], edge[0]);
            let (cx, cy) = delta(self.center, edge[0]);
            let t = (cx * dx + cy * dy) / (dx * dx + dy * dy);
            if (0.000005..=1. - 0.000005).contains(&t) {
                // Direct assignments to Studio's integer x/y truncate.
                check(Point::new(
                    (edge[0].x as f64 + t * dx) as i64,
                    (edge[0].y as f64 + t * dy) as i64,
                ))?;
            }
        }
        Some(squared)
    }

    fn fit(points: &[Point], tolerance: f64) -> Option<Self> {
        let last = points.len() - 1;
        let middle = points.len() / 2;
        let candidate = |p| {
            let circle = Self::through(points[0], p, points[last])?;
            Some((circle, circle.deviation(points, tolerance)?))
        };
        let midpoint = |a: Point, b: Point| Point::new((a.x + b.x) / 2, (a.y + b.y) / 2);
        let mid = if points.len() == 3 {
            points[middle]
        } else if points.len().is_multiple_of(2) {
            midpoint(points[middle], points[middle - 1])
        } else {
            midpoint(points[middle - 1], points[middle + 1])
        };
        if let Some((circle, _)) = candidate(mid) {
            return Some(circle);
        }
        (1..last)
            .filter(|&i| i != middle)
            .filter_map(|i| candidate(points[i]))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(circle, _)| circle)
    }

    fn polar(&self, p: Point) -> f64 {
        let (x, y) = delta(p, self.center);
        y.atan2(x).rem_euclid(TAU)
    }

    fn ray_hits(&self, toward: Point, a: Point, b: Point) -> bool {
        let (rx, ry) = delta(toward, self.center);
        let normal = (-ry / self.radius, rx / self.radius);
        let (dx, dy) = delta(b, a);
        let (cx, cy) = delta(self.center, a);
        let dot = dx * normal.0 + dy * normal.1;
        if dot.abs() < 0.0001 / studio_grid::COORD_MM {
            return false;
        }
        let ray_t = (dx * cy - dy * cx) / dot;
        let edge_t = (cx * normal.0 + cy * normal.1) / dot;
        ray_t >= 0. && (0. ..=1.).contains(&edge_t)
    }
}

struct Fit {
    circle: Circle,
    length: f64,
    ccw: bool,
    major: bool,
}

fn try_arc(points: &[Point], tolerance: f64) -> Option<Fit> {
    let last = points.len() - 1;
    let circle = Circle::fit(points, tolerance)?;
    let start = circle.polar(points[0]);
    let end = circle.polar(points[last]);
    let mid = circle.polar(points[points.len() / 2]);
    if start == mid || mid == end || start == end || (start > end && mid == 0.) {
        return None;
    }
    let ccw_angle = (end - start).rem_euclid(TAU);
    let mut ccw = (mid - start).rem_euclid(TAU) < ccw_angle;
    let mut angle = if ccw { ccw_angle } else { TAU - ccw_angle };
    if angle < 0.0001 {
        return None;
    }
    let length = polyline_length(points);
    let matches_length = |angle: f64| (circle.radius * angle - length).abs() < 0.05 * length;
    if !matches_length(angle) {
        angle = TAU - angle;
        if !matches_length(angle) {
            return None;
        }
        ccw = !ccw;
    }
    // Studio checks the new penultimate vertex and the two newly extended edges.
    let penultimate = circle.polar(points[last - 1]);
    let swept = |theta: f64| if ccw { theta - start } else { start - theta }.rem_euclid(TAU);
    if swept(penultimate) == 0. || swept(penultimate) >= swept(end) {
        return None;
    }
    for i in last - 1..=last {
        if (i != 1 && circle.ray_hits(points[0], points[i - 1], points[i]))
            || (i != last && circle.ray_hits(points[last], points[i - 1], points[i]))
        {
            return None;
        }
    }
    Some(Fit {
        circle,
        length: angle * circle.radius,
        ccw,
        major: angle > PI,
    })
}

/// Fit original samples, then simplify the straight sections between fitted arcs.
/// The second return value retains Studio's exact G-code geometry for each arc.
pub fn fit_path(points: &[Point], tolerance: f64) -> (Path, Vec<ArcMove>) {
    if points.len() < 3 || tolerance <= 0.0001 * SCALE {
        return (
            douglas_peucker(points, tolerance)
                .into_iter()
                .map(Segment::line)
                .collect(),
            Vec::new(),
        );
    }
    let scaled: Vec<_> = points.iter().copied().map(studio_grid::from_mica).collect();
    let mut path = vec![Segment::line(points[0])];
    let mut arcs = Vec::new();
    let mut line_start = 0;
    let mut start = 0;
    while start + 2 < points.len() {
        let mut best = None;
        for end in start + 2..points.len() {
            let Some(fit) = try_arc(
                &scaled[start..=end],
                tolerance / studio_grid::MICA_UNITS as f64,
            ) else {
                break;
            };
            best = Some((end, fit));
        }
        if let Some((end, fit)) = best {
            path.extend(
                douglas_peucker(&points[line_start..=start], tolerance)
                    .into_iter()
                    .skip(1)
                    .map(Segment::line),
            );
            let (i, j) = delta(fit.circle.center, scaled[start]);
            arcs.push(ArcMove {
                end: path.len(),
                ij_mm: (i * studio_grid::COORD_MM, j * studio_grid::COORD_MM),
                length_mm: fit.length * studio_grid::COORD_MM,
            });
            let radius = fit.circle.radius * studio_grid::MICA_UNITS as f64;
            path.push(Segment {
                point: points[end],
                radius: if fit.major { -radius } else { radius },
                ccw: fit.ccw,
            });
            start = end;
            line_start = end;
        } else {
            start += 1;
        }
    }
    path.extend(
        douglas_peucker(&points[line_start..], tolerance)
            .into_iter()
            .skip(1)
            .map(Segment::line),
    );
    (path, arcs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shallow_gap_keeps_three_point_circumcircle_before_simplification() {
        let mut points = [(0., 0.), (0.2, 0.0025), (0.4, 0.)].map(|(x, y)| Point::from_mm(x, y));
        for ccw in [false, true] {
            let (curve, arcs) = fit_path(&points, 0.012 * SCALE);
            assert_eq!(curve.len(), 2);
            assert_eq!(curve[1].ccw, ccw);
            assert_eq!(arcs.len(), 1);
            assert!((arcs[0].ij_mm.0 - if ccw { -0.2 } else { 0.2 }).abs() < 1e-8);
            assert!((arcs[0].ij_mm.1 + 7.99875).abs() < 1e-8);
            assert!((arcs[0].length_mm - 0.40004166536).abs() < 1e-8);
            points.reverse();
        }
    }

    #[test]
    fn straight_and_below_studio_area_threshold_stay_linear() {
        for middle_y in [0., 0.0002] {
            let points = [(0., 0.), (0.2, middle_y), (0.4, 0.)].map(|(x, y)| Point::from_mm(x, y));
            let (curve, arcs) = fit_path(&points, 0.012 * SCALE);
            assert!(arcs.is_empty());
            assert_eq!(
                curve,
                vec![Segment::line(points[0]), Segment::line(points[2])]
            );
        }
    }
}
