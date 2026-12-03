// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

use mica_core::{input, mesh::TriangleMesh, print_job::ToolAssignments, progress::Silent};
use mica_profiles::orca::{self, Dialect, mapping::Disposition};
use std::collections::BTreeMap;

#[test]
fn studio_auto_survives_mapping_and_blocks_only_active_tree_generation() {
    // The pinned BBL fdm_process_common.json values on a standard P1S project.
    let raw = BTreeMap::from([
        ("tree_support_wall_count".into(), "-1".into()),
        ("support_type".into(), "tree(auto)".into()),
        ("enable_support".into(), "0".into()),
    ]);
    let studio = orca::map_config(&raw, Dialect::StudioBbl);
    assert_eq!(studio.report.count(Disposition::Rejected), 0);
    assert_eq!(studio.orca["tree_support_wall_count"], "-1");
    assert_eq!(studio.config.int("tree_support_wall_count"), Some(-1));
    assert_eq!(studio.config.extra("tree_support_wall_count"), Some("-1"));
    assert_eq!(
        studio.config.native.options["tree_support_wall_count"],
        "-1"
    );
    assert_eq!(
        studio.config.bool("support_material_with_sheath"),
        Some(false)
    );
    let sparse = orca::mapping::map_sparse(&raw, Dialect::StudioBbl);
    assert!(
        sparse
            .config
            .get("support_tree_branch_diameter_double_wall")
            .is_none()
    );
    for dialect in [Dialect::Orca242, Dialect::Snapmaker240] {
        assert_eq!(
            orca::map_config(&raw, dialect)
                .report
                .count(Disposition::Rejected),
            1
        );
    }
    assert!(orca::accepts("tree_support_wall_count", "-2", Dialect::StudioBbl).is_err());
    let mut plate = studio.config;
    plate.set_raw("use_relative_e_distances", "1").unwrap();
    // An unprintable mesh makes reaching the subsequent placement check observable without slicing.
    let check = |style, key, value| {
        let mut object = plate.clone();
        object.set_raw("support_material_style", style).unwrap();
        object.set_raw(key, value).unwrap();
        let item = input::InputObject::plain(
            "test object",
            1,
            1,
            TriangleMesh::default(),
            ToolAssignments([None; 5]),
            object,
        );
        input::prepare_plate(vec![item], &plate, &|_| Box::new(Silent))
            .err()
            .unwrap()
    };
    for (key, value) in [
        ("support_material", "1"),
        ("support_material_enforce_layers", "2"),
        ("raft_layers", "1"),
    ] {
        for style in ["organic", "tree"] {
            let error = check(style, key, value);
            assert!(
                error.contains("test object: Bambu Studio tree_support_wall_count=-1 (Auto)"),
                "{error}"
            );
        }
    }
    for (style, enabled) in [
        ("organic", "0"),
        ("tree", "0"),
        ("grid", "1"),
        ("snug", "1"),
    ] {
        let error = check(style, "support_material", enabled);
        assert_eq!(error, "test object: model has no triangles");
    }
}

#[test]
fn official_p1s_default_process_prepares_cube20() {
    use mica_core::print::LayerSource;

    let root = mica_testkit::upstream("bambustudio/resources/profiles");
    if !mica_testkit::require_fixture(root.join("BBL.json"), "official Bambu Studio profiles") {
        return;
    }
    let (bundle, _) =
        orca::discovery::load_installed(Some(&root), orca::discovery::STUDIO_BBL).unwrap();
    let config = bundle
        .single_tool_config(
            "Bambu Lab P1S 0.4 nozzle",
            "0.20mm Standard @BBL X1C",
            "Bambu PLA Basic @BBL P1S 0.4 nozzle",
            None,
        )
        .unwrap();
    assert_eq!(config.int("tree_support_wall_count"), Some(-1));
    assert_eq!(config.bool("support_material"), Some(false));
    let input = input::load(
        &[mica_testkit::model("cube20.stl")],
        input::bed_center(&config),
        false,
        true,
        0,
        &BTreeMap::new(),
        &config,
        &mica_profiles::project::Mapper::default(),
    )
    .unwrap();
    let plate = input::build_print(input.objects, &config, Default::default(), &|_| {
        Box::new(Silent)
    })
    .unwrap();
    assert_eq!(plate.layer_count(), 100);
    assert!((plate.layer_z(99).0 - 20.).abs() < 0.001);
}
