// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! Switching a process or filament preset with unsaved edits (UX C3). The switch happens at
//! once and is one undo step (the undo snapshot holds the selected presets); the edits made
//! on the old preset are set aside, and a small non-modal card under the combo offers what
//! PrusaSlicer's "unsaved changes" dialog does: *Carry over* (apply them to the new preset),
//! *Save as…* (keep them as a user preset based on the old one) or *Discard*. Comparing two
//! presets is a click away without losing the edits, and ⌘Z goes back to the old preset with
//! them.

use crate::app::App;
use crate::overlays::{Overlay, Target};
use crate::panels::profiles::PresetKind;
use crate::panels::widgets;
use crate::theme;
use eframe::egui;

/// Edits set aside by a preset switch, waiting for the user's choice.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingSwitch {
    pub kind: PresetKind,
    /// The filament (tool) for a filament switch; 0 for the process.
    pub tool: usize,
    /// The preset the edits were made on.
    pub from: String,
    pub edits: Overlay,
}

impl PendingSwitch {
    fn target(&self) -> Target {
        match self.kind {
            PresetKind::Filament => Target::Filament(self.tool),
            PresetKind::Printer => Target::Printer,
            PresetKind::Print => Target::Print,
        }
    }

    /// `You had 6 changes on 0.20 Standard.`
    pub fn headline(&self) -> String {
        let n = self.edits.len();
        format!(
            "You had {} on {}.",
            if n == 1 {
                "1 change".to_string()
            } else {
                format!("{n} changes")
            },
            crate::preset_names::display_name(&self.from)
        )
    }

    /// The first two edits in words and how many more: `layer height → 0.28 mm · +4`.
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = self
            .edits
            .iter()
            .take(2)
            .map(|(k, v)| crate::app::change_text(k, v))
            .collect();
        if self.edits.len() > 2 {
            parts.push(format!("+{}", self.edits.len() - 2));
        }
        parts.join(" · ")
    }
}

/// A choice on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchAct {
    CarryOver,
    SaveAs,
    Discard,
}

/// The card under a preset combo: the set-aside edits and the three choices.
pub fn card(ui: &mut egui::Ui, pending: &PendingSwitch) -> Option<SwitchAct> {
    let p = theme::of(ui);
    let mut act = None;
    ui.add_space(6.);
    egui::Frame::new()
        .fill(p.accent_surface)
        .corner_radius(6.)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.;
            ui.label(
                egui::RichText::new(pending.headline())
                    .font(theme::medium(12.))
                    .color(p.text),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                if widgets::styled_button(ui, "Carry over", true, true, 24.)
                    .on_hover_text("Apply these changes to the profile you switched to")
                    .clicked()
                {
                    act = Some(SwitchAct::CarryOver);
                }
                if widgets::styled_button(ui, "Save as…", true, false, 24.)
                    .on_hover_text("Keep them as a profile of your own, based on the old one")
                    .clicked()
                {
                    act = Some(SwitchAct::SaveAs);
                }
                if widgets::styled_button(ui, "Discard", true, false, 24.)
                    .on_hover_text("Drop them (⌘Z still goes back to the old profile with them)")
                    .clicked()
                {
                    act = Some(SwitchAct::Discard);
                }
            });
            ui.label(
                egui::RichText::new(pending.summary())
                    .font(theme::sans(11.))
                    .color(p.muted),
            );
        });
    act
}

impl App {
    /// Selects process preset `name`: one undo step; edits on the old one are set aside for
    /// the card's choice.
    pub(crate) fn switch_process(&mut self, name: String) {
        if name == self.profiles.process {
            return;
        }
        self.record(&format!(
            "Switch process to {}",
            crate::preset_names::display_name(&name)
        ));
        if !self.overlays.print.is_empty() {
            self.editor.preset_switch = Some(PendingSwitch {
                kind: PresetKind::Print,
                tool: 0,
                from: self.profiles.process.clone(),
                edits: self.overlays.print.clone(),
            });
        } else if self
            .editor
            .preset_switch
            .as_ref()
            .is_some_and(|s| s.kind != PresetKind::Print)
        {
            self.editor.preset_switch = None;
        }
        self.profiles.process = name;
        self.overlays.process_switched();
        self.profiles.refresh();
        self.settings_changed();
    }

    /// Sets a filament switch's edits aside (called by `switch_filament` before the edits go).
    pub(crate) fn set_aside_filament_edits(&mut self, tool: usize) {
        let edits = self
            .overlays
            .filaments
            .get(tool)
            .cloned()
            .unwrap_or_default();
        if edits.is_empty() {
            return;
        }
        self.editor.preset_switch = Some(PendingSwitch {
            kind: PresetKind::Filament,
            tool,
            from: self
                .profiles
                .filaments
                .get(tool)
                .cloned()
                .unwrap_or_default(),
            edits,
        });
    }

    /// The card's choice.
    pub(crate) fn preset_switch_act(&mut self, act: SwitchAct) {
        let Some(pending) = self.editor.preset_switch.clone() else {
            return;
        };
        match act {
            SwitchAct::CarryOver => {
                self.editor.preset_switch = None;
                self.record("Carry over changes");
                let target = pending.target();
                let keys: Vec<String> = pending.edits.keys().cloned().collect();
                if matches!(target, Target::Filament(t) if t >= self.overlays.filaments.len()) {
                    return;
                }
                self.overlays.get_mut(target).extend(pending.edits.clone());
                self.drop_unchanged_edits(target, &keys);
                self.overlays.normalize();
                self.settings_changed();
                self.status = format!(
                    "Carried {} over",
                    if keys.len() == 1 {
                        "1 change".to_string()
                    } else {
                        format!("{} changes", keys.len())
                    }
                );
            }
            SwitchAct::SaveAs => {
                self.dialogs.save_as = Some(crate::app::SaveAs {
                    kind: pending.kind,
                    tool: pending.tool,
                    name: format!("{} - Copy", pending.from),
                    error: None,
                });
                self.editor.save_switched = true;
            }
            SwitchAct::Discard => self.editor.preset_switch = None,
        }
    }

    /// Saves the set-aside edits as user preset `name` based on the old preset; the current
    /// selection stays.
    pub(crate) fn save_switched_as(&mut self, name: &str) -> Result<(), String> {
        let Some(pending) = self.editor.preset_switch.clone() else {
            return Err("Nothing to save".into());
        };
        self.profiles
            .save_user_profile(pending.kind, name, &pending.from, &pending.edits)?;
        self.editor.preset_switch = None;
        self.profiles.refresh();
        self.status = format!("Saved profile “{name}”");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_names_the_old_preset_and_the_first_changes() {
        let mut edits = Overlay::new();
        edits.insert("layer_height".into(), "0.28".into());
        edits.insert("fill_density".into(), "25%".into());
        let mut s = PendingSwitch {
            kind: PresetKind::Print,
            tool: 0,
            from: "0.20mm SPEED @COREONE HF0.4".into(),
            edits: edits.clone(),
        };
        assert!(
            s.headline().starts_with("You had 2 changes on "),
            "{}",
            s.headline()
        );
        assert_eq!(s.summary().matches(" · ").count(), 1, "{}", s.summary());
        s.edits.insert("perimeters".into(), "4".into());
        s.edits.insert("ironing".into(), "1".into());
        assert!(s.summary().ends_with(" · +2"), "{}", s.summary());
        s.edits = edits.into_iter().take(1).collect();
        assert!(s.headline().starts_with("You had 1 change on "));
    }
}
