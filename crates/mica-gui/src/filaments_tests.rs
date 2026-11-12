// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! More filaments than tools, end to end on the Snapmaker U1 (four tools): a plate prints
//! the filaments it uses on the printer's tools, its configuration takes each tool's
//! filament settings, a plate with more filaments than tools says so, and a printer change
//! or a save keeps the project's filaments.

use crate::app::{App, Options};
use eframe::egui;
use mica_profiles::user::Store;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mica-filaments-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The U1 with two 20 mm cubes on plate 1 and six filaments, F6 blue at 235 °C.
fn u1_six(ctx: &egui::Context) -> Option<App> {
    if !mica_testkit::require_orca_profiles() {
        return None;
    }
    let mut app = App::create(
        ctx,
        Options {
            prefs_path: None,
            store: Some(Store::open(temp("store"))),
            files: vec![],
            headless: true,
        },
    );
    let (vi, _, name) = app
        .profiles
        .all_printers()
        .into_iter()
        .find(|(_, _, n)| n == "Snapmaker U1 (0.4 nozzle)")
        .expect("the Snapmaker U1 among the loaded printers");
    app.switch_printer(vi, &name);
    let cube = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/models/cube20.stl"
    ));
    let loaded = crate::app::load_files(vec![cube.clone(), cube], &app.config, app.bed.center());
    app.finish_load(loaded);
    assert!(app.grow_filaments(6));
    app.overlays.set_colour(5, Some("#3C7DD9".into()));
    app.overlays.filaments[5].insert("temperature".into(), "235".into());
    app.settings_changed();
    Some(app)
}

fn objects(app: &App) -> Vec<crate::scene::Object> {
    match app.slice_job(0) {
        crate::slice_cache::Job::Objects(o, _) => o,
        crate::slice_cache::Job::Calibration(_) => panic!("an ordinary plate"),
    }
}

#[test]
fn a_plate_prints_its_filaments_on_free_tools() {
    let ctx = egui::Context::default();
    let Some(mut app) = u1_six(&ctx) else {
        return;
    };
    assert_eq!((app.profiles.tool_count(), app.filament_count()), (4, 6));
    app.plates.current_mut().objects[0].set_tool(0);
    app.plates.current_mut().objects[1].set_tool(5);
    app.changed();
    // F1 stays on T1; F6 takes the first free tool, T2.
    let tools = app.plate_tools(0).unwrap();
    assert_eq!(tools.slots[..2], [0, 5]);
    let o = objects(&app);
    assert_eq!(o[0].tools.0[0], Some(0));
    assert_eq!(o[1].tools.0[0], Some(1), "F6 prints as T2");
    // The scene keeps naming the filament.
    assert_eq!(app.plates.current().objects[1].tools.0[0], Some(5));
    let c = app.job_config(0).unwrap();
    assert_eq!(c.vector_len("nozzle_diameter"), 4);
    assert_eq!(c.vector_len("filament_colour"), 4, "one per tool");
    assert_eq!(
        c.int_at("temperature", 1),
        Some(235),
        "T2 has F6's settings"
    );
    let colours = c.raw("filament_colour").unwrap();
    assert_eq!(
        colours.split(';').nth(1).map(|s| s.trim_matches('"')),
        Some("#3C7DD9"),
        "{colours}"
    );
}

#[test]
fn a_plate_with_more_filaments_than_tools_does_not_slice() {
    let ctx = egui::Context::default();
    let Some(mut app) = u1_six(&ctx) else {
        return;
    };
    let p = &mut app.plates.current_mut().objects[0];
    p.set_tool(0);
    p.tools.0[3] = Some(1);
    p.tools.0[4] = Some(2);
    let q = &mut app.plates.current_mut().objects[1];
    q.set_tool(3);
    q.overrides
        .insert("solid_infill_extruder".into(), "5".into());
    app.changed();
    let e = app.job_config(0).unwrap_err();
    // Both cubes print every height: no tool can be shared.
    assert!(
        e.contains("prints 5 filaments at once between 0.0 and 20.0 mm") && e.contains("4 tools"),
        "{e}"
    );
    // The rows' tool chips: a tool picked for a filament still shows, with the plate's reason.
    use crate::loading_plan::OnTool;
    assert_eq!(app.on_tool(4), OnTool::NoTool);
    app.pin_filament(4, Some(1));
    assert_eq!(app.on_tool(4), OnTool::Chosen(1));
    assert!(
        app.plate_tools_error()
            .is_some_and(|e| e.contains("filaments at once"))
    );
    app.undo();
    assert_eq!(app.on_tool(4), OnTool::NoTool);
}

/// Five filaments on the U1's four tools, two of them at separate heights (height ranges of
/// one cube): they share a tool, the print pausing where the upper one begins.
#[test]
fn filaments_at_separate_heights_share_a_tool_with_a_pause() {
    let ctx = egui::Context::default();
    let Some(mut app) = u1_six(&ctx) else {
        return;
    };
    let p = &mut app.plates.current_mut().objects[0];
    p.set_tool(0);
    p.tools.0[1] = Some(2);
    let q = &mut app.plates.current_mut().objects[1];
    q.set_tool(1);
    for (lo, hi, f) in [(0., 10., "5"), (10.6, 20., "6")] {
        let mut r = crate::scene::HeightRange::new(lo, hi);
        r.overrides.insert("extruder".into(), f.into());
        q.height_ranges.push(r);
    }
    app.changed();
    let tools = app.plate_tools(0).unwrap();
    assert_eq!(tools.slots, vec![0, 1, 2, 4], "F5 starts on the free T4");
    assert_eq!(
        tools.swaps,
        vec![crate::filaments::Swap {
            z: 10.6,
            tool: 3,
            filament: 5
        }],
        "F6 follows it on T4 from 10.6 mm"
    );
    assert_eq!(app.tool_of(0, 5), Some(3));
    // The loading plan says the same before the print (UX C4), and the rows' tool chips show
    // where each filament prints (UX A4).
    let plan = app.loading_plan_lines(0);
    assert_eq!(plan.len(), 2, "{plan:?}");
    assert!(
        plan[0].starts_with("Start: T1 F1 ") && plan[0].contains(" · T4 F5 "),
        "{plan:?}"
    );
    assert!(
        plan[1].starts_with("Pause at 10.6 mm: load F6 Blue on T4 (F5 ")
            && plan[1].ends_with(" is finished)"),
        "{plan:?}"
    );
    use crate::loading_plan::OnTool;
    assert_eq!(app.on_tool(4), OnTool::Start(3));
    assert_eq!(app.on_tool(5), OnTool::Later(3));
    assert_eq!(app.on_tool(3), OnTool::Unused);
    assert_eq!(OnTool::Later(3).text(), "T4 later");
    let crate::slice_cache::Job::Objects(o, custom) = app.slice_job(0) else {
        panic!("an ordinary plate");
    };
    let ranges: Vec<_> = o[1]
        .height_ranges
        .iter()
        .map(|r| r.overrides["extruder"].clone())
        .collect();
    assert_eq!(ranges, ["4", "4"], "both print as T4");
    let pause = custom
        .items
        .iter()
        .find(|i| i.extra.starts_with("M117 Load F6 ("))
        .expect("a pause");
    assert!((pause.print_z - 10.6).abs() < 1e-4);
    // Sliced: the message and the printer's pause G-code once, on the layer at 10.6 mm, with
    // T4 printing on both sides of it.
    let inputs = app.slice_inputs(0).unwrap();
    let crate::slice_cache::Job::Objects(objects, custom) = &inputs.job else {
        panic!("an ordinary plate");
    };
    let f = crate::worker::slice_with_custom_gcode(
        objects.clone(),
        custom.clone(),
        inputs.config.clone(),
        &std::sync::atomic::AtomicBool::new(false),
        &|_| {},
    )
    .unwrap();
    let gcode = std::fs::read_to_string(f.preview.job.path.join("print.gcode")).unwrap();
    let pause_gcode = inputs
        .config
        .string("pause_print_gcode")
        .unwrap()
        .to_string();
    let message = "\nM117 Load F6 (Blue) on tool 4\n";
    let pause = gcode.find(message).expect("the message");
    assert_eq!(gcode.matches(message).count(), 1, "one pause");
    assert!(
        gcode[pause + message.len()..].starts_with(&pause_gcode),
        "the printer's pause G-code ({pause_gcode}) follows"
    );
    let before = &gcode[..pause];
    let z = before
        .rfind(";Z:")
        .map(|k| {
            before[k + 3..]
                .lines()
                .next()
                .unwrap()
                .trim()
                .parse::<f64>()
                .unwrap()
        })
        .expect("a layer before the pause");
    assert!((10.4..=10.8).contains(&z), "the pause is at {z} mm");
    assert!(
        before.contains("\nT3") && gcode[pause..].contains("\nT3"),
        "T4 on both sides"
    );
}

#[test]
fn a_printer_change_and_a_save_keep_the_projects_filaments() {
    let ctx = egui::Context::default();
    let Some(mut app) = u1_six(&ctx) else {
        return;
    };
    app.plates.current_mut().objects[1].set_tool(5);
    app.changed();
    let (vi, name) = (app.profiles.vendor, app.profiles.printer.clone());
    app.switch_printer(vi, "Snapmaker U1 (0.2 nozzle)");
    assert_eq!(app.filament_count(), 6, "F6 is used");
    app.switch_printer(vi, &name);
    assert_eq!(app.filament_count(), 6);
    app.overlays.set_colour(5, Some("#3C7DD9".into()));
    app.colours_changed();
    let path = temp("save").join("six.3mf");
    app.save_project_to(&path, mica_core::threemf::Flavour::Orca)
        .unwrap();
    let saved = mica_core::threemf::load_3mf(&path).unwrap();
    let json: serde_json::Value =
        serde_json::from_str(&saved.config.as_ref().unwrap().text).unwrap();
    let colours = json["filament_colour"].as_array().unwrap();
    assert_eq!(colours.len(), 6, "{colours:?}");
    assert_eq!(colours[5], "#3C7DD9");
    // Opened again: six filaments, the cube on F6.
    let mut again = u1_six(&ctx).unwrap();
    let loaded = crate::app::load_files(vec![path], &again.config, again.bed.center());
    again.finish_load(loaded);
    assert_eq!(again.filament_count(), 6);
    assert!(
        again
            .plates
            .plates
            .iter()
            .flat_map(|p| &p.objects)
            .any(|o| o.tools.0[0] == Some(5))
    );
}

#[test]
fn a_chosen_tool_is_kept_with_the_plate_and_undone_in_one_step() {
    let ctx = egui::Context::default();
    let Some(mut app) = u1_six(&ctx) else {
        return;
    };
    app.plates.current_mut().objects[0].set_tool(0);
    app.plates.current_mut().objects[1].set_tool(5);
    app.changed();
    assert_eq!(app.tool_of(0, 5), Some(1), "automatically on T2");
    app.pin_filament(5, Some(3));
    assert_eq!(app.tool_of(0, 5), Some(3));
    assert_eq!(objects(&app)[1].tools.0[0], Some(3), "F6 prints as T4");
    let path = temp("pin").join("pin.3mf");
    app.save_project_to(&path, mica_core::threemf::Flavour::Orca)
        .unwrap();
    app.undo();
    assert_eq!(app.tool_of(0, 5), Some(1), "one undo step");
    let mut again = u1_six(&ctx).unwrap();
    again.new_project_now();
    let loaded = crate::app::load_files(vec![path], &again.config, again.bed.center());
    again.finish_load(loaded);
    let plate = (0..again.plates.len())
        .find(|&i| !again.plates.plate(i).objects.is_empty())
        .unwrap();
    assert_eq!(
        again.plates.plate(plate).filament_tools,
        std::collections::BTreeMap::from([(5, 3)])
    );
}

#[test]
fn filaments_are_added_and_removed_with_the_later_ones_moving_down() {
    let ctx = egui::Context::default();
    let Some(mut app) = u1_six(&ctx) else {
        return;
    };
    app.add_filament();
    assert_eq!(app.filament_count(), 7);
    app.undo();
    assert_eq!(app.filament_count(), 6);
    app.plates.current_mut().objects[1].set_tool(5);
    app.changed();
    assert!(app.remove_filament(5).is_err(), "F6 is in use");
    assert!(app.remove_filament(2).is_err(), "a tool keeps its filament");
    app.remove_filament(4).unwrap();
    assert_eq!(app.filament_count(), 5);
    assert_eq!(
        app.plates.current().objects[1].tools.0[0],
        Some(4),
        "F6 became F5"
    );
    assert_eq!(app.overlays.colour(4), Some("#3C7DD9"), "with its color");
}

#[test]
fn a_sync_colors_the_filament_on_each_tool_of_the_plate() {
    let ctx = egui::Context::default();
    let Some(mut app) = u1_six(&ctx) else {
        return;
    };
    app.plates.current_mut().objects[0].set_tool(0);
    app.plates.current_mut().objects[1].set_tool(5);
    app.changed();
    let before = app.overlays.colour(1).map(str::to_string);
    let loaded = [mica_printhost::LoadedFilament {
        tool: 1,
        material: None,
        colour: Some("#D02020".into()),
    }];
    app.apply_loaded_filaments(0, &loaded);
    assert_eq!(app.overlays.colour(5), Some("#D02020"), "F6 is on T2");
    assert_eq!(
        app.overlays.colour(1).map(str::to_string),
        before,
        "F2 stays"
    );
}
