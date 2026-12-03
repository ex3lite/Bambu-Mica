// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/slic3r/GUI/ParamsPanel.cpp
// Changes: Studio's process tools dispatch to Mica's scope, preset and settings editors.

use super::{scope::Segment, widgets};
use crate::{app::App, theme};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2};

/// IBM Plex size matching the widths of Studio's 14-point GTK process labels at 1×.
pub(super) const TEXT_SIZE: f32 = 14.75;

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Process,
    Objects,
    Compare,
    Save,
    Search,
    Arrow,
    Layer,
    Seam,
    Advanced,
}

pub(super) fn icon(ui: &egui::Ui, at: Pos2, size: f32, icon: Icon) {
    macro_rules! svg {
        ($name:literal) => {
            (
                $name,
                include_bytes!(concat!("../../assets/studio-ui/", $name, ".svg")).as_slice(),
            )
        };
    }
    let (name, data) = match icon {
        Icon::Process => svg!("sidebar_menu_process"),
        Icon::Objects => svg!("table"),
        Icon::Compare => svg!("compare"),
        Icon::Save => svg!("save"),
        Icon::Search => svg!("search"),
        Icon::Arrow => svg!("drop_down"),
        Icon::Layer => svg!("param_layer_height"),
        Icon::Seam => svg!("param_seam"),
        Icon::Advanced => svg!("param_advanced"),
    };
    let tint = ui.visuals().dark_mode.then(|| theme::of(ui).label);
    crate::viewport::icons::studio_icon(
        ui.painter(),
        Rect::from_center_size(at, Vec2::splat(size)),
        name,
        data,
        tint,
        true,
    );
}

fn tool(ui: &egui::Ui, at: Pos2, title: &str, artwork: Icon) -> egui::Response {
    let rect = Rect::from_center_size(at, Vec2::splat(26.));
    let response = ui.interact(rect, ui.make_persistent_id(title), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect.shrink(2.), 2., theme::of(ui).hover);
    }
    icon(ui, at, 16., artwork);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    response.on_hover_text(title)
}

/// Returns the requested Global/Objects scope. Both object controls expose the same live tree.
pub(super) fn header(app: &mut App, ui: &mut egui::Ui, objects: bool) -> Option<bool> {
    let p = theme::of(ui);
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.), Sense::hover());
    let band = r.expand2(Vec2::new(9., 0.));
    let y = band.center().y;
    ui.painter().rect_filled(
        band,
        0.,
        if ui.visuals().dark_mode {
            p.header
        } else {
            Color32::from_gray(232)
        },
    );
    let edge = if ui.visuals().dark_mode {
        p.border
    } else {
        Color32::from_gray(177)
    };
    ui.painter()
        .hline(band.x_range(), band.top() + 0.5, Stroke::new(1., edge));
    icon(ui, Pos2::new(band.left() + 19., y), 16., Icon::Process);
    ui.painter().text(
        Pos2::new(band.left() + 37., y),
        Align2::LEFT_CENTER,
        "Process",
        theme::sans(TEXT_SIZE),
        p.text,
    );
    let switch = Rect::from_center_size(Pos2::new(band.left() + 150., y), Vec2::new(104., 22.));
    ui.painter().rect_filled(
        switch,
        11.,
        if ui.visuals().dark_mode {
            p.raised
        } else {
            Color32::from_gray(218)
        },
    );
    let mut pick = None;
    let mut probe = Vec::new();
    for (i, title, segment) in [
        (0, "Global", Segment::Profile),
        (1, "Objects", Segment::Object),
    ] {
        let rect = Rect::from_min_size(
            switch.min + Vec2::new(i as f32 * 52., 0.),
            Vec2::new(52., 22.),
        );
        let active = objects == (i == 1);
        let id = ui.make_persistent_id(("process scope", title));
        let response = ui.interact(rect, id, Sense::click());
        if active || response.hovered() {
            ui.painter()
                .rect_filled(rect, 11., if active { p.accent } else { p.hover });
        }
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            title,
            theme::sans(14.),
            if active { p.on_accent } else { p.label },
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
        if response.clicked() {
            pick = Some(i == 1);
        }
        probe.push((segment, rect));
    }
    if !objects && app.selected.is_some() {
        app.editor.scope_probe = probe;
    }
    let compare = Pos2::new(band.right() - 24., y);
    let tree = compare - Vec2::new(28., 0.);
    if tool(ui, tree, "Show object settings", Icon::Objects).clicked() {
        pick = Some(true);
    }
    compare_presets(app, ui, compare);
    let rect = Rect::from_center_size(tree - Vec2::new(31., 0.), Vec2::new(27., 16.));
    if band.width() > 385. {
        ui.painter().text(
            Pos2::new(rect.left() - 4., y),
            Align2::RIGHT_CENTER,
            "Advanced",
            theme::sans(TEXT_SIZE),
            p.text,
        );
    }
    let id = ui.make_persistent_id("advanced");
    if let Some(value) = widgets::toggle_at(ui, id, rect, app.prefs.advanced, true) {
        app.prefs.advanced = value;
        app.prefs_dirty = true;
    }
    pick
}

/// Compare two saved process profiles without changing the project's selection or undo state.
fn compare_presets(app: &App, ui: &mut egui::Ui, position: Pos2) {
    type Rows = Result<Vec<(String, String, String)>, String>;
    let button = tool(ui, position, "Compare process presets", Icon::Compare);
    egui::Popup::menu(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let profiles = &app.profiles;
            ui.set_min_width(360.);
            ui.strong("Compare process presets");
            ui.label(format!("Current · {}", profiles.process));
            let selection_id = ui.make_persistent_id("comparison process");
            let mut other = ui
                .data(|d| d.get_temp::<String>(selection_id))
                .filter(|s| profiles.processes.contains(s))
                .or_else(|| {
                    profiles
                        .processes
                        .iter()
                        .find(|p| **p != profiles.process)
                        .cloned()
                })
                .unwrap_or_else(|| profiles.process.clone());
            egui::ComboBox::from_id_salt("comparison target")
                .selected_text(&other)
                .show_ui(ui, |ui| {
                    for name in &profiles.processes {
                        ui.selectable_value(&mut other, name.clone(), name);
                    }
                });
            let id = ui.make_persistent_id("comparison values");
            let key = (
                app.config_generation,
                profiles.process.clone(),
                other.clone(),
            );
            type Cached = ((u64, String, String), std::sync::Arc<Rows>);
            let old = ui.data(|d| d.get_temp::<Cached>(id));
            let rows = match old {
                Some((old_key, rows)) if old_key == key => rows,
                _ => {
                    let compare = || -> Rows {
                        let lhs = profiles.config()?;
                        let rhs = profiles.config_for_bed_and_process(&profiles.bed, &other)?;
                        let keys: std::collections::BTreeSet<_> = lhs
                            .values()
                            .map(|(k, _)| k)
                            .chain(rhs.values().map(|(k, _)| k))
                            .chain(lhs.extras().map(|(k, _)| k))
                            .chain(rhs.extras().map(|(k, _)| k))
                            .collect();
                        Ok(keys
                            .into_iter()
                            .filter(|k| *k != "print_settings_id")
                            .filter_map(|k| {
                                let a = lhs.raw(k);
                                let b = rhs.raw(k);
                                (a != b).then(|| {
                                    (
                                        k.to_owned(),
                                        a.unwrap_or_else(|| "—".into()),
                                        b.unwrap_or_else(|| "—".into()),
                                    )
                                })
                            })
                            .collect())
                    };
                    let rows = std::sync::Arc::new(compare());
                    ui.data_mut(|d| {
                        d.insert_temp(id, (key, rows.clone()));
                        d.insert_temp(selection_id, other);
                    });
                    rows
                }
            };
            ui.separator();
            match rows.as_ref() {
                Ok(rows) if rows.is_empty() => {
                    ui.label("The process settings match.");
                }
                Ok(rows) => {
                    ui.label(format!("{} settings differ", rows.len()));
                    egui::ScrollArea::vertical()
                        .max_height(280.)
                        .show(ui, |ui| {
                            for (key, a, b) in rows {
                                ui.label(egui::RichText::new(crate::settings::label(key)).strong())
                                    .on_hover_text(key);
                                ui.label(format!("{a} → {b}"));
                            }
                        });
                }
                Err(reason) => {
                    ui.label(reason);
                }
            }
        });
}

#[derive(Clone, Copy)]
pub(super) enum PresetAction {
    Save,
    SaveAs,
    Discard,
    Search,
}

pub(super) fn preset(
    ui: &mut egui::Ui,
    head: &str,
    modified: bool,
    is_user: bool,
) -> (egui::Response, Option<PresetAction>) {
    let p = theme::of(ui);
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.), Sense::hover());
    let field = Rect::from_min_max(row.min + Vec2::new(28., 0.), row.max - Vec2::new(66., 0.));
    let response = ui.interact(
        field,
        ui.make_persistent_id("process preset"),
        Sense::click(),
    );
    widgets::studio_frame(ui, field, response.hovered() || modified);
    icon(
        ui,
        Pos2::new(field.left() + 12., field.center().y),
        16.,
        Icon::Arrow,
    );
    let text = if modified {
        format!("* {head}")
    } else {
        head.to_owned()
    };
    let galley = ui.painter().layout_job(widgets::elided_job(
        &text,
        theme::sans(TEXT_SIZE),
        p.text,
        (field.width() - 28.).max(1.),
    ));
    ui.painter().galley(
        Pos2::new(field.left() + 23., field.center().y - galley.size().y / 2.),
        galley,
        p.text,
    );
    let save = tool(
        ui,
        Pos2::new(row.right() - 43., row.center().y),
        "Save process preset",
        Icon::Save,
    );
    let mut action = if save.clicked() {
        Some(if modified && is_user {
            PresetAction::Save
        } else {
            PresetAction::SaveAs
        })
    } else {
        None
    };
    save.context_menu(|ui| {
        if ui.button("Save as new profile…").clicked() {
            action = Some(PresetAction::SaveAs);
            ui.close();
        }
        if ui
            .add_enabled(modified, egui::Button::new("Discard changes"))
            .clicked()
        {
            action = Some(PresetAction::Discard);
            ui.close();
        }
    });
    if tool(
        ui,
        Pos2::new(row.right() - 15., row.center().y),
        "Search settings",
        Icon::Search,
    )
    .clicked()
    {
        action = Some(PresetAction::Search);
    }
    (response, action)
}
