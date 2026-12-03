// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/slic3r/GUI/IMSlider.cpp :: IMSlider::render, IMSlider::vertical_slider, IMSlider::horizontal_slider, IMSlider::switch_one_layer_mode
// Source: bambustudio@23a3375893 src/slic3r/GUI/GCodeRenderer/AdvancedRenderer.cpp :: AdvancedRenderer::update_moves_slider, Layer::update_visible_segment_list
// Changes: Position egui controls on the active canvas, draw Studio's handles and callouts, and map visible moves to Mica's on-disk segment ranges.

use super::{Handle, Preview, View, order, to_pixel, to_value};
use crate::{keymap::Act, preview::layer_gcode, theme};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Sense, Shape, Stroke, Vec2, pos2, vec2};
use std::{path::PathBuf, sync::Arc};

const GREEN: Color32 = Color32::from_rgb(0, 174, 66);
const RADIUS: f32 = 12.;
const EM_SCALE: f32 = 1.2; // wxGTK em_unit() / 10 on the 1× reference display.

pub fn layer_rect(bounds: Rect) -> Rect {
    let pad = 0.1 * bounds.height();
    Rect::from_min_max(
        pos2(
            (bounds.right() - 124.).max(bounds.left()),
            bounds.top() + pad,
        ),
        pos2(bounds.right(), bounds.bottom() - pad),
    )
}

pub fn move_rect(bounds: Rect) -> Rect {
    // At small widths reserve enough room for both the groove and the number.
    let margin = (0.2 * bounds.width())
        .max(113.)
        .min(((bounds.width() - 120.) * 0.5).max(0.));
    Rect::from_min_max(
        pos2(
            bounds.left() + margin,
            (bounds.bottom() - 64.).max(bounds.top()),
        ),
        pos2(bounds.right() - margin, bounds.bottom()),
    )
}

fn colors(ui: &egui::Ui) -> (Color32, Color32) {
    if ui.visuals().dark_mode {
        (Color32::from_rgb(65, 65, 71), Color32::from_rgb(45, 45, 49))
    } else {
        (Color32::WHITE, Color32::from_gray(206))
    }
}

fn selected(ui: &egui::Ui) -> Handle {
    ui.data(|d| d.get_temp(ui.scope_id().with("studio selected layer handle")))
        .unwrap_or(Handle::High)
}

fn set_selected(ui: &egui::Ui, handle: Handle) {
    ui.data_mut(|d| d.insert_temp(ui.scope_id().with("studio selected layer handle"), handle));
}

fn set_layer(view: &mut View, handle: Handle, value: usize, one_layer: bool) {
    let (low, high) = if one_layer {
        (value, value)
    } else {
        match handle {
            Handle::High => order(view.low, value, false),
            Handle::Low => order(value, view.high, true),
        }
    };
    if (view.low, view.high) != (low, high) {
        (view.low, view.high) = (low, high);
        view.moves = u64::MAX;
    }
}

fn toggle_layer(ui: &egui::Ui, view: &mut View, one_layer: &mut bool, max: usize) {
    if view.layer_ui.dialog.is_some() {
        return;
    }
    let id = ui.scope_id().with("studio range before single layer");
    let handle = selected(ui);
    if *one_layer {
        let (low, high) = ui
            .data_mut(|d| d.remove_temp::<(usize, usize)>(id))
            .filter(|&(l, h)| l <= h && h <= max)
            .unwrap_or((0, max));
        match handle {
            Handle::Low => view.high = high.max(view.low),
            Handle::High => view.low = low.min(view.high),
        }
    } else {
        ui.data_mut(|d| d.insert_temp(id, (view.low, view.high)));
        match handle {
            Handle::Low => view.high = view.low,
            Handle::High => view.low = view.high,
        }
    }
    *one_layer = !*one_layer;
    view.moves = u64::MAX;
}

/// Visible ordinal -> one-past-the-record offset used by the renderer. The last
/// ordinal includes trailing hidden records, so reaching the end leaves scrub mode.
#[derive(Default)]
struct VisibleMoves {
    raw_count: u64,
    offsets: Option<Vec<u64>>,
}

impl VisibleMoves {
    fn len(&self) -> usize {
        self.offsets
            .as_ref()
            .map_or(self.raw_count as usize, Vec::len)
    }

    fn ordinal(&self, raw: u64) -> usize {
        self.offsets.as_ref().map_or_else(
            || raw.min(self.raw_count) as usize,
            |offsets| offsets.partition_point(|&offset| offset <= raw),
        )
    }

    fn raw(&self, ordinal: usize) -> u64 {
        if ordinal >= self.len() {
            return u64::MAX;
        }
        if ordinal == 0 {
            return 0;
        }
        self.offsets
            .as_ref()
            .map_or(ordinal as u64, |offsets| offsets[ordinal - 1])
    }
}

#[derive(Clone, PartialEq)]
struct MoveKey {
    job: PathBuf,
    start: u64,
    count: u64,
    roles: u32,
    tools: u32,
}

fn visible_moves(ui: &egui::Ui, preview: &Preview, view: &View) -> Arc<VisibleMoves> {
    let Some(layer) = preview.layers.get(view.high) else {
        return Arc::default();
    };
    let id = ui.scope_id().with("studio visible layer moves");
    let key = MoveKey {
        job: preview.job.path.clone(),
        start: layer.start,
        count: layer.count,
        roles: view.mask,
        tools: view.tool_mask,
    };
    if let Some((old, moves)) = ui.data(|d| d.get_temp::<(MoveKey, Arc<VisibleMoves>)>(id))
        && old == key
    {
        return moves;
    }
    let mut offsets = Vec::new();
    let mut raw = 0;
    let mut arc = preview
        .arc_moves
        .partition_point(|range| range.end <= layer.start);
    let read = preview.read_batches(layer.start..layer.start + layer.count, |batch| {
        for segment in batch {
            raw += 1;
            let absolute_end = layer.start + raw;
            let in_arc = preview
                .arc_moves
                .get(arc)
                .is_some_and(|range| range.start < absolute_end && absolute_end < range.end);
            if preview
                .arc_moves
                .get(arc)
                .is_some_and(|range| range.end == absolute_end)
            {
                arc += 1;
            }
            if !in_arc && view.shows(segment) {
                offsets.push(raw);
            }
        }
    });
    let moves = Arc::new(VisibleMoves {
        raw_count: layer.count,
        offsets: (read.is_ok() && offsets.len() as u64 != layer.count).then_some(offsets),
    });
    ui.data_mut(|d| d.insert_temp(id, (key, moves.clone())));
    moves
}

pub fn preview_keys(
    ui: &egui::Ui,
    keys: &[Act],
    preview: &Preview,
    view: &mut View,
    one_layer: &mut bool,
) -> bool {
    let Some(max) = preview.layers.len().checked_sub(1) else {
        return false;
    };
    let before = (view.low, view.high, view.moves, *one_layer);
    view.high = view.high.min(max);
    view.low = if *one_layer {
        view.high
    } else {
        view.low.min(view.high)
    };
    let handle = selected(ui);
    for &act in keys {
        match act {
            Act::OneLayer => toggle_layer(ui, view, one_layer, max),
            Act::Layer { up, fast } => {
                let current = if handle == Handle::Low {
                    view.low
                } else {
                    view.high
                };
                let step = if fast { 5 } else { 1 };
                let value = if up {
                    current.saturating_add(step).min(max)
                } else {
                    current.saturating_sub(step)
                };
                set_layer(view, handle, value, *one_layer);
            }
            Act::Moves { forward, fast } => {
                let index = visible_moves(ui, preview, view);
                let current = index.ordinal(view.moves);
                let step = if fast { 5 } else { 1 };
                if forward && current == index.len() && view.high < max {
                    view.high += 1;
                    view.moves = 0;
                } else if !forward && current == 0 && view.high > view.low {
                    view.high -= 1;
                    view.moves = u64::MAX;
                } else {
                    let value = if forward {
                        current.saturating_add(step).min(index.len())
                    } else {
                        current.saturating_sub(step)
                    };
                    view.moves = index.raw(value);
                }
                if *one_layer {
                    view.low = view.high;
                }
            }
            Act::MovesStart => view.moves = 0,
            Act::MovesEnd => view.moves = u64::MAX,
            Act::LayerGCode { add } => view.layer_ui.key = Some(add),
            _ => {}
        }
    }
    before != (view.low, view.high, view.moves, *one_layer)
}

struct LayerTrack {
    x: f32,
    single_x: f32,
    top: f32,
    bottom: f32,
    separation: f32,
}

impl LayerTrack {
    fn new(rect: Rect) -> Self {
        let inset = (30. * EM_SCALE + 6.).min(rect.height() * 0.5);
        let top = rect.top() + inset;
        let bottom = rect.bottom() - inset;
        let x = rect.right() - 34f32.min(rect.width() * 0.5);
        Self {
            x,
            single_x: (x - 26.).max(rect.left()),
            top,
            bottom,
            separation: RADIUS.min((bottom - top).max(0.) * 0.5),
        }
    }

    fn endpoints(&self, handle: Handle, one_layer: bool) -> (f32, f32) {
        if one_layer {
            return (self.bottom, self.top);
        }
        match handle {
            Handle::High => (self.bottom - self.separation, self.top),
            Handle::Low => (self.bottom, self.top + self.separation),
        }
    }

    fn center(&self, handle: Handle, value: usize, max: usize, one_layer: bool) -> Pos2 {
        let (bottom, top) = self.endpoints(handle, one_layer);
        pos2(
            if one_layer { self.single_x } else { self.x },
            to_pixel(value, max, bottom, top),
        )
    }
}

fn handle(painter: &Painter, center: Pos2, bg: Color32, plus: bool) {
    painter.circle_filled(center, RADIUS, bg);
    painter.circle_filled(center, RADIUS - 2., GREEN);
    if plus {
        for axis in [vec2(6., 0.), vec2(0., 6.)] {
            painter.line_segment([center - axis, center + axis], Stroke::new(1., bg));
        }
    }
}

// The Studio overlay uses an 18-point row for both layer and move callouts.
fn callout_text(painter: &Painter, text: String) -> Arc<egui::Galley> {
    let format = egui::TextFormat {
        font_id: theme::sans(15.),
        color: GREEN,
        line_height: Some(18.),
        ..Default::default()
    };
    painter.layout_job(egui::text::LayoutJob::single_section(text, format))
}

#[allow(clippy::too_many_arguments)]
fn draw_layer_label(
    painter: &Painter,
    bounds: Rect,
    center: Pos2,
    handle: Handle,
    one_layer: bool,
    value: usize,
    z: f32,
    bg: Color32,
) {
    // Studio uses right-justified five-character fields in a proportional font.
    let text = format!("{:>5}\n{:>5.2}", value + 1, z);
    let galley = callout_text(painter, text);
    let size = galley.size() + vec2(9., 4.);
    let right = center.x - RADIUS - if one_layer { 0. } else { 9. };
    let y = if one_layer {
        center.y - size.y * 0.5
    } else if handle == Handle::Low {
        center.y
    } else {
        center.y - size.y
    };
    let card = Rect::from_min_size(pos2(right - size.x, y), size);
    let card = card.translate(crate::viewport::clamp_shift(bounds, card));
    painter.rect_filled(card, 2., bg);
    if !one_layer {
        let (edge, dy) = if handle == Handle::Low {
            (card.right_top(), 8.)
        } else {
            (card.right_bottom(), -8.)
        };
        let edge = edge - vec2(2., 0.);
        painter.add(Shape::convex_polygon(
            vec![edge, edge + vec2(0., dy), edge + vec2(9., 0.)],
            bg,
            Stroke::NONE,
        ));
    }
    painter.galley(card.min + vec2(5., 2.), galley, GREEN);
}

fn layer_button(ui: &mut egui::Ui, bounds: Rect, one_layer: bool) -> bool {
    let center = pos2(
        bounds.right() - 34f32.min(bounds.width() * 0.5),
        bounds.bottom() - 34f32.min(bounds.height() * 0.5),
    );
    let rect = Rect::from_center_size(center, Vec2::splat(28.)).intersect(bounds);
    let response = ui
        .interact(rect, ui.scope_id().with("studio one layer"), Sense::click())
        .on_hover_text("Toggle path view to current layer/all layers");
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Current layer only"));
    macro_rules! icon {
        ($name:literal) => {
            (
                $name,
                include_bytes!(concat!("../../../assets/studio-ui/", $name, ".svg")).as_slice(),
            )
        };
    }
    let (name, svg) = match (
        one_layer,
        ui.visuals().dark_mode,
        response.hovered() || response.has_focus(),
    ) {
        (false, false, false) => icon!("one_layer_off"),
        (false, false, true) => icon!("one_layer_off_hover"),
        (false, true, false) => icon!("one_layer_off_dark"),
        (false, true, true) => icon!("one_layer_off_hover_dark"),
        (true, false, false) => icon!("one_layer_on"),
        (true, false, true) => icon!("one_layer_on_hover"),
        (true, true, false) => icon!("one_layer_on_dark"),
        (true, true, true) => icon!("one_layer_on_hover_dark"),
    };
    crate::viewport::icons::studio_icon(&ui.painter_at(bounds), rect, name, svg, None, true);
    response.clicked()
}

fn wheel_step(ui: &egui::Ui, hovered: bool) -> isize {
    if !hovered {
        return 0;
    }
    ui.input(|i| {
        let delta: f32 = i
            .events
            .iter()
            .filter_map(|event| match event {
                egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                _ => None,
            })
            .sum();
        if delta == 0. {
            return 0;
        }
        let step = if i.modifiers.shift || i.modifiers.ctrl || i.modifiers.command {
            5
        } else {
            1
        };
        if delta > 0. { step } else { -step }
    })
}

#[allow(clippy::too_many_arguments)]
pub fn layer_slider(
    ui: &mut egui::Ui,
    rect: Rect,
    bounds: Rect,
    preview: &Preview,
    view: &mut View,
    one_layer: &mut bool,
    gcode: Option<&layer_gcode::LayerGCode<'_>>,
    edits: &mut Vec<layer_gcode::Edit>,
) -> bool {
    let Some(max) = preview.layers.len().checked_sub(1) else {
        return false;
    };
    view.high = view.high.min(max);
    view.low = if *one_layer {
        view.high
    } else {
        view.low.min(view.high)
    };
    let before = (view.low, view.high, view.moves, *one_layer);
    let track = LayerTrack::new(rect);
    let mut active = selected(ui);
    let hit = Rect::from_min_max(pos2((track.x - 55.).max(rect.left()), rect.top()), rect.max);
    let response = ui.interact(
        hit,
        ui.scope_id().with("studio layer track"),
        Sense::click_and_drag(),
    );
    let h = track.center(Handle::High, view.high, max, *one_layer);
    let l = track.center(Handle::Low, view.low, max, *one_layer);
    if !*one_layer
        && (response.drag_started() || response.clicked() || response.secondary_clicked())
        && let Some(point) = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| response.interact_pointer_pos())
    {
        let dist = |p: Pos2| (point - p).length_sq();
        if dist(l).min(dist(h)) <= RADIUS * RADIUS {
            active = if dist(l) < dist(h) {
                Handle::Low
            } else {
                Handle::High
            };
            set_selected(ui, active);
        }
    }
    if (response.dragged() || response.clicked())
        && let Some(point) = response.interact_pointer_pos()
    {
        let (bottom, top) = track.endpoints(active, *one_layer);
        set_layer(
            view,
            active,
            to_value(point.y, max, bottom, top),
            *one_layer,
        );
    }
    let step = wheel_step(ui, response.hovered());
    if step != 0 {
        let old = if active == Handle::High {
            view.high
        } else {
            view.low
        };
        set_layer(
            view,
            active,
            old.saturating_add_signed(step).min(max),
            *one_layer,
        );
    }

    let painter = ui.painter_at(bounds);
    let (bg, groove) = colors(ui);
    painter.rect_filled(
        Rect::from_min_max(
            pos2(track.x - 12., track.top - 12.),
            pos2(track.x + 12., track.bottom + 12.),
        ),
        12.,
        bg,
    );
    painter.rect_filled(
        Rect::from_min_max(
            pos2(track.x - 6., track.top - 6.),
            pos2(track.x + 6., track.bottom + 6.),
        ),
        6.,
        groove,
    );
    let h = track.center(Handle::High, view.high, max, *one_layer);
    let l = track.center(Handle::Low, view.low, max, *one_layer);
    if *one_layer {
        painter.line_segment(
            [pos2(track.x - 14., h.y), pos2(track.x + 14., h.y)],
            Stroke::new(2., GREEN),
        );
    } else {
        painter.rect_filled(
            Rect::from_min_max(pos2(track.x - 6., h.y), pos2(track.x + 6., l.y)),
            0.,
            GREEN,
        );
    }
    for &layer in &preview.stats.tool_changes {
        let y = track.center(active, layer.min(max), max, *one_layer).y;
        painter.line_segment(
            [pos2(track.x - 22., y), pos2(track.x - 14., y)],
            Stroke::new(1., theme::WARNING),
        );
    }
    for (which, center, layer) in [(Handle::Low, l, view.low), (Handle::High, h, view.high)] {
        if *one_layer && which == Handle::Low {
            continue;
        }
        handle(&painter, center, bg, false);
        draw_layer_label(
            &painter,
            bounds,
            center,
            which,
            *one_layer,
            layer,
            preview.layers[layer].z,
            bg,
        );
    }
    let current = if active == Handle::High { h } else { l };
    handle(&painter, current, bg, true);
    let mut changed = false;
    if let Some(gcode) = gcode {
        let zs = preview.layer_zs();
        let init = view.layer_ui.clone();
        let mut layer = if active == Handle::High {
            view.high
        } else {
            view.low
        };
        let y_of = |v| track.center(active, v, max, *one_layer).y;
        let button = Rect::from_center_size(current, Vec2::splat(2. * RADIUS));
        if layer_gcode::ui(
            ui,
            bounds,
            track.x,
            &zs,
            &y_of,
            &mut layer,
            &mut view.layer_ui,
            gcode,
            edits,
            Some((button, &response)),
        ) {
            set_layer(view, active, layer, *one_layer);
        }
        changed = view.layer_ui != init;
    }
    if layer_button(ui, bounds, *one_layer) {
        toggle_layer(ui, view, one_layer, max);
    }
    changed || before != (view.low, view.high, view.moves, *one_layer)
}

pub fn move_slider(
    ui: &mut egui::Ui,
    rect: Rect,
    bounds: Rect,
    preview: &Preview,
    view: &mut View,
) -> bool {
    let moves = visible_moves(ui, preview, view);
    let max = moves.len();
    let before = view.moves;
    let response = ui.interact(
        rect,
        ui.scope_id().with("studio move track"),
        Sense::click_and_drag(),
    );
    let y = (rect.bottom() - 34.).max(rect.top());
    let left = rect.left() + 10f32.min(rect.width() * 0.25);
    let reserve = (50. * EM_SCALE + 10.).min(rect.width() * 0.7);
    let right = (rect.right() - reserve).max(left);
    let inset = 6f32.min((right - left) * 0.5);
    let (start, end) = (left + inset, right - inset);
    if (response.clicked() || response.dragged())
        && let Some(p) = response.interact_pointer_pos()
    {
        view.moves = moves.raw(to_value(p.x, max, start, end));
    }
    let step = wheel_step(ui, response.hovered());
    if step != 0 {
        view.moves = moves.raw(
            moves
                .ordinal(view.moves)
                .saturating_add_signed(step)
                .min(max),
        );
    }
    let current = moves.ordinal(view.moves);
    let center = pos2(to_pixel(current, max, start, end), y);
    let (bg, groove) = colors(ui);
    let painter = ui.painter_at(bounds);
    painter.rect_filled(
        Rect::from_min_max(pos2(left - 6., y - 12.), pos2(right + 6., y + 12.)),
        12.,
        bg,
    );
    painter.rect_filled(
        Rect::from_min_max(pos2(left, y - 6.), pos2(right, y + 6.)),
        6.,
        groove,
    );
    painter.rect_filled(
        Rect::from_min_max(pos2(left, y - 6.), pos2(center.x, y + 6.)),
        6.,
        GREEN,
    );
    handle(&painter, center, bg, false);
    let galley = callout_text(&painter, current.to_string());
    let size = galley.size() + vec2(10., 4.);
    let card = Rect::from_min_size(pos2(center.x + 20., center.y - size.y * 0.5), size);
    let card = card.translate(crate::viewport::clamp_shift(bounds, card));
    painter.rect_filled(card, 2., bg);
    let tip = card.left_center();
    painter.add(Shape::convex_polygon(
        vec![
            tip + vec2(0., -3.5),
            tip + vec2(0., 3.5),
            tip - vec2(6., 0.),
        ],
        bg,
        Stroke::NONE,
    ));
    painter.galley(card.min + vec2(5., 2.), galley, GREEN);
    before != view.moves
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_handles_use_distinct_ranges_even_when_showing_the_same_layer() {
        let canvas = Rect::from_min_max(pos2(0., 71.), pos2(1440., 941.));
        let track = LayerTrack::new(layer_rect(canvas));
        assert_eq!(track.center(Handle::High, 99, 99, false), pos2(1406., 200.));
        assert_eq!(track.center(Handle::Low, 0, 99, false), pos2(1406., 812.));
        for value in [0, 30, 99] {
            let hi = track.center(Handle::High, value, 99, false);
            let lo = track.center(Handle::Low, value, 99, false);
            assert!((lo.y - hi.y - RADIUS).abs() < 0.001);
        }
        let moves = move_rect(canvas);
        assert_eq!(moves.left(), 288.);
        assert_eq!(moves.right(), 1152.);
    }

    #[test]
    fn narrow_canvases_keep_both_slider_ranges_ordered() {
        for size in [vec2(1., 1.), vec2(80., 35.), vec2(240., 110.)] {
            let bounds = Rect::from_min_size(pos2(82., 71.), size);
            let track = LayerTrack::new(layer_rect(bounds));
            for h in [Handle::Low, Handle::High] {
                let (bottom, top) = track.endpoints(h, false);
                assert!(bottom >= top);
                assert!(bounds.contains(pos2(track.x, bottom)));
                assert!(bounds.contains(track.center(h, 2, 4, true)));
            }
            assert!(bounds.contains_rect(move_rect(bounds)));
        }
    }

    #[test]
    fn one_layer_restores_the_other_handle_after_scrubbing() {
        egui::__run_test_ui(|ui| {
            let mut view = View {
                low: 13,
                high: 75,
                ..View::default()
            };
            let mut single = false;
            set_selected(ui, Handle::Low);
            toggle_layer(ui, &mut view, &mut single, 99);
            assert_eq!((single, view.low, view.high), (true, 13, 13));
            set_layer(&mut view, Handle::Low, 20, single);
            toggle_layer(ui, &mut view, &mut single, 99);
            assert_eq!((single, view.low, view.high), (false, 20, 75));

            set_selected(ui, Handle::High);
            toggle_layer(ui, &mut view, &mut single, 99);
            assert_eq!((single, view.low, view.high), (true, 75, 75));
            set_layer(&mut view, Handle::High, 5, single);
            toggle_layer(ui, &mut view, &mut single, 99);
            assert_eq!((single, view.low, view.high), (false, 5, 5));
        });
    }

    #[test]
    fn visible_ordinals_scrub_across_hidden_segments_to_the_actual_render_range() {
        let index = VisibleMoves {
            raw_count: 7,
            offsets: Some(vec![2, 4, 6]),
        };
        assert_eq!(
            (index.ordinal(0), index.ordinal(1), index.ordinal(3)),
            (0, 0, 1)
        );
        assert_eq!((index.raw(0), index.raw(1), index.raw(2)), (0, 2, 4));
        assert_eq!(index.raw(3), u64::MAX);
        assert_eq!(index.ordinal(u64::MAX), 3);
    }
}
