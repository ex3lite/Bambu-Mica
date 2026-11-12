// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! More filaments than tools, made visible (UX A4, C4, C8). A plate's *loading plan* says which
//! filament to load on each tool before the print and where the print pauses to load the next
//! one on a shared tool ([`crate::tool_sharing`]); the Filaments card shows it under the rows,
//! the Preview summary repeats it, and [`App::loading_plan_lines`] gives it as text for other
//! places (the Print dialog). The filament rows keep their numbers and show the tool in a chip
//! of its own (a dropdown that pins the filament to a tool on this plate), and a ⋯ button opens
//! the menu right-click opens (Swap with, Move everything to, Remove filament).

use crate::app::App;
use crate::filaments::ToolMap;
use crate::panels::widgets::{self, Glyph};
use crate::theme;
use crate::tool_remap::ToolRemap;
use eframe::egui::{self, Sense, Vec2};
use std::collections::{BTreeMap, BTreeSet};

/// What to load before a plate prints, and where it pauses to load more.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadingPlan {
    /// (tool, filament) at the start, for the tools that print (zero-based).
    pub start: Vec<(usize, usize)>,
    /// Bottom to top.
    pub pauses: Vec<Pause>,
}

/// At `z` mm the print pauses: `load` goes on `tool`, where `finished` printed until then.
#[derive(Clone, Debug, PartialEq)]
pub struct Pause {
    pub z: f32,
    pub tool: usize,
    pub load: usize,
    pub finished: usize,
}

/// The plan of a plate's tool map for the filaments it uses (zero-based).
pub fn plan(map: &ToolMap, used: &BTreeSet<usize>) -> LoadingPlan {
    let start = map
        .slots
        .iter()
        .enumerate()
        .filter(|(_, f)| used.contains(f))
        .map(|(t, &f)| (t, f))
        .collect();
    let mut on: Vec<usize> = map.slots.clone();
    let pauses = map
        .swaps
        .iter()
        .map(|s| {
            let finished = on.get(s.tool).copied().unwrap_or(s.filament);
            if let Some(slot) = on.get_mut(s.tool) {
                *slot = s.filament;
            }
            Pause {
                z: s.z,
                tool: s.tool,
                load: s.filament,
                finished,
            }
        })
        .collect();
    LoadingPlan { start, pauses }
}

/// The plan as text lines, `name(f)` naming filament `f` (`F5 Yellow`):
/// `Start: T1 F1 Orange · T2 F2 Sky blue` and
/// `Pause at 45.0 mm: load F5 Yellow on T1 (F1 Orange is finished)`.
pub fn lines(plan: &LoadingPlan, name: impl Fn(usize) -> String) -> Vec<String> {
    let mut out = vec![];
    if !plan.start.is_empty() {
        let start: Vec<String> = plan
            .start
            .iter()
            .map(|&(t, f)| format!("T{} {}", t + 1, name(f)))
            .collect();
        out.push(format!("Start: {}", start.join(" · ")));
    }
    for p in &plan.pauses {
        out.push(format!(
            "Pause at {:.1} mm: load {} on T{} ({} is finished)",
            p.z,
            name(p.load),
            p.tool + 1,
            name(p.finished)
        ));
    }
    out
}

/// A choice in a filament row's menu (right-click, ⋯ or the tool chip).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowAct {
    /// Print filament `.0` on this plate with tool `.1` (`None`: any free tool).
    Pin(usize, Option<usize>),
    Remap(ToolRemap),
    Remove(usize),
}

/// What a filament row's menu needs.
pub struct RowMenu<'a> {
    pub filaments: usize,
    /// More filaments than tools.
    pub beyond: bool,
    /// The printer's tools.
    pub physical: usize,
    /// The current plate's pins (filament -> tool).
    pub pins: &'a BTreeMap<usize, usize>,
    pub colours: &'a [[u8; 4]],
    pub labels: &'a [String],
    pub removable: &'a [bool],
}

/// The "Print on this plate with" choices: any free tool, or one of the printer's.
pub fn tool_choices(ui: &mut egui::Ui, f: usize, m: &RowMenu) -> Option<RowAct> {
    let mut act = None;
    let auto = !m.pins.contains_key(&f);
    if ui.selectable_label(auto, "Any free tool").clicked() {
        act = Some(RowAct::Pin(f, None));
        ui.close();
    }
    for t in 0..m.physical {
        let chosen = m.pins.get(&f) == Some(&t);
        if ui.selectable_label(chosen, format!("T{}", t + 1)).clicked() {
            act = Some(RowAct::Pin(f, Some(t)));
            ui.close();
        }
    }
    act
}

/// A filament row's menu, the same from right-click and from its ⋯ button.
pub fn row_menu(ui: &mut egui::Ui, f: usize, m: &RowMenu) -> Option<RowAct> {
    let mut act = None;
    if m.beyond {
        ui.menu_button("Print on this plate with", |ui| {
            if let Some(a) = tool_choices(ui, f, m) {
                act = Some(a);
            }
        });
    }
    for (title, make) in [
        (
            "Swap with",
            ToolRemap::Swap as fn(usize, usize) -> ToolRemap,
        ),
        ("Move everything to", ToolRemap::Move),
    ] {
        ui.menu_button(title, |ui| {
            for (t, c) in m.colours.iter().enumerate().take(m.filaments) {
                if t == f {
                    continue;
                }
                let clicked = ui
                    .horizontal(|ui| {
                        crate::panels::swatch(ui, *c, 12.);
                        ui.button(m.labels[t].clone())
                    })
                    .inner
                    .clicked();
                if clicked {
                    act = Some(RowAct::Remap(make(f, t)));
                    ui.close();
                }
            }
        });
    }
    if m.removable.get(f).copied().unwrap_or(false) {
        ui.separator();
        if ui.button("Remove filament").clicked() {
            act = Some(RowAct::Remove(f));
            ui.close();
        }
    }
    act
}

/// Where a filament prints on the current plate, for its row's tool chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnTool {
    /// From the start on this tool.
    Start(usize),
    /// Loaded on this tool at a pause.
    Later(usize),
    /// Used, but the plate cannot print it (more filaments at one height than tools).
    NoTool,
    /// Chosen for this tool, but the plate cannot print as it is (see the plate's reason).
    Chosen(usize),
    Unused,
}

impl OnTool {
    pub fn text(self) -> String {
        match self {
            Self::Start(t) => format!("T{}", t + 1),
            Self::Later(t) => format!("T{} later", t + 1),
            Self::NoTool => "no tool".into(),
            Self::Chosen(t) => format!("T{}", t + 1),
            Self::Unused => "unused".into(),
        }
    }
}

/// The tool chip's width (one column in every row).
pub const CHIP_W: f32 = 72.;

/// The tool chip: the tool a filament prints on for this plate; a click picks another.
/// `why`: the reason the plate cannot print (for `NoTool` and `Chosen`).
pub fn tool_chip(
    ui: &mut egui::Ui,
    f: usize,
    on: OnTool,
    why: Option<&str>,
    m: &RowMenu,
) -> Option<RowAct> {
    let p = theme::of(ui);
    let text = on.text();
    let galley = ui
        .painter()
        .layout_no_wrap(text.clone(), theme::mono(11.5), p.text);
    let size = Vec2::new(CHIP_W.max(galley.size().x + 22.), widgets::COMBO_H - 6.);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let fill = if r.hovered() { p.hover } else { p.search_bg };
    ui.painter().rect_filled(rect, 5., fill);
    let colour = match on {
        OnTool::Unused => p.muted,
        OnTool::NoTool | OnTool::Chosen(_) => p.warn_text,
        _ => p.text,
    };
    ui.painter().galley(
        egui::pos2(rect.left() + 7., rect.center().y - galley.size().y / 2.),
        galley,
        colour,
    );
    widgets::chevron(
        ui.painter(),
        egui::pos2(rect.right() - 8., rect.center().y + 1.),
        true,
        p.muted,
    );
    if r.hovered() {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
    }
    let tip = match on {
        OnTool::Start(t) => format!("Prints on tool {} on this plate. Pick another tool", t + 1),
        OnTool::Later(t) => format!(
            "Loaded on tool {} when the print pauses (see the loading plan). Pick another tool",
            t + 1
        ),
        OnTool::NoTool => format!(
            "Not printable as it is: {}",
            why.unwrap_or(
                "this plate prints more filaments at one height than the printer has tools"
            )
        ),
        OnTool::Chosen(t) => format!(
            "You chose tool {} for this filament, but the plate can't print as it is: {}. \
             Pick another tool or Any free tool",
            t + 1,
            why.unwrap_or("more filaments at one height than the printer has tools")
        ),
        OnTool::Unused => {
            "This plate does not print with it. Choose the tool it would print on".into()
        }
    };
    let r = r.on_hover_text(tip);
    let mut act = None;
    egui::Popup::menu(&r).show(|ui| {
        ui.set_min_width(140.);
        act = tool_choices(ui, f, m);
    });
    act
}

/// The ⋯ button of a filament row: the row's menu.
pub fn more_button(ui: &mut egui::Ui, f: usize, m: &RowMenu) -> Option<RowAct> {
    let r = widgets::icon_button(
        ui,
        Glyph::More,
        "Swap with, move everything to, remove (also on right-click)",
        true,
    );
    let mut act = None;
    egui::Popup::menu(&r).show(|ui| {
        ui.set_min_width(200.);
        act = row_menu(ui, f, m);
    });
    act
}

impl App {
    /// Plate `plate`'s loading plan when the project has more filaments than the printer has
    /// tools and the plate prints (`None` otherwise: each filament is on its own tool).
    pub(crate) fn loading_plan(&self, plate: usize) -> Option<LoadingPlan> {
        if !self.filaments_beyond_tools() {
            return None;
        }
        let map = self.plate_tools(plate).ok()?;
        let used = self.plate_filaments(plate, true);
        let plan = plan(&map, &used);
        (!plan.start.is_empty()).then_some(plan)
    }

    /// `F5 Yellow`: a filament's number and colour, as the plan and the pause message say.
    pub(crate) fn plan_name(&self, f: usize) -> String {
        let colours = self.tool_colours_rgba();
        match colours.get(f) {
            Some(c) => format!(
                "F{} {}",
                f + 1,
                crate::mixes::colour_name([c[0], c[1], c[2]])
            ),
            None => format!("F{}", f + 1),
        }
    }

    /// Plate `plate`'s loading plan as text lines (empty when every filament has its own
    /// tool): `Start: T1 F1 Orange · …`, then one `Pause at 45.0 mm: …` line per pause. For
    /// the Print dialog and other summaries.
    pub(crate) fn loading_plan_lines(&self, plate: usize) -> Vec<String> {
        match self.loading_plan(plate) {
            Some(p) => lines(&p, |f| self.plan_name(f)),
            None => vec![],
        }
    }

    /// The Preview page's "Loading plan" section (more filaments than tools only): the same
    /// lines as the Filaments card, before the print starts.
    pub(crate) fn loading_plan_section(&self, ui: &mut egui::Ui) {
        let lines = self.loading_plan_lines(self.plates.current);
        if lines.is_empty() {
            return;
        }
        let p = theme::of(ui);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(widgets::MARGIN as i8, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 3.;
                ui.label(
                    egui::RichText::new(widgets::spaced_upper("Loading plan"))
                        .font(theme::sans(10.5))
                        .color(p.muted),
                );
                for line in lines {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(line)
                                .font(theme::sans(12.))
                                .color(p.text),
                        )
                        .wrap(),
                    );
                }
            });
    }

    /// Where filament `f` prints on the current plate, for its row's chip.
    pub(crate) fn on_tool(&self, f: usize) -> OnTool {
        let i = self.plates.current;
        if !self.plate_filaments(i, true).contains(&f) {
            return OnTool::Unused;
        }
        match self.plate_tools(i) {
            Ok(m) => match m.slots.iter().position(|&s| s == f) {
                Some(t) => OnTool::Start(t),
                None => m
                    .swaps
                    .iter()
                    .find(|s| s.filament == f)
                    .map_or(OnTool::NoTool, |s| OnTool::Later(s.tool)),
            },
            Err(_) => match self.plates.plate(i).filament_tools.get(&f) {
                Some(&t) => OnTool::Chosen(t),
                None => OnTool::NoTool,
            },
        }
    }

    /// Why the current plate's filaments don't fit the tools (`None`: they do).
    pub(crate) fn plate_tools_error(&self) -> Option<String> {
        self.plate_tools(self.plates.current).err()
    }

    /// The Filaments card's "Loading plan · Plate 1" box (more filaments than tools only).
    pub(crate) fn loading_plan_box(&self, ui: &mut egui::Ui) {
        let i = self.plates.current;
        let Some(plan) = self.loading_plan(i) else {
            return;
        };
        let p = theme::of(ui);
        let title = format!("Loading plan · {}", self.plates.plate(i).name);
        ui.add_space(8.);
        egui::Frame::new()
            .fill(p.search_bg)
            .corner_radius(6.)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 3.;
                ui.label(
                    egui::RichText::new(widgets::spaced_upper(&title))
                        .font(theme::sans(10.5))
                        .color(p.muted),
                );
                for line in lines(&plan, |f| self.plan_name(f)) {
                    ui.label(
                        egui::RichText::new(line)
                            .font(theme::sans(12.))
                            .color(p.text),
                    );
                }
                if plan.pauses.is_empty() {
                    ui.label(
                        egui::RichText::new("No pauses: each filament has a tool of its own.")
                            .font(theme::sans(11.))
                            .color(p.muted),
                    );
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filaments::Swap;

    /// Five filaments on four tools, F5 after F1 on T1 at 45 mm: the plan loads F1…F4 and
    /// pauses once, saying what is finished.
    #[test]
    fn the_plan_loads_the_first_filaments_and_names_each_pause() {
        let map = ToolMap {
            slots: vec![0, 1, 2, 3],
            map: [(5, 1)].into_iter().collect(),
            swaps: vec![Swap {
                z: 45.,
                tool: 0,
                filament: 4,
            }],
        };
        let used: BTreeSet<usize> = (0..5).collect();
        let p = plan(&map, &used);
        assert_eq!(p.start, vec![(0, 0), (1, 1), (2, 2), (3, 3)]);
        assert_eq!(
            p.pauses,
            vec![Pause {
                z: 45.,
                tool: 0,
                load: 4,
                finished: 0
            }]
        );
        let text = lines(&p, |f| format!("F{}", f + 1));
        assert_eq!(
            text,
            vec![
                "Start: T1 F1 · T2 F2 · T3 F3 · T4 F4".to_string(),
                "Pause at 45.0 mm: load F5 on T1 (F1 is finished)".to_string(),
            ]
        );
    }

    /// A tool shared twice: the second pause finishes the filament the first one loaded; a
    /// tool whose filament the plate does not use is not in the start list.
    #[test]
    fn a_second_pause_on_a_tool_finishes_the_one_loaded_before() {
        let map = ToolMap {
            slots: vec![0, 1],
            map: BTreeMap::new(),
            swaps: vec![
                Swap {
                    z: 10.,
                    tool: 0,
                    filament: 2,
                },
                Swap {
                    z: 20.,
                    tool: 0,
                    filament: 3,
                },
            ],
        };
        let used: BTreeSet<usize> = [0, 2, 3].into_iter().collect();
        let p = plan(&map, &used);
        assert_eq!(p.start, vec![(0, 0)]);
        assert_eq!(p.pauses[1].finished, 2);
        assert_eq!(p.pauses[1].load, 3);
    }
}
