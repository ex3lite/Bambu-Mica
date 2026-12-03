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
        theme::semibold(15.5)
    } else {
        theme::sans(15.)
    };
    ui.painter().with_clip_rect(r).text(
        pos2(r.left() + x, r.center().y + 1.),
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

const SCHEMES: [ColorMode; 11] = [
    ColorMode::Summary,
    ColorMode::Feature,
    ColorMode::ColorPrint,
    ColorMode::Speed,
    ColorMode::Height,
    ColorMode::Width,
    ColorMode::VolumetricFlow,
    ColorMode::LayerTimeLog,
    ColorMode::Fan,
    ColorMode::AuxiliaryFan,
    ColorMode::Temperature,
];

fn scheme_name(mode: ColorMode) -> &'static str {
    match mode {
        ColorMode::Feature => "Line Type",
        ColorMode::ColorPrint | ColorMode::Tool => "Filament",
        ColorMode::Height => "Layer Height",
        ColorMode::Width => "Line Width",
        ColorMode::Fan => "Fan Speed",
        ColorMode::VolumetricFlow => "Flow",
        ColorMode::LayerTimeLog => "Layer Time",
        other => other.label(),
    }
}

fn select_scheme(view: &mut View, mode: ColorMode) {
    // Studio's feature reset affects extrusions, leaving travel and point markers alone.
    if matches!(mode, ColorMode::Feature | ColorMode::ColorPrint) {
        view.mask |= ((1 << crate::preview::ROLE_COUNT) - 1) & !(1 << TRAVEL);
    }
    if mode == ColorMode::ColorPrint {
        view.tool_mask = u32::MAX;
    }
    view.color = mode;
}

fn scheme(ui: &mut Ui, view: &mut View, show_auxiliary_fan: bool) {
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
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(rect.width())
        .gap(0.)
        .frame(
            egui::Frame::new()
                .fill(Color32::from_black_alpha(205))
                .inner_margin(egui::Margin {
                    left: 8,
                    right: 3,
                    top: 6,
                    bottom: 6,
                }),
        )
        .show(|ui| {
            ui.set_width(rect.width() - 11.);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.spacing_mut().scroll = egui::style::ScrollStyle {
                bar_width: 9.,
                bar_inner_margin: 10.,
                ..egui::style::ScrollStyle::solid()
            };
            ui.spacing_mut().scroll.fade.strength = 0.;
            let visuals = ui.visuals_mut();
            visuals.extreme_bg_color = Color32::TRANSPARENT;
            visuals.widgets.inactive.bg_fill = Color32::from_gray(102);
            visuals.widgets.hovered.bg_fill = Color32::from_gray(128);
            visuals.widgets.active.bg_fill = Color32::from_gray(150);
            egui::ScrollArea::vertical()
                .id_salt("Studio schemes")
                .max_height(8. * 22.)
                .show(ui, |ui| {
                    for mode in SCHEMES {
                        if mode == ColorMode::AuxiliaryFan && !show_auxiliary_fan {
                            continue;
                        }
                        let selected = mode == view.color
                            || (mode == ColorMode::ColorPrint && view.color == ColorMode::Tool);
                        let (item, pick) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 22.), Sense::click());
                        if selected && response.clicked() {
                            pick.scroll_to_me(None);
                        }
                        if selected {
                            ui.painter().rect_filled(item, 0., GREEN);
                        } else if pick.hovered() || pick.has_focus() {
                            ui.painter().rect_stroke(
                                item,
                                0.,
                                Stroke::new(1., GREEN),
                                egui::StrokeKind::Inside,
                            );
                        }
                        text(ui, item, 20., scheme_name(mode), false);
                        if pick.clicked() {
                            select_scheme(view, mode);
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
        pos2(r.left() + 32., r.center().y + 1. - label.size().y * 0.5),
        label,
        Color32::WHITE,
    );
    check(ui, r, *mask & (1 << bit) != 0);
    r
}

fn check(ui: &Ui, r: Rect, checked: bool) {
    check_at(ui, r.left_center() + vec2(455., 0.), checked);
}

fn check_at(ui: &Ui, center: Pos2, checked: bool) {
    let box_rect = Rect::from_center_size(center, Vec2::splat(18.));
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

fn numeric_legend(ui: &mut Ui, view: &mut View, p: &Preview) {
    let mode = view.color;
    let label = match mode {
        ColorMode::LayerTimeLog => "Layer Time".to_owned(),
        ColorMode::VolumetricFlow => "Volumetric flow rate (mm³/s)".to_owned(),
        ColorMode::AuxiliaryFan => "AUX  Fan Speed (%)".to_owned(),
        _ => format!("{} ({})", scheme_name(mode), mode.unit()),
    };
    heading(ui, &[(&label, 12.)]);
    if let Some(range) = legend::studio_range(view, p) {
        let last = legend::STUDIO_RANGE.len() - 1;
        let decimals = match mode {
            ColorMode::Width | ColorMode::Height | ColorMode::VolumetricFlow => 2,
            ColorMode::LayerTime | ColorMode::LayerTimeLog => 1,
            _ => 0,
        };
        let values = legend::ticks(
            range.min,
            range.max,
            last + 1,
            mode == ColorMode::LayerTimeLog,
        );
        for i in (0..=last).rev() {
            if (range.count == 1 && i != 0) || (range.count == 2 && i != 0 && i != last) {
                continue;
            }
            let r = row(ui, 24.);
            let [red, green, blue] = legend::STUDIO_RANGE[i];
            swatch(ui, r, Color32::from_rgb(red, green, blue));
            let value = if i == 0 {
                range.min
            } else if i == last {
                range.max
            } else {
                values[i]
            };
            text(ui, r, 32., &format!("{value:.decimals$}"), false);
        }
    }
    if mode == ColorMode::Speed {
        ui.add_space(6.);
        heading(ui, &[("Options", 12.), ("Display", 265.)]);
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::click());
        if response.clicked() {
            view.mask ^= 1 << TRAVEL;
        }
        text(ui, r, 12., "travel", false);
        check_at(ui, r.left_center() + vec2(278., 0.), view.travel_visible());
    }
}

fn summary_table(ui: &mut Ui, summary: &Summary) {
    for (title, value) in [
        (
            "Total:",
            format!(
                "{:.2} m / {:.2} g",
                summary.filament_mm / 1000.,
                summary.grams
            ),
        ),
        ("Cost:", format!("{:.2}", summary.cost)),
        ("Total time:", short_time(summary.time_s)),
    ] {
        let r = row(ui, 22.).translate(vec2(0., -1.));
        text(ui, r, 12., title, false);
        let width = ui
            .painter()
            .layout_no_wrap(title.to_owned(), theme::sans(15.), Color32::WHITE)
            .size()
            .x;
        text(ui, r, 20. + width, &value, false);
    }
}

impl App {
    pub(crate) fn studio_result(&mut self, ctx: &egui::Context, viewport: Rect) {
        let Some(f) = self.finished() else { return };
        let p = f.preview.clone();
        let summary = f.summary.clone();
        let stats = f.stats;
        let tool_colors = self.tool_colors_f32();
        let vendor = self
            .gcode
            .as_ref()
            .and_then(|doc| doc.printer.preset.as_ref())
            .map_or(self.profiles.vendor, |(vendor, _)| *vendor);
        let show_auxiliary_fan = self
            .profiles
            .vendors
            .get(vendor)
            .is_some_and(|(key, bundle)| {
                if !matches!(
                    key.as_str(),
                    "BBL" | mica_profiles::orca::discovery::STUDIO_BBL
                ) {
                    return false;
                }
                let crate::panels::profiles::Vendor::Orca(bundle) = bundle else {
                    return false;
                };
                let bed = self
                    .gcode
                    .as_ref()
                    .and_then(|d| d.bed.as_ref())
                    .unwrap_or(&self.bed);
                bundle
                    .machine_model(&bed.name)
                    .and_then(|model| model.get("support_side_panel_fan"))
                    .and_then(|value| value.as_str())
                    != Some("false")
            });
        let view = &mut self.view;
        if view.color == ColorMode::AuxiliaryFan && !show_auxiliary_fan {
            select_scheme(view, ColorMode::Feature);
        }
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
                // Area remembers the folded height. Give its child scroll area room to
                // grow again when the title is reopened or a larger legend is selected.
                ui.set_max_height(bounds.height());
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
                            scheme(ui, view, show_auxiliary_fan);
                            match view.color {
                                ColorMode::Summary => summary_table(ui, &summary),
                                ColorMode::Feature => feature_table(ui, view, &p, &summary, &stats),
                                ColorMode::ColorPrint | ColorMode::Tool => {
                                    filament_table(ui, view, &p, &summary, &tool_colors, &stats)
                                }
                                _ => numeric_legend(ui, view, &p),
                            }
                            ui.add_space(if view.color == ColorMode::Summary {
                                4.
                            } else {
                                8.
                            });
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
