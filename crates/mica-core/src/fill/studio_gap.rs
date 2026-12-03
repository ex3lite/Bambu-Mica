// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/libslic3r/Fill/FillRectilinear.cpp :: FillMonotonicLineWGapFill::fill_surface_extrusion, plan_monotonic_route, append_monotonic_route
// Source: bambustudio@23a3375893 src/libslic3r/ExtrusionEntity.hpp :: extrusion_entities_append_paths_with_wipe
// Source: bambustudio@23a3375893 src/libslic3r/ExtrusionEntity.cpp :: ExtrusionPath::polygons_covered_by_spacing
// Changes: The clipper paths and the routing probes are in Studio object coordinates.
// Changes: Reuse the Rust medial axis and extrusion path types. Only material paths are emitted.

use super::{FillParams, Pattern, studio_gap_width};
use crate::{
    flow::Flow,
    geometry::{
        ExPolygon, Point, Polyline, SCALE,
        clip::Join,
        clip64,
        medial_axis::{ThickPolyline, studio_medial_axis},
        simplify::douglas_peucker,
        studio_grid,
    },
    settings::PrintSettings,
    toolpath::{ExtrusionPath, Role},
};
use clipper2_rust::{ClipType, EndType, FillRule, JoinType, Paths64, Point64, raw_offset64};

/// Coverage includes each extrusion and each short inter-line wipe. Studio
/// offsets each polyline independently with a butt cap before unioning.
fn coverage(lines: &[Polyline], spacing: f64, width: f64, wall_ratio: f64) -> Vec<ExPolygon> {
    let radius = f64::from(0.5 * (spacing as f32) + 10.);
    let mut expanded = Paths64::new();
    let mut add = |line: &[Point]| {
        let path = line.iter().map(|p| Point64::new(p.x, p.y)).collect();
        expanded.extend(raw_offset64(
            &vec![path],
            radius,
            JoinType::Square,
            EndType::Butt,
            0.,
            0.25,
        ));
    };
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            let prev = &lines[i - 1];
            let end = prev[prev.len() - 1];
            let start = line[0];
            if end != start && end.distance_to(start) <= 3. * width {
                if wall_ratio > 1e-4 {
                    let extend = |p: Point, other: Point| {
                        let length = p.distance_to(other);
                        if length == 0. {
                            return p;
                        }
                        let ratio = width * wall_ratio / length;
                        Point::new(
                            p.x + ((p.x - other.x) as f64 * ratio) as i64,
                            p.y + ((p.y - other.y) as f64 * ratio) as i64,
                        )
                    };
                    add(&[
                        end,
                        extend(end, prev[0]),
                        extend(start, line[line.len() - 1]),
                        start,
                    ]);
                } else {
                    add(&[end, start]);
                }
            }
        }
        add(line);
    }
    clip64::execute_tree(
        ClipType::Union,
        &expanded,
        &Paths64::new(),
        FillRule::Positive,
    )
}

fn simplify_ring(points: &[Point]) -> Polyline {
    if points.len() < 3 {
        return Vec::new();
    }
    let mut closed = points.to_vec();
    closed.push(points[0]);
    let mut path = douglas_peucker(&closed, 0.00125 / studio_grid::COORD_MM);
    path.pop();
    path
}

fn centerlines(
    area: &[ExPolygon],
    lines: &[Polyline],
    flow: Flow,
    settings: &PrintSettings,
) -> Vec<ThickPolyline> {
    let spacing = (flow.spacing() / studio_grid::COORD_MM).trunc();
    let min = 0.2 * spacing * (1. - 0.4);
    let max = 2. * spacing;
    let gaps = clipper2_rust::with_studio_offset_rounding(|| {
        let cover = coverage(
            lines,
            spacing,
            flow.width / studio_grid::COORD_MM,
            settings.small_features.monotonic_travel_into_wall,
        );
        // The lines, wipes and no-overlap boundary are in the same integer frame.
        let remaining = clip64::boolean_ex(ClipType::Difference, area, &cover);
        let narrow = clip64::offset2_ex(&remaining, -min / 2., min / 2., Join::Miter, 3.);
        let broad = clip64::offset2_ex(&remaining, -max / 2., max / 2. + 10., Join::Miter, 3.);
        clip64::boolean_ex(ClipType::Difference, &narrow, &broad)
    });
    let filter_length = settings.small_features.filter_out_gap_fill * SCALE;
    let mut out = Vec::new();
    for i in crate::shortest_path::chain_expolygons(&gaps) {
        let ex = &gaps[i];
        let ex = ExPolygon {
            contour: simplify_ring(&ex.contour),
            holes: ex
                .holes
                .iter()
                .map(|h| simplify_ring(h))
                .filter(|h| h.len() >= 3)
                .collect(),
        };
        if ex.contour.len() < 3 {
            continue;
        }
        out.extend(studio_medial_axis(&ex, min, max).into_iter().filter(|gap| {
            let length = gap.length();
            length > 0.0001 * SCALE && length >= filter_length
        }));
    }
    out
}

fn rotate(p: Point, cos: f64, sin: f64) -> Point {
    Point::new(
        (cos * p.x as f64 - sin * p.y as f64).round() as i64,
        (sin * p.x as f64 + cos * p.y as f64).round() as i64,
    )
}

fn is_closed(g: &ThickPolyline) -> bool {
    g.first_point() == g.last_point()
}

#[derive(Clone, Copy)]
struct End {
    pos: Point,
    line: usize,
    island: usize,
    start: bool,
}

fn gap_probes(g: &ThickPolyline) -> impl Iterator<Item = Point> + '_ {
    let n = g.points.len();
    (0..if is_closed(g) { n - 1 } else { 2 })
        .map(move |i| g.points[if !is_closed(g) && i == 1 { n - 1 } else { i }])
}

/// A closed gap may start anywhere on its loop. Use the same projected
/// exit as Studio when orienting the gap that follows it.
fn loop_exit(gap: &ThickPolyline, neighbor: Option<Point>) -> Point {
    let Some(p) = neighbor else {
        return gap.last_point();
    };
    let p = studio_grid::from_mica(p);
    let sample = |s: &[Point]| {
        let a = studio_grid::from_mica(s[0]);
        let b = studio_grid::from_mica(s[1]);
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let length = dx * dx + dy * dy;
        if length == 0. {
            return a;
        }
        let weight = (((b.x - p.x) as f64 * dx + (b.y - p.y) as f64 * dy) / length).clamp(0., 1.);
        Point::new(
            (weight * a.x as f64 + (1. - weight) * b.x as f64) as i64,
            (weight * a.y as f64 + (1. - weight) * b.y as f64) as i64,
        )
    };
    let foot = gap
        .points
        .windows(2)
        .map(sample)
        .min_by_key(|q| q.distance_sq(p))
        .unwrap();
    studio_grid::to_mica(foot)
}

fn orient(
    g: &mut ThickPolyline,
    prev: Option<(Point, bool)>,
    next: Option<(Point, bool)>,
    max: f64,
) {
    let score = |reverse: bool| {
        let n = g.points.len();
        let at = |i: usize| g.points[if reverse { n - 1 - i } else { i }];
        let cost = |neighbor: Option<(Point, bool)>, tip: Point, inner: Point| {
            let Some((p, can_link)) = neighbor else {
                return (0, 0.);
            };
            let length = p.distance_to(tip);
            let folds = (tip.x - p.x) as i128 * (inner.x - tip.x) as i128
                + (tip.y - p.y) as i128 * ((inner.y - tip.y) as i128)
                < 0;
            (i32::from(can_link && length <= max && folds), length)
        };
        let a = cost(prev, at(0), at(1));
        let b = cost(next, at(n - 1), at(n - 2));
        (a.0 + b.0, a.1 + b.1)
    };
    if score(true) < score(false) {
        g.reverse()
    }
}

#[derive(Clone, Copy)]
enum Item {
    Line(usize),
    Gap(usize),
}

fn route(
    lines: &[Polyline],
    island_ends: &[usize],
    gaps: &mut [ThickPolyline],
    angle: f64,
    max: f64,
) -> Vec<Item> {
    let (sin, cos) = (-angle).sin_cos();
    let scan = |p| rotate(studio_grid::from_mica(p), cos, sin);
    // The two ends of each scanline remain identifiable after sorting by column.
    let mut spans = vec![(i64::MAX, i64::MIN); island_ends.len()];
    let mut ends = Vec::with_capacity(2 * lines.len());
    let mut island = 0;
    for (line, points) in lines.iter().enumerate() {
        while line >= island_ends[island] {
            island += 1;
        }
        for (start, p) in [(true, points[0]), (false, points[points.len() - 1])] {
            let pos = scan(p);
            let span = &mut spans[island];
            span.0 = span.0.min(pos.x);
            span.1 = span.1.max(pos.x);
            ends.push(End {
                pos,
                line,
                island,
                start,
            });
        }
    }
    ends.sort_by_key(|e| e.pos.x);
    let linked = |i: usize| {
        i > 0 && i < lines.len() && lines[i][0].distance_to(*lines[i - 1].last().unwrap()) <= max
    };
    let mut slots = vec![Vec::<(usize, bool, i128)>::new(); lines.len() + 1];
    if ends.is_empty() {
        let mut pool = (0..gaps.len()).collect::<Vec<_>>();
        let mut prev = None;
        while !pool.is_empty() {
            let (j, rev) = pool
                .iter()
                .enumerate()
                .flat_map(|(j, &g)| {
                    [
                        (j, false, gaps[g].first_point()),
                        (j, true, gaps[g].last_point()),
                    ]
                })
                .min_by_key(|(_, _, p)| prev.map_or(0, |q| p.distance_sq(q)))
                .map(|(j, r, _)| (j, r))
                .unwrap();
            let g = pool.remove(j);
            if rev && !is_closed(&gaps[g]) {
                gaps[g].reverse()
            }
            prev = Some(gaps[g].last_point());
            slots[0].push((g, false, 0));
        }
    } else {
        for (g, gap) in gaps.iter().enumerate() {
            let mut min_x = i64::MAX;
            let mut max_x = i64::MIN;
            let mut nearest = None;
            for probe in gap_probes(gap) {
                let p = scan(probe);
                min_x = min_x.min(p.x);
                max_x = max_x.max(p.x);
                let mut hi = ends.partition_point(|e| e.pos.x < p.x);
                let mut lo = hi;
                while lo > 0 || hi < ends.len() {
                    let left = if lo > 0 {
                        p.x - ends[lo - 1].pos.x
                    } else {
                        i64::MAX
                    };
                    let right = if hi < ends.len() {
                        ends[hi].pos.x - p.x
                    } else {
                        i64::MAX
                    };
                    let dx = i128::from(left.min(right));
                    if nearest.is_some_and(|(d, _)| dx * dx >= d) {
                        break;
                    }
                    let e = if left <= right {
                        lo -= 1;
                        ends[lo]
                    } else {
                        hi += 1;
                        ends[hi - 1]
                    };
                    let d = e.pos.distance_sq(p);
                    if nearest.is_none_or(|(best, _)| d < best) {
                        nearest = Some((d, e))
                    }
                }
            }
            let (mut d, e) = nearest.unwrap();
            let mut start = e.start;
            let index = |start: bool| e.line + usize::from(!start);
            // At the outermost column, use the other side of a line if inserting
            // here would break an otherwise printable wipe between its neighbors.
            let boundary = if (min_x + max_x) / 2 > e.pos.x {
                spans[e.island].1 <= max_x
            } else {
                spans[e.island].0 >= min_x
            };
            if boundary && linked(index(start)) && !linked(index(!start)) {
                start = !start;
                let l = &lines[e.line];
                let tip = if start { l[0] } else { l[l.len() - 1] };
                d = gap_probes(gap)
                    .map(|p| studio_grid::from_mica(p).distance_sq(studio_grid::from_mica(tip)))
                    .min()
                    .unwrap();
            }
            slots[index(start)].push((g, start, d));
        }
    }
    let mut items = Vec::with_capacity(lines.len() + gaps.len());
    for (i, mut slot) in slots.into_iter().enumerate() {
        if !ends.is_empty() {
            // Finish gaps attached to the preceding end before approaching the next start.
            slot.sort_by_key(|&(_, start, d)| (start, if start { -d } else { d }));
        }
        items.extend(slot.into_iter().map(|(g, _, _)| Item::Gap(g)));
        if i < lines.len() {
            items.push(Item::Line(i))
        }
    }
    let mut prev = None;
    for (i, &item) in items.iter().enumerate() {
        match item {
            Item::Line(l) => prev = Some((*lines[l].last().unwrap(), true)),
            Item::Gap(g) => {
                let gap = &gaps[g];
                let next = items.get(i + 1).map(|item| match *item {
                    Item::Line(l) => (lines[l][0], true),
                    Item::Gap(k) => {
                        let other = &gaps[k];
                        let closest = |p: Point| {
                            p.distance_sq(gap.first_point())
                                .min(p.distance_sq(gap.last_point()))
                        };
                        let (a, b) = (other.first_point(), other.last_point());
                        (
                            if closest(a) <= closest(b) { a } else { b },
                            !is_closed(other),
                        )
                    }
                });
                if is_closed(&gaps[g]) {
                    let neighbor = prev.or(next).map(|(p, _)| p);
                    prev = Some((loop_exit(&gaps[g], neighbor), false));
                } else {
                    orient(&mut gaps[g], prev, next, max);
                    prev = Some((gaps[g].last_point(), true));
                }
            }
        }
    }
    items
}

pub(super) fn fill(
    area: &[ExPolygon],
    mut lines: Vec<Polyline>,
    island_ends: &[usize],
    params: &FillParams,
    flow: Flow,
    role: Role,
    s: &PrintSettings,
) -> Vec<Vec<ExtrusionPath>> {
    let origin = params.origin;
    let relative = |p: Point| Point::new(p.x - origin.x, p.y - origin.y);
    let grid = |p: Point| studio_grid::from_mica(relative(p));
    let local_area = area
        .iter()
        .map(|island| studio_grid::map_polygon(island, grid))
        .collect::<Vec<_>>();
    let local_lines = lines
        .iter()
        .map(|l| l.iter().copied().map(grid).collect())
        .collect::<Vec<_>>();
    let mut gaps = centerlines(&local_area, &local_lines, flow, s);
    let regular = |points| {
        vec![ExtrusionPath {
            points,
            role,
            flow,
            seam: None,
            overhang: None,
            perimeter_index: None,
            brick: None,
        }]
    };
    if gaps.is_empty() {
        return lines.into_iter().map(regular).collect();
    }
    for line in &mut lines {
        for p in line {
            *p = relative(*p);
        }
    }
    let angle = f64::from(
        params.angle.to_radians() as f32
            + Pattern::MonotonicLines.layer_angle(params.layer_id) as f32
            + std::f32::consts::FRAC_PI_2,
    );
    let items = route(
        &lines,
        island_ends,
        &mut gaps,
        angle,
        3. * flow.width * SCALE,
    );
    let mut paths = Vec::with_capacity(items.len());
    for item in items {
        let mut entity = match item {
            Item::Line(i) => regular(std::mem::take(&mut lines[i])),
            Item::Gap(g) => studio_gap_width::paths(&gaps[g], flow),
        };
        if entity.is_empty() {
            continue;
        }
        for path in &mut entity {
            for p in &mut path.points {
                p.x += origin.x;
                p.y += origin.y;
            }
        }
        paths.push(entity);
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::scale;

    fn point(x: f64, y: f64) -> Point {
        Point::from_mm(x, y)
    }
    fn gap(start: Point, end: Point) -> ThickPolyline {
        ThickPolyline {
            points: vec![start, end],
            width: vec![scale(0.2) as f64; 2],
            endpoints: (true, true),
        }
    }

    #[test]
    fn short_wipe_covers_the_boundary_between_nearby_line_ends() {
        let grid = |x, y| studio_grid::from_mica(point(x, y));
        let lines = vec![
            vec![grid(0., 0.), grid(4., 0.)],
            vec![grid(4., 0.4), grid(0., 0.4)],
        ];
        let wide = coverage(&lines, 10000., 40000., 0.);
        let narrow = coverage(&lines, 10000., 1000., 0.);
        let area = |polys: &[ExPolygon]| polys.iter().map(ExPolygon::area_mm2).sum::<f64>();
        assert!(area(&wide) > area(&narrow));
    }

    #[test]
    fn thin_island_without_primary_lines_obeys_the_gap_length_threshold() {
        let grid = |x, y| studio_grid::from_mica(point(x, y));
        let strip = ExPolygon {
            contour: vec![grid(0., 0.), grid(4., 0.), grid(4., 0.22), grid(0., 0.22)],
            holes: vec![],
        };
        let mut settings = PrintSettings::core_one_hf04_speed_pla();
        let flow = Flow::new(0.42, 0.2);
        let short = centerlines(std::slice::from_ref(&strip), &[], flow, &settings);
        assert!(short.iter().any(|g| g.length() > 3. * SCALE));
        settings.small_features.filter_out_gap_fill = 5.;
        assert!(centerlines(std::slice::from_ref(&strip), &[], flow, &settings).is_empty());
    }

    #[test]
    fn outer_gap_uses_its_own_island_boundary_and_preserves_a_short_wipe() {
        let lines = vec![
            vec![point(0., 0.), point(2., 0.)],
            vec![point(2., 0.4), point(0., 0.4)],
            vec![point(6., 0.), point(8., 0.)],
        ];
        let mut gaps = vec![gap(point(2.2, -0.05), point(2.1, 0.02))];
        let items = route(&lines, &[0, 2, 3], &mut gaps, 0., 0.8 * SCALE);
        assert!(matches!(
            items.as_slice(),
            [Item::Gap(0), Item::Line(0), Item::Line(1), Item::Line(2)]
        ));
    }

    #[test]
    fn a_gap_between_two_tracks_takes_its_direction_from_the_neighbors() {
        let lines = vec![
            vec![point(0., 0.), point(2., 0.)],
            vec![point(2., 1.), point(0., 1.)],
        ];
        let mut gaps = vec![gap(point(1.9, 0.7), point(1.9, 0.2))];
        let items = route(&lines, &[lines.len()], &mut gaps, 0., scale(1.) as f64);
        assert!(matches!(
            items.as_slice(),
            [Item::Line(0), Item::Gap(0), Item::Line(1)]
        ));
        assert_eq!(gaps[0].first_point(), point(1.9, 0.2));
    }
}
