// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/slic3r/GUI/MainFrame.cpp
// Source: bambustudio@23a3375893 src/slic3r/GUI/BBLTopbar.cpp
// Changes: Studio title tools, workflow tabs and split actions connected to Mica operations.

//! Project and window controls above the workflow tabs and plate actions.

use super::{duration, widgets};
use crate::app::App;
use crate::keymap::Act;
use crate::theme;
use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2};

/// Width of the slicing progress read-out in the header, independent of the stage name.
const PROGRESS_WIDTH: f32 = 260.;

pub const HEADER_H: f32 = 71.;

type Artwork = (&'static str, &'static [u8]);

macro_rules! artwork {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("../../assets/studio-ui/", $name, ".svg")).as_slice(),
        )
    };
}

impl App {
    pub(crate) fn topbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = theme::of(ui);
        egui::Panel::top("header")
            .exact_size(HEADER_H)
            .show_separator_line(false)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(p.header))
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let title = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 28.));
                self.title_bar(ui, title);

                let nav = Rect::from_min_max(Pos2::new(rect.left(), title.bottom()), rect.max);
                ui.painter()
                    .rect_filled(nav, 0., egui::Color32::from_rgb(59, 68, 70));
                let nav_end = self.mode_switch(ui, nav);
                let right = Rect::from_min_max(
                    Pos2::new(nav_end, nav.top()),
                    Pos2::new(nav.right() - 4., nav.bottom()),
                );
                let cluster = ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(right)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 8.;
                        let can_print = self.finished().is_some() && !self.busy();
                        let all = self.can_export_all();
                        let studio = self
                            .gcode
                            .as_ref()
                            .and_then(|d| d.bed.as_ref())
                            .unwrap_or(&self.bed)
                            .is_bambu();
                        let (print, options) =
                            widgets::split_button(ui, "Print plate", can_print, studio);
                        if print
                            .on_hover_text(if can_print {
                                "Send the sliced plate to a printer".into()
                            } else {
                                self.blocked_reason(self.busy())
                            })
                            .clicked()
                            && can_print
                        {
                            self.open_print_dialog();
                        }
                        probe(ui, "export menu", options.rect);
                        open_requested(ui, "export menu", &options);
                        egui::Popup::menu(&options).show(|ui| {
                            if menu_item(ui, "Print plate…", None, can_print) {
                                self.open_print_dialog();
                            }
                            let doc = self.viewing_gcode();
                            if menu_item(
                                ui,
                                if doc {
                                    "Save copy…"
                                } else {
                                    "Export plate…"
                                },
                                Some(Act::ExportGcode),
                                can_print,
                            ) {
                                self.export(&ctx);
                            }
                            if !doc
                                && self.plates.len() > 1
                                && menu_item(ui, "Export all plates…", None, all)
                            {
                                self.export_all_dialog(&ctx);
                            }
                        });
                        self.readout(ui, &ctx, studio);
                    },
                );
                crate::tour::anchor(ui, crate::tour::Anchor::SliceExport, cluster.response.rect);
            });
    }

    fn title_bar(&mut self, ui: &mut egui::Ui, title: Rect) {
        let painter = ui.painter();
        painter.rect_filled(title, 0., egui::Color32::BLACK);
        painter.rect_filled(title.shrink(1.), 0., egui::Color32::from_rgb(38, 46, 48));
        let ctx = ui.ctx().clone();
        let mut left = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(title.shrink2(Vec2::new(8., 0.)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        left.spacing_mut().item_spacing.x = 0.;
        let file = title_button(&mut left, 56., artwork!("topbar_file"), Some("File"), true)
            .on_hover_text("File");
        left.add_space(5.);
        let more = title_button(&mut left, 26., artwork!("topbar_dropdown"), None, true)
            .on_hover_text("Application menus");
        self.menu_bar(&mut left, &file, &more);

        left.add_space(9.);
        let (divider, _) = left.allocate_exact_size(Vec2::new(1., 18.), Sense::hover());
        left.painter()
            .rect_filled(divider, 0., egui::Color32::from_gray(174));
        left.add_space(19.);
        for (act, tip, on, off) in [
            (
                Act::Save,
                "Save project",
                artwork!("topbar_save"),
                artwork!("topbar_save_inactive"),
            ),
            (
                Act::Undo,
                "Undo",
                artwork!("topbar_undo"),
                artwork!("topbar_undo_inactive"),
            ),
            (
                Act::Redo,
                "Redo",
                artwork!("topbar_redo"),
                artwork!("topbar_redo_inactive"),
            ),
        ] {
            let action = crate::menu::Action::Act(act);
            let state = self.menu_state(action, false);
            let icon = if state.enabled { on } else { off };
            let tip = state.label.as_deref().unwrap_or(tip);
            if title_button(&mut left, 26., icon, None, state.enabled)
                .on_hover_text(tip)
                .clicked()
            {
                self.run_menu(action, &ctx);
            }
            left.add_space(10.);
        }

        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(title.shrink2(Vec2::new(2., 0.)))
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        right.spacing_mut().item_spacing.x = 0.;
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        for (icon, tip, cmd) in [
            (
                artwork!("topbar_close"),
                "Close window",
                egui::ViewportCommand::Close,
            ),
            (
                if maximized {
                    artwork!("topbar_win")
                } else {
                    artwork!("topbar_max")
                },
                if maximized {
                    "Restore window"
                } else {
                    "Maximize window"
                },
                egui::ViewportCommand::Maximized(!maximized),
            ),
            (
                artwork!("topbar_min"),
                "Minimize window",
                egui::ViewportCommand::Minimized(true),
            ),
        ] {
            if title_button(&mut right, 30., icon, None, true)
                .on_hover_text(tip)
                .clicked()
            {
                ctx.send_viewport_cmd(cmd);
            }
        }

        let room = Rect::from_min_max(
            Pos2::new(left.cursor().left(), title.top()),
            Pos2::new(right.cursor().right(), title.bottom()),
        );
        let response = ui.interact(
            room,
            ui.scope_id().with("window title"),
            Sense::click_and_drag(),
        );
        if response.double_clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        } else if response.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let title_text = if let Some(doc) = &self.gcode {
            Some((format!("{} · read-only", doc.name), &doc.path))
        } else {
            self.document.path.as_ref().map(|path| {
                let name = self.document_name();
                let text = if self.is_modified() {
                    format!("* {name}")
                } else {
                    name
                };
                (text, path)
            })
        };
        if let Some((text, path)) = title_text {
            let mut job = egui::text::LayoutJob::simple_singleline(
                text,
                theme::sans(14.),
                egui::Color32::WHITE,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(room.width().max(0.));
            let galley = ui.painter().layout_job(job);
            let x = (title.center().x - galley.size().x * 0.5).clamp(
                room.left(),
                (room.right() - galley.size().x).max(room.left()),
            );
            let pos = Pos2::new(x, room.center().y - galley.size().y * 0.5);
            ui.painter().galley(pos, galley, egui::Color32::WHITE);
            response.on_hover_text(path.display().to_string());
        }
    }

    /// Why Export and Print are disabled: the current plate's failed slice, a running job, or
    /// no slice yet.
    pub(crate) fn blocked_reason(&self, busy: bool) -> String {
        if busy {
            return "Wait for the current job to finish".into();
        }
        if let Some(none) = self.no_printer() {
            return none.reason();
        }
        if let Err(issue) = &self.config {
            return issue.clone();
        }
        match &self.plates.current().slice_error {
            Some(e) => format!("Can't export or print: {}", e.message),
            None => "Slice the plate first".into(),
        }
    }

    /// One split control for the current plate and the whole project.
    fn slice_button(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        can_slice: bool,
        fresh: bool,
        hover: &str,
    ) {
        let can_all = self
            .menu_state(crate::menu::Action::Act(Act::SliceAll), false)
            .enabled;
        let needs_slice = can_slice && !fresh;
        let (main, menu) = widgets::split_button(ui, "Slice plate", needs_slice, false);
        probe(ui, "slice menu", menu.rect);
        open_requested(ui, "slice menu", &menu);
        if main
            .on_hover_text(hover)
            .on_disabled_hover_text(hover)
            .clicked()
            && needs_slice
        {
            self.slice_current(ctx);
        }
        egui::Popup::menu(&menu).show(|ui| {
            if menu_item(ui, "Slice plate", Some(Act::Slice), can_slice) {
                self.slice_current(ctx);
            }
            if menu_item(ui, "Slice all plates", Some(Act::SliceAll), can_all) {
                self.slice_all(ctx);
            }
        });
    }

    /// Studio's arrow selects what the adjacent button will slice. It never starts a job.
    fn studio_slice_button(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let all = self.studio_slice_all;
        let label = if all { "Slice all" } else { "Slice plate" };
        let empty = self.plates.current().objects.is_empty();
        let enabled = !self.viewing_gcode()
            && !self.busy()
            && self.config.is_ok()
            && (all || !self.slice_button_up_to_date(ctx));
        let (main, menu) = widgets::split_button(ui, label, enabled, true);
        probe(ui, "slice action", main.rect);
        probe(ui, "slice menu", menu.rect);
        open_requested(ui, "slice menu", &menu);
        if main.clicked() && enabled {
            if all {
                self.slice_all(ctx);
            } else if !empty {
                self.slice_current(ctx);
            }
            // Studio selects Preview as soon as the command is accepted, even when the
            // empty plate has no toolpaths. A refused worker start keeps its error in Prepare.
            if empty || self.busy() || self.finished().is_some() {
                self.preview = true;
                self.preview_side.hold = true;
            }
        }
        egui::Popup::menu(&menu).show(|ui| {
            if menu_item(ui, "Slice all", None, true) {
                self.studio_slice_all = true;
            }
            if menu_item(ui, "Slice plate", None, true) {
                self.studio_slice_all = false;
            }
        });
    }

    /// Replaces Slice with progress and Cancel while a worker is running.
    fn readout(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, studio: bool) {
        let p = theme::of(ui);
        if self.gcode_progress(ui) {
            return;
        }
        if studio && self.viewing_gcode() {
            self.studio_slice_button(ui, ctx);
            return;
        }
        if let Some(doc) = &self.gcode {
            let s = &doc.finished.summary;
            // A file without its filament's density gives no weight: its length instead.
            let amount = if s.grams > 0. {
                format!("{:.1} g", s.grams)
            } else {
                format!("{:.2} m", s.filament_mm / 1000.)
            };
            ui.label(
                egui::RichText::new(format!("{} · {amount}", short_duration(s.time_s)))
                    .font(theme::mono(12.))
                    .color(p.muted_alt),
            )
            .on_hover_text(format!(
                "{} · {:.2} m of filament (from the file)",
                duration(s.time_s),
                s.filament_mm / 1000.
            ));
            return;
        }
        if self.worker.is_some() {
            if widgets::button(ui, "Cancel", true).clicked() {
                self.cancel_slice();
            }
            // The stage and its own percentage, with the whole job as a thin bar under it.
            let text = crate::worker::Progress {
                overall: self.progress,
                stage: self.progress_stage.clone(),
                fraction: self.progress_fraction,
                detail: String::new(),
            }
            .header();
            // A fixed-size slot so the bar doesn't jump with the stage name: the stage on the
            // left (without its own percentage), the whole job's percentage on the right.
            let stage = match text.rsplit_once(' ') {
                Some((head, "%")) => head.rsplit_once(' ').map_or(head, |(h, _)| h).to_string(),
                _ => text.clone(),
            };
            // Slice all: which plate of how many.
            let batch = self.batch_position();
            let stage = match batch {
                Some((k, n)) => format!("Slicing plate {k} of {n} · {stage}"),
                None => stage,
            };
            let (slot, response) =
                ui.allocate_exact_size(Vec2::new(PROGRESS_WIDTH, 22.), egui::Sense::hover());
            let font = theme::mono(12.);
            let percent = format!("{:.0} %", self.progress.clamp(0., 1.) * 100.);
            let percent_galley = ui
                .painter()
                .layout_no_wrap(percent, font.clone(), p.muted_alt);
            let stage_width = slot.width() - percent_galley.size().x - 8.;
            let mut stage_job = egui::text::LayoutJob::simple_singleline(stage, font, p.muted_alt);
            stage_job.wrap = egui::text::TextWrapping::truncate_at_width(stage_width);
            let stage_galley = ui.painter().layout_job(stage_job);
            ui.painter()
                .galley(slot.left_top(), stage_galley, p.muted_alt);
            ui.painter().galley(
                Pos2::new(slot.right() - percent_galley.size().x, slot.top()),
                percent_galley,
                p.muted_alt,
            );
            let label = response;
            let bar = Rect::from_min_size(
                Pos2::new(slot.left(), slot.bottom() - 2.),
                Vec2::new(slot.width(), 3.),
            );
            ui.painter().rect_filled(bar, 1.5, p.field_border);
            ui.painter().rect_filled(
                Rect::from_min_size(
                    bar.min,
                    Vec2::new(bar.width() * self.progress.clamp(0., 1.), bar.height()),
                ),
                1.5,
                p.accent,
            );
            let plate = self
                .worker
                .as_ref()
                .and_then(|(id, _)| self.plates.index_of(*id))
                .map(|i| self.plates.plate(i).name.clone())
                .unwrap_or_default();
            label.on_hover_text(match batch {
                Some((k, n)) => format!(
                    "Slicing all plates: {plate} ({k} of {n}) · {:.0} % of this plate · {}\nCancel stops the remaining plates too.",
                    self.progress * 100.,
                    self.status
                ),
                None => format!(
                    "{:.0} % of the whole job · {}",
                    self.progress * 100.,
                    self.status
                ),
            });
            return;
        }
        if self.stopping.is_some() {
            let text = if self.pending_slice.is_some() {
                "Canceling… then slicing again"
            } else {
                "Canceling…"
            };
            ui.label(
                egui::RichText::new(text)
                    .font(theme::mono(12.))
                    .color(p.muted),
            );
            return;
        }
        let can_slice =
            !self.busy() && self.config.is_ok() && !self.plates.current().objects.is_empty();
        if studio {
            self.studio_slice_button(ui, ctx);
        } else {
            let fresh = self.slice_button_up_to_date(ctx);
            let hint = if let Some(none) = self.no_printer() {
                none.reason()
            } else if let Err(issue) = &self.config {
                issue.clone()
            } else if let Some(finished) = self.finished().filter(|_| fresh) {
                format!(
                    "Plate sliced · {} · {:.1} g. Use the arrow menu or {} to slice again.",
                    short_duration(finished.summary.time_s),
                    finished.summary.grams,
                    crate::keymap::shortcut_text(Act::Slice)
                )
            } else if can_slice {
                format!(
                    "Slice the current plate ({})",
                    crate::keymap::shortcut_text(Act::Slice)
                )
            } else {
                "Add a model to slice this plate".to_owned()
            };
            self.slice_button(ui, ctx, can_slice, fresh, &hint);
        }
        if let Some(error) = &self.plates.current().slice_error {
            if failed_pill(ui, &format!("Slice failed: {}", error.short))
                .on_hover_text(&error.message)
                .clicked()
            {
                self.focus_slice_error();
            }
            return;
        }
        // Outdated: the previous totals stay readable but muted, with a note.
        if self.finished().is_none()
            && can_slice
            && let Some(prev) = &self.plates.current().previous
        {
            ui.label(
                egui::RichText::new(format!(
                    "{} · {:.1} g · changed, slice again",
                    short_duration(prev.time_s),
                    prev.grams
                ))
                .font(theme::mono(12.))
                .color(p.muted.gamma_multiply(0.8)),
            )
            .on_hover_text("Totals of the last slice; the plate has changed since");
        }
    }

    /// Color-only edits keep the old toolpath in Preview. Compare the slice inputs when the
    /// plate, configuration or worker result changes, rather than hashing geometry on each frame.
    fn slice_button_up_to_date(&self, ctx: &egui::Context) -> bool {
        let plate = self.plates.current();
        let Some(finished) = &plate.finished else {
            return false;
        };
        let key = (
            plate.id,
            plate.epoch,
            self.config_generation,
            std::sync::Arc::as_ptr(&finished.preview) as usize,
        );
        let id = egui::Id::unique("slice button freshness");
        if let Some((old, fresh)) = ctx.data(|d| d.get_temp::<((u64, u64, u64, usize), bool)>(id))
            && key == old
        {
            return fresh;
        }
        let fresh = self.up_to_date(self.plates.current);
        ctx.data_mut(|d| d.insert_temp(id, (key, fresh)));
        fresh
    }

    /// The Studio workflow tabs, from Home to Filament Manager.
    fn mode_switch(&mut self, ui: &mut egui::Ui, nav: Rect) -> f32 {
        const LABELS: [&str; 7] = [
            "Prepare",
            "Preview",
            "Device",
            "",
            "Project",
            "Calibration",
            "Filament Manager",
        ];
        /// The order the segments are drawn in (indices into `LABELS`).
        const ORDER: [usize; 7] = [3, 0, 1, 2, 4, 5, 6];
        let p = theme::of(ui);
        let font = theme::sans(15.5);
        let full_widths: [f32; 7] = [163., 163., 163., 48., 163., 163., 163.];
        let action_width = if self.worker.is_some() {
            PROGRESS_WIDTH + 220.
        } else {
            286.
        };
        let available = (nav.width() - action_width).max(7. * 30.);
        let scale = (available / full_widths.iter().sum::<f32>()).min(1.);
        let icons_only = scale < 0.66;
        let widths = full_widths.map(|w| if icons_only { 33. } else { w * scale });
        let outer = Rect::from_min_size(nav.min, Vec2::new(widths.iter().sum(), nav.height()));
        crate::tour::anchor(ui, crate::tour::Anchor::Tabs, outer);
        let mut x = outer.left();
        let can_preview = self.finished().is_some();
        let studio = self.bed.is_bambu();
        // Preview of an unsliced plate slices it first (as PrusaSlicer and Orca do).
        let can_slice =
            !self.busy() && self.config.is_ok() && !self.plates.current().objects.is_empty();
        // An opened G-code file has no Prepare: closing it returns to the plate.
        let doc = self.viewing_gcode();
        let ctx = ui.ctx().clone();
        // Jobs running on the printers Mica watches: a dot on the Machine tab.
        let running: Vec<String> = self
            .printers
            .running()
            .into_iter()
            .map(|(name, s)| {
                let mut line = format!("{name} printing");
                if let Some(j) = &s.job_name {
                    line.push_str(&format!(" {j}"));
                }
                if let Some(p) = s.progress {
                    line.push_str(&format!(" · {p:.0} %"));
                }
                if let Some(l) = s.remaining.filter(|l| *l > 0.) {
                    line.push_str(&format!(
                        " · {} left",
                        crate::preview::stats::format_time(l)
                    ));
                }
                line
            })
            .collect();
        let current = if self.library.shown {
            3
        } else if self.machine {
            2
        } else if self.previewing() {
            1
        } else {
            0
        };
        for i in ORDER {
            let (label, w) = (&LABELS[i], widths[i]);
            let r = Rect::from_min_size(Pos2::new(x, outer.top()), Vec2::new(w, nav.height()));
            x += w;
            if i == 2 {
                crate::tour::anchor(ui, crate::tour::Anchor::MachineTab, r);
            }
            let active = i == current;
            let enabled = (i != 1 || can_preview || can_slice || studio) && !(doc && i == 0);
            let response = ui.interact(
                r,
                ui.make_persistent_id(("mode", i)),
                if enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            if active {
                ui.painter().rect_filled(r, 0., p.accent);
            } else if enabled && response.hovered() {
                ui.painter()
                    .rect_filled(r, 0., egui::Color32::from_rgb(78, 86, 87));
            }
            // A model dragged from the Library: Prepare opens under it.
            if i == 0 && enabled {
                self.library_drag_tab(ui, r);
            }
            let color = if enabled {
                egui::Color32::WHITE
            } else {
                egui::Color32::LIGHT_GRAY
            };
            let text_width = ui
                .painter()
                .layout_no_wrap(label.to_string(), font.clone(), color)
                .size()
                .x;
            let single_icon = icons_only || i == 3 || text_width + 32. > w;
            let icon = if single_icon {
                r.center()
            } else {
                r.center() - Vec2::new((text_width + 10.) / 2., 0.)
            };
            nav_icon(ui, i, icon, color);
            if !single_icon {
                ui.painter().text(
                    icon + Vec2::new(20., 0.),
                    Align2::LEFT_CENTER,
                    *label,
                    font.clone(),
                    color,
                );
            }
            if i == 4 {
                egui::Popup::menu(&response).show(|ui| {
                    ui.strong(self.document_name());
                    ui.separator();
                    for i in 0..self.plates.len() {
                        let plate = self.plates.plate(i);
                        if ui
                            .selectable_label(
                                i == self.plates.current,
                                format!("{} · {} objects", plate.name, plate.objects.len()),
                            )
                            .clicked()
                        {
                            self.machine = false;
                            self.library.shown = false;
                            self.preview = false;
                            self.select_plate(i);
                            ui.close();
                        }
                    }
                });
                continue;
            }
            if i == 5 {
                egui::Popup::menu(&response).show(|ui| {
                    for (n, test) in crate::calibration::Test::ALL.iter().enumerate() {
                        let action = crate::menu::Action::Calibrate(n);
                        let enabled = self.menu_state(action, false).enabled;
                        if ui
                            .add_enabled(enabled, egui::Button::new(test.title()))
                            .on_disabled_hover_text(
                                "This test requires a supported printer and G-code flavor",
                            )
                            .clicked()
                        {
                            self.run_menu(action, &ctx);
                            ui.close();
                        }
                    }
                });
                continue;
            }
            if i == 6 {
                if response.on_hover_text("Filament Manager").clicked() {
                    self.open_my_filaments();
                }
                continue;
            }
            let running_tip = (i == 2 && !running.is_empty()).then(|| {
                ui.painter().circle_filled(
                    Pos2::new(r.right() - 9., r.center().y),
                    3.5,
                    p.accent_bright,
                );
                running.join("\n")
            });
            let tip = if i == 0 && doc {
                "Close the G-code file to arrange and set up the plate"
            } else if i == 0 {
                "Arrange and set up the plate (Tab)"
            } else if i == 2 {
                "Watch and control your printers"
            } else if i == 3 {
                "Find models, projects and G-code in your folders"
            } else if can_preview || (studio && !can_slice) {
                "Show the sliced toolpaths (Tab)"
            } else if can_slice {
                "Slice the plate, then show the toolpaths (Tab)"
            } else {
                "Add a model to the plate, then slice it to see the toolpaths"
            };
            let response = match running_tip {
                Some(jobs) => response.on_hover_text(format!("{tip}\n\n{jobs}")),
                None => response.on_hover_text(tip),
            };
            if enabled && response.clicked() {
                self.library.shown = i == 3;
                if i == 3 {
                    continue;
                }
                self.machine = i == 2;
                if i == 1 && !can_preview {
                    if can_slice {
                        self.slice_current(&ctx);
                    }
                    if studio {
                        self.preview = true;
                        self.preview_side.hold = true;
                    }
                } else if i < 2 {
                    self.preview = i == 1;
                }
            }
        }
        outer.right()
    }
}

fn nav_icon(ui: &egui::Ui, tab: usize, center: Pos2, color: egui::Color32) {
    let (name, data) = match tab {
        0 => artwork!("tab_3d_active"),
        1 => artwork!("tab_preview_active"),
        2 => artwork!("tab_monitor_active"),
        4 => artwork!("tab_auxiliary_avtice"),
        5 => artwork!("tab_calibration_active"),
        6 => artwork!("tab_filament_active"),
        _ => artwork!("tab_home_active"),
    };
    crate::viewport::icons::studio_icon(
        ui.painter(),
        Rect::from_center_size(center, Vec2::splat(if tab == 3 { 22. } else { 20. })),
        name,
        data,
        Some(color),
        true,
    );
}

/// A title-bar tool retains the native artwork's enabled or disabled colors.
fn title_button(
    ui: &mut egui::Ui,
    width: f32,
    icon: Artwork,
    label: Option<&str>,
    enabled: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, 24.),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, 0., egui::Color32::from_rgb(63, 74, 77));
    }
    let center = if let Some(label) = label {
        ui.painter().text(
            Pos2::new(rect.left() + 26., rect.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::sans(14.),
            egui::Color32::WHITE,
        );
        Pos2::new(rect.left() + 14., rect.center().y)
    } else {
        rect.center()
    };
    crate::viewport::icons::studio_icon(
        ui.painter(),
        Rect::from_center_size(center, Vec2::splat(18.)),
        icon.0,
        icon.1,
        None,
        true,
    );
    response
}

/// One row of the Slice / Export split buttons' menus, with its shortcut; true when picked.
fn menu_item(ui: &mut egui::Ui, label: &str, act: Option<Act>, enabled: bool) -> bool {
    let key = act.map(crate::keymap::shortcut_text).unwrap_or_default();
    let r = ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(key));
    probe(ui, label, r.rect);
    if r.clicked() {
        ui.close();
        true
    } else {
        false
    }
}

/// Opens the menu of split button `which` (`slice menu`, `export menu`) on this frame (the
/// screenshot tool's `--command slice-menu`).
pub fn request_menu(ctx: &egui::Context, which: &str) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("topbar open").with(which), true));
}

fn open_requested(ui: &egui::Ui, which: &str, menu: &egui::Response) {
    let id = egui::Id::unique("topbar open").with(which);
    if ui
        .ctx()
        .data_mut(|d| d.remove_temp::<bool>(id))
        .unwrap_or(false)
    {
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(menu));
    }
}

/// Where the header's split buttons and their menu rows were drawn (UI tests click them).
#[derive(Clone, Default)]
pub struct Probe(pub Vec<(String, Rect)>);

fn probe(ui: &egui::Ui, label: &str, rect: Rect) {
    ui.ctx().data_mut(|d| {
        let probe = d.get_temp_mut_or_default::<Probe>(egui::Id::unique("topbar probe"));
        probe.0.retain(|(l, _)| l != label);
        probe.0.push((label.to_string(), rect));
    });
}

/// The rect `label` (a menu row, `slice menu`, `export menu`) was last drawn at.
#[cfg(test)]
pub fn probed(ctx: &egui::Context, label: &str) -> Option<Rect> {
    ctx.data(|d| {
        d.get_temp::<Probe>(egui::Id::unique("topbar probe"))
            .and_then(|p| p.0.iter().find(|(l, _)| l == label).map(|(_, r)| *r))
    })
}

pub fn short_duration(seconds: f64) -> String {
    let s = seconds.max(0.).round() as u64;
    let (h, m) = (s / 3600, (s % 3600) / 60);
    if h > 0 {
        format!("{h} h {m:02} min")
    } else if m > 0 {
        format!("{m} min")
    } else {
        format!("{s} s")
    }
}

/// The header's failed-slice state: a red-edged pill with the reason in a few words,
/// truncated to the room there is; clicking it shows the notification.
fn failed_pill(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = theme::of(ui);
    let font = theme::medium(12.);
    let room = (ui.available_width() - 8.).max(80.);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, p.text);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room - 30.);
    let galley = ui.painter().layout_job(job);
    let size = Vec2::new(galley.size().x + 30., 26.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered();
    ui.painter().rect_filled(
        rect,
        6.,
        theme::DANGER.gamma_multiply(if hovered { 0.28 } else { 0.18 }),
    );
    ui.painter().rect_stroke(
        rect,
        6.,
        Stroke::new(1., theme::DANGER),
        egui::StrokeKind::Inside,
    );
    ui.painter().circle_filled(
        Pos2::new(rect.left() + 12., rect.center().y),
        4.,
        theme::DANGER,
    );
    ui.painter().galley(
        Pos2::new(rect.left() + 22., rect.center().y - galley.size().y / 2.),
        galley,
        p.text,
    );
    if hovered {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
    }
    response
}

#[cfg(test)]
mod tests {
    #[test]
    fn stages_and_durations() {
        assert_eq!(super::short_duration(38. * 60. + 28.), "38 min");
        assert_eq!(super::short_duration(3600. + 12. * 60.), "1 h 12 min");
        assert_eq!(super::short_duration(45.), "45 s");
    }
}
