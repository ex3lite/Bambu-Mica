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
    // The biggest piece is the body (tool 1); the other a movable part with its own tool.
    assert_eq!(o.tools.0[0], Some(0));
    assert_eq!(o.volumes.len(), 1, "the post is a part");
    let post = &o.volumes[0];
    assert_eq!(post.kind, PartKind::Model);
    assert_eq!(
        crate::assembly::volume_tool(post),
        Some(1),
        "it keeps its tool"
    );
    let (a, b) = crate::scene::transform_mesh(&post.mesh, o.volume_transform(post)).bounds();
    assert!(
        near(Vec3::from(b) - Vec3::from(a), Vec3::new(10., 10., 30.)) && (a[2] - 10.).abs() < 1e-3,
        "the post stands on the base: {a:?} {b:?}"
    );
    // A click on the post alone (from the side, above the base) picks the assembled object,
    // and so does one from under the bed; painting keeps picking the body mesh only.
    let mid = (Vec3::from(a) + Vec3::from(b)) / 2.;
    let side = (mid - Vec3::X * 100., Vec3::X);
    assert!(crate::scene::picking::pick_face(objects, side.0, side.1).is_none());
    assert_eq!(
        crate::scene::picking::pick(objects, side.0, side.1),
        Some(0)
    );
    assert_eq!(
        crate::scene::picking::click_target(objects, None, side.0, side.1, false),
        Some((0, None))
    );
    // Selected, a click on the post picks the post itself (drill-down); Option-click too.
    assert_eq!(
        crate::scene::picking::click_target(objects, Some(0), side.0, side.1, false),
        Some((0, Some(post.id)))
    );
    assert_eq!(
        crate::scene::picking::click_target(objects, None, side.0, side.1, true),
        Some((0, Some(post.id)))
    );
    let under = (mid.with_z(-50.), Vec3::Z);
    assert_eq!(
        crate::scene::picking::pick(objects, under.0, under.1),
        Some(0)
    );
    let card = app
        .notifications
        .list
        .iter()
        .find(|n| n.title.starts_with("Assembled 2 pieces into 1 object"))
        .expect("the result as a card");
    assert!(
        card.actions
            .iter()
            .any(|(l, a)| l == "Undo" && *a == crate::notifications::Action::Undo)
    );

    app.undo();
    assert_eq!(app.plates.current().objects.len(), 2, "one undo step");
}

#[test]
fn assembled_pieces_stay_movable_parts_after_a_save_and_reopen() {
    let ctx = egui::Context::default();
    let path = dir("movable").join("pieces.3mf");
    project(&path);
    let mut app = open(&ctx, &path);
    app.assemble();
    let post = |app: &App| {
        let objects = &app.plates.current().objects;
        assert_eq!(objects.len(), 1);
        let o = &objects[0];
        let v = o
            .volumes
            .first()
            .expect("the post is still a part of its own");
        assert_eq!(v.kind, PartKind::Model);
        (
            crate::assembly::volume_tool(v),
            part_box(o, v),
            o.mesh.faces.len(),
        )
    };
    let before = post(&app);
    for (name, flavour) in [("orca", Flavour::Orca), ("prusa", Flavour::Prusa)] {
        let saved = dir(&format!("movable-{name}")).join("saved.3mf");
        app.save_project_to(&saved, flavour).unwrap();
        let again = open(&ctx, &saved);
        let after = post(&again);
        assert_eq!(after.0, before.0, "{name}: it keeps its tool");
        assert_eq!(after.2, before.2, "{name}: the body is not merged with it");
        assert!(
            near(after.1.0, before.1.0) && near(after.1.1, before.1.1),
            "{name}: {:?} became {:?}",
            before.1,
            after.1
        );
    }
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

/// World box of a part of `o`.
fn part_box(o: &crate::scene::Object, v: &crate::scene::Volume) -> (Vec3, Vec3) {
    let (a, b) = crate::scene::transform_mesh(&v.mesh, o.volume_transform(v)).bounds();
    (Vec3::from(a), Vec3::from(b))
}

#[test]
fn snap_to_face_stands_a_piece_on_another_and_turns_it() {
    let ctx = egui::Context::default();
    let path = dir("snap").join("pieces.3mf");
    // A 20 × 20 × 10 base (tool 1) and a 10 × 6 × 30 slab (tool 2) lying along Y beside it.
    let mut lying = moved(140., 100., 3.);
    lying.0[1] = [0., 0., -1., 100.];
    lying.0[2] = [0., 1., 0., 3.];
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
            piece(2, "slab.stl", [10., 6., 30.], 2, lying, moved(0., 0., 25.)),
        ],
        ..Default::default()
    };
    threemf::write(&path, &p, Flavour::Orca).unwrap();
    let mut app = open(&ctx, &path);
    // On a plate away from the first: the viewport picks faces among the plates' objects
    // shifted by their plate's offset, which the snap must take back off.
    let moved_pieces = std::mem::take(&mut app.plates.current_mut().objects);
    app.plates.add();
    let third = app.plates.add();
    app.plates.plates[third].objects = moved_pieces;
    app.select_plate(third);
    let offset = app.plates.offset(third);
    assert!(offset.length() > 100., "{offset}");
    let objects: Vec<_> = app.scene_objects().0.into_iter().take(2).collect();
    let (base, slab) = (&objects[0], &objects[1]);
    let centre = |o: &crate::scene::Object| {
        let (a, b) = o.bounds();
        (a + b) * 0.5
    };
    let mut cache = crate::snap::Cache::default();
    // The slab's end (it lies along Y: its +Y end), then the base's top.
    let end = crate::snap::face_under(
        &objects,
        &mut cache,
        centre(slab) + Vec3::new(0., 100., 0.),
        -Vec3::Y,
    )
    .expect("the slab's end");
    assert_eq!(end.object, slab.id);
    assert!((end.normal - Vec3::Y).length() < 1e-4, "{}", end.normal);
    let top = crate::snap::face_under(
        &objects,
        &mut cache,
        centre(base) + Vec3::new(0., 0., 100.),
        -Vec3::Z,
    )
    .expect("the base's top");
    assert_eq!(top.object, base.id);
    assert_eq!(top.triangles.len(), 2, "the whole top, nothing else");

    app.snap(end, top.clone());
    let objects = &app.plates.current().objects;
    assert_eq!(
        objects.len(),
        1,
        "the slab became a part of the base: {}",
        app.status
    );
    let o = &objects[0];
    assert_eq!(o.volumes.len(), 1);
    let v = &o.volumes[0];
    assert_eq!(
        crate::assembly::volume_tool(v),
        Some(1),
        "it keeps its tool"
    );
    let (a, b) = part_box(o, v);
    let size = b - a;
    assert!((size.z - 30.).abs() < 1e-3, "stands upright: {size}");
    assert!((a.z - 10.).abs() < 1e-3, "on the base's top: {a}");
    let mid = (a + b) * 0.5;
    assert!(
        (mid.truncate() - (top.centre - offset).truncate()).length() < 1e-3,
        "centred on the top: {mid} vs {}",
        top.centre - offset
    );
    assert!(
        (o.bounds().1.z - 40.).abs() < 1e-3,
        "the object's height counts the part"
    );

    // A quarter turn about the faces swaps its width and depth.
    app.snap_turn(1);
    let o = &app.plates.current().objects[0];
    let (a2, b2) = part_box(o, &o.volumes[0]);
    let size2 = b2 - a2;
    assert!(
        (size2.x - size.y).abs() < 1e-3 && (size2.y - size.x).abs() < 1e-3,
        "{size} turned to {size2}"
    );
    assert!((a2.z - 10.).abs() < 1e-3);

    app.undo();
    app.undo();
    assert_eq!(app.plates.current().objects.len(), 2, "two undo steps");
}

/// A 30 × 20 base on a small foot, and a loose 30 × 20 × 40 block: the block's end finds the
/// base's free top (its bottom is taken by the foot; no other face is the same shape).
#[test]
fn snap_finds_the_free_face_with_the_same_outline() {
    let ctx = egui::Context::default();
    let path = dir("mate").join("pieces.3mf");
    let p = Project {
        objects: vec![
            piece(
                1,
                "base.stl",
                [30., 20., 10.],
                1,
                moved(80., 100., 5.),
                moved(0., 0., 5.),
            ),
            piece(
                2,
                "foot.stl",
                [10., 10., 2.],
                1,
                moved(40., 100., 1.),
                moved(0., 0., -1.),
            ),
            piece(
                3,
                "block.stl",
                [30., 20., 40.],
                2,
                moved(160., 100., 20.),
                moved(300., 0., 20.),
            ),
        ],
        ..Default::default()
    };
    threemf::write(&path, &p, Flavour::Orca).unwrap();
    let mut app = open(&ctx, &path);
    app.assemble();
    let objects = app.plates.current().objects.clone();
    assert_eq!(objects.len(), 2, "base and foot assembled, the block apart");
    let by_name = |n: &str| objects.iter().find(|o| o.name == n).unwrap();
    let (base, block) = (by_name("base assembly"), by_name("block.stl"));
    let mut cache = crate::snap::Cache::default();
    let (lo, hi) = block.bounds();
    let top = crate::snap::face_under(
        &objects,
        &mut cache,
        (lo + hi) / 2. + Vec3::Z * 100.,
        -Vec3::Z,
    )
    .expect("the block's top");
    let mate = crate::snap::find_mate(&objects, &mut cache, &top).expect("a match");
    assert_eq!((mate.object, mate.volume), (base.id, None), "on the base");
    assert!(
        mate.normal.z > 0.99,
        "its top, not its bottom: {}",
        mate.normal
    );
    let (_, base_hi) = base.bounds();
    assert!((mate.centre.z - base_hi.z).abs() < 1e-3);
}
