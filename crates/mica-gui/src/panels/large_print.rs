// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! The "Make it big" card (`crate::large_print`): the final size as a scale or a height, the
//! size it comes to, dowels on or off, what the plan makes (pieces, dowels) and Split.

use super::mesh_tools::{muted, toggle_row};
use super::subcards::{card, single};
use super::widgets;
use crate::app::App;
use crate::large_print::SCALE_RANGE;
use crate::theme;
use eframe::egui;

impl App {
    /// The card while "Make it big" is open on the primary object.
    pub(crate) fn large_print_card(&mut self, ctx: &egui::Context) {
        self.poll_large_print(ctx);
        let (Some(i), Some(key)) = (self.large_print_target(), self.large_print_key()) else {
            return;
        };
        let Some(s) = &self.large_print else { return };
        let o = &self.plates.current().objects[i];
        let (min, max) = o.bounds();
        let size = max - min;
        let name = std::path::Path::new(&o.name)
            .file_stem()
            .map_or(o.name.clone(), |s| s.to_string_lossy().into_owned());
        let scale = s.scale;
        let dowels = s.dowels;
        let planning = s.planning();
        let plan = s.current(key).cloned();
        let mut new_scale = None;
        let mut new_dowels = None;
        let mut apply = false;
        let mut close = false;
        card(
            ctx,
            self.viewport_rect,
            &format!("{name} · Make it big"),
            |ui| {
                let p = theme::of(ui);
                let (lo, hi) = SCALE_RANGE;
                if let Some(v) = single(
                    ui,
                    "Scale",
                    "bigscale",
                    scale * 100.,
                    "%",
                    0,
                    f64::from(lo * 100.),
                    f64::from(hi * 100.),
                    10.,
                ) {
                    new_scale = Some(v / 100.);
                }
                if size.z > 0.
                    && let Some(h) = single(
                        ui,
                        "Height",
                        "bigheight",
                        size.z * scale,
                        "mm",
                        0,
                        f64::from(size.z * lo),
                        f64::from(size.z * hi),
                        1.,
                    )
                {
                    new_scale = Some(h / size.z);
                }
                let big = size * scale;
                muted(
                    ui,
                    &format!("{:.0} × {:.0} × {:.0} mm", big.x, big.y, big.z),
                );
                ui.add_space(4.);
                new_dowels = toggle_row(
                    ui,
                    "big-dowels",
                    dowels,
                    "Dowels",
                    "Holes in both pieces at each cut, and printed pins to glue into them, so the pieces line up",
                );
                ui.add_space(6.);
                let (summary, ok) = match &plan {
                    Some(Ok(plan)) if plan.pieces.len() == 1 => {
                        ("It fits the printer in one piece".to_string(), true)
                    }
                    Some(Ok(plan)) => {
                        let n = plan.pieces.len();
                        let d = plan.dowels.len();
                        let mut s = format!("{n} pieces");
                        if dowels {
                            s += &format!(" · {d} dowel{}", if d == 1 { "" } else { "s" });
                        }
                        (s, true)
                    }
                    Some(Err(why)) => (format!("Can't split it: {why}"), false),
                    None => ("Planning the cuts…".to_string(), false),
                };
                ui.label(egui::RichText::new(summary).font(theme::sans(12.5)).color(
                    if plan.as_ref().is_some_and(|p| p.is_err()) {
                        p.warn_text
                    } else {
                        p.text
                    },
                ));
                if planning && plan.is_some() {
                    muted(ui, "Updating…");
                }
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.;
                    let label = match &plan {
                        Some(Ok(plan)) if plan.pieces.len() > 1 => {
                            format!("Split into {} pieces", plan.pieces.len())
                        }
                        Some(Ok(_)) => "Scale".to_string(),
                        _ => "Split".to_string(),
                    };
                    if widgets::primary_button(ui, &label, ok).clicked() {
                        apply = true;
                    }
                    if widgets::styled_button(ui, "Cancel", true, false, 28.).clicked() {
                        close = true;
                    }
                    ui.label(
                        egui::RichText::new("Esc cancels")
                            .font(theme::sans(11.))
                            .color(p.muted),
                    );
                });
            },
        );
        if let Some(s) = &mut self.large_print {
            if let Some(v) = new_scale {
                s.scale = v.clamp(SCALE_RANGE.0, SCALE_RANGE.1);
            }
            if let Some(v) = new_dowels {
                s.dowels = v;
            }
        }
        if apply {
            self.apply_large_print();
        }
        if close {
            self.large_print = None;
        }
    }
}
