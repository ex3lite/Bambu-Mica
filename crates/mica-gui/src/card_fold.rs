// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! The Printer and Filaments cards fold to one line each (UX C5), so on a laptop the settings
//! list and its topic rail start near the top: `▸ Snapmaker U1 · 0.4 nozzle ✎` and
//! `▸ T1■ T2■ T3■ T4■ Generic PLA ×4 · M1■`. A click on the line opens the card again, the ⌃
//! button in a card's header folds it, and both fold by themselves when a settings topic is
//! picked or the settings search takes the keyboard. The state is remembered with the folded
//! settings sections (`Prefs::collapsed_sections`, ids [`PRINTER`] and [`FILAMENTS`]).

use crate::app::App;
use crate::panels::widgets::{self, Glyph};
use crate::theme;
use eframe::egui::{self, Pos2, Rect, Sense, Stroke, Vec2};

/// The folded Printer card's id among the folded sections.
pub const PRINTER: &str = "card:printer";
/// The folded Filaments card's id.
pub const FILAMENTS: &str = "card:filaments";

/// `Generic PLA ×4 · PETG`: the filaments' presets, repeated ones counted, in order.
pub fn preset_summary(names: &[&str]) -> String {
    let mut out: Vec<(&str, usize)> = vec![];
    for n in names {
        match out.iter_mut().find(|(m, _)| m == n) {
            Some(e) => e.1 += 1,
            None => out.push((n, 1)),
        }
    }
    out.iter()
        .map(|(n, k)| {
            if *k > 1 {
                format!("{n} ×{k}")
            } else {
                n.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

impl App {
    /// Whether card `id` is folded.
    pub(crate) fn card_folded(&self, id: &str) -> bool {
        self.prefs.collapsed_sections.iter().any(|s| s == id)
    }

    /// Folds or opens card `id`.
    pub(crate) fn set_card_folded(&mut self, id: &str, folded: bool) {
        if self.card_folded(id) == folded {
            return;
        }
        if folded {
            self.prefs.collapsed_sections.push(id.to_string());
        } else {
            self.prefs.collapsed_sections.retain(|s| s != id);
        }
        self.prefs_dirty = true;
    }

    /// Folds both cards (a topic was picked, the settings search took the keyboard).
    pub(crate) fn fold_cards(&mut self) {
        self.set_card_folded(PRINTER, true);
        self.set_card_folded(FILAMENTS, true);
    }

    /// The ⌃ button of an open card's header: folds it.
    pub(crate) fn fold_button(ui: &mut egui::Ui) -> bool {
        widgets::icon_button(ui, Glyph::Up, "Fold to one line", true).clicked()
    }

    /// The folded Printer card: `▸ Snapmaker U1 · 0.4 nozzle` and ✎.
    pub(crate) fn printer_line(&mut self, ui: &mut egui::Ui) {
        let (model, variant) = crate::panels::sidebar::split_printer_name(&self.profiles.printer);
        let text = if variant.is_empty() {
            model.to_string()
        } else {
            format!("{model} · {variant}")
        };
        let (open, edit) = folded_line(ui, PRINTER, true, |ui, p| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.), Sense::hover());
            widgets::glyph(ui.painter(), r, Glyph::Printer, p.muted_alt);
            ui.label(
                egui::RichText::new(text)
                    .font(theme::sans(13.))
                    .color(p.text),
            );
        });
        if open {
            self.set_card_folded(PRINTER, false);
        }
        if edit {
            self.dialogs.printer_editor = true;
        }
    }

    /// The folded Filaments card: a swatch per filament (and mixed color) and the presets.
    pub(crate) fn filaments_line(&mut self, ui: &mut egui::Ui) {
        let colours = self.tool_colours_rgba();
        let n = self.profiles.filaments.len();
        let labels: Vec<String> = (0..n).map(|f| self.filament_label(f)).collect();
        let names: Vec<&str> = self
            .profiles
            .filaments
            .iter()
            .map(|f| crate::preset_names::display_name(f))
            .collect();
        let presets = preset_summary(&names);
        let mixes: Vec<(String, [u8; 4])> = if self.prefs.features.color_mix {
            let shown = self.model_colours();
            self.mixes
                .list
                .iter()
                .enumerate()
                .map(|(k, m)| {
                    let [r, g, b] = shown.get(m.id - 1).copied().unwrap_or([128; 3]);
                    (format!("M{}", k + 1), [r, g, b, 255])
                })
                .collect()
        } else {
            vec![]
        };
        let (open, _) = folded_line(ui, FILAMENTS, false, |ui, p| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (f, label) in labels.iter().enumerate() {
                ui.label(
                    egui::RichText::new(label)
                        .font(theme::mono(11.))
                        .color(p.muted),
                );
                if let Some(c) = colours.get(f) {
                    crate::panels::swatch(ui, *c, 11.);
                }
                ui.add_space(3.);
            }
            ui.add_space(3.);
            ui.label(
                egui::RichText::new(&presets)
                    .font(theme::sans(12.5))
                    .color(p.text),
            );
            for (label, c) in &mixes {
                ui.add_space(4.);
                ui.label(
                    egui::RichText::new(label)
                        .font(theme::mono(11.))
                        .color(p.muted),
                );
                crate::panels::swatch(ui, *c, 11.);
            }
        });
        if open {
            self.set_card_folded(FILAMENTS, false);
        }
    }
}

/// A folded card's line: ▸, `body`, optionally ✎; returns (opened, ✎ clicked).
fn folded_line(
    ui: &mut egui::Ui,
    id: &str,
    pencil: bool,
    body: impl FnOnce(&mut egui::Ui, &theme::Palette),
) -> (bool, bool) {
    let p = theme::of(ui);
    let mut edit = false;
    let frame = egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 16,
            right: 12,
            top: 6,
            bottom: 6,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(widgets::ICON_BUTTON);
                let (r, _) = ui.allocate_exact_size(Vec2::new(10., 16.), Sense::hover());
                widgets::chevron(
                    ui.painter(),
                    Pos2::new(r.center().x, r.center().y),
                    false,
                    p.muted,
                );
                ui.add_space(4.);
                let right = if pencil {
                    widgets::ICON_BUTTON + 4.
                } else {
                    0.
                };
                let w = (ui.available_width() - right).max(20.);
                ui.allocate_ui_with_layout(
                    Vec2::new(w, widgets::ICON_BUTTON),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                        body(ui, p);
                    },
                );
                if pencil
                    && widgets::icon_button(ui, Glyph::Pencil, "Printer settings", true).clicked()
                {
                    edit = true;
                }
            });
        });
    let rect = frame.response.rect;
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1., p.border),
    );
    // The line itself opens the card (the pencil keeps its own click).
    let hit = Rect::from_min_max(
        rect.min,
        Pos2::new(
            rect.right()
                - if pencil {
                    widgets::ICON_BUTTON + 12.
                } else {
                    0.
                },
            rect.bottom(),
        ),
    );
    let r = ui
        .interact(
            hit,
            ui.make_persistent_id(("folded-card", id)),
            Sense::click(),
        )
        .on_hover_text("Open");
    if r.hovered() {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
    }
    (r.clicked(), edit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_presets_are_counted() {
        assert_eq!(
            preset_summary(&["Generic PLA", "Generic PLA", "PETG", "Generic PLA"]),
            "Generic PLA ×3 · PETG"
        );
        assert_eq!(preset_summary(&["PLA"]), "PLA");
    }
}
