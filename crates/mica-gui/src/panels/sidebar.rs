// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/slic3r/GUI/Plater.cpp :: Sidebar::Sidebar
// Source: bambustudio@23a3375893 src/slic3r/GUI/Plater.cpp :: Plater::priv::init_collapse_toolbar
// Changes: Prepare preset bands, scope tabs and sidebar toggle work with Mica's profiles, selection and menu actions.

//! Prepare's printer, filament and process controls, plus the viewport control that collapses
//! and restores them. The Process tab switches between the project profile and its object tree.

#[path = "studio_presets.rs"]
mod studio;

use super::{
    editor::{self, FieldContext},
    import::{MenuPick, preset_row},
    profiles::PresetKind,
    swatch,
    widgets::{self, Glyph, MARGIN},
};
use crate::app::{App, SaveAs};
use crate::overlays::Target;
use crate::preset_names;
use crate::settings::{self, Tab};
use crate::theme;
use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2};
use mica_core::config::Config;

/// Height of a section header.
const SECTION_H: f32 = 34.;

/// One row of the settings list: label, key and which overlay it edits.
pub(super) struct RowDef {
    pub(super) label: String,
    pub(super) key: &'static str,
    pub(super) target: Target,
}
/// A section inside a topic (Orca's option group: Layer height, Seam, …).
pub(super) struct GroupDef {
    pub(super) name: String,
    /// Stable name for the remembered fold state (the cooling groups' filament name left out).
    pub(super) id: String,
    pub(super) rows: Vec<RowDef>,
}
/// A topic of the rail (Orca's settings page, plus Essentials and Cooling & temperatures).
pub(super) struct TopicDef {
    pub(super) name: &'static str,
    /// Rows always shown.
    pub(super) groups: Vec<GroupDef>,
    /// Rows behind "Show N more settings" (Essentials); other topics use Simple/Advanced.
    pub(super) more: Vec<GroupDef>,
}

/// A sidebar section with a separator below its content.
pub(super) fn card<R>(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = theme::of(ui);
    let r = egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 9,
            right: 9,
            top: 3,
            bottom: 6,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui)
        });
    let rect = r.response.rect;
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1., p.border),
    );
    r.inner
}

pub use mica_profiles::project::split_printer_name;

/// A printer or plate picker. The picture and the name are one click target.
fn preset_tile(
    ui: &mut egui::Ui,
    width: f32,
    text: &str,
    image: Option<&egui::TextureHandle>,
    picture_size: f32,
) -> egui::Response {
    let p = theme::of(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 98.), Sense::click());
    ui.painter().rect_filled(rect, 7., p.panel);
    let border = if response.hovered() {
        p.accent
    } else if ui.visuals().dark_mode {
        p.border
    } else {
        egui::Color32::from_gray(238)
    };
    ui.painter()
        .rect_stroke(rect, 7., Stroke::new(1., border), egui::StrokeKind::Inside);
    let center = rect.center_top() + Vec2::new(0., 37.);
    if let Some(texture) = image {
        let size = texture.size_vec2();
        let scale = picture_size.min(rect.width() - 8.) / size.x.max(size.y);
        ui.painter().image(
            texture.id(),
            Rect::from_center_size(center, size * scale),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
            egui::Color32::WHITE,
        );
    } else {
        widgets::glyph(
            ui.painter(),
            Rect::from_center_size(center, Vec2::splat(35.)),
            Glyph::Printer,
            p.label,
        );
    }
    let ink = studio::text_color(ui);
    let max_width = (rect.width() - 34.).max(1.);
    let galley =
        ui.painter()
            .layout_job(widgets::elided_job(text, theme::sans(14.), ink, max_width));
    let y = rect.bottom() - 21.;
    let start = rect.center().x - (galley.size().x + 20.) / 2.;
    studio::arrow(ui, Pos2::new(start + 5., y));
    ui.painter().galley(
        Pos2::new(start + 17., y - galley.size().y / 2.),
        galley,
        ink,
    );
    response.on_hover_text(text)
}

fn bed_picture(ctx: &egui::Context, name: &str, family: &str) -> Option<egui::TextureHandle> {
    macro_rules! picture {
        ($name:literal) => {
            include_bytes!(concat!("../../assets/studio-ui/", $name, ".png")).as_slice()
        };
    }
    let bytes = match (name, family) {
        ("Textured PEI Plate", "180") => picture!("bed_texture_180"),
        ("Textured PEI Plate", "256") => picture!("bed_texture_256"),
        ("Textured PEI Plate", "330") => picture!("bed_texture_330"),
        ("Textured PEI Plate", "350") => picture!("bed_texture_350"),
        ("Textured PEI Plate", _) => picture!("bed_texture"),
        ("High Temp Plate", "180") => picture!("bed_high_templ_180"),
        ("High Temp Plate", "256") => picture!("bed_high_templ_256"),
        ("High Temp Plate", "330") => picture!("bed_high_templ_330"),
        ("High Temp Plate", "350") => picture!("bed_high_templ_350"),
        ("High Temp Plate", _) => picture!("bed_high_templ"),
        ("Cool Plate", "256") => picture!("bed_cool_256"),
        ("Cool Plate", _) => picture!("bed_cool"),
        ("Engineering Plate", "256") => picture!("bed_engineering_256"),
        ("Engineering Plate", "330") => picture!("bed_engineering_330"),
        ("Engineering Plate", "350") => picture!("bed_engineering_350"),
        ("Engineering Plate", _) => picture!("bed_engineering"),
        _ => return None,
    };
    preset_image(
        ctx,
        egui::Id::unique(("studio bed picture", name, family)),
        name,
        bytes,
    )
}

fn preset_image(
    ctx: &egui::Context,
    id: egui::Id,
    name: &str,
    bytes: &[u8],
) -> Option<egui::TextureHandle> {
    if let Some(texture) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(texture);
    }
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let texture = ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    Some(texture)
}

/// Section title and actions in the Prepare sidebar.
fn section_title(
    ui: &mut egui::Ui,
    title: &str,
    glyph: Glyph,
    actions: impl FnOnce(&mut egui::Ui),
) {
    let p = theme::of(ui);
    let pos = ui.cursor().min;
    let band = Rect::from_min_size(pos, Vec2::new(ui.available_width(), 32.));
    ui.painter().rect_filled(
        band.expand2(Vec2::new(9., 0.)),
        0.,
        if ui.visuals().dark_mode {
            p.header
        } else {
            egui::Color32::from_gray(232)
        },
    );
    ui.horizontal(|ui| {
        ui.set_min_height(32.);
        ui.spacing_mut().item_spacing.x = 6.;
        let (icon, _) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
        widgets::glyph(ui.painter(), icon, glyph, p.label);
        ui.label(
            egui::RichText::new(title)
                .font(theme::semibold(14.))
                .color(p.text),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            actions(ui);
        });
    });
}

impl App {
    pub(crate) fn prepare_sidebar_toggle(&mut self, ctx: &egui::Context) {
        let right = self.prefs.sidebar_right;
        let hidden = self.keys.sidebar_hidden;
        let rect = self.viewport_rect;
        let (position, pivot) = if right {
            (rect.right_top(), Align2::RIGHT_TOP)
        } else {
            (rect.left_top(), Align2::LEFT_TOP)
        };
        let response = egui::Area::new(egui::Id::unique("Prepare sidebar toggle"))
            .fixed_pos(position)
            .pivot(pivot)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(29.), Sense::click());
                let p = theme::of(ui);
                ui.painter().rect_filled(
                    rect,
                    0.,
                    if response.hovered() {
                        p.hover
                    } else if hidden && !ui.visuals().dark_mode {
                        egui::Color32::from_rgb(217, 218, 218)
                    } else {
                        p.panel
                    },
                );
                let (name, svg) = if hidden != right {
                    (
                        "sidebar_expand",
                        include_bytes!("../../assets/studio-ui/sidebar_expand.svg").as_slice(),
                    )
                } else {
                    (
                        "sidebar_collapse",
                        include_bytes!("../../assets/studio-ui/sidebar_collapse.svg").as_slice(),
                    )
                };
                crate::viewport::icons::studio_icon(
                    ui.painter(),
                    rect,
                    name,
                    svg,
                    Some(p.text),
                    true,
                );
                response.on_hover_text(if hidden {
                    "Show sidebar"
                } else {
                    "Collapse sidebar"
                })
            })
            .inner;
        if response.clicked() {
            self.run_menu(
                crate::menu::Action::Act(crate::keymap::Act::CollapseSidebar),
                ctx,
            );
        }
    }

    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let busy = self.loading.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            egui::ScrollArea::vertical()
                .id_salt("sidebar-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8., 0.);
                    if let Some(none) = self.no_printer() {
                        // No printer, no filament or print profiles: the user chooses one.
                        let card = ui.scope(|ui| self.no_printer_card(ui, &none));
                        crate::tour::anchor(
                            ui,
                            crate::tour::Anchor::PrinterFilament,
                            card.response.rect,
                        );
                    } else {
                        // Each card folds to one line (UX C5, `card_fold.rs`).
                        let cards = ui.scope(|ui| {
                            if self.card_folded(crate::card_fold::PRINTER) {
                                if self.profiles.is_bambu() {
                                    studio::card(ui, true, 0, |ui| {
                                        self.studio_printer_header(ui, true)
                                    });
                                } else {
                                    self.printer_line(ui);
                                }
                            } else {
                                self.printer_card(ui);
                            }
                            if self.card_folded(crate::card_fold::FILAMENTS) {
                                if self.profiles.is_bambu() {
                                    studio::card(ui, true, 0, |ui| {
                                        self.studio_filaments_header(ui, true)
                                    });
                                } else {
                                    self.filaments_line(ui);
                                }
                            } else {
                                self.filament_card(ui);
                            }
                        });
                        crate::tour::anchor(
                            ui,
                            crate::tour::Anchor::PrinterFilament,
                            cards.response.rect,
                        );
                        self.project_card(ui);
                        self.process_card(ui);
                    }
                    let profile_issue = self.profile_inspection_issue();
                    let notice_count = self.notices.len() + usize::from(profile_issue.is_some());
                    if notice_count > 0 {
                        ui.add_space(8.);
                        ui.horizontal(|ui| {
                            ui.add_space(16.);
                            ui.collapsing(format!("Notices ({notice_count})"), |ui| {
                                if let Some(issue) = profile_issue {
                                    ui.small(issue);
                                }
                                for n in &self.notices {
                                    ui.small(n);
                                }
                            });
                        });
                    }
                    ui.add_space(12.);
                });
        });
    }

    /// The opened project's own settings: offered (`Use project settings` / `Keep mine`) or,
    /// when the project was made for the selected printer, already in use. In use, the
    /// project's saved values are its own (not edits); the card says how many differ from the
    /// current presets (with the list) and offers "Update to current profile" and a revert.
    /// Once answered the card folds to a one-line strip that opens it again (never gone, so
    /// the project's settings stay one click away). Non-modal; the project's filament colours
    /// apply either way.
    fn project_card(&mut self, ui: &mut egui::Ui) {
        use crate::project::State;
        let Some(prompt) = &self.project else {
            return;
        };
        if prompt.collapsed && prompt.state != State::Pending {
            let strip = prompt.strip();
            let p = theme::of(ui);
            let mut open = false;
            card(ui, |ui| {
                let (r, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 6., p.hover);
                    ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
                }
                widgets::chevron(
                    ui.painter(),
                    Pos2::new(r.left() + 10., r.center().y),
                    false,
                    p.muted,
                );
                ui.painter().text(
                    Pos2::new(r.left() + 22., r.center().y),
                    Align2::LEFT_CENTER,
                    strip,
                    theme::sans(12.),
                    p.label,
                );
                open = resp
                    .on_hover_text("Show the project's settings and what you can do with them")
                    .clicked();
            });
            if open && let Some(p) = &mut self.project {
                p.collapsed = false;
            }
            return;
        }
        let dismissed = prompt.state == State::Dismissed;
        let pending = prompt.state == State::Pending;
        let mismatch = if matches!(prompt.state, State::Applied { .. }) {
            None
        } else {
            prompt.tool_mismatch(self.profiles.tool_count())
        };
        let applied = matches!(prompt.state, State::Applied { .. });
        let updated = prompt.updated;
        let summary = prompt.summary();
        let differences = if applied {
            self.project_differences.clone()
        } else {
            Vec::new()
        };
        let process = preset_names::display_name(&self.profiles.process);
        let p = theme::of(ui);
        let mut action: Option<&str> = None;
        card(ui, |ui| {
            egui::Frame::new()
                .fill(p.accent_surface)
                .stroke(Stroke::new(1., p.accent))
                .corner_radius(6.)
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 6.;
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(if applied {
                                "Using this project's settings"
                            } else {
                                "This project has its own settings"
                            })
                            .font(theme::semibold(13.))
                            .color(p.text),
                        );
                        // Answered: fold it to its strip (it replaces the old "OK").
                        if !pending {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if widgets::icon_button(ui, Glyph::Up, "Fold", true).clicked() {
                                        action = Some("fold");
                                    }
                                },
                            );
                        }
                    });
                    ui.label(
                        egui::RichText::new(&summary)
                            .font(theme::sans(12.))
                            .color(p.label),
                    );
                    if let Some(m) = &mismatch {
                        ui.label(
                            egui::RichText::new(m)
                                .font(theme::sans(12.))
                                .color(p.warn_text),
                        );
                    }
                    ui.label(
                        egui::RichText::new(match (applied, updated) {
                            (true, false) => {
                                "Sliced with the values the project was saved with (they are \
                                 the project's own, not your edits); the filament colors come \
                                 from the project."
                            }
                            (true, true) => {
                                "Updated to the current profiles, keeping the values the \
                                 project marks as changed; the filament colors come from the \
                                 project."
                            }
                            _ => "The filament colors already come from the project.",
                        })
                        .font(theme::sans(11.))
                        .color(p.muted),
                    );
                    if applied && !differences.is_empty() {
                        let n = differences.len();
                        egui::CollapsingHeader::new(
                            egui::RichText::new(format!(
                                "{n} value{} differ{} from the current {process} profile",
                                if n == 1 { "" } else { "s" },
                                if n == 1 { "s" } else { "" },
                            ))
                            .font(theme::sans(12.))
                            .color(p.label),
                        )
                        .id_salt("project-differences")
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(220.)
                                .show(ui, |ui| {
                                    for d in &differences {
                                        difference_row(ui, d, p);
                                    }
                                });
                        });
                    }
                    ui.add_space(2.);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.;
                        if applied {
                            if !updated
                                && !differences.is_empty()
                                && widgets::button(ui, "Update to current profile", true)
                                    .on_hover_text(
                                        "Use today's presets instead of the values the project \
                                         was saved with, keeping the values the project marks \
                                         as deliberately changed",
                                    )
                                    .clicked()
                            {
                                action = Some("update");
                            }
                            if widgets::button(ui, "Revert to my settings", true).clicked() {
                                action = Some("revert");
                            }
                        } else {
                            if widgets::primary_button(ui, "Use project settings", true).clicked() {
                                action = Some("use");
                            }
                            if !dismissed && widgets::button(ui, "Keep mine", true).clicked() {
                                action = Some("keep");
                            }
                        }
                    });
                });
        });
        match action {
            Some("use") => self.use_project_settings(),
            Some("update") => self.update_project_to_current(),
            Some("keep") => self.keep_my_settings(),
            Some("revert") => self.revert_project_settings(),
            Some("fold") => {
                if let Some(p) = &mut self.project {
                    p.collapsed = true;
                }
            }
            _ => {}
        }
    }

    /// The Printer card without a printer: "No printer selected" with Add printer… (the
    /// gallery) and the user's printers, or the remembered Prusa printer waiting for the Prusa
    /// printer profiles with the download's state and Try again. Never another printer.
    fn no_printer_card(&mut self, ui: &mut egui::Ui, none: &crate::app::NoPrinter) {
        let p = theme::of(ui);
        let mine = self.profiles.my_printers_in_picker_order(&self.prefs);
        let mut choice: Option<(usize, String)> = None;
        let mut open_gallery = false;
        card(ui, |ui| {
            section_title(ui, "Printer", Glyph::Printer, |_| {});
            ui.spacing_mut().item_spacing.y = 6.;
            match none {
                crate::app::NoPrinter::Unchosen => {
                    ui.label(
                        egui::RichText::new("No printer selected")
                            .font(theme::semibold(14.))
                            .color(p.text),
                    );
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "Mica slices for the printer you choose. Add yours to see its \
                                 bed and its print and filament profiles.",
                            )
                            .font(theme::sans(12.))
                            .color(p.muted),
                        )
                        .wrap(),
                    );
                    ui.add_space(4.);
                    if widgets::primary_button(ui, "Add printer…", true)
                        .on_hover_text("Pick a printer model and nozzle from the gallery.")
                        .clicked()
                    {
                        open_gallery = true;
                    }
                    if !mine.is_empty() {
                        ui.add_space(4.);
                        ui.label(
                            egui::RichText::new("Or choose one of your printers:")
                                .font(theme::sans(12.))
                                .color(p.label),
                        );
                        for (vi, name) in &mine {
                            if ui.selectable_label(false, name).clicked() {
                                choice = Some((*vi, name.clone()));
                            }
                        }
                    }
                    if self.profiles.prusa_missing {
                        ui.add_space(4.);
                        self.prusa_download_ui(ui);
                    }
                }
                crate::app::NoPrinter::Waiting(name) => {
                    let (model, variant) = split_printer_name(name);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
                        widgets::glyph(ui.painter(), r, Glyph::Printer, p.muted_alt);
                        ui.label(
                            egui::RichText::new(model)
                                .font(theme::semibold(14.))
                                .color(p.text),
                        );
                        if !variant.is_empty() {
                            ui.label(
                                egui::RichText::new(variant)
                                    .font(theme::sans(12.))
                                    .color(p.muted),
                            );
                        }
                    });
                    ui.label(
                        egui::RichText::new(match self.prusa_download.phase {
                            crate::prusa_download::Phase::Downloading(_) => {
                                "Profiles downloading… This printer is ready once they are here."
                            }
                            _ => "This printer needs the Prusa printer profiles.",
                        })
                        .font(theme::sans(12.))
                        .color(p.label),
                    );
                    self.prusa_download_ui(ui);
                    ui.add_space(4.);
                    if widgets::button(ui, "Choose another printer", true).clicked() {
                        open_gallery = true;
                    }
                }
            }
        });
        if let Some((vi, name)) = choice {
            self.switch_printer(vi, &name);
        }
        if open_gallery {
            self.open_printer_gallery();
        }
    }

    fn printer_card(&mut self, ui: &mut egui::Ui) {
        let p = theme::of(ui);
        let mine = self.profiles.my_printers_in_picker_order(&self.prefs);
        let current = self.profiles.printer.clone();
        let vendor = self.profiles.vendor;
        let mut choice: Option<(usize, String)> = None;
        let mut open_mine = false;
        let mut open_add = false;
        let mut edit = false;
        let mut bed_choice = None;
        let mut flow_choice = None;
        let printer_changed = !self.overlays.printer.is_empty();
        let rules = self
            .inspector_config()
            .map(mica_core::rules::Rules::of)
            .unwrap_or_else(|| self.profiles.profile_rules());
        let mut rules_clicked = false;
        let mut fold = false;
        self.add_printer.images.begin_frame();
        let (printer_photo, _) = self.profile_look(ui.ctx(), vendor, &current);
        let bbl = self.profiles.is_bambu();
        studio::card(ui, bbl, 12, |ui| {
            if bbl {
                self.studio_printer_header(ui, false);
            } else {
                section_title(ui, "Printer", Glyph::Printer, |ui| {
                    fold = Self::fold_button(ui);
                    let rules_tip = format!(
                        "G-code follows {}'s behavior for walls, seams, travel, cooling and tool changes. Change it in Printer settings → Basic information.",
                        rules.label()
                    );
                    rules_clicked = widgets::badge(
                        ui,
                        crate::settings::rules_badge(rules),
                        rules != self.profiles.profile_rules(),
                    )
                    .on_hover_text(&rules_tip)
                    .clicked();
                    let settings = if printer_changed {
                        "Printer settings (changed)"
                    } else {
                        "Printer settings: bed, G-code, speeds, extruders"
                    };
                    if widgets::icon_button(ui, Glyph::Pencil, settings, true).clicked() {
                        edit = true;
                    }
                });
            }
            ui.add_space(5.);
            let (model, variant) = split_printer_name(&current);
            let id = ui.make_persistent_id("printer-combo");
            let response = if bbl {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    let area = ui.available_width();
                    let side = (area * 0.2).clamp(57., 96.);
                    let model_data =
                        self.profiles
                            .vendors
                            .get(vendor)
                            .and_then(|(_, vendor)| match vendor {
                                super::profiles::Vendor::Orca(b) => b.machine_model(&self.bed.name),
                                _ => None,
                            });
                    let model_option = |key| {
                        model_data
                            .and_then(|m| m.get(key))
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("")
                    };
                    let studio_photo = studio::printer_picture(ui.ctx(), model_option("model_id"));
                    let select = preset_tile(
                        ui,
                        area - 2. * side - 8.,
                        &model,
                        studio_photo.as_ref().or(printer_photo.as_ref()),
                        48.,
                    );
                    if select.hovered() {
                        let at = select.rect.right_top() + Vec2::new(-16., 16.);
                        if studio::icon_button(
                            ui,
                            studio::Icon::Edit,
                            at,
                            14.,
                            "Edit printer preset",
                            true,
                        )
                        .clicked()
                        {
                            edit = true;
                        }
                    }
                    let bed = &self.profiles.bed;
                    let photo = bed_picture(ui.ctx(), bed, model_option("image_bed_type"));
                    let choose_bed = preset_tile(ui, side, bed, photo.as_ref(), 48.);
                    let help = choose_bed.rect.right_top() + Vec2::new(-16., 20.);
                    if studio::icon_button(
                        ui,
                        studio::Icon::Help,
                        help,
                        14.,
                        "View Bambu Lab build plate guide",
                        true,
                    )
                    .clicked()
                    {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(
                            "https://wiki.bambulab.com/en/filament-acc/acc/plates",
                        ));
                    }
                    egui::Popup::menu(&choose_bed).show(|ui| {
                        for bed in super::profiles::SNAPMAKER_BEDS {
                            if model_option("not_support_bed_type")
                                .split(';')
                                .any(|other| other.trim() == bed)
                            {
                                continue;
                            }
                            if ui.selectable_label(bed == self.profiles.bed, bed).clicked() {
                                bed_choice = Some(bed.to_string());
                                ui.close();
                            }
                        }
                    });
                    let (tile, sync) = ui.allocate_exact_size(Vec2::new(side, 98.), Sense::click());
                    let fill = if ui.visuals().dark_mode {
                        p.raised
                    } else {
                        egui::Color32::from_gray(248)
                    };
                    ui.painter().rect_filled(tile, 7., fill);
                    ui.painter().rect_stroke(
                        tile,
                        7.,
                        Stroke::new(1., p.accent),
                        egui::StrokeKind::Inside,
                    );
                    studio::Icon::PrinterSync.draw(
                        ui,
                        tile.center_top() + Vec2::new(0., 36.),
                        Vec2::splat(32.),
                    );
                    ui.painter().text(
                        tile.center_top() + Vec2::new(0., 66.),
                        Align2::CENTER_CENTER,
                        "Sync info",
                        theme::sans(15.),
                        studio::text_color(ui),
                    );
                    if sync
                        .on_hover_text("Sync loaded filament from the linked printer")
                        .clicked()
                    {
                        if self.linked_printer().is_some() {
                            self.sync_filaments_from_printer(ui.ctx());
                        } else {
                            open_mine = true;
                        }
                    }
                    select
                })
                .inner
            } else {
                widgets::combo_button(
                    ui,
                    id,
                    |ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(25.), Sense::hover());
                        if let Some(photo) = &printer_photo {
                            let size = photo.size_vec2();
                            ui.painter().image(
                                photo.id(),
                                Rect::from_center_size(
                                    r.center(),
                                    size * (25. / size.x.max(size.y)),
                                ),
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                                egui::Color32::WHITE,
                            );
                        } else {
                            widgets::glyph(ui.painter(), r, Glyph::Printer, p.muted_alt);
                        }
                    },
                    &model,
                    &variant,
                    None,
                )
            };
            egui::Popup::menu(&response)
                .id(id.with("menu"))
                .width(response.rect.width())
                .show(|ui| {
                    // The rows fill the combo's width, not the window's (a row takes what is
                    // available, which in a popup is unbounded).
                    let w = response.rect.width() - 12.;
                    ui.set_max_width(w);
                    if mine.is_empty() {
                        ui.weak("No printers added yet");
                    }
                    for (vi, name) in &mine {
                        // As the card shows it: the model, its variant muted on the right.
                        let clicked = ui
                            .horizontal(|ui| {
                                let badge = matches!(
                                    self.profiles.origin(PresetKind::Printer, name),
                                    super::profiles::Origin::Imported(_)
                                );
                                let clicked = printer_row(
                                    ui,
                                    name,
                                    &self.profiles.vendors[*vi].0,
                                    *vi == vendor && *name == current,
                                    if badge { w - 44. } else { w },
                                )
                                .clicked();
                                super::import::preset_badge(
                                    ui,
                                    &self.profiles,
                                    PresetKind::Printer,
                                    name,
                                );
                                clicked
                            })
                            .inner;
                        if clicked {
                            choice = Some((*vi, name.clone()));
                            ui.close();
                        }
                    }
                    if self.profiles.prusa_missing {
                        ui.separator();
                        self.prusa_download_ui(ui);
                    }
                    ui.separator();
                    if ui.button("Add printer…").clicked() {
                        open_add = true;
                        ui.close();
                    }
                    if ui
                        .button("My printers…")
                        .on_hover_text("Rename, connect or remove your printers")
                        .clicked()
                    {
                        open_mine = true;
                        ui.close();
                    }
                });
            if bbl {
                ui.add_space(11.);
                let (box_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 78.), Sense::hover());
                let border = if ui.visuals().dark_mode {
                    p.border
                } else {
                    egui::Color32::from_rgb(207, 198, 190)
                };
                ui.painter().rect_stroke(
                    box_rect,
                    0.,
                    Stroke::new(1., border),
                    egui::StrokeKind::Inside,
                );
                let ink = studio::text_color(ui);
                ui.painter().text(
                    box_rect.left_top() + Vec2::new(3., 20.),
                    Align2::LEFT_CENTER,
                    "Nozzle",
                    theme::sans(13.),
                    p.muted,
                );
                let y = box_rect.bottom() - 22.;
                let left = box_rect.left() + 3.;
                let split = box_rect.left() + box_rect.width() * 0.52;
                ui.painter().text(
                    Pos2::new(left, y),
                    Align2::LEFT_CENTER,
                    "Diameter",
                    theme::sans(15.),
                    ink,
                );
                let dia = Rect::from_min_max(
                    Pos2::new(left + 64., y - 13.),
                    Pos2::new(split - 9., y + 13.),
                );
                let nozzle = studio::combo(
                    ui,
                    dia,
                    id.with("diameter"),
                    if variant.is_empty() {
                        &current
                    } else {
                        &variant
                    },
                    false,
                );
                egui::Popup::menu(&nozzle).show(|ui| {
                    for candidate in &self.profiles.printers {
                        let (other_model, diameter) = split_printer_name(candidate);
                        if other_model == model
                            && !diameter.is_empty()
                            && ui
                                .selectable_label(candidate == &current, &diameter)
                                .clicked()
                        {
                            choice = Some((vendor, candidate.clone()));
                            ui.close();
                        }
                    }
                });
                if let Some(flow) = self.profiles.nozzle_flow_label() {
                    ui.painter().text(
                        Pos2::new(split, y),
                        Align2::LEFT_CENTER,
                        "Flow",
                        theme::sans(15.),
                        ink,
                    );
                    let flow_rect = Rect::from_min_max(
                        Pos2::new(split + 34., y - 13.),
                        Pos2::new(box_rect.right() - 9., y + 13.),
                    );
                    let field = studio::combo(ui, flow_rect, id.with("flow"), flow, false);
                    if self.profiles.nozzle_flow_options().len() > 1 {
                        egui::Popup::menu(&field).show(|ui| {
                            for value in self.profiles.nozzle_flow_options() {
                                if ui.selectable_label(value == flow, value).clicked() {
                                    flow_choice = Some(value.clone());
                                    ui.close();
                                }
                            }
                        });
                    } else {
                        field.on_hover_text("Flow specified by the selected nozzle");
                    }
                }
                return;
            }
            ui.add_space(4.);
            // Second line: size on the left, the plate type (Snapmaker) or tools on the right.
            let (line, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.), Sense::hover());
            let size_text = if let Some(c) = self.inspector_config() {
                let bed = self.bed.max - self.bed.min;
                format!(
                    "{:.0} × {:.0} × {:.0} mm",
                    bed.x,
                    bed.y,
                    c.float("max_print_height").unwrap_or(0.)
                )
            } else {
                String::new()
            };
            ui.painter().text(
                Pos2::new(line.left(), line.center().y),
                Align2::LEFT_CENTER,
                size_text,
                theme::sans(12.),
                p.muted,
            );
            if self.profiles.is_orca() {
                let g = ui.painter().layout_no_wrap(
                    self.profiles.bed.clone(),
                    theme::sans(12.),
                    p.accent_bright,
                );
                let r = Rect::from_min_size(
                    Pos2::new(line.right() - g.size().x - 12., line.top()),
                    Vec2::new(g.size().x + 12., line.height()),
                );
                let resp = ui.interact(r, ui.make_persistent_id("bed-type"), Sense::click());
                let color = if resp.hovered() {
                    p.accent_hi
                } else {
                    p.accent_bright
                };
                ui.painter().galley(
                    Pos2::new(r.left(), line.center().y - g.size().y / 2.),
                    g,
                    color,
                );
                widgets::chevron(
                    ui.painter(),
                    Pos2::new(r.right() - 4., line.center().y + 1.),
                    true,
                    color,
                );
                egui::Popup::menu(&resp).show(|ui| {
                    for b in super::profiles::SNAPMAKER_BEDS {
                        if ui
                            .selectable_label(*b == self.profiles.bed, b.to_string())
                            .clicked()
                        {
                            bed_choice = Some(b.to_string());
                            ui.close();
                        }
                    }
                });
            } else if let Some(c) = self.inspector_config() {
                let n = c.vector_len("nozzle_diameter").max(1);
                let text = if n > 1 {
                    format!("{n} tools")
                } else if printer_changed {
                    format!("{} changed", self.overlays.printer.len())
                } else {
                    String::new()
                };
                ui.painter().text(
                    Pos2::new(line.right(), line.center().y),
                    Align2::RIGHT_CENTER,
                    text,
                    theme::sans(12.),
                    p.muted,
                );
            }
        });
        if let Some((vi, name)) = choice
            && (vi != vendor || name != current)
        {
            self.switch_printer(vi, &name);
        }
        if let Some(flow) = flow_choice {
            self.change_nozzle_flow(&flow);
        }
        if let Some(b) = bed_choice
            && b != self.profiles.bed
        {
            self.profiles.bed = b;
            self.settings_changed();
        }
        if open_mine {
            self.dialogs.my_printers = true;
        }
        if open_add {
            self.open_add_printer();
        }
        if fold {
            self.set_card_folded(crate::card_fold::PRINTER, true);
        }
        if edit {
            self.dialogs.printer_editor = !self.dialogs.printer_editor;
        }
        if rules_clicked {
            // The switch is on the printer's first page.
            self.dialogs.printer_editor = true;
            self.editor.printer_page = crate::settings::pages(crate::settings::Tab::Printer)
                .iter()
                .position(|p| p.name == "Basic information")
                .unwrap_or(0);
        }
    }

    fn filament_card(&mut self, ui: &mut egui::Ui) {
        let p = theme::of(ui);
        let tools = self.profiles.filaments.len();
        let colours = self.tool_colours_rgba();
        let mut change: Option<(usize, String)> = None;
        let mut show_all = None;
        // (tool, act) from a picker's visible-filament list.
        let mut choose_acts: Vec<(usize, super::import::ChooseAct)> = Vec::new();
        let mut edit: Option<usize> = None;
        // The physical printer this profile prints on, and what it says differs per tool.
        let linked = self
            .linked_printer()
            .and_then(|i| self.printers.list.get(i))
            .map(|p| p.name.clone());
        let printer_side: Vec<Option<super::sync::PrinterFilament>> =
            (0..tools).map(|t| self.printer_filament(t)).collect();
        let summary =
            super::sync::summary_lines(&printer_side.iter().flatten().cloned().collect::<Vec<_>>());
        let mut sync = false;
        let mut ignore_all = false;
        // (tool, action) from a printer swatch's popover.
        let mut popover_action: Option<(usize, PopoverAction)> = None;
        let mut colour_pick: Option<(usize, super::colour::Pick)> = None;
        let mut library_choice: Option<(usize, super::colour::Choice)> = None;
        let recent = self.recent_colours();
        // My filaments: each filament's short list (of its material) and the full rows.
        let shorts: Vec<(Vec<super::colour::Mine>, usize, Option<String>)> =
            (0..tools).map(|t| self.my_filaments_short(t)).collect();
        let mine_rows = self.my_filament_rows();
        let mine_total = self.my_filaments.list.len();
        let mine_of: Vec<Option<String>> = colours
            .iter()
            .enumerate()
            .take(tools)
            .map(|(t, c)| self.my_filament_of(t, *c))
            .collect();
        let mut mix_draft = self.mixes.draft.clone();
        let mut mix_acts = Vec::new();
        let mut remap: Option<crate::tool_remap::ToolRemap> = None;
        // More filaments than tools: rows say F1…Fn and which tool each is on for this plate.
        let physical = self.profiles.tool_count();
        let beyond = self.filaments_beyond_tools();
        let labels: Vec<String> = (0..tools).map(|f| self.filament_label(f)).collect();
        // The tool each filament prints on for this plate: a chip of its own (UX A4/C4).
        let on_tools: Vec<crate::loading_plan::OnTool> = if beyond {
            (0..tools).map(|f| self.on_tool(f)).collect()
        } else {
            vec![]
        };
        let tools_error = if beyond {
            self.plate_tools_error()
        } else {
            None
        };
        let pins = self.plates.current().filament_tools.clone();
        let removable: Vec<bool> = (0..tools)
            .map(|f| f >= physical && !self.filament_in_use(f))
            .collect();
        let mut pin: Option<(usize, Option<usize>)> = None;
        let mut remove: Option<usize> = None;
        let mut add = false;
        let mut switch_act = None;
        let mut row_act: Option<crate::loading_plan::RowAct> = None;
        let menu = crate::loading_plan::RowMenu {
            filaments: tools,
            beyond,
            physical,
            pins: &pins,
            colours: &colours,
            labels: &labels,
            removable: &removable,
        };
        let bbl = self.profiles.is_bambu();
        let mut fold = false;
        studio::card(ui, bbl, 13, |ui| {
            if bbl {
                self.studio_filaments_header(ui, false);
                ui.add_space(5.);
                let (sub, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.), Sense::hover());
                let y = sub.center().y;
                let label = ui.painter().text(
                    Pos2::new(sub.left() + 6., y),
                    Align2::LEFT_CENTER,
                    "Filament",
                    theme::sans(15.),
                    egui::Color32::from_gray(172),
                );
                let line = if ui.visuals().dark_mode {
                    p.border
                } else {
                    egui::Color32::from_gray(205)
                };
                ui.painter().line_segment(
                    [
                        Pos2::new(label.right() + 8., y),
                        Pos2::new(sub.right() - 64., y),
                    ],
                    Stroke::new(1., line),
                );
                add = studio::icon_button(
                    ui,
                    studio::Icon::Add,
                    Pos2::new(sub.right() - 48., y),
                    16.,
                    "Add filament",
                    true,
                )
                .clicked();
                let last = tools.saturating_sub(1);
                if studio::icon_button(
                    ui,
                    studio::Icon::Remove,
                    Pos2::new(sub.right() - 20., y),
                    16.,
                    "Remove last unused filament",
                    removable.get(last).copied().unwrap_or(false),
                )
                .clicked()
                {
                    remove = Some(last);
                }
                ui.add_space(9.);
            } else {
                section_title(ui, "Project Filaments", Glyph::Brush, |ui| {
                    fold = Self::fold_button(ui);
                    if let Some(name) = &linked
                    && widgets::icon_button(
                        ui,
                        Glyph::Sync,
                        &format!("Sync from printer: take each tool's color and material from what {name} has loaded"),
                        true,
                    )
                    .clicked()
                {
                    sync = true;
                }
                });
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Filament")
                            .font(theme::sans(12.))
                            .color(p.muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let last = tools.saturating_sub(1);
                        if widgets::icon_button_sized(
                            ui,
                            Glyph::Minus,
                            "Remove last unused filament",
                            removable.get(last).copied().unwrap_or(false),
                            23.,
                        )
                        .clicked()
                        {
                            remove = Some(last);
                        }
                        if widgets::icon_button_sized(ui, Glyph::Plus, "Add filament", true, 23.)
                            .clicked()
                        {
                            add = true;
                        }
                        ui.separator();
                    });
                });
            }
            // One quiet line when anything differs: colors as information, types as a
            // warning; the rows carry the details.
            for (k, (text, warning)) in summary.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    ui.label(
                        egui::RichText::new(text)
                            .font(theme::sans(12.))
                            .color(if *warning { p.warn_text } else { p.muted }),
                    );
                    if k + 1 == summary.len() {
                        ui.label(
                            egui::RichText::new("·")
                                .font(theme::sans(12.))
                                .color(p.muted),
                        );
                        if widgets::link(ui, "Sync all")
                            .on_hover_text("Take every tool's color and material from the printer")
                            .clicked()
                        {
                            sync = true;
                        }
                        ui.label(
                            egui::RichText::new("·")
                                .font(theme::sans(12.))
                                .color(p.muted),
                        );
                        if widgets::link(ui, "Ignore")
                            .on_hover_text(
                                "Hide these differences until the printer reports other filament",
                            )
                            .clicked()
                        {
                            ignore_all = true;
                        }
                    }
                });
            }
            if !summary.is_empty() {
                ui.add_space(4.);
            }
            // More filaments than tools: one line states the rule (UX A4).
            if beyond {
                ui.label(
                    egui::RichText::new(format!(
                        "{tools} filaments, {physical} tool{} on this printer. Each plate prints \
                         the filaments it uses on the tools; “later” marks one loaded at a pause.",
                        if physical == 1 { "" } else { "s" }
                    ))
                    .font(theme::sans(11.5))
                    .color(p.muted),
                );
                ui.add_space(6.);
            }
            for (tool, colour) in colours.iter().enumerate().take(tools) {
                if tool > 0 {
                    ui.add_space(6.);
                }
                let theirs = printer_side.get(tool).cloned().flatten();
                let name = self.profiles.filaments[tool].clone();
                let changed = self
                    .overlays
                    .filaments
                    .get(tool)
                    .is_some_and(|o| !o.is_empty());
                // As the picker's row for it reads (told apart from the presets listed with it).
                let label = preset_names::label_in(
                    &name,
                    self.profiles
                        .materials
                        .iter()
                        .filter(|m| !self.profiles.filament_hidden(&self.prefs, m))
                        .map(|m| {
                            let other = self.profiles.is_incompatible(PresetKind::Filament, m);
                            (m.as_str(), other)
                        }),
                );
                let head = label.name.strip_prefix("Bambu ").unwrap_or(&label.name);
                let mut tail = label.suffix.clone();
                if changed {
                    tail = if tail.is_empty() {
                        "changed".into()
                    } else {
                        format!("{tail} · changed")
                    };
                }
                let id = ui.make_persistent_id(("filament-combo", tool));
                let colour_id = id.with("colour");
                // The screenshot tool's `--colour-popup N`.
                if ui.data(|d| d.get_temp::<usize>(egui::Id::unique(super::colour::OPEN_POPUP)))
                    == Some(tool)
                {
                    ui.data_mut(|d| {
                        d.remove_temp::<usize>(egui::Id::unique(super::colour::OPEN_POPUP))
                    });
                    egui::Popup::open_id(ui.ctx(), colour_id);
                }
                let colour_open = egui::Popup::is_id_open(ui.ctx(), colour_id);
                let mut square = None;
                let printer_id = id.with("printer");
                let mut printer_square: Option<egui::Response> = None;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    let response = if bbl {
                        ui.add_space(6.);
                        let (col, r) = ui.allocate_exact_size(Vec2::splat(22.), Sense::click());
                        let square_rect = Rect::from_center_size(col.center(), Vec2::splat(20.));
                        super::colour::paint_colour(ui.painter(), square_rect, 0., *colour);
                        let [r8, g8, b8, _] = *colour;
                        let ink = if u32::from(r8) * 299 + u32::from(g8) * 587 + u32::from(b8) * 114
                            > 164_000
                        {
                            egui::Color32::BLACK
                        } else {
                            egui::Color32::WHITE
                        };
                        ui.painter().text(
                            col.center(),
                            Align2::CENTER_CENTER,
                            tool + 1,
                            theme::sans(16.),
                            ink,
                        );
                        square = Some(r.on_hover_text(format!(
                            "{}. Change the color",
                            super::colour::describe(*colour)
                        )));
                        let room = ui.available_width()
                            - if beyond {
                                crate::loading_plan::CHIP_W + 85.
                            } else {
                                30.
                            };
                        let width = room.clamp(72., 178.);
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(width, 30.), Sense::hover());
                        let title = if changed {
                            format!("{head} · changed")
                        } else {
                            head.to_string()
                        };
                        let field = studio::combo(ui, rect, id, &title, name.starts_with("Bambu "));
                        if let Some(f) = &theirs {
                            printer_square = Some(printer_swatch(
                                ui,
                                f,
                                egui::Popup::is_id_open(ui.ctx(), printer_id),
                            ));
                        }
                        field
                    } else {
                        let (slot, slot_response) =
                            ui.allocate_exact_size(Vec2::splat(22.), Sense::hover());
                        ui.painter().rect_filled(slot, 3., p.accent);
                        ui.painter().text(
                            slot.center(),
                            egui::Align2::CENTER_CENTER,
                            tool + 1,
                            theme::semibold(13.),
                            p.on_accent,
                        );
                        slot_response.on_hover_text(&labels[tool]);
                        let chip = if beyond {
                            crate::loading_plan::CHIP_W + 4.
                        } else {
                            0.
                        };
                        let actions = if tools > 1 { 2. } else { 1. };
                        let combo_w =
                            (ui.available_width() - actions * (widgets::ICON_BUTTON + 4.) - chip)
                                .clamp(72., 200.);
                        ui.allocate_ui_with_layout(
                            Vec2::new(combo_w, widgets::COMBO_H),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                widgets::combo_button(
                                    ui,
                                    id,
                                    |ui| {
                                        square = Some(
                                            super::colour::swatch_button(
                                                ui,
                                                *colour,
                                                16.,
                                                colour_open,
                                            )
                                            .on_hover_text(format!(
                                                "{}. Change the color",
                                                super::colour::describe(*colour)
                                            )),
                                        );
                                        if let Some(f) = &theirs {
                                            printer_square = Some(printer_swatch(
                                                ui,
                                                f,
                                                egui::Popup::is_id_open(ui.ctx(), printer_id),
                                            ));
                                        }
                                    },
                                    head,
                                    &tail,
                                    None,
                                )
                            },
                        )
                        .inner
                    };
                    let response = match preset_names::tooltip(&name, &label) {
                        Some(full) => response.on_hover_text(full),
                        None => response,
                    };
                    // Right-click or ⋯: what prints with this filament moves to another one;
                    // with more filaments than tools, the tool it prints on for this plate
                    // (also the tool chip). UX C8.
                    if tools > 1 {
                        response.context_menu(|ui| {
                            if let Some(a) = crate::loading_plan::row_menu(ui, tool, &menu) {
                                row_act = Some(a);
                            }
                        });
                    }
                    if beyond
                        && let Some(a) = crate::loading_plan::tool_chip(
                            ui,
                            tool,
                            on_tools[tool],
                            tools_error.as_deref(),
                            &menu,
                        )
                    {
                        row_act = Some(a);
                    }
                    if bbl {
                        let (button, _) = ui.allocate_exact_size(Vec2::splat(20.), Sense::hover());
                        if studio::icon_button(
                            ui,
                            studio::Icon::More,
                            button.center(),
                            16.,
                            "Filament settings",
                            true,
                        )
                        .clicked()
                        {
                            edit = Some(tool);
                        }
                    } else {
                        let edit_glyph = if tools > 1 {
                            Glyph::Pencil
                        } else {
                            Glyph::More
                        };
                        if widgets::icon_button(ui, edit_glyph, "Filament settings", true).clicked()
                        {
                            edit = Some(tool);
                        }
                    }
                    if tools > 1
                        && let Some(a) = crate::loading_plan::more_button(ui, tool, &menu)
                    {
                        row_act = Some(a);
                    }
                    if let Some(square) = &square {
                        let title = if tools > 1 {
                            format!("Color of {}", labels[tool])
                        } else {
                            "Filament color".to_string()
                        };
                        let (short, more, material) = &shorts[tool];
                        let library = super::colour::Library {
                            mine: short,
                            current: mine_of[tool].as_deref(),
                            material: material.as_deref(),
                            more: *more,
                            total: mine_total,
                        };
                        match super::colour::popup(
                            square,
                            colour_id,
                            &title,
                            *colour,
                            &recent,
                            Some(library),
                        ) {
                            Some(super::colour::Choice::Colour(pick)) => {
                                colour_pick = Some((tool, pick));
                            }
                            Some(other) => {
                                egui::Popup::close_id(ui.ctx(), colour_id);
                                library_choice = Some((tool, other));
                            }
                            None => {}
                        }
                    }
                    // The list closes on a pick, not on clicks inside it (the visible-filament
                    // list and "Show profiles for other printers" keep it open).
                    let menu_id = id.with("menu");
                    // The screenshot tool's `--filament-menu N`.
                    if ui.data(|d| d.get_temp::<usize>(egui::Id::unique(super::colour::OPEN_MENU)))
                        == Some(tool)
                    {
                        ui.data_mut(|d| {
                            d.remove_temp::<usize>(egui::Id::unique(super::colour::OPEN_MENU))
                        });
                        egui::Popup::open_id(ui.ctx(), menu_id);
                    }
                    // The screenshot tool's `--visible-filaments`: T1's list, open.
                    if tool == 0
                        && let Some(search) = ui.data_mut(|d| {
                            d.remove_temp::<String>(egui::Id::unique(
                                super::import::OPEN_VISIBLE_FILAMENTS,
                            ))
                        })
                    {
                        egui::Popup::open_id(ui.ctx(), menu_id);
                        ui.data_mut(|d| {
                            d.insert_temp(id.with("choosing"), true);
                            d.insert_temp(id.with("choose-search"), search);
                        });
                    } else if !egui::Popup::is_id_open(ui.ctx(), menu_id) {
                        super::import::reset_chooser(ui.ctx(), id);
                    }
                    let choosing = ui
                        .data(|d| d.get_temp::<bool>(id.with("choosing")))
                        .unwrap_or(false);
                    egui::Popup::menu(&response)
                        .id(menu_id)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .width(response.rect.width().max(320.))
                        .show(|ui| {
                            let profiles = &self.profiles;
                            let prefs = &self.prefs;
                            if choosing {
                                let system: Vec<String> = profiles
                                    .materials
                                    .iter()
                                    .filter(|m| {
                                        !profiles.is_incompatible(PresetKind::Filament, m)
                                            && !profiles.is_user_preset(PresetKind::Filament, m)
                                    })
                                    .cloned()
                                    .collect();
                                let list = profiles.visible_filaments(prefs);
                                let acts = super::import::visible_chooser(
                                    ui,
                                    id,
                                    profiles,
                                    &system,
                                    |m| list.is_none_or(|l| l.iter().any(|n| n == m)),
                                );
                                choose_acts.extend(acts.into_iter().map(|a| (tool, a)));
                                return;
                            }
                            // One search for both lists, then My filaments (of this
                            // filament's material), then the profiles.
                            let focus = ui
                                .data_mut(|d| d.remove_temp::<bool>(id.with("mine-focus")))
                                .unwrap_or(false);
                            let query = super::import::picker_search(ui, id, focus);
                            if mine_total > 0 {
                                if let Some(m) = super::my_filaments::menu_section(
                                    ui,
                                    id,
                                    &mine_rows,
                                    shorts[tool].2.as_deref(),
                                    focus,
                                    Some(&query),
                                ) {
                                    library_choice = Some((tool, super::colour::Choice::Mine(m)));
                                    ui.close();
                                    return;
                                }
                                ui.label(
                                    egui::RichText::new(widgets::spaced_upper("Profiles"))
                                        .font(theme::sans(10.5))
                                        .color(p.muted),
                                );
                            }
                            // A search also finds the filaments the list leaves out.
                            let searching = !query.trim().is_empty();
                            let shown: Vec<String> = profiles
                                .materials
                                .iter()
                                .filter(|m| searching || !profiles.filament_hidden(prefs, m))
                                .cloned()
                                .collect();
                            let materials = super::import::material_map(ui, profiles);
                            let filter = super::import::FilamentFilter {
                                query: &query,
                                current_material: shorts[tool].2.as_deref(),
                                materials: &materials,
                            };
                            let hidden = profiles
                                .materials
                                .iter()
                                .filter(|m| {
                                    !profiles.is_incompatible(PresetKind::Filament, m)
                                        && profiles.filament_hidden(prefs, m)
                                })
                                .count();
                            let pick = super::import::grouped_presets_with(
                                ui,
                                id,
                                profiles,
                                PresetKind::Filament,
                                &shown,
                                &name,
                                Some(super::import::Visibility { hidden }),
                                Some(&filter),
                                |ui, m, label| {
                                    if let Some(c) = profiles.filament_colour_rgba(m) {
                                        swatch(ui, c, 12.);
                                    } else {
                                        ui.add_space(12.);
                                    }
                                    let on = m == name;
                                    preset_row(ui, profiles, PresetKind::Filament, m, label, on)
                                },
                            );
                            match pick {
                                Some(MenuPick::Choose(m)) => {
                                    change = Some((tool, m));
                                    ui.close();
                                }
                                Some(MenuPick::ShowAll(on)) => show_all = Some(on),
                                Some(MenuPick::ChooseVisible) => {
                                    ui.data_mut(|d| d.insert_temp(id.with("choosing"), true));
                                }
                                Some(MenuPick::AllFilaments) => {
                                    choose_acts.push((tool, super::import::ChooseAct::ShowAll));
                                }
                                None => {}
                            }
                        });
                });
                // The printer swatch's popover: what differs and what to do about it.
                if let (Some(r), Some(f)) = (&printer_square, &theirs)
                    && let Some(a) = egui::Popup::menu(r)
                        .id(printer_id)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .width(300.)
                        .show(|ui| difference_popover(ui, f))
                        .and_then(|r| r.inner)
                {
                    popover_action = Some((tool, a));
                }
                // Edits a switch of this filament set aside (UX C3).
                if let Some(pending) = self
                    .editor
                    .preset_switch
                    .as_ref()
                    .filter(|s| s.kind == PresetKind::Filament && s.tool == tool)
                    && let Some(a) = crate::preset_switch::card(ui, pending)
                {
                    switch_act = Some(a);
                }
            }
            if !bbl {
                ui.add_space(10.);
            }
            // Which filament goes on which tool, and where the print pauses (UX C4).
            self.loading_plan_box(ui);
            // ColorMix can be switched off in Settings › Features.
            if self.prefs.features.color_mix {
                self.mixed_colors_section(ui, &mut mix_draft, &mut mix_acts);
            }
        });
        self.mixes.draft = mix_draft;
        self.apply_mix_acts(mix_acts);
        match row_act {
            Some(crate::loading_plan::RowAct::Pin(f, t)) => pin = Some((f, t)),
            Some(crate::loading_plan::RowAct::Remap(r)) => remap = Some(r),
            Some(crate::loading_plan::RowAct::Remove(f)) => remove = Some(f),
            None => {}
        }
        if let Some(r) = remap
            && let Err(e) = self.remap_tool(r, None)
        {
            self.notify_error("Tools not changed", e);
        }
        if let Some((f, t)) = pin {
            self.pin_filament(f, t);
        }
        if let Some(f) = remove
            && let Err(e) = self.remove_filament(f)
        {
            self.notify_error("Filament not removed", e);
        }
        if add {
            self.add_filament();
        }
        if let Some(act) = switch_act {
            self.preset_switch_act(act);
        }
        if fold {
            self.set_card_folded(crate::card_fold::FILAMENTS, true);
        }
        if let Some((tool, action)) = popover_action {
            let id = ui
                .make_persistent_id(("filament-combo", tool))
                .with("printer");
            egui::Popup::close_id(ui.ctx(), id);
            match action {
                PopoverAction::UseColour => self.use_printer_colour(tool),
                PopoverAction::UseFilament => self.use_printer_filament(tool),
                PopoverAction::Ignore => self.ignore_filament_difference(tool),
                PopoverAction::Close => {}
            }
        }
        if ignore_all {
            for (t, f) in printer_side.iter().enumerate() {
                if f.as_ref().is_some_and(|f| f.differs()) {
                    self.ignore_filament_difference(t);
                }
            }
        }
        if sync {
            let ctx = ui.ctx().clone();
            self.sync_filaments_from_printer(&ctx);
        }
        if let Some((tool, pick)) = colour_pick {
            self.set_filament_colour(tool, pick);
        }
        match library_choice {
            Some((tool, super::colour::Choice::Mine(id))) => self.use_my_filament(tool, &id),
            Some((tool, super::colour::Choice::SaveMine)) => self.save_as_my_filament(tool),
            Some((_, super::colour::Choice::Manage)) => self.open_my_filaments(),
            Some((tool, super::colour::Choice::More)) => {
                let id = ui.make_persistent_id(("filament-combo", tool));
                ui.data_mut(|d| d.insert_temp(id.with("mine-focus"), true));
                egui::Popup::open_id(ui.ctx(), id.with("menu"));
            }
            _ => {}
        }
        if let Some((tool, name)) = change
            && self.profiles.filaments[tool] != name
        {
            self.switch_filament(tool, name);
        }
        if let Some(on) = show_all {
            self.show_presets_for_other_printers(on);
        }
        for (tool, act) in choose_acts {
            let id = ui.make_persistent_id(("filament-combo", tool));
            self.choose_visible_filament(ui.ctx(), id, act);
        }
        if let Some(tool) = edit {
            self.dialogs.filament_editor = match self.dialogs.filament_editor {
                Some(t) if t == tool => None,
                _ => Some(tool),
            };
        }
    }

    pub(super) fn process_card(&mut self, ui: &mut egui::Ui) {
        let p = theme::of(ui);
        let studio = self.profiles.is_bambu();
        let current = self.profiles.process.clone();
        let changes = self.overlays.print.len();
        let modified = changes > 0;
        let is_user = self.profiles.is_user_preset(PresetKind::Print, &current);
        let mut choice = None;
        let mut other_printers = None;
        let mut save = false;
        let mut save_as = false;
        let mut discard = false;
        let mut switch_act = None;
        let show_all = self.prefs.advanced;
        // The scope follows the selection only to leave object scope on deselect (UX C1).
        self.follow_selection_scope();
        let tower = self.editor.tower_mode && self.tower().is_some();
        // With a selection the scope bar (Profile | object | part) replaces the scope line;
        // every scope shows the topic rail with its own search.
        let mut objects = self.editor.tree.objects_tab
            || self.editor.object_mode
            || self.editor.plate_mode
            || tower
            || self.editor.open_add_menu;
        let bar = !tower && self.selected.is_some();
        let global = !tower && (bar || !self.editor.plate_mode);
        // Where the scope line starts: the quick tour's settings step shows from there down.
        let mut scope_top = None;
        // Header + combo + scope + search: the card's own padding; the list runs edge to edge.
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 9,
                right: 9,
                top: 3,
                bottom: 0,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if studio {
                    if let Some(is_objects) = super::process_chrome::header(self, ui, objects) {
                        objects = is_objects;
                        self.editor.plate_mode = false;
                        self.editor.tower_mode = false;
                        self.set_scope(if is_objects && self.selected.is_some() {
                            super::scope::Segment::Object
                        } else {
                            super::scope::Segment::Profile
                        });
                        self.editor.tree.objects_tab = is_objects;
                    }
                } else {
                    section_title(ui, "Process", Glyph::Tower, |ui| {
                        let (switch, _) =
                            ui.allocate_exact_size(Vec2::new(28., 17.), Sense::hover());
                        if let Some(value) = widgets::toggle_at(
                            ui,
                            ui.make_persistent_id("advanced"),
                            switch,
                            self.prefs.advanced,
                            true,
                        ) {
                            self.prefs.advanced = value;
                            self.prefs_dirty = true;
                        }
                        ui.label(egui::RichText::new("Advanced").font(theme::sans(12.)));
                        ui.add_space((ui.available_width() - 130.).max(0.));
                        let mut tabs = Vec::new();
                        for (tab, is_objects) in [("Objects", true), ("Global", false)] {
                            let active = objects == is_objects;
                            let response = ui.add(
                                egui::Button::new(
                                    egui::RichText::new(tab)
                                        .font(theme::sans(12.))
                                        .color(if active { p.on_accent } else { p.label }),
                                )
                                .fill(if active { p.accent } else { p.border_soft })
                                .corner_radius(10.)
                                .stroke(Stroke::NONE),
                            );
                            tabs.push((
                                if is_objects {
                                    super::scope::Segment::Object
                                } else {
                                    super::scope::Segment::Profile
                                },
                                response.rect,
                            ));
                            if response.clicked() {
                                objects = is_objects;
                                self.editor.plate_mode = false;
                                self.editor.tower_mode = false;
                                self.set_scope(if is_objects && self.selected.is_some() {
                                    super::scope::Segment::Object
                                } else {
                                    super::scope::Segment::Profile
                                });
                                self.editor.tree.objects_tab = is_objects;
                            }
                        }
                        if !objects && self.selected.is_some() {
                            tabs.reverse();
                            self.editor.scope_probe = tabs;
                        }
                    });
                }
                let label = preset_names::label_in(
                    &current,
                    self.profiles.processes.iter().map(|o| {
                        let other = self.profiles.is_incompatible(PresetKind::Print, o);
                        (o.as_str(), other)
                    }),
                );
                let head = if self.profiles.is_bambu() {
                    current.clone()
                } else {
                    label.text()
                };
                let trailing = match changes {
                    0 => String::new(),
                    1 => "● 1 change".to_string(),
                    n => format!("● {n} changes"),
                };
                let id = ui.make_persistent_id("process-combo");
                ui.add_space(if studio { 17. } else { 10. });
                let response = if studio {
                    use super::process_chrome::PresetAction;
                    let (field, action) =
                        super::process_chrome::preset(ui, &head, modified, is_user);
                    match action {
                        Some(PresetAction::Save) => save = true,
                        Some(PresetAction::SaveAs) => save_as = true,
                        Some(PresetAction::Discard) => discard = true,
                        Some(PresetAction::Search) => {
                            let open = !super::topics::search_expanded(ui.ctx());
                            super::topics::set_search_expanded(ui.ctx(), open);
                            self.keys.focus_settings_search = open;
                            if !open {
                                self.editor.search.clear();
                                self.editor.changed_only = false;
                            }
                        }
                        None => {}
                    }
                    field
                } else {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.;
                        ui.add_space(24.);
                        let width =
                            (ui.available_width() - 3. * widgets::ICON_BUTTON - 8.).max(60.);
                        let response = ui
                            .allocate_ui_with_layout(
                                Vec2::new(width, widgets::COMBO_H),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_width(width);
                                    widgets::combo_button(
                                        ui,
                                        id,
                                        |_| {},
                                        &head,
                                        &trailing,
                                        Some(p.accent_bright),
                                    )
                                },
                            )
                            .inner;
                        if widgets::icon_button(ui, Glyph::Search, "Search settings", true)
                            .clicked()
                        {
                            let open = !super::topics::search_expanded(ui.ctx());
                            super::topics::set_search_expanded(ui.ctx(), open);
                            self.keys.focus_settings_search = open;
                            if !open {
                                self.editor.search.clear();
                                self.editor.changed_only = false;
                            }
                        }
                        let more = widgets::icon_button(
                            ui,
                            Glyph::More,
                            "Save as, discard, show all settings",
                            true,
                        );
                        egui::Popup::menu(&more).show(|ui| {
                            ui.set_min_width(220.);
                            if ui.button("Save as new profile…").clicked() {
                                save_as = true;
                                ui.close();
                            }
                            if ui
                                .add_enabled(modified, egui::Button::new("Discard changes"))
                                .clicked()
                            {
                                discard = true;
                                ui.close();
                            }
                            ui.separator();
                            let mut all = show_all;
                            if ui.checkbox(&mut all, "Show all settings").changed() {
                                self.prefs.advanced = all;
                                self.prefs_dirty = true;
                                ui.close();
                            }
                        });
                        // On a system preset the save icon saves as a profile of your own (UX C3).
                        if widgets::icon_button(
                            ui,
                            Glyph::Save,
                            if is_user {
                                "Save changes into this profile"
                            } else {
                                "Save as a profile of your own (system presets are read-only)"
                            },
                            modified,
                        )
                        .clicked()
                        {
                            if is_user {
                                save = true;
                            } else {
                                save_as = true;
                            }
                        }
                        response
                    })
                    .inner
                };
                let response = match preset_names::tooltip(&current, &label) {
                    Some(full) => response.on_hover_text(full),
                    None => response,
                };
                egui::Popup::menu(&response)
                    .id(id.with("menu"))
                    .width(response.rect.width())
                    .show(|ui| {
                        let profiles = &self.profiles;
                        let pick = super::import::grouped_presets(
                            ui,
                            id,
                            profiles,
                            PresetKind::Print,
                            &profiles.processes,
                            &current,
                            None,
                            |ui, o, label| {
                                preset_row(ui, profiles, PresetKind::Print, o, label, o == current)
                            },
                        );
                        match pick {
                            Some(MenuPick::Choose(o)) => {
                                choice = Some(o);
                                ui.close();
                            }
                            Some(MenuPick::ShowAll(on)) => other_printers = Some(on),
                            // Filament pickers only.
                            Some(MenuPick::ChooseVisible | MenuPick::AllFilaments) | None => {}
                        }
                    });
                // Edits a switch set aside: carry over, save as or discard (UX C3).
                if let Some(pending) = self
                    .editor
                    .preset_switch
                    .as_ref()
                    .filter(|s| s.kind == PresetKind::Print)
                {
                    switch_act = crate::preset_switch::card(ui, pending);
                }
                ui.add_space(if studio { 8. } else { 4. });
                scope_top = Some(ui.cursor().top());
                if objects {
                    let previous = self.selected;
                    self.object_tree(ui);
                    if previous != self.selected && self.selected.is_some() && self.sub.is_none() {
                        self.set_scope(super::scope::Segment::Object);
                    }
                    if bar {
                        self.scope_bar(ui);
                    } else if tower || self.editor.plate_mode {
                        self.scope_line(ui);
                    }
                }
                if global {
                    // The topic list has its own search field and Changed filter.
                    return;
                }
                ui.add_space(10.);
                let searching = !self.editor.search.trim().is_empty();
                let annotation = if searching {
                    let n = self.search_result_count();
                    format!("{n} result{}", if n == 1 { "" } else { "s" })
                } else {
                    String::new()
                };
                let id = ui.make_persistent_id("process-search");
                if std::mem::take(&mut self.keys.focus_settings_search) {
                    // ⌘F (keymap.rs): the search field takes the keyboard.
                    ui.memory_mut(|m| m.request_focus(id.with("search")));
                }
                widgets::search_field(
                    ui,
                    id,
                    &mut self.editor.search,
                    "Search all settings",
                    &annotation,
                );
            });
        ui.add_space(3.);
        if tower {
            self.tower_settings(ui);
        } else if !bar && self.editor.plate_mode {
            self.plate_overrides(ui);
        } else if objects && self.selected.is_none() {
            ui.weak("Select an object to edit its settings.");
        } else {
            self.settings_list(ui);
        }
        if let Some(top) = scope_top {
            let x = ui.max_rect().x_range();
            let r = Rect::from_x_y_ranges(x, (top - 4.)..=ui.cursor().top());
            crate::tour::anchor(ui, crate::tour::Anchor::Settings, r);
        }
        if save && let Err(e) = self.save_profile(PresetKind::Print, 0, &current) {
            self.notify_error("The profile was not saved", e);
        }
        if save_as {
            self.editor.save_switched = false;
            self.dialogs.save_as = Some(SaveAs {
                kind: PresetKind::Print,
                tool: 0,
                name: format!("{current} - Copy"),
                error: None,
            });
        }
        if let Some(act) = switch_act {
            self.preset_switch_act(act);
        }
        if discard {
            self.record("Discard changes");
            self.overlays.print.clear();
            self.settings_changed();
        }
        if let Some(pr) = choice
            && pr != current
        {
            self.switch_process(pr);
        }
        if let Some(on) = other_printers {
            self.show_presets_for_other_printers(on);
        }
    }

    /// A filament picker's visible-filament list: a star toggled, "Show all" or "Done". Only
    /// what the picker lists changes; the selection and the slice don't.
    pub(crate) fn choose_visible_filament(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        act: super::import::ChooseAct,
    ) {
        use super::import::ChooseAct;
        match act {
            ChooseAct::Toggle(name, on) => {
                self.profiles
                    .set_filament_visible(&mut self.prefs, &name, on);
                self.prefs_dirty = true;
            }
            ChooseAct::ShowAll => {
                self.profiles.show_all_filaments(&mut self.prefs);
                self.prefs_dirty = true;
            }
            ChooseAct::Done => super::import::reset_chooser(ctx, id),
        }
    }

    /// The print and filament pickers' "Show profiles for other printers".
    pub(crate) fn show_presets_for_other_printers(&mut self, on: bool) {
        let before = (
            self.profiles.process.clone(),
            self.profiles.filaments.clone(),
        );
        self.profiles.show_incompatible = on;
        self.profiles.refresh();
        if before
            != (
                self.profiles.process.clone(),
                self.profiles.filaments.clone(),
            )
        {
            self.settings_changed();
        }
    }

    /// "Settings for All objects ▾", or the object-scope card when one object is edited.
    fn scope_line(&mut self, ui: &mut egui::Ui) {
        let p = theme::of(ui);
        if self.editor.tower_mode
            && let Some(t) = self.tower()
        {
            // The tower's scope: its rows are process (and filament) settings, not overrides.
            let name = t.label();
            let mut back = false;
            egui::Frame::new()
                .fill(p.selected_row)
                .stroke(Stroke::new(1., p.scope_border))
                .corner_radius(8.)
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.;
                        ui.label(
                            egui::RichText::new("Settings for ")
                                .font(theme::sans(13.))
                                .color(p.muted_alt),
                        );
                        ui.label(
                            egui::RichText::new(name)
                                .font(theme::semibold(13.))
                                .color(p.text),
                        );
                    });
                    ui.label(
                        egui::RichText::new(
                            "Size, brim and purge of the tower. These are process settings: they apply to every plate.",
                        )
                        .font(theme::sans(12.))
                        .color(p.scope_text),
                    );
                    ui.add_space(4.);
                    if widgets::link(ui, "← Back to all objects").clicked() {
                        back = true;
                    }
                });
            if back {
                self.editor.tower_mode = false;
            }
            return;
        }
        let objects: Vec<String> = self
            .plates
            .current()
            .objects
            .iter()
            .map(|o| o.name.clone())
            .collect();
        let selected = self.selected.filter(|&i| i < objects.len());
        let scoped = self.editor.object_mode && selected.is_some();
        if !scoped && self.editor.plate_mode {
            self.plate_scope_card(ui);
            return;
        }
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.), Sense::hover());
        let painter = ui.painter();
        let lead = painter.layout_no_wrap("Settings for ".into(), theme::sans(13.), p.muted_alt);
        painter.galley(
            Pos2::new(row.left(), row.center().y - lead.size().y / 2.),
            lead.clone(),
            p.muted_alt,
        );
        let g = painter.layout_no_wrap("All objects".into(), theme::medium(13.), p.text);
        let r = Rect::from_min_size(
            Pos2::new(row.left() + lead.size().x + 6., row.top()),
            Vec2::new(g.size().x + 14., row.height()),
        );
        let resp = ui.interact(r, ui.make_persistent_id("scope"), Sense::click());
        let color = if resp.hovered() { p.accent_hi } else { p.text };
        ui.painter().galley(
            Pos2::new(r.left(), row.center().y - g.size().y / 2.),
            g,
            color,
        );
        widgets::chevron(
            ui.painter(),
            Pos2::new(r.right() - 5., row.center().y + 1.),
            true,
            color,
        );
        if resp.hovered() {
            ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
        }
        let mut pick: Option<Option<usize>> = None;
        let mut plate_pick = false;
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(220.);
            if ui.selectable_label(true, "All objects").clicked() {
                pick = Some(None);
                ui.close();
            }
            let own = self.plates.current().overrides.len();
            let plate = if own == 0 {
                "This plate".to_string()
            } else {
                format!(
                    "This plate ({own} own setting{})",
                    if own == 1 { "" } else { "s" }
                )
            };
            if ui
                .selectable_label(false, plate)
                .on_hover_text(
                    "Settings only this plate prints with, as OrcaSlicer's plate settings",
                )
                .clicked()
            {
                plate_pick = true;
                ui.close();
            }
            if !objects.is_empty() {
                ui.separator();
                ui.weak("Overrides for one object");
            }
            for (i, n) in objects.iter().enumerate() {
                if ui.selectable_label(false, n).clicked() {
                    pick = Some(Some(i));
                    ui.close();
                }
            }
        });
        if plate_pick {
            self.editor.plate_mode = true;
            self.editor.object_mode = false;
        }
        match pick {
            Some(None) => {
                self.editor.object_mode = false;
                self.editor.plate_mode = false;
            }
            Some(Some(i)) => {
                self.selected = Some(i);
                self.editor.object_mode = true;
                self.editor.plate_mode = false;
            }
            None => {}
        }
    }

    /// How many rows the search would show (for the "N results" annotation).
    fn search_result_count(&self) -> usize {
        let Some(config) = self.inspector_config() else {
            return 0;
        };
        let sections = self.sections();
        let ctx = |r: &RowDef| FieldContext {
            config,
            overlay: self.overlays.get(r.target),
            preset_overrides: None,
            tool: tool_of(r.target),
            advanced: true,
            search: &self.editor.search,
            id: "count",
            force: true,
            inherit: None,
        };
        sections
            .iter()
            .flat_map(|s| s.groups.iter().chain(s.more.iter()))
            .flat_map(|g| {
                let keys: Vec<&str> = g.rows.iter().map(|r| r.key).collect();
                g.rows.iter().map(move |r| (r, keys.clone()))
            })
            .map(|(r, group_keys)| {
                let c = ctx(r);
                let own = usize::from(c.visible(r.key));
                let deps = if settings::dependents_active(r.key, config) {
                    settings::dependents(r.key)
                        .iter()
                        .filter(|k| {
                            !group_keys.contains(k)
                                && c.visible(k)
                                && crate::brim_ears::option_shown(k, config)
                        })
                        .count()
                } else {
                    0
                };
                own + deps
            })
            .sum()
    }

    /// The section definitions: Essentials, then the Orca pages plus cooling.
    pub(super) fn sections(&self) -> Vec<TopicDef> {
        let mut out = Vec::new();
        let curated = GroupDef {
            name: String::new(),
            id: String::new(),
            rows: settings::ESSENTIALS_CURATED
                .iter()
                .map(|(k, label)| RowDef {
                    label: label.to_string(),
                    key: k,
                    target: Target::Print,
                })
                .collect(),
        };
        let more = settings::ESSENTIALS_MORE
            .iter()
            .map(|(group, keys)| GroupDef {
                name: group.to_string(),
                id: group.to_string(),
                rows: keys
                    .iter()
                    .map(|k| RowDef {
                        label: settings::label(k),
                        key: k,
                        target: Target::Print,
                    })
                    .collect(),
            })
            .collect();
        out.push(TopicDef {
            name: "Essentials",
            groups: vec![curated],
            more,
        });
        let tools = self.filament_count();
        let mut pages: Vec<TopicDef> = settings::pages(Tab::Print)
            .iter()
            .filter(|page| page.name != "Multimaterial" || tools > 1)
            // Textures can be switched off in Settings › Features.
            .filter(|page| page.name != "Texture" || self.prefs.features.textures)
            .map(|page| {
                let groups = page
                    .groups
                    .iter()
                    // Brick layers: hidden unless turned on by hand in mica.toml.
                    .filter(|g| {
                        g.name != crate::brick_layers::GROUP
                            || self.prefs.features.brick_layers_enabled()
                    })
                    .map(|g| GroupDef {
                        name: g.name.clone(),
                        id: g.name.clone(),
                        rows: g
                            .lines
                            .iter()
                            .flat_map(|l| {
                                l.keys.iter().map(move |k| RowDef {
                                    label: if l.label.is_empty() || l.keys.len() == 1 {
                                        settings::label(k)
                                    } else {
                                        format!("{} · {}", l.label, settings::label(k))
                                    },
                                    key: k,
                                    target: Target::Print,
                                })
                            })
                            .collect(),
                    })
                    .collect();
                let name: &'static str = match page.name.as_str() {
                    "Quality" => "Quality",
                    "Strength" => "Strength",
                    "Speed" => "Speed",
                    "Support" => "Support",
                    "Multimaterial" => "Multimaterial",
                    "Texture" => "Texture",
                    _ => "Advanced",
                };
                TopicDef {
                    name,
                    groups,
                    more: vec![],
                }
            })
            .collect();
        // Cooling & temperatures (per tool) after Support: the tools the current plate prints
        // with first; the others after them, folded (UX C10).
        let mut cooling = Vec::new();
        let used = self.plate_filaments(self.plates.current, true);
        let unused = |t: usize| tools > 1 && !used.is_empty() && !used.contains(&t);
        let mut order: Vec<usize> = (0..tools).collect();
        order.sort_by_key(|&t| unused(t));
        for tool in order {
            let suffix = if tools > 1 {
                format!(
                    " · tool {} · {}{}",
                    tool + 1,
                    preset_names::display_name(&self.profiles.filaments[tool]),
                    if unused(tool) {
                        " · not on this plate"
                    } else {
                        ""
                    }
                )
            } else {
                String::new()
            };
            let tool_id = if tools > 1 {
                format!(
                    " · tool {}{}",
                    tool + 1,
                    if unused(tool) {
                        super::topics::UNUSED_TOOL
                    } else {
                        ""
                    }
                )
            } else {
                String::new()
            };
            cooling.push(GroupDef {
                name: format!("Temperatures{suffix}"),
                id: format!("Temperatures{tool_id}"),
                rows: settings::ESSENTIAL_FILAMENT
                    .iter()
                    .map(|k| RowDef {
                        label: match *k {
                            "first_layer_temperature" => "Nozzle, first layer".into(),
                            "temperature" => "Nozzle, other layers".into(),
                            "first_layer_bed_temperature" => "Bed, first layer".into(),
                            "bed_temperature" => "Bed, other layers".into(),
                            _ => settings::label(k),
                        },
                        key: k,
                        target: Target::Filament(tool),
                    })
                    .collect(),
            });
            cooling.push(GroupDef {
                name: format!("Cooling{suffix}"),
                id: format!("Cooling{tool_id}"),
                rows: settings::COOLING
                    .iter()
                    .map(|k| RowDef {
                        label: match *k {
                            "min_fan_speed" => "Fan, minimum".into(),
                            "max_fan_speed" => "Fan, maximum".into(),
                            "bridge_fan_speed" => "Fan on bridges".into(),
                            "disable_fan_first_layers" => "No fan for the first".into(),
                            "slowdown_below_layer_time" => "Slow down below layer time".into(),
                            _ => settings::label(k),
                        },
                        key: k,
                        target: Target::Filament(tool),
                    })
                    .collect(),
            });
        }
        let at = pages
            .iter()
            .position(|s| s.name == "Multimaterial" || s.name == "Advanced")
            .unwrap_or(pages.len());
        pages.insert(
            at,
            TopicDef {
                name: "Cooling & temperatures",
                groups: cooling,
                more: vec![],
            },
        );
        out.extend(pages);
        out
    }
}

/// `15 %`, `2 loops`, `aligned`: a raw setting value for the "Plate: …" line.
pub(crate) fn pretty_value(key: &str, raw: &str) -> String {
    let unit = settings::text()
        .get(key)
        .map(|t| editor::unit_for(key, &t.unit))
        .unwrap_or("");
    let v = raw.trim();
    if let Some(pct) = v.strip_suffix('%') {
        return format!("{} %", pct.trim());
    }
    if v.parse::<f64>().is_ok() {
        return if unit.is_empty() {
            v.to_string()
        } else {
            format!("{v} {unit}")
        };
    }
    settings::text()
        .get(key)
        .and_then(|t| t.enums.iter().find(|(val, _)| val == v))
        .map_or(v.to_string(), |(_, l)| l.clone())
}

pub(super) fn dashed_rect(painter: &egui::Painter, r: Rect, radius: f32, stroke: Stroke) {
    let _ = radius;
    for (a, b) in [
        (r.left_top(), r.right_top()),
        (r.right_top(), r.right_bottom()),
        (r.right_bottom(), r.left_bottom()),
        (r.left_bottom(), r.left_top()),
    ] {
        painter.add(egui::Shape::dashed_line(&[a, b], stroke, 4., 4.));
    }
}

/// A printer in the printer card's menu, as the card shows it: the model on the left, its
/// variant (nozzle) muted on the right; the preset name and vendor in the tooltip.
fn printer_row(
    ui: &mut egui::Ui,
    name: &str,
    vendor: &str,
    selected: bool,
    w: f32,
) -> egui::Response {
    let p = theme::of(ui);
    let (model, variant) = split_printer_name(name);
    let w = w.max(160.);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 24.), Sense::click());
    if selected || r.hovered() {
        ui.painter()
            .rect_filled(rect, 4., if selected { p.accent_surface } else { p.hover });
    }
    let g = ui
        .painter()
        .layout_no_wrap(variant.clone(), theme::sans(12.), p.muted);
    let vw = g.size().x;
    ui.painter().galley(
        Pos2::new(rect.right() - 6. - vw, rect.center().y - g.size().y / 2.),
        g,
        p.muted,
    );
    let mut job = egui::text::LayoutJob::simple_singleline(model, theme::sans(13.), p.text);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 12. - vw - 12.);
    let g = ui.painter().layout_job(job);
    ui.painter().galley(
        Pos2::new(rect.left() + 6., rect.center().y - g.size().y / 2.),
        g,
        p.text,
    );
    r.on_hover_text(format!("{name}\n{vendor}"))
}

/// One of the project's values in the card's list: `T2 Nozzle temperature  225 (profile 215)`.
fn difference_row(ui: &mut egui::Ui, d: &mica_profiles::project::Difference, p: &theme::Palette) {
    let short = |t: &str| {
        let one_line = t.replace('\n', " ⏎ ");
        if one_line.chars().count() > 40 {
            format!("{}…", one_line.chars().take(40).collect::<String>())
        } else {
            one_line
        }
    };
    let name = match d.tool {
        Some(t) => format!("T{} {}", t + 1, crate::settings::label(&d.key)),
        None => crate::settings::label(&d.key),
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        ui.label(
            egui::RichText::new(name)
                .font(theme::sans(11.))
                .color(p.text),
        )
        .on_hover_text(&d.key);
        ui.label(
            egui::RichText::new(short(&d.project))
                .font(theme::sans(11.))
                .color(p.label),
        )
        .on_hover_text(&d.project);
        ui.label(
            egui::RichText::new(format!(
                "(profile {})",
                d.preset.as_deref().map_or_else(|| "—".to_string(), short)
            ))
            .font(theme::sans(11.))
            .color(p.muted),
        );
    });
}

pub(super) fn tool_of(target: Target) -> usize {
    match target {
        Target::Filament(t) => t,
        _ => 0,
    }
}

/// Collapsible section header (34 px): chevron, semibold title, muted summary on the right,
/// a 1 px rule above.
pub(super) fn section_header(
    ui: &mut egui::Ui,
    name: &str,
    open: bool,
    summary: &str,
    rule: bool,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), SECTION_H), Sense::click());
    paint_section_header(ui, rect, name, open, summary, response.hovered(), rule);
    if response.hovered() {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
    }
    response
}

fn paint_section_header(
    ui: &egui::Ui,
    rect: Rect,
    name: &str,
    open: bool,
    summary: &str,
    hovered: bool,
    rule: bool,
) {
    let p = theme::of(ui);
    let painter = ui.painter();
    if rule {
        painter.line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(1., p.border),
        );
    }
    let color = if hovered { p.accent_hi } else { p.text };
    widgets::chevron(
        painter,
        Pos2::new(rect.left() + 16. + 6., rect.center().y),
        open,
        p.label,
    );
    let title = painter.layout_no_wrap(name.to_string(), theme::semibold(13.), color);
    let title_pos = Pos2::new(
        rect.left() + 16. + 12. + 8.,
        rect.center().y - title.size().y / 2.,
    );
    let title_w = title.size().x;
    painter.galley(title_pos, title, color);
    if !summary.is_empty() {
        let left = title_pos.x + title_w + 12.;
        let galley = painter.layout_no_wrap(summary.to_string(), theme::sans(12.), p.muted);
        let x = (rect.right() - MARGIN - galley.size().x).max(left);
        let clip = Rect::from_min_max(
            Pos2::new(left, rect.top()),
            Pos2::new(rect.right() - MARGIN, rect.bottom()),
        );
        painter.with_clip_rect(clip).galley(
            Pos2::new(x, rect.center().y - galley.size().y / 2.),
            galley,
            p.muted,
        );
    }
}

/// One line that says what a collapsed section currently does.
pub fn section_summary(name: &str, c: &Config) -> String {
    let f = |k: &str| c.float(k).unwrap_or(0.);
    let i = |k: &str| c.int(k).unwrap_or(0);
    let e = |k: &str| {
        let v = c.string(k).unwrap_or("");
        settings::text()
            .get(k)
            .and_then(|t| t.enums.iter().find(|(val, _)| val == v))
            .map_or(v.to_string(), |(_, l)| l.clone())
    };
    match name {
        "Essentials" => format!(
            "{:.2} mm · {} walls · {:.0} %",
            f("layer_height"),
            i("perimeters"),
            f("fill_density"),
        ),
        "Quality" => format!(
            "{} walls · {} seam",
            e("perimeter_generator"),
            e("seam_position").to_lowercase()
        ),
        "Strength" => format!(
            "{} walls · {:.0} % {}",
            i("perimeters"),
            f("fill_density"),
            e("fill_pattern").to_lowercase()
        ),
        "Speed" => format!("{:.0} mm/s outer wall", f("external_perimeter_speed")),
        "Support" => {
            if c.bool("support_material") != Some(true) {
                "Off".into()
            } else if c.bool("support_material_auto") == Some(false) {
                "Enforcers only".into()
            } else {
                format!(
                    "{} · {}{}",
                    if c.bool("support_material_buildplate_only") == Some(true) {
                        "Build plate only"
                    } else {
                        "Everywhere"
                    },
                    e("support_material_style").to_lowercase(),
                    if i("raft_layers") > 0 { " · raft" } else { "" }
                )
            }
        }
        "Cooling & temperatures" => format!(
            "{:.0} °C · {:.0} °C bed",
            c.float_at("temperature", 0).unwrap_or(0.),
            c.float_at("bed_temperature", 0).unwrap_or(0.)
        ),
        "Multimaterial" => {
            if c.bool("wipe_tower") == Some(true) {
                "Prime tower on".into()
            } else {
                "Prime tower off".into()
            }
        }
        _ => {
            let brim = if c.string("brim_type") == Some("no_brim") || f("brim_width") <= 0. {
                "no brim".to_string()
            } else {
                format!("{:.0} mm brim", f("brim_width"))
            };
            format!("{brim} · {} skirt loops · G-code output", i("skirts"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summaries() {
        let mut c = Config::defaults();
        c.set_raw("layer_height", "0.2").unwrap();
        c.set_raw("perimeters", "2").unwrap();
        c.set_raw("fill_density", "15%").unwrap();
        c.set_raw("fill_pattern", "grid").unwrap();
        c.set_raw("support_material", "1").unwrap();
        c.set_raw("support_material_auto", "0").unwrap();
        c.set_raw("perimeter_generator", "arachne").unwrap();
        c.set_raw("seam_position", "aligned").unwrap();
        assert_eq!(
            section_summary("Essentials", &c),
            "0.20 mm · 2 walls · 15 %"
        );
        assert_eq!(
            section_summary("Quality", &c),
            "Arachne walls · aligned seam"
        );
        assert_eq!(section_summary("Strength", &c), "2 walls · 15 % grid");
        assert_eq!(section_summary("Support", &c), "Enforcers only");
        c.set_raw("support_material_auto", "1").unwrap();
        assert!(section_summary("Support", &c).starts_with("Everywhere"));
        c.set_raw("brim_type", "no_brim").unwrap();
        assert!(section_summary("Advanced", &c).starts_with("no brim"));
        c.set_raw("temperature", "215").unwrap();
        c.set_raw("bed_temperature", "60").unwrap();
        assert_eq!(
            section_summary("Cooling & temperatures", &c),
            "215 °C · 60 °C bed"
        );
    }
    #[test]
    fn names_split_like_the_mockup() {
        assert_eq!(
            split_printer_name("Prusa CORE One HF0.4 nozzle"),
            ("Prusa CORE One".into(), "HF 0.4".into())
        );
        assert_eq!(
            split_printer_name("Original Prusa XL - 5T Input Shaper 0.4 nozzle"),
            ("Original Prusa XL - 5T Input Shaper".into(), "0.4".into())
        );
        assert_eq!(
            split_printer_name("Snapmaker U1 (0.4 nozzle)"),
            ("Snapmaker U1".into(), "0.4".into())
        );
        assert_eq!(pretty_value("fill_density", "15%"), "15 %");
        assert_eq!(pretty_value("perimeters", "2"), "2 loops");
        assert_eq!(pretty_value("seam_position", "aligned"), "Aligned");
    }
}

/// What a printer-swatch popover asks the card to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PopoverAction {
    UseColour,
    UseFilament,
    Ignore,
    Close,
}

/// The printer's swatch beside the project's in a Filament row: smaller, with a dot when
/// the loaded filament differs (amber for another type, the accent for another color).
fn printer_swatch(
    ui: &mut egui::Ui,
    f: &super::sync::PrinterFilament,
    open: bool,
) -> egui::Response {
    let p = theme::of(ui);
    let differs = f.differs();
    // Room for the dot on every row, so the preset names line up.
    let w = 22.;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(w, 16.), Sense::click());
    let sq = Rect::from_center_size(
        Pos2::new(rect.left() + 6., rect.center().y),
        Vec2::splat(11.),
    );
    match f.loaded_colour {
        Some(c) => {
            ui.painter()
                .rect_filled(sq, 2.5, egui::Color32::from_rgb(c[0], c[1], c[2]));
            ui.painter().rect_stroke(
                sq,
                2.5,
                Stroke::new(
                    1.,
                    if response.hovered() || open {
                        p.text
                    } else {
                        p.border_raised
                    },
                ),
                egui::StrokeKind::Inside,
            );
        }
        None => {
            ui.painter()
                .rect_stroke(sq, 2.5, Stroke::new(1., p.muted), egui::StrokeKind::Inside);
        }
    }
    if differs {
        let colour = if f.type_differs {
            p.warn_text
        } else {
            p.accent_bright
        };
        ui.painter()
            .circle_filled(Pos2::new(rect.right() - 3.5, rect.top() + 4.), 3.5, colour);
    }
    if response.hovered() {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
    }
    response.on_hover_text(f.tooltip())
}

/// The popover's content: the differences in words and the choices.
fn difference_popover(
    ui: &mut egui::Ui,
    f: &super::sync::PrinterFilament,
) -> Option<PopoverAction> {
    let p = theme::of(ui);
    let mut action = None;
    ui.spacing_mut().item_spacing.y = 6.;
    let lines = f.lines();
    if lines.is_empty() {
        ui.label(
            egui::RichText::new(if f.ignored {
                "Difference ignored until the loaded filament changes"
            } else {
                "The printer has the project's filament loaded"
            })
            .font(theme::sans(12.5))
            .color(p.text),
        );
    }
    for l in &lines {
        ui.label(egui::RichText::new(l).font(theme::sans(12.5)).color(p.text));
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.;
        if f.type_differs && !f.ignored {
            if widgets::primary_button(ui, "Use printer's filament", true).clicked() {
                action = Some(PopoverAction::UseFilament);
            }
        } else if f.colour_differs
            && !f.ignored
            && widgets::primary_button(ui, "Use printer's color", true).clicked()
        {
            action = Some(PopoverAction::UseColour);
        }
        if f.differs() {
            if widgets::button(ui, "Ignore", true)
                .on_hover_text("Until the printer reports other filament in this slot")
                .clicked()
            {
                action = Some(PopoverAction::Ignore);
            }
        } else if widgets::button(ui, "Close", true).clicked() {
            action = Some(PopoverAction::Close);
        }
    });
    action
}
