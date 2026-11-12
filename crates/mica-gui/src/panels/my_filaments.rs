// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! "My filaments": the filaments the user owns (`mica_profiles::filament_library`). A list
//! on the left (search, a row per filament: its colours, brand and name, material and
//! profile) and on the right either the selected filament's details (brand, name, material,
//! colours, translucency, TD, the profile it prints with, notes; every change is saved at
//! once) or "Add a filament": a search of the SpoolmanDB catalogue (offline, about 6000
//! filaments) where a click adds one, with its profile suggested from the installed ones.
//!
//! The Filament card's colour popup lists the same filaments: one click sets a project
//! filament's profile and colour ([`App::use_my_filament`]); "Save as my filament" keeps the
//! current one ([`App::save_as_my_filament`]).

use super::colour::{self, Choice};
use super::widgets::{self, Glyph};
use crate::app::App;
use crate::theme;
use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2};
use mica_profiles::filament_library::{self as lib, MyFilament};

const SIZE: Vec2 = Vec2::new(860., 600.);
const PAD: f32 = 24.;
const LIST_W: f32 = 300.;
const ROW_H: f32 = 48.;
const LABEL_W: f32 = 104.;
/// Catalogue results shown at once.
const RESULTS: usize = 60;

/// The window's state between frames.
#[derive(Default)]
pub struct State {
    /// The filament shown on the right (by id); `None` with `adding` false shows a hint.
    pub selected: Option<String>,
    /// The right side is "Add a filament".
    pub adding: bool,
    /// The list's search.
    pub search: String,
    /// The catalogue search.
    pub catalog: String,
}

/// Filaments the colour popup lists at most (one row).
pub const SHORT: usize = 8;

/// Whether a filament of material `a` belongs with a profile of material `b`: the same
/// family (`filament_library::material_family`: PLA+ and Silk PLA are PLA, PETG-CF is not
/// PETG).
pub fn same_material(a: &str, b: &str) -> bool {
    lib::same_material(a, b)
}

/// A filament in the profile list's My filaments section.
#[derive(Clone, Debug)]
pub struct MenuRow {
    pub id: String,
    pub title: String,
    pub material: String,
    pub profile: Option<String>,
    pub colours: Vec<[u8; 4]>,
    /// Its profile is not for this printer (only its colour would be set).
    pub other: bool,
}

/// The profile list's My filaments section: a header with the material filter (on by default
/// when the filament has a material: "PETG ✕"), a search, and a row per matching filament
/// (scrolls past a few). Returns the clicked filament's id. `id` keeps the search and the
/// filter between frames; `focus` puts the cursor in the search. `query`: the picker's own
/// search above the section filters it instead (no search field of its own).
pub fn menu_section(
    ui: &mut egui::Ui,
    id: egui::Id,
    rows: &[MenuRow],
    material: Option<&str>,
    focus: bool,
    query: Option<&str>,
) -> Option<String> {
    let p = theme::of(ui);
    let search_id = id.with("mine-search");
    let all_id = id.with("mine-all");
    let mut search = match query {
        Some(q) => q.to_string(),
        None => ui
            .data(|d| d.get_temp::<String>(search_id))
            .unwrap_or_default(),
    };
    let mut all = ui.data(|d| d.get_temp::<bool>(all_id)).unwrap_or(false) || material.is_none();
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    let of_material = |r: &MenuRow| all || material.is_none_or(|m| same_material(&r.material, m));
    let shown: Vec<&MenuRow> = rows
        .iter()
        .filter(|r| of_material(r))
        .filter(|r| {
            let hay = format!("{} {}", r.title, r.profile.as_deref().unwrap_or("")).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    let mut pick = None;
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(widgets::spaced_upper("My filaments"))
                .font(theme::sans(10.5))
                .color(p.muted),
        );
        if let Some(m) = material {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = if all {
                    format!("Only {m}")
                } else {
                    "All materials".to_string()
                };
                let tip = if all {
                    format!("Show only {m} filaments, the material of this filament's profile")
                } else {
                    format!("Showing {m} filaments, the material of this filament's profile")
                };
                if widgets::link(ui, &text).on_hover_text(tip).clicked() {
                    all = !all;
                    ui.data_mut(|d| d.insert_temp(all_id, all));
                }
            });
        }
    });
    let hint = match (material, all) {
        (Some(m), false) => format!("Search my {m} filaments"),
        _ => "Search my filaments".to_string(),
    };
    let annotation = if words.is_empty() {
        String::new()
    } else {
        shown.len().to_string()
    };
    if query.is_none() {
        widgets::search_field(ui, search_id, &mut search, &hint, &annotation);
        if focus {
            ui.memory_mut(|m| m.request_focus(search_id.with("search")));
        }
        ui.data_mut(|d| d.insert_temp(search_id, search));
    } else if shown.is_empty() {
        ui.label(
            egui::RichText::new("None of yours match")
                .font(theme::sans(12.))
                .color(p.muted),
        );
    }
    egui::ScrollArea::vertical()
        .id_salt(id.with("mine-scroll"))
        .max_height(5.5 * 30.)
        .show(ui, |ui| {
            for r in &shown {
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rect, 6., p.hover);
                    ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
                }
                let sw = Rect::from_center_size(
                    Pos2::new(rect.left() + 6. + 8., rect.center().y),
                    Vec2::splat(16.),
                );
                paint_colours(ui, sw, &r.colours);
                let colour = if r.other { p.muted } else { p.text };
                let right = if all { r.material.as_str() } else { "" };
                let right_w = if right.is_empty() {
                    0.
                } else {
                    let g = ui
                        .painter()
                        .layout_no_wrap(right.into(), theme::sans(12.), p.muted);
                    let w = g.size().x;
                    ui.painter().galley(
                        Pos2::new(rect.right() - 8. - w, rect.center().y - g.size().y / 2.),
                        g,
                        p.muted,
                    );
                    w + 12.
                };
                let x = sw.right() + 10.;
                let mut job = egui::text::LayoutJob::simple_singleline(
                    if r.title.is_empty() {
                        "Unnamed filament".into()
                    } else {
                        r.title.clone()
                    },
                    theme::sans(13.),
                    colour,
                );
                job.wrap =
                    egui::text::TextWrapping::truncate_at_width(rect.right() - 8. - right_w - x);
                let g = ui.painter().layout_job(job);
                ui.painter()
                    .galley(Pos2::new(x, rect.center().y - g.size().y / 2.), g, colour);
                let tip = match (&r.profile, r.other) {
                    (Some(pr), false) => format!("Profile {pr} and its color"),
                    (Some(pr), true) => {
                        format!("Its profile {pr} is not for this printer: only its color is set")
                    }
                    (None, _) => "Its color (it names no profile)".into(),
                };
                if resp.on_hover_text(tip).clicked() {
                    pick = Some(r.id.clone());
                }
            }
            if shown.is_empty() {
                let text = match (material, all, words.is_empty()) {
                    (_, _, false) => "No filament matches".to_string(),
                    (Some(m), false, true) => format!("None of your filaments is {m}"),
                    _ => "None yet: Printer › My filaments… adds them".into(),
                };
                ui.label(
                    egui::RichText::new(text)
                        .font(theme::sans(12.))
                        .color(p.muted),
                );
            }
        });
    ui.add_space(4.);
    pick
}

/// A change asked for this frame.
enum Act {
    Select(String),
    StartAdding,
    AddFromCatalog(&'static lib::CatalogFilament),
    AddBlank,
    Edit(String, Box<MyFilament>),
    Remove(String),
    Close,
}

/// `#RRGGBB`, or `#RRGGBBAA` when not opaque.
pub fn colour_text(c: [u8; 4]) -> String {
    if c[3] == 255 {
        crate::project::hex([c[0], c[1], c[2]])
    } else {
        mica_core::color::to_hex_rgba(c)
    }
}

/// A filament's colours side by side in `rect` (one swatch when it has one colour).
fn paint_colours(ui: &egui::Ui, rect: Rect, colours: &[[u8; 4]]) {
    let p = theme::of(ui);
    match colours {
        [] => colour::paint_colour(ui.painter(), rect, 4., [128, 128, 128, 255]),
        [one] => colour::paint_colour(ui.painter(), rect, 4., *one),
        many => {
            let w = rect.width() / many.len() as f32;
            let painter = ui.painter().with_clip_rect(rect);
            for (k, c) in many.iter().enumerate() {
                let r = Rect::from_min_size(
                    Pos2::new(rect.left() + k as f32 * w, rect.top()),
                    Vec2::new(w + 0.5, rect.height()),
                );
                colour::paint_colour(&painter, r, 0., *c);
            }
        }
    }
    ui.painter().rect_stroke(
        rect,
        4.,
        Stroke::new(1., p.border_raised),
        egui::StrokeKind::Inside,
    );
}

impl App {
    /// The My filaments window (while `dialogs.my_filaments`).
    pub(crate) fn my_filaments_window(&mut self, ctx: &egui::Context) {
        let p = theme::of_ctx(ctx);
        let mut acts: Vec<Act> = vec![];
        // The profiles the details offer: those for this printer.
        let presets: Vec<String> = self
            .profiles
            .materials
            .iter()
            .filter(|m| {
                !self
                    .profiles
                    .is_incompatible(super::profiles::PresetKind::Filament, m)
            })
            .cloned()
            .collect();
        let recent = self.recent_colours();
        egui::Window::new("My filaments")
            .id(egui::Id::unique("my-filaments"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .fixed_size(SIZE)
            .default_pos(ctx.content_rect().center() - SIZE / 2.)
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(p.bg)
                    .stroke(Stroke::new(1., p.border_soft))
                    .corner_radius(12)
                    .inner_margin(0),
            )
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(SIZE, Sense::hover());
                let left = rect.left() + PAD;
                let close = Rect::from_min_size(
                    Pos2::new(rect.right() - PAD - 32., rect.top() + 18.),
                    Vec2::splat(32.),
                );
                let cr = ui.interact(
                    close,
                    egui::Id::unique("my-filaments-close"),
                    Sense::click(),
                );
                ui.painter()
                    .rect_filled(close, 8., if cr.hovered() { p.hover } else { p.raised });
                widgets::glyph(ui.painter(), close.shrink(9.), Glyph::Close, p.muted_alt);
                if cr.on_hover_text("Close").clicked() {
                    acts.push(Act::Close);
                }
                ui.painter().text(
                    Pos2::new(left, close.center().y),
                    Align2::LEFT_CENTER,
                    "My filaments",
                    theme::semibold(22.),
                    p.text,
                );
                let add = Rect::from_min_size(
                    Pos2::new(close.left() - 12. - 140., close.top() - 2.),
                    Vec2::new(140., 36.),
                );
                if super::add_printer::button_in(
                    ui,
                    add,
                    egui::Id::unique("my-filaments-add"),
                    "+ Add filament",
                    super::add_printer::Style::Primary,
                    true,
                )
                .clicked()
                {
                    acts.push(Act::StartAdding);
                }
                let top = rect.top() + 70.;
                let list = Rect::from_min_max(
                    Pos2::new(left, top),
                    Pos2::new(left + LIST_W, rect.bottom() - PAD),
                );
                let detail = Rect::from_min_max(
                    Pos2::new(list.right() + PAD, top),
                    Pos2::new(rect.right() - PAD, rect.bottom() - PAD),
                );
                ui.painter().vline(
                    list.right() + PAD / 2.,
                    top..=rect.bottom() - PAD,
                    Stroke::new(1., p.border_soft),
                );
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
                self.my_filaments_list(&mut child, &mut acts);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(detail));
                if self.my_filaments_ui.adding {
                    self.my_filaments_add(&mut child, &mut acts);
                } else if let Some(f) = self
                    .my_filaments_ui
                    .selected
                    .as_deref()
                    .and_then(|id| self.my_filaments.get(id))
                    .cloned()
                {
                    my_filament_details(&mut child, &f, &presets, &recent, &mut acts);
                } else {
                    child.add_space(8.);
                    child.label(
                        egui::RichText::new(if self.my_filaments.list.is_empty() {
                            "Keep the filaments you own here. Add them from a catalogue of \
                             about 6000 filaments by brand and color, or type one in. In \
                             the Filament card's color square, one click then sets a \
                             filament's profile and color."
                        } else {
                            "Select a filament to see and change its details."
                        })
                        .font(theme::sans(13.))
                        .color(p.muted),
                    );
                }
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !widgets::field_editing(ctx) {
            acts.push(Act::Close);
        }
        self.apply_my_filament_acts(acts);
    }

    /// The left column: search and a row per filament.
    fn my_filaments_list(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let p = theme::of(ui);
        let found: Vec<MyFilament> = self
            .my_filaments
            .search(&self.my_filaments_ui.search)
            .into_iter()
            .cloned()
            .collect();
        let annotation = if self.my_filaments_ui.search.trim().is_empty() {
            String::new()
        } else {
            format!("{}", found.len())
        };
        widgets::search_field(
            ui,
            egui::Id::unique("my-filaments-search"),
            &mut self.my_filaments_ui.search,
            "Search my filaments",
            &annotation,
        );
        ui.add_space(8.);
        egui::ScrollArea::vertical()
            .id_salt("my-filaments-list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for f in &found {
                    let selected = !self.my_filaments_ui.adding
                        && self.my_filaments_ui.selected.as_deref() == Some(f.id.as_str());
                    let (rect, r) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), ROW_H),
                        Sense::click(),
                    );
                    if selected || r.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            8.,
                            if selected { p.selected_row } else { p.hover },
                        );
                    }
                    let sw = Rect::from_center_size(
                        Pos2::new(rect.left() + 8. + 14., rect.center().y),
                        Vec2::splat(28.),
                    );
                    paint_colours(ui, sw, &f.all_rgba());
                    let x = sw.right() + 12.;
                    let w = rect.right() - x - 8.;
                    let name = [f.brand.trim(), f.name.trim()]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let name = if name.is_empty() {
                        "Unnamed filament".into()
                    } else {
                        name
                    };
                    let sub = match (&f.material, &f.profile) {
                        (m, Some(pr)) if !m.is_empty() => format!("{m} · {pr}"),
                        (m, None) if !m.is_empty() => format!("{m} · no profile"),
                        (_, Some(pr)) => pr.clone(),
                        _ => "no profile".into(),
                    };
                    let line = |text: String, font: egui::FontId, colour, y: f32| {
                        let mut job = egui::text::LayoutJob::simple_singleline(text, font, colour);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(w);
                        let g = ui.painter().layout_job(job);
                        ui.painter().galley(Pos2::new(x, y), g, colour);
                    };
                    line(name, theme::sans(13.), p.text, rect.top() + 7.);
                    line(sub, theme::sans(12.), p.muted, rect.top() + 26.);
                    if r.hovered() {
                        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        acts.push(Act::Select(f.id.clone()));
                    }
                }
                if found.is_empty() && !self.my_filaments.list.is_empty() {
                    ui.label(
                        egui::RichText::new("No filament matches")
                            .font(theme::sans(13.))
                            .color(p.muted),
                    );
                }
            });
    }

    /// The right side while adding: the catalogue search and its results.
    fn my_filaments_add(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let p = theme::of(ui);
        ui.label(
            egui::RichText::new("Add a filament")
                .font(theme::semibold(18.))
                .color(p.text),
        );
        ui.add_space(4.);
        ui.label(
            egui::RichText::new("Search by brand, color name or material.")
                .font(theme::sans(13.))
                .color(p.muted),
        );
        ui.add_space(8.);
        let hits = lib::search_catalog(&self.my_filaments_ui.catalog, RESULTS);
        let annotation = if self.my_filaments_ui.catalog.trim().is_empty() {
            String::new()
        } else if hits.len() == RESULTS {
            format!("{RESULTS}+")
        } else {
            format!("{}", hits.len())
        };
        let id = egui::Id::unique("my-filaments-catalog");
        widgets::search_field(
            ui,
            id,
            &mut self.my_filaments_ui.catalog,
            "e.g. Prusament Galaxy Black",
            &annotation,
        );
        // Typing can start at once.
        if ui.memory(|m| m.focused().is_none()) {
            ui.memory_mut(|m| m.request_focus(id.with("search")));
        }
        ui.add_space(8.);
        let footer = 46.;
        let list_h = (ui.available_height() - footer).max(60.);
        egui::ScrollArea::vertical()
            .id_salt("my-filaments-results")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for f in &hits {
                    let (rect, r) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), ROW_H - 6.),
                        Sense::click(),
                    );
                    if r.hovered() {
                        ui.painter().rect_filled(rect, 8., p.hover);
                        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
                    }
                    let colours: Vec<[u8; 4]> = f
                        .colours()
                        .iter()
                        .filter_map(|c| mica_core::color::parse_hex_rgba(c))
                        .collect();
                    let sw = Rect::from_center_size(
                        Pos2::new(rect.left() + 8. + 12., rect.center().y),
                        Vec2::splat(24.),
                    );
                    paint_colours(ui, sw, &colours);
                    let x = sw.right() + 12.;
                    ui.painter().text(
                        Pos2::new(x, rect.top() + 5.),
                        Align2::LEFT_TOP,
                        format!("{} {}", f.manufacturer, f.name),
                        theme::sans(13.),
                        p.text,
                    );
                    let traits = f.traits();
                    let sub = if traits.is_empty() {
                        f.material.clone()
                    } else {
                        format!("{} · {traits}", f.material)
                    };
                    ui.painter().text(
                        Pos2::new(x, rect.top() + 23.),
                        Align2::LEFT_TOP,
                        sub,
                        theme::sans(12.),
                        p.muted,
                    );
                    if r.on_hover_text("Add to My filaments").clicked() {
                        acts.push(Act::AddFromCatalog(f));
                    }
                }
                if hits.is_empty() && !self.my_filaments_ui.catalog.trim().is_empty() {
                    ui.label(
                        egui::RichText::new("Not in the catalogue: type it in instead.")
                            .font(theme::sans(13.))
                            .color(p.muted),
                    );
                }
            });
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if widgets::button(ui, "Type one in", true).clicked() {
                acts.push(Act::AddBlank);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new("Catalogue: SpoolmanDB (MIT), offline copy")
                        .font(theme::sans(11.))
                        .color(p.muted),
                )
                .on_hover_text("github.com/Donkie/SpoolmanDB, the filament database of Spoolman");
            });
        });
    }

    fn apply_my_filament_acts(&mut self, acts: Vec<Act>) {
        let mut changed = false;
        for a in acts {
            match a {
                Act::Close => self.dialogs.my_filaments = false,
                Act::Select(id) => {
                    self.my_filaments_ui.selected = Some(id);
                    self.my_filaments_ui.adding = false;
                }
                Act::StartAdding => {
                    self.my_filaments_ui.adding = true;
                }
                Act::AddFromCatalog(c) => {
                    let mut f = c.to_mine();
                    f.profile = self.suggest_filament_profile(&f.brand, &f.material);
                    let id = self.my_filaments.add(f);
                    self.status = format!(
                        "Added {} to My filaments",
                        self.my_filaments
                            .get(&id)
                            .map(MyFilament::title)
                            .unwrap_or_default()
                    );
                    self.my_filaments_ui.selected = Some(id);
                    self.my_filaments_ui.adding = false;
                    changed = true;
                }
                Act::AddBlank => {
                    let id = self.my_filaments.add(MyFilament {
                        colours: vec!["#FFFFFF".into()],
                        ..Default::default()
                    });
                    self.my_filaments_ui.selected = Some(id);
                    self.my_filaments_ui.adding = false;
                    changed = true;
                }
                Act::Edit(id, f) => {
                    if let Some(e) = self.my_filaments.list.iter_mut().find(|e| e.id == id)
                        && *e != *f
                    {
                        *e = *f;
                        changed = true;
                    }
                }
                Act::Remove(id) => {
                    if let Some(f) = self.my_filaments.remove(&id) {
                        self.status = format!("Removed {} from My filaments", f.title());
                        self.my_filaments_ui.selected = None;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.save_my_filaments();
        }
    }

    pub(crate) fn save_my_filaments(&mut self) {
        if let Err(e) = self.my_filaments.save() {
            self.notify_error("Could not save My filaments", e);
        }
    }

    /// The filament profile to suggest for `brand`'s `material`, among the ones for this
    /// printer.
    pub(crate) fn suggest_filament_profile(&self, brand: &str, material: &str) -> Option<String> {
        let names: Vec<&str> = self
            .profiles
            .materials
            .iter()
            .filter(|m| {
                !self
                    .profiles
                    .is_incompatible(super::profiles::PresetKind::Filament, m)
            })
            .map(String::as_str)
            .collect();
        lib::suggest_profile(brand, material, &names).map(str::to_string)
    }

    /// The colour popup's short list for project filament `tool`: at most [`SHORT`] of the
    /// filaments of its material (loaded on the printer first, then the recently used), how
    /// many more of that material there are, and the material.
    pub(crate) fn my_filaments_short(
        &self,
        tool: usize,
    ) -> (Vec<colour::Mine>, usize, Option<String>) {
        let material = self.project_material(tool).filter(|m| !m.is_empty());
        let loaded: Vec<[u8; 3]> = self
            .linked_loaded()
            .map(|(_, l)| {
                l.iter()
                    .filter_map(|f| mica_core::color::parse_hex_rgba(f.colour.as_deref()?))
                    .map(|[r, g, b, _]| [r, g, b])
                    .collect()
            })
            .unwrap_or_default();
        let of = |f: &MyFilament| {
            material
                .as_deref()
                .is_none_or(|m| same_material(&f.material, m))
        };
        let all = self.my_filaments.list.iter().filter(|f| of(f)).count();
        let short: Vec<colour::Mine> = self
            .my_filaments
            .short_list(&loaded, usize::MAX)
            .into_iter()
            .filter(|f| of(f))
            .take(SHORT)
            .map(|f| colour::Mine {
                id: f.id.clone(),
                title: f.title(),
                rgba: f.rgba(),
            })
            .collect();
        let more = all - short.len();
        (short, more, material)
    }

    /// Every filament as the profile list's My filaments section shows it, recently used
    /// first.
    pub(crate) fn my_filament_rows(&self) -> Vec<MenuRow> {
        let compatible = |p: &str| {
            self.profiles.materials.iter().any(|m| m == p)
                && !self
                    .profiles
                    .is_incompatible(super::profiles::PresetKind::Filament, p)
        };
        self.my_filaments
            .short_list(&[], usize::MAX)
            .into_iter()
            .map(|f| MenuRow {
                id: f.id.clone(),
                title: f.title(),
                material: f.material.clone(),
                profile: f.profile.clone(),
                colours: f.all_rgba(),
                other: f.profile.as_deref().is_some_and(|p| !compatible(p)),
            })
            .collect()
    }

    /// The library entry project filament `tool` is (same colour, and same profile when the
    /// entry names one), if any.
    pub(crate) fn my_filament_of(&self, tool: usize, rgba: [u8; 4]) -> Option<String> {
        let profile = self.profiles.filaments.get(tool).map(String::as_str);
        self.my_filaments
            .list
            .iter()
            .find(|f| f.rgba() == rgba && (f.profile.is_none() || f.profile.as_deref() == profile))
            .map(|f| f.id.clone())
    }

    /// Project filament `tool` becomes My filament `id`: its profile (when it names one this
    /// printer has) and its colour.
    pub(crate) fn use_my_filament(&mut self, tool: usize, id: &str) {
        let Some(f) = self.my_filaments.get(id).cloned() else {
            return;
        };
        self.my_filaments.touch(id);
        self.save_my_filaments();
        if let Some(profile) = &f.profile
            && self.profiles.materials.contains(profile)
            && self.profiles.filaments.get(tool) != Some(profile)
        {
            self.switch_filament(tool, profile.clone());
        }
        let [r, g, b, a] = f.rgba();
        self.set_filament_colour(
            tool,
            colour::Pick {
                colour: [r, g, b],
                alpha: Some(a),
                commit: true,
            },
        );
        self.last_change = Some(format!("{} → {}", self.filament_label(tool), f.title()));
        self.status = match &f.profile {
            Some(p) if !self.profiles.materials.contains(p) => format!(
                "{}: color set; its profile {p} is not available for this printer",
                f.title()
            ),
            _ => format!("{} is now {}", self.filament_label(tool), f.title()),
        };
    }

    /// Keeps project filament `tool` (its profile and colour) in My filaments and shows it,
    /// for naming.
    pub(crate) fn save_as_my_filament(&mut self, tool: usize) {
        let Some(profile) = self.profiles.filaments.get(tool).cloned() else {
            return;
        };
        let Some(rgba) = self.tool_colours_rgba().get(tool).copied() else {
            return;
        };
        let config = self.effective_config();
        let at = |key: &str| {
            config
                .as_ref()
                .and_then(|c| c.string_at(key, tool))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let brand = at("filament_vendor")
            .filter(|v| !v.eq_ignore_ascii_case("generic"))
            .unwrap_or_default();
        let material = at("filament_type").unwrap_or_default();
        let id = self.my_filaments.add(MyFilament {
            brand,
            name: crate::mixes::colour_name([rgba[0], rgba[1], rgba[2]]).to_string(),
            material,
            colours: vec![colour_text(rgba)],
            translucent: rgba[3] < 255,
            profile: Some(profile),
            ..Default::default()
        });
        self.save_my_filaments();
        self.my_filaments_ui.selected = Some(id);
        self.my_filaments_ui.adding = false;
        self.dialogs.my_filaments = true;
        self.status = "Saved to My filaments: give it its product name".into();
    }

    /// Opens My filaments (from the menu or the colour popup's "Manage…").
    pub(crate) fn open_my_filaments(&mut self) {
        self.dialogs.my_filaments = true;
        if self.my_filaments.list.is_empty() {
            self.my_filaments_ui.adding = true;
        }
    }
}

/// The right side for filament `f`: its details, each change an [`Act::Edit`].
fn my_filament_details(
    ui: &mut egui::Ui,
    f: &MyFilament,
    presets: &[String],
    recent: &[[u8; 3]],
    acts: &mut Vec<Act>,
) {
    let p = theme::of(ui);
    let id = egui::Id::unique("my-filament").with(f.id.as_str());
    let mut edit = f.clone();
    // Header: the colours large, the title and Remove.
    let (head, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.), Sense::hover());
    let sw = Rect::from_min_size(head.min, Vec2::splat(56.));
    paint_colours(ui, sw, &f.all_rgba());
    let title = if f.title().is_empty() {
        "Unnamed filament".to_string()
    } else {
        f.title()
    };
    ui.painter().text(
        Pos2::new(sw.right() + 14., sw.center().y - 9.),
        Align2::LEFT_CENTER,
        title,
        theme::semibold(18.),
        p.text,
    );
    let source = if f.catalog_id.is_some() {
        "From the SpoolmanDB catalogue"
    } else {
        "Typed in"
    };
    ui.painter().text(
        Pos2::new(sw.right() + 14., sw.center().y + 12.),
        Align2::LEFT_CENTER,
        source,
        theme::sans(12.),
        p.muted,
    );
    ui.add_space(14.);
    let control_w = (ui.available_width() - LABEL_W).min(340.);
    let row = |ui: &mut egui::Ui, label: &str, hint: Option<&str>| -> Rect {
        let (r, resp) = ui.allocate_exact_size(
            Vec2::new(LABEL_W + control_w, widgets::CONTROL_H + 4.),
            Sense::hover(),
        );
        ui.painter().text(
            Pos2::new(r.left(), r.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::sans(13.),
            p.label,
        );
        if let Some(h) = hint {
            resp.on_hover_text(h);
        }
        ui.add_space(6.);
        Rect::from_min_size(
            Pos2::new(r.left() + LABEL_W, r.center().y - widgets::CONTROL_H / 2.),
            Vec2::new(control_w, widgets::CONTROL_H),
        )
    };
    for (label, value, key) in [
        ("Brand", &mut edit.brand, "brand"),
        ("Name", &mut edit.name, "name"),
        ("Material", &mut edit.material, "material"),
    ] {
        let r = row(ui, label, None);
        if let Some(t) = widgets::text_field(ui, id.with(key), r, value, true) {
            *value = t.trim().to_string();
        }
    }
    // Colours: a swatch each (click to change, right-click to remove), and + for one more.
    let r = row(
        ui,
        "Colors",
        Some("More than one for a multi-color filament (silk dual color, gradient)"),
    );
    let mut x = r.left();
    let mut remove = None;
    for k in 0..edit.colours.len() {
        let c = mica_core::color::parse_hex_rgba(&edit.colours[k]).unwrap_or([128, 128, 128, 255]);
        let sr = Rect::from_min_size(Pos2::new(x, r.top()), Vec2::splat(widgets::CONTROL_H));
        let pid = id.with(("colour", k));
        let open = egui::Popup::is_id_open(ui.ctx(), pid);
        let resp = ui.interact(sr, pid.with("button"), Sense::click());
        colour::paint_colour(ui.painter(), sr, 4., c);
        ui.painter().rect_stroke(
            sr,
            4.,
            Stroke::new(
                1.,
                if resp.hovered() || open {
                    p.text
                } else {
                    p.border_raised
                },
            ),
            egui::StrokeKind::Inside,
        );
        let resp = resp.on_hover_text(format!(
            "{}. Click to change{}",
            colour::describe(c),
            if edit.colours.len() > 1 {
                ", right-click to remove"
            } else {
                ""
            }
        ));
        if edit.colours.len() > 1 {
            resp.context_menu(|ui| {
                if ui.button("Remove color").clicked() {
                    remove = Some(k);
                    ui.close();
                }
            });
        }
        if let Some(Choice::Colour(pick)) =
            colour::popup(&resp, pid, "Filament color", c, recent, None)
            && pick.commit
        {
            edit.colours[k] = colour_text(pick.rgba(c[3]));
        }
        x = sr.right() + 6.;
    }
    if let Some(k) = remove {
        edit.colours.remove(k);
    }
    if edit.colours.len() < 4 {
        let ar = Rect::from_min_size(Pos2::new(x, r.top()), Vec2::splat(widgets::CONTROL_H));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(ar));
        if widgets::icon_button_sized(
            &mut child,
            Glyph::Plus,
            "Add a color",
            true,
            widgets::CONTROL_H,
        )
        .clicked()
        {
            let last = edit
                .colours
                .last()
                .cloned()
                .unwrap_or_else(|| "#FFFFFF".into());
            edit.colours.push(last);
        }
    }
    let r = row(ui, "Translucent", Some("Lets light through"));
    if let Some(on) = widgets::toggle(ui, id.with("translucent"), r, edit.translucent, true) {
        edit.translucent = on;
    }
    let r = row(
        ui,
        "TD",
        Some(
            "Transmission distance (mm): how deep light gets through the filament, from a TD \
             meter or HueForge's list. Color mixing uses it. Empty when not known.",
        ),
    );
    let field = Rect::from_min_size(r.min, Vec2::new(96., r.height()));
    let shown = edit
        .td
        .map(|v| widgets::format_number(f64::from(v), 1))
        .unwrap_or_default();
    if let Some(t) = widgets::text_field(ui, id.with("td"), field, &shown, true) {
        let t = t.trim().replace(',', ".");
        if t.is_empty() {
            edit.td = None;
        } else if let Ok(v) = t.parse::<f32>()
            && v > 0.
            && v < 100.
        {
            edit.td = Some(v);
        }
    }
    ui.painter().text(
        Pos2::new(field.right() + 8., field.center().y),
        Align2::LEFT_CENTER,
        if edit.td.is_some() {
            "mm"
        } else {
            "mm · not set"
        },
        theme::sans(12.),
        p.muted,
    );
    let r = row(ui, "Profile", Some("The filament profile it prints with"));
    let mut items: Vec<(String, String)> = vec![(String::new(), "None".into())];
    items.extend(presets.iter().map(|m| (m.clone(), m.clone())));
    if let Some(pr) = &edit.profile
        && !presets.contains(pr)
    {
        items.push((pr.clone(), format!("{pr} (not for this printer)")));
    }
    let current = edit.profile.clone().unwrap_or_default();
    let label = if current.is_empty() {
        "None".to_string()
    } else {
        current.clone()
    };
    if let Some(v) = widgets::dropdown_with(
        ui,
        id.with("profile"),
        r,
        &current,
        &label,
        None,
        &items,
        true,
        false,
    ) {
        edit.profile = Some(v).filter(|v| !v.is_empty());
    }
    let r = row(ui, "Notes", None);
    if let Some(t) = widgets::text_field(ui, id.with("notes"), r, &edit.notes, true) {
        edit.notes = t.trim().to_string();
    }
    ui.add_space(10.);
    ui.horizontal(|ui| {
        ui.add_space(LABEL_W);
        if widgets::button(ui, "Remove from My filaments", true).clicked() {
            acts.push(Act::Remove(f.id.clone()));
        }
    });
    if edit != *f {
        acts.push(Act::Edit(f.id.clone(), Box::new(edit)));
    }
}
