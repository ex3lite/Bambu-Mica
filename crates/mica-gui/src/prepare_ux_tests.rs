// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! Prepare through the whole app: what undo and redo say, Snap to face's key and card, a
//! model part's filament (digits, the menu command, "same as object"), the card's bed
//! position, and plain models opened together being spread out.

use crate::app::{App, Options};
use crate::commands::Command;
use crate::scene::Volume;
use eframe::egui::{self, Event, Key, Modifiers, RawInput};
use mica_core::threemf::PartKind;
use mica_profiles::user::Store;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn app(models: &[&str]) -> (egui::Context, App) {
    let ctx = egui::Context::default();
    let dir = std::env::temp_dir().join(format!(
        "mica-prepare-ux-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let app = App::create(
        &ctx,
        Options {
            prefs_path: None,
            store: Some(Store::open(dir)),
            files: models
                .iter()
                .map(|m| {
                    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/models/"))
                        .join(m)
                })
                .collect(),
            headless: true,
        },
    );
    (ctx, app)
}

fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>) {
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1440., 900.),
        )),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| app.show(ui));
    output.textures_delta.clear();
}

fn settle(ctx: &egui::Context, app: &mut App) {
    for _ in 0..60 {
        frame(ctx, app, vec![]);
        if app.loading.is_none() && !app.plates.current().objects.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    frame(ctx, app, vec![]);
}

fn press(ctx: &egui::Context, app: &mut App, key: Key, modifiers: Modifiers) {
    let ev = |pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    frame(ctx, app, vec![Event::ModifiersChanged(modifiers), ev(true)]);
    frame(
        ctx,
        app,
        vec![ev(false), Event::ModifiersChanged(Modifiers::NONE)],
    );
}

/// Undo and redo say which step they took back or redid, and when there is nothing left.
#[test]
fn undo_and_redo_name_the_step() {
    let (ctx, mut a) = app(&["cube20.stl"]);
    settle(&ctx, &mut a);
    a.select(Some(0), false);
    a.run_command(Command::Rotate90, &ctx);
    a.undo();
    assert!(a.status.starts_with("Undid: Rotate · "), "{}", a.status);
    assert!(a.status.ends_with(" redoes"), "{}", a.status);
    a.redo();
    assert_eq!(a.status, "Redid: Rotate");
    a.redo();
    assert_eq!(a.status, "Nothing to redo");
    while a.undo.can_undo() {
        a.undo();
    }
    a.undo();
    assert_eq!(a.status, "Nothing to undo");
    // The same text again is shown afresh (its timer restarts).
    frame(&ctx, &mut a, vec![]);
    let shown = a.status_at;
    std::thread::sleep(std::time::Duration::from_millis(5));
    a.undo();
    frame(&ctx, &mut a, vec![]);
    assert!(a.status_at > shown);
}

/// J starts and leaves Snap to face; starting it never puts a status message over the mode's
/// hint line (the step-2 text must show at once after the first click).
#[test]
fn snap_to_face_has_a_key_and_no_status() {
    let (ctx, mut a) = app(&["cube20.stl", "cube20.stl"]);
    settle(&ctx, &mut a);
    a.status.clear();
    press(&ctx, &mut a, Key::J, Modifiers::NONE);
    assert!(a.viewport.snap, "J starts it without a selection");
    assert!(a.status.is_empty(), "{}", a.status);
    press(&ctx, &mut a, Key::J, Modifiers::NONE);
    assert!(!a.viewport.snap, "J again leaves it");
    a.select(Some(0), false);
    a.run_command(Command::SnapToFace, &ctx);
    assert!(a.viewport.snap);
    assert!(a.status.is_empty(), "{}", a.status);
    // Its card is up in place of the Move card, and M leaves the mode.
    frame(&ctx, &mut a, vec![]);
    press(&ctx, &mut a, Key::M, Modifiers::NONE);
    assert!(!a.viewport.snap);
}

/// The card's two steps.
#[test]
fn snap_card_says_both_steps() {
    let mut o = crate::scene::Object::new(mica_core::input::InputObject::plain(
        "Block.stl",
        0,
        0,
        mica_core::mesh_edit::cuboid([10., 10., 10.]),
        mica_core::print_job::ToolAssignments([Some(0); 5]),
        mica_core::config::Config::defaults(),
    ));
    let v = Volume::new(
        "Hat",
        PartKind::Model,
        mica_core::mesh_edit::cuboid([4., 4., 4.]),
    );
    let hat = v.id;
    o.volumes.push(v);
    let face = |volume| crate::snap::Face {
        object: o.id,
        volume,
        normal: glam::Vec3::Z,
        centre: glam::Vec3::ZERO,
        triangles: std::sync::Arc::new(vec![[
            glam::Vec3::ZERO,
            glam::Vec3::new(6., 0., 0.),
            glam::Vec3::new(0., 6., 0.),
        ]]),
        seed: 0,
    };
    let objects = [o.clone()];
    let (one, two) = crate::snap::card_lines(&objects, None, None);
    assert!(one.starts_with("Click a tinted flat face"));
    assert!(two.starts_with("Then"));
    let first = face(Some(hat));
    let (one, two) = crate::snap::card_lines(&objects, Some(&first), None);
    assert_eq!(one, "Hat · 18 mm²");
    assert!(two.contains("no match"));
    let mate = face(None);
    let (_, two) = crate::snap::card_lines(&objects, Some(&first), Some(&mate));
    assert!(two.ends_with("on Block"), "{two}");
}

/// A cube with a model part (an assembled piece), the part selected.
fn cube_with_part(ctx: &egui::Context, a: &mut App) -> u64 {
    settle(ctx, a);
    let v = Volume::new(
        "Hat",
        PartKind::Model,
        mica_core::mesh_edit::cuboid([6., 6., 6.]),
    );
    let id = v.id;
    a.plates.current_mut().objects[0].volumes.push(v);
    a.select(Some(0), false);
    a.sub = Some(crate::scene::Sub::Volume(id));
    id
}

fn part_tool(a: &App, id: u64) -> Option<usize> {
    crate::assembly::volume_tool(a.plates.current().objects[0].volume(id).unwrap())
}

/// With a model part selected, the digit keys and "Change tool" set the part's filament,
/// not the object's; "Same as object" takes the part's own away; each is one undo step.
/// Rename and Delete act on the part, "Delete object" on the object.
#[test]
fn a_selected_parts_filament_is_its_own() {
    let (ctx, mut a) = app(&["cube20.stl"]);
    let id = cube_with_part(&ctx, &mut a);
    let multi = a.filament_count() >= 3;
    if multi {
        let object_tool = a.plates.current().objects[0].tools.0[0];
        press(&ctx, &mut a, Key::Num3, Modifiers::NONE);
        assert_eq!(part_tool(&a, id), Some(2));
        assert_eq!(a.plates.current().objects[0].tools.0[0], object_tool);
    }
    a.run_command(Command::ChangeTool(1), &ctx);
    assert_eq!(part_tool(&a, id), Some(1));
    a.run_command(Command::PartTool(None), &ctx);
    assert_eq!(part_tool(&a, id), None);
    a.undo();
    assert_eq!(part_tool(&a, id), Some(1));
    assert!(
        a.status.starts_with("Undid: Change part filament"),
        "{}",
        a.status
    );
    // "Whole object" changes the object; the part keeps its own.
    a.run_command(Command::ObjectTool(0), &ctx);
    assert_eq!(a.plates.current().objects[0].tools.0[0], Some(0));
    assert_eq!(part_tool(&a, id), Some(1));
    a.run_command(Command::Rename, &ctx);
    assert!(a.editor.tree.part_renaming.is_some());
    a.editor.tree.part_renaming = None;
    a.rename_part(0, id, "  Brim hat ");
    assert_eq!(
        a.plates.current().objects[0].volume(id).unwrap().name,
        "Brim hat"
    );
    a.run_command(Command::DeleteSub, &ctx);
    assert!(a.plates.current().objects[0].volume(id).is_none());
    assert_eq!(a.undo.undo_label(), Some("Delete part"));
    a.undo();
    a.sub = Some(crate::scene::Sub::Volume(id));
    a.run_command(Command::DeleteObject, &ctx);
    assert!(a.plates.current().objects.is_empty());
}

/// The menu for an object whose part is selected is the part's: its filament, Rename,
/// Delete part (the only Delete), the object one level down. The object menu fits a
/// 900 px window.
#[test]
fn the_part_menu_says_part_and_the_object_menu_fits() {
    let info = |part| crate::commands::MenuInfo {
        tools: 4,
        tool_labels: vec![],
        tool: 0,
        plates: vec![String::new()],
        current_plate: 0,
        instances: 2,
        can_paste: true,
        selection: 1,
        locked: false,
        part,
        move_inside: true,
        assemble: true,
        textures: true,
        text: true,
    };
    let (labels, height) = menu(|ui| {
        crate::commands::object_menu(ui, &info(None));
    });
    assert!(height < 760., "{height} px: {labels:?}");
    assert!(labels.contains(&"Object settings…".to_string()));
    assert!(labels.contains(&"Mesh".to_string()));
    let part = crate::commands::PartMenu {
        name: "Hat".into(),
        kind: "Part",
        volume: true,
        model: true,
        tool: Some(2),
    };
    let (labels, _) = menu(|ui| {
        crate::commands::object_menu(ui, &info(Some(part)));
    });
    for want in [
        "Hat (part)",
        "Filament",
        "Rename",
        "Delete part",
        "Whole object",
    ] {
        assert!(labels.contains(&want.to_string()), "{want}: {labels:?}");
    }
    assert!(!labels.contains(&"Delete".to_string()), "{labels:?}");
}

/// The texts a menu body draws, and its height.
fn menu(body: impl FnOnce(&mut egui::Ui)) -> (Vec<String>, f32) {
    let ctx = egui::Context::default();
    let mut body = Some(body);
    let mut height = 0.;
    let mut out = ctx.run_ui(RawInput::default(), |ui| {
        if let Some(b) = body.take() {
            let top = ui.min_rect().top();
            b(ui);
            height = ui.min_rect().bottom() - top;
        }
    });
    out.textures_delta.clear();
    let mut labels = vec![];
    fn collect(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }
    for s in out.shapes {
        collect(&s.shape, &mut labels);
    }
    (labels, height)
}

#[test]
fn assembled_part_names_lose_the_file_extension() {
    use crate::assembly::tidy_name;
    assert_eq!(tidy_name("Dale R01.stl_5"), "Dale R01 · 5");
    assert_eq!(tidy_name("Hat.STL"), "Hat");
    assert_eq!(tidy_name("Arm.obj_12"), "Arm · 12");
    assert_eq!(tidy_name("Plain name"), "Plain name");
    assert_eq!(tidy_name("v1.stl_backup"), "v1.stl_backup");
}

/// Models opened onto a plate that has some already land beside them, not in a heap at the
/// bed centre (several STLs opened at once already come in a row, but a row centred on the
/// bed runs into what is there); one undo step puts them back where the files had them.
#[test]
fn models_opened_together_are_spread_out() {
    let (ctx, mut a) = app(&["cube20.stl"]);
    settle(&ctx, &mut a);
    let models = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/models/"));
    a.load(
        vec![models.join("cube20.stl"), models.join("hole_block.stl")],
        &ctx,
    );
    for _ in 0..60 {
        frame(&ctx, &mut a, vec![]);
        if a.loading.is_none() && a.plates.current().objects.len() == 3 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let objects = &a.plates.current().objects;
    assert_eq!(objects.len(), 3);
    for i in 0..3 {
        for j in i + 1..3 {
            let (p, q) = (objects[i].bounds(), objects[j].bounds());
            let apart = p.1.x <= q.0.x || q.1.x <= p.0.x || p.1.y <= q.0.y || q.1.y <= p.0.y;
            assert!(apart, "{i} and {j} overlap");
        }
    }
    assert_eq!(a.undo.undo_label(), Some("Spread out models"));
    a.undo();
    let objects = &a.plates.current().objects;
    let heaped = (0..3).any(|i| {
        (i + 1..3).any(|j| {
            let (p, q) = (objects[i].bounds(), objects[j].bounds());
            p.0.x < q.1.x && q.0.x < p.1.x && p.0.y < q.1.y && q.0.y < p.1.y
        })
    });
    assert!(heaped, "undo puts them back where the files had them");
}
