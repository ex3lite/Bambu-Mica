// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! Filament colours: the swatch button, the colour popup (common filament colours, recent
//! picks, a custom picker and a hex field) and the edit behind them.
//!
//! A colour is a visual aid only (PrusaSlicer and Orca both say so), and it is project state,
//! not a change of the filament profile (`Overlays::colours`, like a project's or the
//! printer's colours): picking one repaints the models and the preview at once and the slice
//! is kept. The G-code mentions the colours (settings block, thumbnails), so exporting or
//! printing a slice made before the change slices once more first, unless a slice with
//! these colours is cached (`App::reslice_for_colours`).
//!
//! Translucent filaments (`#RRGGBBAA`, from Bambu Studio / OrcaSlicer projects) show as a split
//! swatch: the colour itself on the left, the colour at its alpha over a checkerboard on the
//! right. The picker edits the colour only; its alpha stays unless the hex field is given an
//! 8-digit colour (or a 6-digit one, which makes it opaque).

use super::widgets;
use crate::app::App;
use crate::theme;
use eframe::egui::{self, Color32, Id, Rect, Sense, Stroke, Vec2};

/// Common filament colours, in the order of a spool rack.
pub const PALETTE: [(&str, [u8; 3]); 16] = [
    ("White", [0xFF, 0xFF, 0xFF]),
    ("Light gray", [0xC8, 0xC8, 0xC8]),
    ("Gray", [0x80, 0x80, 0x80]),
    ("Black", [0x16, 0x16, 0x16]),
    ("Red", [0xD0, 0x2E, 0x2E]),
    ("Orange", [0xF2, 0x79, 0x1F]),
    ("Yellow", [0xF5, 0xD0, 0x2A]),
    ("Natural", [0xE8, 0xDC, 0xB8]),
    ("Green", [0x2E, 0xA0, 0x4F]),
    ("Teal", [0x1E, 0x9C, 0xA0]),
    ("Blue", [0x2B, 0x6C, 0xD8]),
    ("Navy", [0x1F, 0x2E, 0x6B]),
    ("Purple", [0x7B, 0x4A, 0xC2]),
    ("Pink", [0xF0, 0x7C, 0xB4]),
    ("Brown", [0x7A, 0x4E, 0x2D]),
    ("Silver", [0xA8, 0xB0, 0xB8]),
];

/// How many recent picks the popup keeps.
pub const RECENT: usize = 8;

const CELL: f32 = 22.;
const GAP: f32 = 6.;
const COLUMNS: usize = 8;

/// A colour chosen in the popup. `commit` is false while the custom picker is being dragged
/// (the change is shown live; the pick is remembered as recent on release). `alpha` is `None`
/// when the pick leaves the current alpha as it is (palette, recent, custom picker) and the
/// new alpha when the hex field set one (an 8-digit colour, or 255 for a 6-digit one).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    pub colour: [u8; 3],
    pub alpha: Option<u8>,
    pub commit: bool,
}

impl Pick {
    /// The picked colour with its alpha: the pick's own, else `current`'s.
    pub fn rgba(&self, current: u8) -> [u8; 4] {
        let [r, g, b] = self.colour;
        [r, g, b, self.alpha.unwrap_or(current)]
    }
}

/// A swatch colour: RGB (opaque) or RGBA (a translucent filament).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwatchColour(pub [u8; 4]);
impl From<[u8; 3]> for SwatchColour {
    fn from([r, g, b]: [u8; 3]) -> Self {
        Self([r, g, b, 255])
    }
}
impl From<[u8; 4]> for SwatchColour {
    fn from(c: [u8; 4]) -> Self {
        Self(c)
    }
}

/// Paints a colour square into `rect`: opaque colours filled, translucent ones split (left
/// half the colour itself, right half the colour at its alpha over a checkerboard).
pub fn paint_colour(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    colour: impl Into<SwatchColour>,
) {
    let [r, g, b, a] = colour.into().0;
    let solid = Color32::from_rgb(r, g, b);
    if a == 255 {
        painter.rect_filled(rect, radius, solid);
        return;
    }
    let rad = radius.round().clamp(0., 255.) as u8;
    let mid = rect.center().x.round();
    let left = Rect::from_min_max(rect.min, egui::pos2(mid, rect.max.y));
    let right = Rect::from_min_max(egui::pos2(mid, rect.min.y), rect.max);
    painter.rect_filled(
        left,
        egui::CornerRadius {
            nw: rad,
            sw: rad,
            ne: 0,
            se: 0,
        },
        solid,
    );
    let corners = egui::CornerRadius {
        nw: 0,
        sw: 0,
        ne: rad,
        se: rad,
    };
    painter.rect_filled(right, corners, Color32::from_gray(235));
    // Checker cells: about four across a 16 px swatch's half, at least 3 px.
    let cell = (right.height() / 4.).max(3.);
    let clip = painter.with_clip_rect(right.shrink(0.5).intersect(painter.clip_rect()));
    let (cols, rows) = (
        (right.width() / cell).ceil() as usize,
        (right.height() / cell).ceil() as usize,
    );
    for row in 0..rows {
        for col in 0..cols {
            if (row + col) % 2 == 1 {
                let min = right.min + Vec2::new(col as f32 * cell, row as f32 * cell);
                clip.rect_filled(
                    Rect::from_min_size(min, Vec2::splat(cell)).intersect(right),
                    0.,
                    Color32::from_gray(150),
                );
            }
        }
    }
    painter.rect_filled(right, corners, Color32::from_rgba_unmultiplied(r, g, b, a));
}

/// "Red, 50% opaque" style hover text for a colour (`hex` shown in brackets).
pub fn describe(colour: impl Into<SwatchColour>) -> String {
    let [r, g, b, a] = colour.into().0;
    let name = mica_printhost::colour::colour_name([r, g, b]);
    if a == 255 {
        format!("{name} ({})", mica_core::color::to_hex([r, g, b]))
    } else {
        format!(
            "{name}, translucent: {}% opaque ({})",
            (f32::from(a) / 2.55).round(),
            mica_core::color::to_hex_rgba([r, g, b, a])
        )
    }
}

/// A clickable colour square: hover ring and pointer cursor, accent ring while `open`.
pub fn swatch_button(
    ui: &mut egui::Ui,
    colour: impl Into<SwatchColour>,
    size: f32,
    open: bool,
) -> egui::Response {
    let p = theme::of(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    paint_swatch(ui, rect, colour, response.hovered() || open);
    if response.hovered() {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
    }
    if open {
        ui.painter().rect_stroke(
            rect.expand(2.),
            5.,
            Stroke::new(1.5, p.accent),
            egui::StrokeKind::Inside,
        );
    }
    response
}

fn paint_swatch(ui: &egui::Ui, rect: Rect, colour: impl Into<SwatchColour>, hot: bool) {
    let p = theme::of(ui);
    paint_colour(ui.painter(), rect, 3., colour);
    ui.painter().rect_stroke(
        rect,
        3.,
        Stroke::new(1., if hot { p.text } else { p.border_raised }),
        egui::StrokeKind::Inside,
    );
}

/// The screenshot tool's `--colour-popup N`: egui temp data (a `usize`, the filament from 0)
/// under this id opens that filament's colour popup in the Filament card.
pub(crate) const OPEN_POPUP: &str = "mica-open-colour-popup";
/// The screenshot tool's `--filament-menu N`: the same for filament N's profile list.
pub(crate) const OPEN_MENU: &str = "mica-open-filament-menu";

/// A filament of "My filaments" as the popup shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mine {
    pub id: String,
    /// "Prusament PLA Galaxy Black".
    pub title: String,
    pub rgba: [u8; 4],
}

/// What the popup's filament part offers: a short list of the user's filaments (of the
/// filament's material), whether the current one is among them (else "Save as my filament" is
/// offered) and how many more there are.
#[derive(Clone, Copy, Debug)]
pub struct Library<'a> {
    pub mine: &'a [Mine],
    /// The id of the entry the current filament is (accent ring), if any.
    pub current: Option<&'a str>,
    /// The filament's material ("PETG"): the list holds only that material.
    pub material: Option<&'a str>,
    /// Filaments of that material not in the short list ("All 23…" opens the full list).
    pub more: usize,
    /// How many filaments the library holds in all.
    pub total: usize,
}

/// What was chosen in the popup.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    /// A colour (palette, recent, custom, hex).
    Colour(Pick),
    /// One of My filaments (by id): its profile and colour.
    Mine(String),
    /// "Manage…": the My filaments window.
    Manage,
    /// "All N…": the filament's profile list, on its My filaments section.
    More,
    /// "Save as my filament": the current filament (profile and colour) into the library.
    SaveMine,
}

/// The colour popup under `anchor` (opened and closed by clicking it). Returns the choice of
/// this frame, if any. `library` adds the My filaments row above the palette.
pub fn popup(
    anchor: &egui::Response,
    id: Id,
    title: &str,
    current: [u8; 4],
    recent: &[[u8; 3]],
    library: Option<Library<'_>>,
) -> Option<Choice> {
    egui::Popup::menu(anchor)
        .id(id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(COLUMNS as f32 * (CELL + GAP) - GAP)
        .show(|ui| {
            ui.set_width(COLUMNS as f32 * (CELL + GAP) - GAP);
            if let Some(lib) = library {
                let out = my_filaments(ui, title, lib);
                ui.add_space(2.);
                ui.label(
                    egui::RichText::new("Colors")
                        .font(theme::sans(12.))
                        .color(theme::of(ui).muted),
                );
                picker(ui, id, "", current, recent)
                    .map(Choice::Colour)
                    .or(out)
            } else {
                picker(ui, id, title, current, recent).map(Choice::Colour)
            }
        })
        .and_then(|r| r.inner)
}

/// The popup's My filaments part: a title with "Manage…", the filaments as swatches (named
/// on hover) and "Save as my filament" when the current one is not among them.
fn my_filaments(ui: &mut egui::Ui, title: &str, lib: Library<'_>) -> Option<Choice> {
    let p = theme::of(ui);
    let mut out = None;
    ui.spacing_mut().item_spacing.y = 6.;
    ui.label(egui::RichText::new(title).font(theme::semibold(13.)));
    ui.horizontal(|ui| {
        let heading = match lib.material {
            Some(m) => format!("My {m} filaments"),
            None => "My filaments".into(),
        };
        ui.label(
            egui::RichText::new(heading)
                .font(theme::sans(12.))
                .color(p.muted),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::link(ui, "Manage…")
                .on_hover_text("Add, edit and remove the filaments you own")
                .clicked()
            {
                out = Some(Choice::Manage);
            }
        });
    });
    if lib.mine.is_empty() {
        let text = match lib.material {
            Some(m) if lib.total > 0 => format!("None of your filaments is {m}."),
            _ => "Keep the filaments you own here: one click sets a filament's profile and color."
                .into(),
        };
        ui.label(
            egui::RichText::new(text)
                .font(theme::sans(12.))
                .color(p.muted),
        );
    }
    for row in lib.mine.chunks(COLUMNS) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for m in row {
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(CELL), Sense::click());
                paint_swatch(ui, rect, m.rgba, r.hovered());
                if lib.current == Some(m.id.as_str()) {
                    ui.painter().rect_stroke(
                        rect.expand(2.),
                        5.,
                        Stroke::new(1.5, p.accent),
                        egui::StrokeKind::Inside,
                    );
                }
                if r.hovered() {
                    ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
                }
                if r.on_hover_text(m.title.as_str()).clicked() {
                    out = Some(Choice::Mine(m.id.clone()));
                }
            }
        });
    }
    if lib.more > 0 || lib.current.is_none() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            if lib.more > 0
                && widgets::link(ui, &format!("All {}…", lib.mine.len() + lib.more))
                    .on_hover_text("Search them in the filament's profile list")
                    .clicked()
            {
                out = Some(Choice::More);
            }
            if lib.current.is_none()
                && widgets::link(ui, "Save as my filament")
                    .on_hover_text("Keep this filament's profile and color in My filaments")
                    .clicked()
            {
                out = Some(Choice::SaveMine);
            }
        });
    }
    out
}

/// The popup's content (also usable inline); an empty `title` shows none. `current` carries the alpha the hex field shows
/// (`#RRGGBBAA` when it is not 255); every other control keeps it.
pub fn picker(
    ui: &mut egui::Ui,
    id: Id,
    title: &str,
    current_rgba: [u8; 4],
    recent: &[[u8; 3]],
) -> Option<Pick> {
    let [r, g, b, alpha] = current_rgba;
    let current = [r, g, b];
    let p = theme::of(ui);
    let mut pick = None;
    let width = COLUMNS as f32 * (CELL + GAP) - GAP;
    ui.set_width(width);
    ui.spacing_mut().item_spacing.y = 6.;
    if !title.is_empty() {
        ui.label(egui::RichText::new(title).font(theme::semibold(13.)));
    }
    let grid = |ui: &mut egui::Ui, colours: &mut dyn Iterator<Item = (String, [u8; 3])>| {
        let mut chosen = None;
        let items: Vec<(String, [u8; 3])> = colours.collect();
        for row in items.chunks(COLUMNS) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for (name, c) in row {
                    let (rect, r) = ui.allocate_exact_size(Vec2::splat(CELL), Sense::click());
                    paint_swatch(ui, rect, [c[0], c[1], c[2], alpha], r.hovered());
                    if *c == current {
                        ui.painter().rect_stroke(
                            rect.expand(2.),
                            5.,
                            Stroke::new(1.5, p.accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if r.hovered() {
                        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
                    }
                    if r.on_hover_text(name.as_str()).clicked() {
                        chosen = Some(*c);
                    }
                }
            });
        }
        chosen
    };
    if let Some(c) = grid(ui, &mut PALETTE.iter().map(|(n, c)| (n.to_string(), *c))) {
        pick = Some(Pick {
            colour: c,
            alpha: None,
            commit: true,
        });
    }
    if !recent.is_empty() {
        ui.add_space(2.);
        ui.label(
            egui::RichText::new("Recent")
                .font(theme::sans(12.))
                .color(p.muted),
        );
        if let Some(c) = grid(
            ui,
            &mut recent
                .iter()
                .take(RECENT)
                .map(|c| (crate::project::hex(*c), *c)),
        ) {
            pick = Some(Pick {
                colour: c,
                alpha: None,
                commit: true,
            });
        }
    }
    ui.add_space(2.);
    ui.label(
        egui::RichText::new("Custom")
            .font(theme::sans(12.))
            .color(p.muted),
    );
    let (changed, colour) = sv_hue(ui, id.with("custom"), current, width);
    let down = ui.input(|i| i.pointer.any_down());
    let dragging = id.with("dragging");
    if changed {
        if down {
            ui.data_mut(|d| d.insert_temp(dragging, true));
        }
        pick = Some(Pick {
            colour,
            alpha: None,
            commit: !down,
        });
    } else if !down && ui.data(|d| d.get_temp::<bool>(dragging)).unwrap_or(false) {
        ui.data_mut(|d| d.remove::<bool>(dragging));
        pick = Some(Pick {
            colour: current,
            alpha: None,
            commit: true,
        });
    }
    // The hex text, applied on Enter or when the field loses focus.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.;
        ui.label(
            egui::RichText::new("Hex")
                .font(theme::sans(12.))
                .color(p.muted),
        );
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), widgets::COMBO_H),
            Sense::hover(),
        );
        let shown = if alpha == 255 {
            crate::project::hex(current)
        } else {
            mica_core::color::to_hex_rgba(current_rgba)
        };
        if let Some(text) = widgets::text_field(ui, id.with("hex"), rect, &shown, true) {
            match mica_core::color::parse_hex_rgba(text.trim()) {
                Some([r, g, b, a]) => {
                    pick = Some(Pick {
                        colour: [r, g, b],
                        alpha: Some(a),
                        commit: true,
                    })
                }
                None => {
                    ui.data_mut(|d| d.remove::<String>(id.with("hex").with("buffer")));
                }
            }
        }
    });
    pick
}

/// Where the app leaves the recent colours for the settings editor, and where the editor
/// leaves a committed pick for the app to remember (egui temp data, read every frame).
fn recent_id() -> Id {
    Id::unique("mica-recent-colours")
}
fn committed_id() -> Id {
    Id::unique("mica-committed-colour")
}

/// A compact custom picker: saturation × value square over a hue bar. The hue is kept
/// between frames so greys (which have none) do not snap it back to red.
fn sv_hue(ui: &mut egui::Ui, id: Id, current: [u8; 3], width: f32) -> (bool, [u8; 3]) {
    use egui::ecolor::Hsva;
    let p = theme::of(ui);
    let mut hsv = match ui.data(|d| d.get_temp::<Hsva>(id)) {
        Some(h) if h.to_srgb() == current => h,
        _ => Hsva::from_srgb(current),
    };
    let mut changed = false;
    // Saturation (x) × value (y, bright at the top).
    let (sv, r) = ui.allocate_exact_size(Vec2::new(width, 96.), Sense::click_and_drag());
    let mut mesh = egui::Mesh::default();
    const N: usize = 16;
    for row in 0..=N {
        for col in 0..=N {
            let (s, v) = (col as f32 / N as f32, 1. - row as f32 / N as f32);
            mesh.colored_vertex(
                egui::pos2(
                    sv.left() + s * sv.width(),
                    sv.top() + (1. - v) * sv.height(),
                ),
                Hsva::new(hsv.h, s, v, 1.).into(),
            );
        }
    }
    for row in 0..N as u32 {
        for col in 0..N as u32 {
            let i = row * (N as u32 + 1) + col;
            let j = i + N as u32 + 1;
            mesh.add_triangle(i, i + 1, j + 1);
            mesh.add_triangle(i, j + 1, j);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    ui.painter().rect_stroke(
        sv,
        3.,
        Stroke::new(1., p.border_raised),
        egui::StrokeKind::Inside,
    );
    if let Some(pos) = r.interact_pointer_pos() {
        hsv.s = ((pos.x - sv.left()) / sv.width()).clamp(0., 1.);
        hsv.v = 1. - ((pos.y - sv.top()) / sv.height()).clamp(0., 1.);
        changed = true;
    }
    let knob = egui::pos2(
        sv.left() + hsv.s * sv.width(),
        sv.top() + (1. - hsv.v) * sv.height(),
    );
    ui.painter()
        .circle_stroke(knob, 5., Stroke::new(2., Color32::WHITE));
    ui.painter()
        .circle_stroke(knob, 6.5, Stroke::new(1., Color32::from_black_alpha(160)));
    // Hue.
    let (bar, r) = ui.allocate_exact_size(Vec2::new(width, 12.), Sense::click_and_drag());
    let mut mesh = egui::Mesh::default();
    const H: usize = 36;
    for k in 0..=H {
        let h = k as f32 / H as f32;
        let x = bar.left() + h * bar.width();
        let c: Color32 = Hsva::new(h, 1., 1., 1.).into();
        mesh.colored_vertex(egui::pos2(x, bar.top()), c);
        mesh.colored_vertex(egui::pos2(x, bar.bottom()), c);
    }
    for k in 0..H as u32 {
        mesh.add_triangle(2 * k, 2 * k + 1, 2 * k + 3);
        mesh.add_triangle(2 * k, 2 * k + 3, 2 * k + 2);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    if let Some(pos) = r.interact_pointer_pos() {
        hsv.h = ((pos.x - bar.left()) / bar.width()).clamp(0., 1.);
        changed = true;
    }
    let x = bar.left() + hsv.h * bar.width();
    ui.painter().rect_stroke(
        Rect::from_center_size(
            egui::pos2(x, bar.center().y),
            Vec2::new(5., bar.height() + 4.),
        ),
        2.,
        Stroke::new(2., Color32::WHITE),
        egui::StrokeKind::Middle,
    );
    ui.data_mut(|d| d.insert_temp(id, hsv));
    let colour = hsv.to_srgb();
    (changed && colour != current, colour)
}

/// The swatch-and-hex control of a colour option in the settings editor (`filament_colour`,
/// `extruder_colour`). Returns the new text (`#RRGGBB`, or `#RRGGBBAA` for a translucent one).
pub fn option_control(
    ui: &mut egui::Ui,
    id: Id,
    rect: Rect,
    title: &str,
    value: &str,
    enabled: bool,
) -> Option<String> {
    let p = theme::of(ui);
    let recent: Vec<[u8; 3]> = ui
        .data(|d| d.get_temp::<Vec<[u8; 3]>>(recent_id()))
        .unwrap_or_default();
    let current = mica_core::color::parse_hex_rgba(value);
    let popup_id = id.with("colour");
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let response = ui.interact(
        rect,
        id.with("button"),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    widgets::frame(ui, rect, response.hovered() || open, enabled);
    let square = Rect::from_center_size(
        egui::pos2(rect.left() + 8. + 8., rect.center().y),
        Vec2::splat(16.),
    );
    match current {
        Some(c) => paint_swatch(ui, square, c, false),
        None => {
            ui.painter().rect_stroke(
                square,
                3.,
                Stroke::new(1., p.border_raised),
                egui::StrokeKind::Inside,
            );
        }
    }
    let text = match current {
        Some(c) => colour_text(value, c),
        None if value.trim().is_empty() => "None".into(),
        None => value.trim().to_string(),
    };
    let g = ui.painter().layout_no_wrap(
        text,
        theme::mono(12.),
        if enabled { p.text } else { p.muted },
    );
    ui.painter().galley(
        egui::pos2(square.right() + 8., rect.center().y - g.size().y / 2.),
        g,
        p.text,
    );
    if response.hovered() && enabled {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
    }
    if !enabled {
        return None;
    }
    let Choice::Colour(pick) = popup(
        &response,
        popup_id,
        title,
        current.unwrap_or([0x80, 0x80, 0x80, 255]),
        &recent,
        None,
    )?
    else {
        return None;
    };
    if pick.commit {
        ui.data_mut(|d| d.insert_temp(committed_id(), pick.colour));
    }
    let alpha = current.map_or(255, |c| c[3]);
    Some(colour_text(value, pick.rgba(alpha)))
}

/// The text for colour `c` that was `previous`: `#RRGGBB` when opaque, else `previous` itself
/// when it already says `c` (an imported `#RRGGBBAA` is kept byte for byte), else `#RRGGBBAA`.
pub fn colour_text(previous: &str, c: [u8; 4]) -> String {
    let [r, g, b, a] = c;
    if mica_core::color::has_alpha(previous)
        && mica_core::color::parse_hex_rgba(previous) == Some(c)
    {
        previous.trim().to_string()
    } else if a == 255 {
        crate::project::hex([r, g, b])
    } else {
        mica_core::color::to_hex_rgba(c)
    }
}

impl App {
    /// The recent colour picks, newest first.
    pub(crate) fn recent_colours(&self) -> Vec<[u8; 3]> {
        self.prefs
            .recent_colours
            .iter()
            .filter_map(|c| mica_profiles::project::parse_colour(c))
            .collect()
    }

    /// Once a frame: hands the recent colours to the settings editor and remembers the
    /// colour it committed, if any.
    pub(crate) fn sync_recent_colours(&mut self, ctx: &egui::Context) {
        if let Some(c) = ctx.data_mut(|d| d.remove_temp::<[u8; 3]>(committed_id())) {
            self.remember_colour(c);
        }
        let recent = self.recent_colours();
        ctx.data_mut(|d| d.insert_temp(recent_id(), recent));
    }

    /// Remembers a pick as the newest recent colour.
    pub(crate) fn remember_colour(&mut self, c: [u8; 3]) {
        let hex = crate::project::hex(c);
        let recent = &mut self.prefs.recent_colours;
        recent.retain(|r| !r.eq_ignore_ascii_case(&hex));
        recent.insert(0, hex);
        recent.truncate(RECENT);
        self.prefs_dirty = true;
    }

    /// Sets tool `tool`'s filament colour: a project colour (none when it is the preset's
    /// own), shown at once, the slice kept (`App::colours_changed`).
    pub(crate) fn set_filament_colour(&mut self, tool: usize, pick: Pick) {
        if tool >= self.filament_count() {
            return;
        }
        self.begin_gesture("Change filament color");
        self.overlays.resize(self.filament_count());
        let preset = self
            .profiles
            .filaments
            .get(tool)
            .and_then(|f| self.profiles.filament_colour_rgba(f));
        // Project state (`Overlays::colours`), not an edit of the filament profile; the
        // preset's own colour needs no entry. The alpha stays unless the pick sets one.
        let current = self.tool_colours_rgba().get(tool).copied();
        let previous = self.overlays.colour(tool).unwrap_or_default().to_string();
        let rgba = pick.rgba(current.map_or(255, |c| c[3]));
        let colour = (preset != Some(rgba)).then(|| colour_text(&previous, rgba));
        self.overlays.set_colour(tool, colour);
        self.colours_changed();
        if pick.commit {
            self.remember_colour(pick.colour);
            self.last_change = Some(format!(
                "{} color → {}",
                self.filament_label(tool),
                crate::mixes::colour_name(pick.colour).to_lowercase()
            ));
        }
    }
}

/// Whether `key` only changes how things look (no re-slice needed).
pub fn is_colour_key(key: &str) -> bool {
    matches!(key, "filament_colour" | "extruder_colour")
}
