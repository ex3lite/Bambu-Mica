// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! Assemble end to end: an OrcaSlicer project with two pieces lying apart on the plate and an
//! assembly that stacks them loads with each piece's assembly placement and offers
//! Assemble; Assemble makes one object with a part per piece (each keeping its tool) standing
//! as the assembly has it, one undo step; the placement survives moving a piece and an Orca
//! save and reload, and a PrusaSlicer save (which has no assembly) drops it.

use crate::app::{App, Options};
use eframe::egui;
use glam::Vec3;
use mica_core::threemf::{self, Flavour, Instance, Part, PartKind, Project, ResourceId, Transform};
use mica_profiles::user::Store;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn dir(what: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mica-assembly-{what}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn app(ctx: &egui::Context) -> App {
    App::create(
        ctx,
        Options {
            prefs_path: None,
            store: Some(Store::open(dir("store"))),
            files: vec![],
            headless: true,
        },
    )
}

fn open(ctx: &egui::Context, path: &Path) -> App {
    let mut app = app(ctx);
    let result = crate::app::load_files(vec![path.to_path_buf()], &app.config, app.bed.center());
    app.finish_load(result);
    assert!(!app.plates.is_blank(), "{}", app.status);
    app
}

fn moved(x: f64, y: f64, z: f64) -> Transform {
    let mut t = Transform::IDENTITY;
    t.0[0][3] = x;
    t.0[1][3] = y;
    t.0[2][3] = z;
    t
}

/// A `size` box piece printing with `tool`, lying at `build`, assembled at `assembly`.
fn piece(
    id: u32,
    name: &str,
    size: [f32; 3],
    tool: u32,
    build: Transform,
    assembly: Transform,
) -> threemf::Object {
    let source = ResourceId {
        path: "3D/3dmodel.model".into(),
        id,
    };
    threemf::Object {
        height_ranges: vec![],
        layer_height_profile: vec![],
        brim_points: vec![],
        name: name.into(),
        source: source.clone(),
        parts: vec![Part {
            name: name.into(),
            kind: PartKind::Model,
            source,
            mesh: mica_core::mesh_edit::cuboid(size),
            source_mesh: None,
            painting: Default::default(),
            transform: Transform::IDENTITY,
            settings: Default::default(),
            metadata: Default::default(),
        }],
        instances: vec![Instance {
            transform: build,
            printable: true,
            plate: None,
            assembly: Some(assembly),
        }],
        settings: [("extruder".to_string(), tool.to_string())].into(),
        metadata: Default::default(),
    }
}

/// A 20 × 20 × 10 base (tool 1) and a 10 × 10 × 30 post (tool 2) lying on its side beside it;
/// assembled, the post stands upright on the base's middle.
fn project(path: &Path) {
    let mut lying = moved(140., 100., 5.);
    // A quarter turn about X: the post's 30 mm along Y.
    lying.0[1] = [0., 0., -1., 100.];
    lying.0[2] = [0., 1., 0., 5.];
    let p = Project {
        objects: vec![
            piece(
                1,
                "base.stl",
                [20., 20., 10.],
                1,
                moved(80., 100., 5.),
                moved(0., 0., 5.),
            ),
            piece(2, "post.stl", [10., 10., 30.], 2, lying, moved(0., 0., 25.)),
        ],
        ..Default::default()
    };
    threemf::write(path, &p, Flavour::Orca).unwrap();
}

/// Each object's box in the assembly, by name.
fn assembled(app: &App) -> Vec<(String, Vec3, Vec3)> {
    let mut out: Vec<_> = app
        .plates
        .plates
        .iter()
        .flat_map(|p| &p.objects)
        .filter_map(|o| {
            let m = o.assembly?;
            let mesh = crate::scene::transform_mesh(&o.mesh, m);
            let (a, b) = mesh.bounds();
            Some((o.name.clone(), Vec3::from(a), Vec3::from(b)))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() < 1e-3
}

#[test]
fn a_project_with_an_assembly_offers_assemble_and_assembles_in_one_step() {
    let ctx = egui::Context::default();
    let path = dir("open").join("pieces.3mf");
    project(&path);
    let mut app = open(&ctx, &path);
    // The notice outlives the frames after opening (the state-derived ones are re-synced).
    app.sync_notifications();
    app.sync_notifications();
    let pieces = assembled(&app);
    assert_eq!(pieces.len(), 2, "both pieces keep their assembly placement");
    assert!(
        near(pieces[0].1, Vec3::new(-10., -10., 0.)) && near(pieces[0].2, Vec3::new(10., 10., 10.)),
        "{pieces:?}"
    );
    assert!(
        near(pieces[1].1, Vec3::new(-5., -5., 10.)) && near(pieces[1].2, Vec3::new(5., 5., 40.)),
        "{pieces:?}"
    );
    assert!(
        app.notifications
            .list
            .iter()
            .any(|n| n.title == "2 pieces can be assembled"
                && n.actions.iter().any(|(l, _)| l == "Assemble")),
        "the import offers Assemble"
    );

    app.assemble();
    let objects = &app.plates.current().objects;
    assert_eq!(objects.len(), 1, "{}", app.status);
    let o = &objects[0];
    assert_eq!(o.name, "base assembly");
    let (lo, hi) = o.bounds();
    assert!(
        near(hi - lo, Vec3::new(20., 20., 40.)),
        "stands as assembled: {lo} {hi}"
    );
    assert!(lo.z.abs() < 1e-3, "on the bed");
    let region = o.region.as_ref().expect("a part per piece");
    let tools: Vec<_> = region
        .volumes
        .iter()
        .map(|v| v.config.raw("extruder").unwrap_or_default())
        .collect();
    assert_eq!(tools, ["1", "2"], "each piece keeps its tool");
    assert_eq!(o.parts.len(), 2);
    assert!(
        app.status.starts_with("Assembled 2 pieces into 1 object"),
        "{}",
        app.status
    );

    app.undo();
    assert_eq!(app.plates.current().objects.len(), 2, "one undo step");
}

#[test]
fn the_assembly_survives_moving_a_piece_and_an_orca_save_and_not_a_prusa_one() {
    let ctx = egui::Context::default();
    let path = dir("save").join("pieces.3mf");
    project(&path);
    let mut app = open(&ctx, &path);
    let before = assembled(&app);
    // Moving and turning a piece on the plate does not move it in the assembly.
    let o = &mut app.plates.current_mut().objects[1];
    o.position += Vec3::new(-30., 12., 0.);
    o.angle += 0.7;
    assert_eq!(assembled(&app), before);

    let orca = dir("orca").join("saved.3mf");
    app.save_project_to(&orca, Flavour::Orca).unwrap();
    let again = open(&ctx, &orca);
    let after = assembled(&again);
    assert_eq!(after.len(), 2);
    for (a, b) in before.iter().zip(&after) {
        assert!(near(a.1, b.1) && near(a.2, b.2), "{a:?} became {b:?}");
    }

    let prusa = dir("prusa").join("saved.3mf");
    app.save_project_to(&prusa, Flavour::Prusa).unwrap();
    assert!(
        assembled(&open(&ctx, &prusa)).is_empty(),
        "PrusaSlicer's 3MF has no assembly"
    );
}

#[test]
fn the_reader_keeps_the_items_and_the_writer_puts_them_back() {
    let path = dir("raw").join("pieces.3mf");
    project(&path);
    let p = threemf::load_3mf(&path).unwrap();
    let a = p.objects[1].instances[0].assembly.expect("read");
    assert_eq!(a.0[2][3], 25.);
    let out = dir("raw2").join("again.3mf");
    threemf::write(&out, &p, Flavour::Orca).unwrap();
    let q = threemf::load_3mf(&out).unwrap();
    assert_eq!(q.objects[1].instances[0].assembly, Some(a));
}
