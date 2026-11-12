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
