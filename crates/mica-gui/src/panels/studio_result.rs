// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/slic3r/GUI/GCodeRenderer/BaseRenderer.cpp :: BaseRenderer::render_legend
// Source: bambustudio@23a3375893 src/libslic3r/Utils.hpp :: short_time, get_time_dhms
// Changes: The panel uses egui, Mica's slice statistics and the live renderer visibility masks.

//! Bambu Studio's Slicing Result overlay. The reference dimensions are in points at 100% DPI.

use crate::{
    app::App,
    preview::{ColorMode, Preview, TRAVEL, View, legend},
    theme,
    worker::Summary,
};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use mica_gcode::writer::MoveStats;

const WIDTH: f32 = 530.;
const TITLE_H: f32 = 34.;
const GREEN: Color32 = Color32::from_rgb(0, 174, 66);
const PANEL: Color32 = Color32::from_rgba_premultiplied(21, 21, 21, 204);
const COLUMNS: [f32; 6] = [12., 160., 223., 293., 353., 441.];

fn bounds(viewport: Rect) -> Rect {
    let margin = 124_f32.min(viewport.width() * 0.18);
    let width = WIDTH.min((viewport.width() - margin).max(0.));
    let right = viewport.right() - margin;
    Rect::from_min_size(
        pos2(right - width, viewport.top()),
        vec2(width, viewport.height().max(0.) * 0.75),
    )
}

fn text(ui: &Ui, r: Rect, x: f32, value: &str, bold: bool) {
    let font = if bold {
        theme::semibold(15.75)
    } else {
        theme::sans(15.)
    };
    ui.painter().with_clip_rect(r).text(
        pos2(r.left() + x, r.center().y),
        Align2::LEFT_CENTER,
        value,
        font,
        Color32::WHITE,
    );
}

fn row(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}

fn separator(ui: &Ui, rect: Rect) {
    let y = rect.bottom() - 0.5;
    ui.painter().hline(
        rect.x_range(),
        y,
        Stroke::new(1., Color32::from_white_alpha(150)),
    );
}

fn chevron(ui: &Ui, center: Pos2, width: f32, height: f32) {
    let stroke = Stroke::new(1.25, Color32::WHITE);
    let peak = center - vec2(0., height * 0.5);
    for sign in [-1., 1.] {
        ui.painter()
            .line_segment([peak, peak + vec2(sign * width * 0.5, height)], stroke);
    }
}

fn scheme_name(mode: ColorMode) -> &'static str {
    match mode {
        ColorMode::Feature => "Line Type",
        ColorMode::Tool => "Tool",
        ColorMode::ColorPrint => "Filament",
        ColorMode::Height => "Layer Height",
        ColorMode::Width => "Line Width",
        ColorMode::Fan => "Fan Speed",
        ColorMode::VolumetricFlow => "Flow",
        ColorMode::LayerTimeLog => "Layer Time",
        ColorMode::LayerTime => "Layer Time (linear)",
        other => other.label(),
    }
}

fn scheme(ui: &mut Ui, view: &mut View) {
    let header = row(ui, 32.);
    text(
        ui,
        header.translate(vec2(0., -3.)),
        12.,
        "Color Scheme",
        true,
    );
    let rect = Rect::from_min_size(header.min + vec2(121., 4.), vec2(240., 24.));
    ui.painter()
        .rect_filled(rect, 4., Color32::from_black_alpha(75));
    chevron(ui, rect.left_center() + vec2(13., 0.), 12., -4.);
    text(ui, rect, 28., scheme_name(view.color), false);
    let response = ui.interact(rect, ui.scope_id().with("scheme"), Sense::click());
    egui::Popup::menu(&response)
        .width(rect.width())
        .gap(0.)
        .frame(
            egui::Frame::new()
                .fill(Color32::from_gray(32))
                .inner_margin(4),
        )
        .show(|ui| {
            egui::ScrollArea::vertical()
                .max_height(280.)
                .show(ui, |ui| {
                    for mode in [
                        ColorMode::Feature,
                        ColorMode::ColorPrint,
                        ColorMode::Speed,
                        ColorMode::Height,
                        ColorMode::Width,
                        ColorMode::VolumetricFlow,
                        ColorMode::LayerTimeLog,
                        ColorMode::Fan,
                        ColorMode::Temperature,
                        ColorMode::ActualSpeed,
                        ColorMode::Acceleration,
                        ColorMode::LayerTime,
                        ColorMode::Tool,
                    ] {
                        let label = egui::RichText::new(scheme_name(mode)).color(Color32::WHITE);
                        if ui.selectable_label(mode == view.color, label).clicked() {
                            view.color = mode;
                            ui.close();
                        }
                    }
                });
        });
}

/// Studio truncates seconds, then rounds jobs of at least an hour to the nearest minute.
fn short_time(seconds: f64) -> String {
    let n = seconds.max(0.) as u64;
    if n == 0 && seconds > 0. {
        return "<1s".into();
    }
    if n >= 3600 {
        let minutes = n.saturating_add(30) / 60;
        let h = minutes / 60;
        if h >= 24 {
            format!("{}d{}h{}m", h / 24, h % 24, minutes % 60)
        } else {
            format!("{h}h{}m", minutes % 60)
        }
    } else if n >= 60 {
        format!("{}m{}s", n / 60, n % 60)
    } else {
        format!("{n}s")
    }
}

fn percent(part: f64, total: f64) -> String {
    if part <= 0. || total <= 0. {
        return "0%".into();
    }
    let pct = part / total * 100.;
    if pct <= 0.1 {
        "<0.1%".into()
    } else {
        format!("{pct:.1}%")
    }
}

fn swatch(ui: &Ui, r: Rect, c: Color32) {
    ui.painter().rect_filled(
        Rect::from_center_size(r.left_center() + vec2(18.5, -0.5), Vec2::splat(11.)),
        0.,
        c,
    );
}

/// The hit target includes the label and the statistics, as in Studio.
fn visibility_row(ui: &mut Ui, title: &str, color: Color32, mask: &mut u32, bit: usize) -> Rect {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::click());
    if response.clicked() {
        *mask ^= 1 << bit;
    }
    if response.hovered() {
        ui.painter()
            .rect_stroke(r, 0., Stroke::new(1., GREEN), egui::StrokeKind::Inside);
    }
    swatch(ui, r, color);
    let label = legend::truncated(
        ui.painter(),
        title.to_owned(),
        theme::sans(15.),
        Color32::WHITE,
        COLUMNS[1] - 32. - 4.,
    );
    if label.elided {
        response.on_hover_text(title);
    }
    ui.painter().galley(
        pos2(r.left() + 32., r.center().y - label.size().y * 0.5),
        label,
        Color32::WHITE,
    );
    check(ui, r, *mask & (1 << bit) != 0);
    r
}

fn check(ui: &Ui, r: Rect, checked: bool) {
    let box_rect = Rect::from_center_size(r.left_center() + vec2(455., 0.), Vec2::splat(18.));
    ui.painter()
        .rect_filled(box_rect, 0., Color32::from_gray(85));
    if checked {
        let c = box_rect.center();
        let mid = c + vec2(-2., 3.5);
        let pen = Stroke::new(2., GREEN);
        ui.painter().line_segment([c + vec2(-5.4, 0.), mid], pen);
        ui.painter().line_segment([mid, c + vec2(5.5, -4.)], pen);
    }
}

fn heading(ui: &mut Ui, titles: &[(&str, f32)]) {
    let r = row(ui, 23.);
    for &(title, offset) in titles {
        text(ui, r.translate(vec2(0., -2.)), offset, title, true);
    }
    separator(ui, r);
}

fn amount(ui: &Ui, r: Rect, mm: f64, grams: f64, offsets: [f32; 2]) {
    text(ui, r, offsets[0], &format!("{:.2} m", mm / 1000.), false);
    text(ui, r, offsets[1], &format!("{grams:.2} g"), false);
}

fn role_name(p: &Preview, role: usize) -> &'static str {
    if let Some((slot, name)) = p.relabel
        && role == slot
    {
        return name;
    }
    match role {
        6 => "Internal solid infill",
        _ => p.role_name(role),
    }
}

fn numeric_legend(ui: &mut Ui, view: &View, p: &Preview) {
    let mode = view.color;
    let unit = mode.unit();
    let label = if unit.is_empty() {
        scheme_name(mode).into()
    } else {
        format!("{} ({unit})", scheme_name(mode))
    };
    heading(ui, &[(&label, 12.)]);
    if let Some(range) = legend::raw_range(mode, p) {
        let single = legend::single_value(mode, p);
        let vals = if let Some(v) = single {
            vec![v]
        } else {
            legend::ticks(range.min, range.max, 10, mode == ColorMode::LayerTimeLog)
        };
        let last = vals.len() - 1;
        for (i, &v) in vals.iter().enumerate().rev() {
            let r = row(ui, 24.);
            let t = if last == 0 {
                0.
            } else {
                i as f32 / last as f32
            };
            swatch(ui, r, theme::to_color32(legend::studio_gradient(t)));
            text(ui, r, 32., &legend::tick_text(mode, v), false);
        }
    }
}

impl App {
    pub(crate) fn studio_result(&mut self, ctx: &egui::Context, viewport: Rect) {
        let Some(f) = self.finished() else { return };
        let p = f.preview.clone();
        let summary = f.summary.clone();
        let stats = f.stats;
        let tool_colors = self.tool_colors_f32();
        let view = &mut self.view;
        let bounds = bounds(viewport);
        if bounds.width() < 1. || bounds.height() < TITLE_H {
            return;
        }
        let id = egui::Id::unique("Bambu Studio Slicing Result");
        let folded_id = id.with("folded");
        let mut folded = ctx.data(|d| d.get_temp::<bool>(folded_id)).unwrap_or(false);
        egui::Area::new(id)
            .order(egui::Order::Middle)
            .fixed_pos(bounds.min)
            .constrain(false)
            .default_size(bounds.size())
            .show(ctx, |ui| {
                ui.set_width(bounds.width());
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                egui::Frame::new().fill(PANEL).show(ui, |ui| {
                    let (r, toggle) = ui.allocate_exact_size(
                        vec2(bounds.width(), if folded { 32. } else { TITLE_H }),
                        Sense::click(),
                    );
                    ui.painter()
                        .rect_filled(r, 0., Color32::from_black_alpha(72));
                    text(ui, r.translate(vec2(0., -1.)), 12., "Slicing Result", true);
                    let c = r.right_center() - vec2(21., 0.);
                    let h = if folded { -4.5 } else { 4.5 };
                    chevron(ui, c - vec2(0., 2.), 14., h);
                    chevron(ui, c + vec2(0., 2.), 14., h);
                    if toggle.clicked() {
                        folded = !folded;
                        ui.data_mut(|d| d.insert_temp(folded_id, folded));
                    }
                    if folded {
                        return;
                    }
                    egui::ScrollArea::both()
                        .max_height(bounds.height() - TITLE_H)
                        .min_scrolled_height(0.)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_width(WIDTH);
                            scheme(ui, view);
                            match view.color {
                                ColorMode::Feature => feature_table(ui, view, &p, &summary, &stats),
                                ColorMode::ColorPrint | ColorMode::Tool => {
                                    filament_table(ui, view, &p, &summary, &tool_colors, &stats)
                                }
                                _ => numeric_legend(ui, view, &p),
                            }
                            ui.add_space(8.);
                        });
                });
            });
    }
}

/// Prefer filament from the timed G-code pass. A file without machine data falls back
/// to splitting each filament's declared length and weight by the role's extruded volume.
fn role_amount(p: &Preview, summary: &Summary, stats: &MoveStats, role: usize) -> (f64, f64) {
    if let Some(bambu) = &stats.bambu {
        let amount = bambu.material[role];
        return (amount.mm, amount.grams);
    }
    let mut mm = 0.;
    let mut grams = 0.;
    for tool in &summary.tools {
        let Some(bucket) = p.stats.tools.get(tool.tool) else {
            continue;
        };
        if bucket.volume_mm3 > 0. {
            let share = p.stats.role_tool_volume[role][tool.tool] / bucket.volume_mm3;
            mm += share * tool.filament_mm;
            grams += share * tool.grams;
        }
    }
    (mm, grams)
}

fn estimate_section(
    ui: &mut Ui,
    p: &Preview,
    summary: &Summary,
    stats: &MoveStats,
    show_filament: bool,
) {
    let timelapse = stats.bambu.as_ref().map_or(0., |b| b.timelapse_s);
    let value_x = if timelapse > 0. { 213. } else { 159. };
    ui.add_space(10.);
    let section = row(ui, 25.);
    let title = if show_filament {
        "Total Estimation"
    } else {
        "Time Estimation"
    };
    text(ui, section.translate(vec2(0., -2.)), 12., title, true);
    separator(ui, section);
    if show_filament {
        let r = row(ui, 22.);
        text(ui, r, 12., "Total Filament:", false);
        amount(
            ui,
            r,
            summary.filament_mm,
            summary.grams,
            [value_x, value_x + 64.],
        );
        let mut excluded = (0., 0.);
        for role in [12, 13, 15, 18, 19, 20] {
            let (mm, g) = role_amount(p, summary, stats, role);
            excluded.0 += mm;
            excluded.1 += g;
        }
        let r = row(ui, 22.);
        text(ui, r, 12., "Model Filament:", false);
        amount(
            ui,
            r,
            (summary.filament_mm - excluded.0).max(0.),
            (summary.grams - excluded.1).max(0.),
            [value_x, value_x + 64.],
        );
        let r = row(ui, 22.);
        text(ui, r, 12., "Cost:", false);
        text(ui, r, value_x, &format!("{:.2}", summary.cost), false);
    }
    let mut time_row = |name, value: String| {
        let r = row(ui, 22.);
        text(ui, r, 12., name, false);
        text(ui, r, value_x, &value, false);
    };
    if let Some(prepare) = stats.prepare_time_s {
        if timelapse > 0. {
            time_row(
                "Prepare and timelapse time:",
                format!("{} + {}", short_time(prepare), short_time(timelapse)),
            );
        } else {
            time_row("Prepare time:", short_time(prepare));
        }
        time_row(
            "Model printing time:",
            short_time((summary.time_s - prepare - timelapse).max(0.)),
        );
    }
    time_row("Total time:", short_time(summary.time_s));
}

fn feature_table(ui: &mut Ui, view: &mut View, p: &Preview, summary: &Summary, stats: &MoveStats) {
    heading(
        ui,
        &[
            ("Line Type", COLUMNS[0]),
            ("Time", COLUMNS[1]),
            ("Percent", COLUMNS[2]),
            ("Used filament", COLUMNS[3]),
            ("Display", COLUMNS[5]),
        ],
    );
    let order = [
        4,
        2,
        3,
        5,
        6,
        17,
        9,
        16,
        10,
        7,
        8,
        11,
        0,
        1,
        12,
        13,
        18,
        19,
        15,
        21,
        20,
        22,
        23,
        TRAVEL as usize,
    ];
    for role in order {
        let bucket = &p.stats.roles[role];
        if bucket.count == 0 {
            continue;
        }
        let rgb = legend::studio_role_color(p, role);
        let c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        let r = visibility_row(ui, role_name(p, role), c, &mut view.mask, role);
        if let Some(bambu) = &stats.bambu {
            let time = bambu.seconds[role];
            text(ui, r, COLUMNS[1], &short_time(time), false);
            text(ui, r, COLUMNS[2], &percent(time, summary.time_s), false);
        }
        if role != TRAVEL as usize {
            let (mm, g) = role_amount(p, summary, stats, role);
            amount(ui, r, mm, g, [COLUMNS[3], COLUMNS[4]]);
        }
        if stats.bambu.is_none() {
            ui.interact(r, ui.scope_id().with(("role estimate", role)), Sense::hover())
                .on_hover_text("This file did not supply the Bambu motion profile. Filament is allocated by extruded volume per tool.");
        }
    }
    for (bit, name, rgb) in [
        (crate::preview::RETRACT, "Retract", [205, 34, 214]),
        (crate::preview::UNRETRACT, "Unretract", [73, 173, 207]),
        (crate::preview::WIPE, "Wipe", [255, 255, 0]),
        (crate::preview::SEAM, "Seams", [230, 230, 230]),
    ] {
        let c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        if p.stats.roles[bit as usize].count > 0 {
            visibility_row(ui, name, c, &mut view.mask, bit as usize);
        } else {
            let r = row(ui, 24.);
            swatch(ui, r, c);
            text(ui, r, 32., name, false);
            disabled_check(ui, r, name);
        }
    }
    estimate_section(ui, p, summary, stats, true);
}

fn disabled_check(ui: &Ui, r: Rect, name: &str) {
    let response = ui.interact(
        r,
        ui.scope_id().with(("missing records", name)),
        Sense::hover(),
    );
    response.on_hover_text(format!("This preview contains no separate {name} records."));
    let mark = Rect::from_center_size(r.left_center() + vec2(455., 0.), Vec2::splat(18.));
    ui.painter().rect_filled(mark, 0., Color32::from_gray(70));
}

fn filament_table(
    ui: &mut Ui,
    view: &mut View,
    p: &Preview,
    summary: &Summary,
    tool_colors: &[[f32; 3]],
    stats: &MoveStats,
) {
    heading(
        ui,
        &[
            ("Filament", 12.),
            ("Used filament", 160.),
            ("Time", 310.),
            ("Display", 441.),
        ],
    );
    for t in &summary.tools {
        let c = tool_colors
            .get(t.tool)
            .copied()
            .unwrap_or_else(|| legend::tool_color(t.tool));
        let r = visibility_row(
            ui,
            &format!("{} {}", t.tool + 1, t.material),
            theme::to_color32(c),
            &mut view.tool_mask,
            t.tool,
        );
        amount(ui, r, t.filament_mm, t.grams, [160., 223.]);
        if let Some(seconds) = stats
            .bambu
            .as_ref()
            .and_then(|b| b.tool_seconds.get(t.tool))
        {
            text(ui, r, 310., &short_time(*seconds), false);
        }
    }
    if view.color == ColorMode::ColorPrint
        && let Some(changes) = &p.color_print
    {
        for seg in &changes.segments {
            let z = |i| p.layers.get(i).map_or(0., |l: &crate::preview::Layer| l.z);
            let r = row(ui, 24.);
            swatch(
                ui,
                r,
                theme::to_color32(changes.swatch_color(seg.swatch, tool_colors)),
            );
            text(
                ui,
                r,
                32.,
                &format!("{:.2}–{:.2} mm", z(seg.first), z(seg.last)),
                false,
            );
        }
    }
    estimate_section(ui, p, summary, stats, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_legend_bounds_follow_viewport_and_leave_the_layer_rail_clear() {
        let full = bounds(Rect::from_min_max(pos2(0., 71.), pos2(1440., 941.)));
        assert_eq!(full.min, pos2(786., 71.));
        assert_eq!(full.width(), 530.);
        for width in [140., 400., 640.] {
            let viewport = Rect::from_min_size(pos2(100., 120.), vec2(width, 360.));
            let panel = bounds(viewport);
            assert!(viewport.contains_rect(panel));
            assert!(panel.right() < viewport.right());
        }
    }

    #[test]
    fn studio_time_and_percentage_labels_keep_small_nonzero_values() {
        assert_eq!(short_time(0.3), "<1s");
        assert_eq!(short_time(3_599.), "59m59s");
        assert_eq!(short_time(3_630.), "1h1m");
        assert_eq!(percent(0.01, 100.), "<0.1%");
        assert_eq!(percent(9., 100.), "9.0%");
    }
}
