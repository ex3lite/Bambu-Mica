// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! The settings search beyond the process (UX C9): "Search all topics" also looks through the
//! printer's and the filaments' settings (retraction, z-hop, max volumetric speed live there)
//! and lists the matches under their own headings, each with its current value and *Open ›*,
//! which opens that editor searching for the same words. A row found only by its help text
//! shows the matching phrase under it.

use super::editor;
use super::widgets;
use crate::settings::{self, Tab};
use crate::theme;
use eframe::egui::{self, Sense, Vec2};
use mica_core::config::Config;
use std::collections::BTreeSet;

/// A printer or filament setting the search found.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub key: &'static str,
    pub label: String,
    pub value: String,
}

/// Where a group of hits lives.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub tab: Tab,
    /// The filament for a filament group.
    pub tool: usize,
    /// `Printer settings · Snapmaker U1`, `Filament · T1 Generic PLA`.
    pub title: String,
    pub hits: Vec<Hit>,
}

/// The most rows a group lists.
const MAX_HITS: usize = 8;

/// Keys of `tab`'s pages matching `query`, in page order, without those in `skip` (the
/// process topics already list them).
pub fn matching_keys(tab: Tab, query: &str, skip: &BTreeSet<&str>) -> Vec<&'static str> {
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    for page in settings::pages(tab) {
        for group in &page.groups {
            for line in &group.lines {
                for &key in &line.keys {
                    if !skip.contains(key)
                        && seen.insert(key)
                        && !editor::is_multiline(key)
                        && settings::matches(key, query)
                    {
                        out.push(key);
                    }
                }
            }
        }
    }
    out
}

/// The hits of `keys` with their values in `config` (`tool`'s element for vectors).
pub fn hits(keys: &[&'static str], config: &Config, tool: usize) -> Vec<Hit> {
    keys.iter()
        .take(MAX_HITS)
        .map(|&key| Hit {
            key,
            label: settings::full_label(key),
            value: editor::inherited_text(key, config, tool),
        })
        .collect()
}

/// The phrase of `key`'s help text around `query` when the row matches only there (not by
/// its label or key): `…applies a scarf to the seam only on…`.
pub fn help_snippet(label: &str, key: &str, query: &str) -> Option<String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() || label.to_lowercase().contains(&q) || key.to_lowercase().contains(&q) {
        return None;
    }
    let help = settings::help(key);
    let lower = help.to_lowercase();
    // Lower-casing keeps byte offsets for the ASCII the help texts are written in; check.
    if lower.len() != help.len() {
        return None;
    }
    let at = lower.find(&q)?;
    let mut start = at.saturating_sub(28);
    while !help.is_char_boundary(start) {
        start -= 1;
    }
    // From a word start.
    if start > 0
        && let Some(space) = help[start..at].find(' ')
    {
        start += space + 1;
    }
    let mut end = (at + q.len() + 28).min(help.len());
    while !help.is_char_boundary(end) {
        end += 1;
    }
    if end < help.len()
        && let Some(space) = help[at + q.len()..end].rfind(' ')
    {
        end = at + q.len() + space;
    }
    Some(format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        help[start..end].trim(),
        if end < help.len() { "…" } else { "" }
    ))
}

/// Draws the help-text phrase under a found row.
pub fn snippet_line(ui: &mut egui::Ui, text: &str) {
    let p = theme::of(ui);
    ui.horizontal(|ui| {
        ui.add_space(widgets::LEFT + 8.);
        ui.label(
            egui::RichText::new(text)
                .font(theme::sans(11.))
                .color(p.muted),
        );
    });
    ui.add_space(2.);
}

/// Draws the groups; returns the group whose *Open ›* was clicked.
pub fn draw(ui: &mut egui::Ui, groups: &[Group], query: &str) -> Option<(Tab, usize)> {
    let p = theme::of(ui);
    let mut open = None;
    for g in groups {
        ui.add_space(10.);
        ui.horizontal(|ui| {
            ui.add_space(widgets::LEFT);
            ui.label(
                egui::RichText::new(widgets::spaced_upper(&g.title))
                    .font(theme::semibold(11.))
                    .color(p.muted),
            );
        });
        ui.add_space(2.);
        for h in &g.hits {
            let (row, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.), Sense::hover());
            let painter = ui.painter();
            let job = widgets::highlighted(
                &h.label,
                query,
                theme::sans(13.),
                p.label,
                p.mark_bg,
                p.mark_fg,
            );
            let open_w = 54.;
            let value_w = 90.;
            let label_w =
                (row.width() - widgets::LEFT - widgets::MARGIN - open_w - value_w - 8.).max(40.);
            let mut job = job;
            job.wrap = egui::text::TextWrapping::truncate_at_width(label_w);
            let g_label = painter.layout_job(job);
            painter.galley(
                egui::pos2(
                    row.left() + widgets::LEFT,
                    row.center().y - g_label.size().y / 2.,
                ),
                g_label,
                p.label,
            );
            let g_value = painter.layout_job(widgets::elided_job(
                &h.value,
                theme::mono(12.),
                p.text,
                value_w,
            ));
            painter.galley(
                egui::pos2(
                    row.right() - widgets::MARGIN - open_w - g_value.size().x - 8.,
                    row.center().y - g_value.size().y / 2.,
                ),
                g_value,
                p.text,
            );
            let link = egui::Rect::from_min_size(
                egui::pos2(row.right() - widgets::MARGIN - open_w, row.top()),
                Vec2::new(open_w, row.height()),
            );
            let r = ui
                .interact(
                    link,
                    ui.make_persistent_id(("search-open", g.title.as_str(), h.key)),
                    Sense::click(),
                )
                .on_hover_text(match g.tab {
                    Tab::Printer => "Open the printer settings at this setting",
                    _ => "Open the filament settings at this setting",
                });
            ui.painter().text(
                egui::pos2(link.right(), link.center().y),
                egui::Align2::RIGHT_CENTER,
                "Open ›",
                theme::sans(12.),
                if r.hovered() {
                    p.accent_hi
                } else {
                    p.accent_bright
                },
            );
            if r.hovered() {
                ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                open = Some((g.tab, g.tool));
            }
        }
    }
    open
}

impl crate::app::App {
    /// The printer and filament settings matching `query` that the process topics do not
    /// list (`skip`): one group for the printer, one per filament with hits.
    pub(crate) fn other_search_groups(&self, query: &str, skip: &BTreeSet<&str>) -> Vec<Group> {
        let Some(config) = self.effective_config() else {
            return vec![];
        };
        let mut out = vec![];
        let printer = matching_keys(Tab::Printer, query, skip);
        if !printer.is_empty() {
            let (model, _) = super::sidebar::split_printer_name(&self.profiles.printer);
            out.push(Group {
                tab: Tab::Printer,
                tool: 0,
                title: format!("Printer settings · {model}"),
                hits: hits(&printer, config, self.editor.printer_extruder),
            });
        }
        // The filament: the first one the current plate prints (its editor has the others).
        let filament = matching_keys(Tab::Filament, query, skip);
        if !filament.is_empty() {
            let t = self
                .plate_filaments(self.plates.current, false)
                .into_iter()
                .next()
                .unwrap_or(0)
                .min(self.profiles.filaments.len().saturating_sub(1));
            let name = self
                .profiles
                .filaments
                .get(t)
                .map_or("", |n| crate::preset_names::display_name(n));
            out.push(Group {
                tab: Tab::Filament,
                tool: t,
                title: format!("Filament · {} {name}", self.filament_label(t)),
                hits: hits(&filament, config, t),
            });
        }
        out
    }

    /// *Open ›* on a found printer or filament setting: that editor, searching for `query`.
    pub(crate) fn open_search_hit(&mut self, tab: Tab, tool: usize, query: &str) {
        match tab {
            Tab::Printer => {
                self.editor.printer_search = query.trim().to_string();
                self.dialogs.printer_editor = true;
            }
            _ => {
                self.editor.filament_search = query.trim().to_string();
                self.dialogs.filament_editor = Some(tool);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "retract" is no process setting: the printer's and the filaments' pages have it.
    #[test]
    fn retraction_is_found_in_the_printer_and_filament_pages() {
        let none = BTreeSet::new();
        let printer = matching_keys(Tab::Printer, "retract", &none);
        assert!(printer.contains(&"retract_length"), "{printer:?}");
        let filament = matching_keys(Tab::Filament, "retract", &none);
        assert!(!filament.is_empty());
        // Keys the process already lists are left out.
        let skip: BTreeSet<&str> = printer.iter().copied().collect();
        assert!(matching_keys(Tab::Printer, "retract", &skip).is_empty());
    }

    #[test]
    fn a_help_text_hit_shows_its_phrase() {
        // Found by its label: no phrase.
        assert_eq!(help_snippet("Layer height", "layer_height", "layer"), None);
        let help = settings::help("seam_position");
        let word = help
            .split_whitespace()
            .find(|w| w.len() > 5 && w.chars().all(|c| c.is_ascii_alphabetic()))
            .unwrap()
            .to_lowercase();
        let s = help_snippet("Seam position", "seam_position", &word).unwrap();
        assert!(s.to_lowercase().contains(&word), "{s}");
        assert!(s.len() <= word.len() + 2 * 28 + 8, "{s}");
    }
}
