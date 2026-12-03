// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/slic3r/GUI/Plater.cpp :: Sidebar::Sidebar
// Changes: Studio's Bambu preset controls in egui. Input uses the project and preset actions.

use super::{theme, widgets};
use eframe::egui::{
    self, Align2, Color32, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

pub(super) fn card<R>(ui: &mut Ui, studio: bool, bottom: i8, body: impl FnOnce(&mut Ui) -> R) -> R {
    if !studio {
        return super::card(ui, body);
    }
    egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: 4,
            right: 8,
            top: 0,
            bottom,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui)
        })
        .inner
}

pub(super) fn text_color(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        theme::of(ui).text
    } else {
        Color32::from_rgb(38, 46, 48)
    }
}

pub(super) fn edge(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        theme::of(ui).border
    } else {
        Color32::from_gray(219)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Icon {
    Fold,
    Expand,
    Settings,
    PrinterSync,
    Help,
    Ams,
    Add,
    Remove,
    More,
    Edit,
    Bambu,
}

impl Icon {
    fn asset(self) -> (&'static str, &'static [u8]) {
        macro_rules! asset {
            ($file:literal) => {
                (
                    $file,
                    include_bytes!(concat!("../../assets/studio-ui/", $file, ".svg")).as_slice(),
                )
            };
        }
        match self {
            Self::Fold => asset!("sidebar_menu_up"),
            Self::Expand => asset!("sidebar_menu_down"),
            Self::Settings => asset!("settings"),
            Self::PrinterSync => asset!("printer_sync"),
            Self::Help => asset!("help"),
            Self::Ams => asset!("ams_fila_sync"),
            Self::Add => asset!("add_filament"),
            Self::Remove => asset!("delete_filament"),
            Self::More => asset!("menu_filament"),
            Self::Edit => asset!("edit"),
            Self::Bambu => asset!("bambu_mark"),
        }
    }

    pub(super) fn draw(self, ui: &Ui, at: Pos2, size: egui::Vec2) {
        let (name, data) = self.asset();
        let tint = (ui.visuals().dark_mode && self != Self::PrinterSync).then(|| text_color(ui));
        crate::viewport::icons::studio_icon(
            ui.painter(),
            Rect::from_center_size(at, size),
            name,
            data,
            tint,
            true,
        );
    }
}

pub(super) fn icon_button(
    ui: &Ui,
    icon: Icon,
    at: Pos2,
    size: f32,
    tip: &str,
    enabled: bool,
) -> Response {
    let rect = Rect::from_center_size(at, vec2(size + 9., size + 9.));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let r = ui.interact(rect, ui.scope_id().with(tip), sense);
    if enabled && r.hovered() {
        ui.painter().rect_filled(rect, 3., theme::of(ui).raised);
    }
    icon.draw(ui, at, egui::Vec2::splat(size));
    r.on_hover_text(tip)
}

/// The header participates in folding; the settings and sync controls occupy its right end.
fn header(ui: &mut Ui, title: &str, height: f32, buttons: usize, folded: bool) -> (Rect, bool) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let band = row.expand2(vec2(4., 0.));
    let fill = if ui.visuals().dark_mode {
        theme::of(ui).header
    } else {
        Color32::from_gray(232)
    };
    ui.painter().rect_filled(band, 0., fill);
    let border = Stroke::new(
        1.,
        if ui.visuals().dark_mode {
            edge(ui)
        } else {
            Color32::from_gray(205)
        },
    );
    ui.painter()
        .line_segment([band.left_top(), band.right_top()], border);
    ui.painter()
        .line_segment([band.left_bottom(), band.right_bottom()], border);
    let center = band.center().y;
    let left = if title == "Printer" { 20. } else { 18. };
    let icon = if folded { Icon::Expand } else { Icon::Fold };
    icon.draw(ui, pos2(band.left() + left, center), vec2(16., 16.));
    ui.painter().text(
        pos2(band.left() + left + 20., center),
        Align2::LEFT_CENTER,
        title,
        theme::sans(15.),
        text_color(ui),
    );
    let fold = Rect::from_min_max(
        band.min,
        pos2(band.right() - buttons as f32 * 30. - 9., band.bottom()),
    );
    (
        band,
        ui.interact(fold, ui.scope_id().with(title), Sense::click())
            .on_hover_text(format!(
                "{} {title}",
                if folded { "Expand" } else { "Collapse" }
            ))
            .clicked(),
    )
}

pub(super) fn arrow(ui: &Ui, at: Pos2) {
    let color = if ui.visuals().dark_mode {
        theme::of(ui).label
    } else {
        Color32::from_gray(168)
    };
    ui.painter().add(egui::Shape::line(
        vec![
            at + vec2(-4.5, -1.7),
            at + vec2(0., 1.7),
            at + vec2(4.5, -1.7),
        ],
        Stroke::new(1., color),
    ));
}

/// GTK's combo has its arrow at the left of the current selection.
pub(super) fn combo(ui: &mut Ui, rect: Rect, id: egui::Id, text: &str, branded: bool) -> Response {
    let r = ui.interact(rect, id, Sense::click());
    ui.painter().rect_stroke(
        rect,
        0.,
        Stroke::new(
            1.,
            if r.hovered() {
                theme::of(ui).accent
            } else {
                edge(ui)
            },
        ),
        StrokeKind::Inside,
    );
    arrow(ui, pos2(rect.left() + 12., rect.center().y));
    let mut left = rect.left() + 24.;
    if branded {
        Icon::Bambu.draw(ui, pos2(left + 7., rect.center().y), vec2(12., 15.));
        left += 20.;
    }
    let g = ui.painter().layout_job(widgets::elided_job(
        text,
        theme::sans(15.),
        text_color(ui),
        (rect.right() - left - 4.).max(1.),
    ));
    ui.painter().galley(
        pos2(left, rect.center().y - g.size().y * 0.5),
        g,
        text_color(ui),
    );
    r
}

/// Bambu Studio selects printer_preview_<model_id>.png for the machine in the preset.
pub(super) fn printer_picture(ctx: &egui::Context, model_id: &str) -> Option<egui::TextureHandle> {
    macro_rules! picture {
        ($id:literal) => {
            include_bytes!(concat!(
                "../../assets/studio-ui/printer_preview_",
                $id,
                ".png"
            ))
            .as_slice()
        };
    }
    let bytes = match model_id {
        "BL-P001" => picture!("BL-P001"),
        "BL-P002" => picture!("BL-P002"),
        "C11" => picture!("C11"),
        "C12" => picture!("C12"),
        "C13" => picture!("C13"),
        "N1" => picture!("N1"),
        "N10" => picture!("N10"),
        "N11" => picture!("N11"),
        "N2S" => picture!("N2S"),
        "N6" => picture!("N6"),
        "N7" => picture!("N7"),
        "N9" => picture!("N9"),
        "O1C" => picture!("O1C"),
        "O1C2" => picture!("O1C2"),
        "O1D" => picture!("O1D"),
        "O1E" => picture!("O1E"),
        "O1S" => picture!("O1S"),
        _ => return None,
    };
    super::preset_image(
        ctx,
        egui::Id::unique(("Studio printer picture", model_id)),
        model_id,
        bytes,
    )
}

impl crate::app::App {
    pub(super) fn studio_printer_header(&mut self, ui: &mut Ui, folded: bool) {
        let (band, toggle) = header(ui, "Printer", 36., 1, folded);
        if toggle {
            self.set_card_folded(crate::card_fold::PRINTER, !folded);
        }
        if icon_button(
            ui,
            Icon::Settings,
            band.right_center() - vec2(26., 0.),
            14.,
            "Select printers to use",
            true,
        )
        .clicked()
        {
            self.open_add_printer();
        }
    }

    pub(super) fn studio_filaments_header(&mut self, ui: &mut Ui, folded: bool) {
        let (band, toggle) = header(ui, "Project Filaments", 32., 2, folded);
        if toggle {
            self.set_card_folded(crate::card_fold::FILAMENTS, !folded);
        }
        if icon_button(
            ui,
            Icon::Settings,
            band.right_center() - vec2(24., 0.),
            14.,
            "Choose filaments to use",
            true,
        )
        .clicked()
        {
            if folded {
                self.set_card_folded(crate::card_fold::FILAMENTS, false);
            }
            ui.data_mut(|d| {
                d.insert_temp(
                    egui::Id::unique(crate::panels::import::OPEN_VISIBLE_FILAMENTS),
                    String::new(),
                )
            });
        }
        if icon_button(
            ui,
            Icon::Ams,
            band.right_center() - vec2(53., 0.),
            18.,
            "Synchronize filament list from printer",
            true,
        )
        .clicked()
        {
            if self.linked_printer().is_some() {
                self.sync_filaments_from_printer(ui.ctx());
            } else {
                self.dialogs.my_printers = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, Options};

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<(String, Pos2)> {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(510., 900.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.sidebar(ui));
        output.textures_delta.clear();
        let mut texts = vec![];
        fn collect(s: &egui::Shape, texts: &mut Vec<(String, Pos2)>) {
            match s {
                egui::Shape::Text(t) => {
                    texts.push((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, texts)),
                _ => {}
            }
        }
        for shape in output.shapes {
            collect(&shape.shape, &mut texts);
        }
        texts
    }

    fn click(app: &mut App, ctx: &egui::Context, at: Pos2) {
        frame(app, ctx, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            frame(
                app,
                ctx,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        frame(app, ctx, vec![]);
    }

    #[test]
    fn studio_preset_sidebar_folds_and_edits_real_project_filaments() {
        let ctx = egui::Context::default();
        let store = mica_library::testkit::TempDir::new("studio-preset-sidebar");
        let mut app = App::create(
            &ctx,
            Options {
                prefs_path: None,
                store: Some(mica_profiles::user::Store::open(store.path().to_path_buf())),
                files: vec![],
                headless: true,
            },
        );
        // Loading BBL needs the installed Studio catalog, just as the real GUI does.
        let Ok((vendor, name)) = app
            .profiles
            .resolve_printer("Studio:BBL/Bambu Lab P1S 0.4 nozzle")
        else {
            return;
        };
        app.profiles.select_printer(vendor, &name);
        app.settings_changed();
        let locate = |app: &mut App, text: &str| {
            frame(app, &ctx, vec![])
                .into_iter()
                .find(|(t, _)| t == text)
                .unwrap_or_else(|| panic!("missing sidebar text {text:?}"))
                .1
        };
        let printer = locate(&mut app, "Printer");
        click(&mut app, &ctx, printer);
        assert!(app.card_folded(crate::card_fold::PRINTER));
        click(&mut app, &ctx, printer);
        assert!(!app.card_folded(crate::card_fold::PRINTER));
        let title = locate(&mut app, "Project Filaments");
        click(&mut app, &ctx, title);
        assert!(app.card_folded(crate::card_fold::FILAMENTS));
        click(&mut app, &ctx, title);
        assert!(!app.card_folded(crate::card_fold::FILAMENTS));
        let y = locate(&mut app, "Filament").y;
        let count = app.filament_count();
        click(&mut app, &ctx, pos2(454., y));
        assert_eq!(app.filament_count(), count + 1);
        click(&mut app, &ctx, pos2(482., y));
        assert_eq!(app.filament_count(), count);
        let y = locate(&mut app, "1").y;
        click(&mut app, &ctx, pos2(229., y));
        assert_eq!(app.dialogs.filament_editor, Some(0));
    }
}
