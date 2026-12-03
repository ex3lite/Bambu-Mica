// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: prusaslicer@b028299c77 src/libslic3r/GCode.cpp :: GCodeGenerator::extrude_perimeters, GCodeGenerator::_extrude, cap_speed
// Source: orca@8500fcdcca src/libslic3r/GCode.cpp :: GCode::_extrude
// Source: bambustudio@23a3375893 src/libslic3r/GCode.cpp :: GCode::_extrude, GCode::calc_max_volumetric_speed
// Source: bambustudio@23a3375893 src/libslic3r/Flow.cpp :: Flow::mm3_per_mm
// Changes: Studio speeds use process and role flow ratios independently of filament E calibration.
// Source: orca@8500fcdcca src/libslic3r/Flow.cpp :: Flow::mm3_per_mm
// Changes: Orca volumetric caps use float32 path volume and the filament flow ratio, also used by role-based wipe speed. Independent Orca internal bridge speed, resolved against external bridge speed; first-layer non-wall roles use infill speed.
// Changes: Existing Mica roles, first-layer infill override, small perimeters and positive-only volumetric caps.
// Changes: Engine choices read mica_slicing_rules (mica_core::rules), not gcode_flavor or the presence of Orca keys (docs/slicing-rules.md).
use mica_core::{
    config::Config,
    geometry::{SCALE, polyline_length},
    settings::PrintSettings,
    toolpath::{ExtrusionPath, Role},
};

pub(crate) fn nominal_speed(
    c: &Config,
    s: &PrintSettings,
    path: &ExtrusionPath,
    first: bool,
) -> f64 {
    let mut speed = match path.role {
        Role::Skirt if s.adhesion.orca && s.adhesion.skirt_speed > 0.0 => s.adhesion.skirt_speed,
        Role::Skirt | Role::Brim => s.support_material_speed,
        Role::ExternalPerimeter => s.external_perimeter_speed,
        Role::Perimeter => s.perimeter_speed,
        Role::InternalInfill => s.infill_speed,
        Role::SolidInfill => s.solid_infill_speed,
        Role::TopSolidInfill => s.top_solid_infill_speed,
        Role::Ironing => s.ironing.speed,
        Role::GapFill => s.gap_fill_speed,
        Role::InternalBridgeInfill => c
            .abs_value("internal_bridge_speed", s.bridge_speed)
            .unwrap_or(s.bridge_speed),
        Role::OverhangPerimeter | Role::BridgeInfill => s.bridge_speed,
        Role::SupportMaterial => s.support_material_speed,
        Role::SupportMaterialInterface => s.support_material_interface_speed,
    };
    let threshold = s.small_features.small_perimeter_threshold;
    if threshold > 0. && matches!(path.role, Role::ExternalPerimeter | Role::Perimeter) {
        let orca = mica_core::rules::Rules::of(c).is_orca();
        let configured = orca || threshold != 6.5;
        let loop_length = path.seam.as_ref().and_then(|s| s.loop_length_mm);
        let length = if configured {
            loop_length.unwrap_or_else(|| polyline_length(&path.points) / SCALE)
        } else {
            polyline_length(&path.points) / SCALE
        };
        let is_loop =
            !configured || loop_length.is_some() || path.points.first() == path.points.last();
        if is_loop && length <= threshold * std::f64::consts::TAU {
            let base = if orca {
                s.external_perimeter_speed
            } else {
                s.perimeter_speed
            };
            speed = match c.abs_value("small_perimeter_speed", base) {
                Some(0.) if orca => 0.5 * base,
                Some(v) if v > 0. => v,
                _ => speed,
            };
        }
    }
    if first && !(path.role == Role::Skirt && s.adhesion.orca && s.adhesion.skirt_speed > 0.0) {
        let infill = c
            .abs_value("first_layer_infill_speed", speed)
            .unwrap_or(0.0);
        let orca_infill = mica_core::rules::Rules::of(c).is_orca()
            && !matches!(
                path.role,
                Role::Perimeter | Role::ExternalPerimeter | Role::OverhangPerimeter
            );
        speed = if (path.role == Role::SolidInfill || orca_infill) && infill > 0.0 {
            infill
        } else {
            c.abs_value("first_layer_speed", speed)
                .unwrap_or(s.first_layer_speed)
        };
    }
    speed
}

/// Feedrate limit before cooling, shared by ordinary paths and the overhang speed table.
#[derive(Clone, Copy)]
pub(crate) struct SpeedLimit {
    maximum: f64,
    auto: Option<f64>,
}

impl SpeedLimit {
    pub(crate) fn for_path(
        c: &Config,
        s: &PrintSettings,
        path: &ExtrusionPath,
        tool: usize,
        print_z: f64,
        flow_calibration: bool,
    ) -> Self {
        if s.adhesion.studio_bbl {
            let nominal_flow = studio_path_volume(path);
            let process = studio_ratio(c, "print_flow_ratio", 0);
            let surface = if path.role == Role::TopSolidInfill {
                studio_ratio(c, "top_solid_infill_flow_ratio", tool)
            } else if print_z - path.flow.height <= 1e-4 {
                studio_ratio(c, "initial_layer_flow_ratio", 0)
            } else {
                1.
            };
            // Calibration varies the process ratio, keeping the speed of each coupon constant.
            let flow = nominal_flow
                * surface
                * if flow_calibration && process > 0. {
                    1.
                } else {
                    process
                };
            let mut volumetric = s.filament_max_volumetric_speed;
            if matches!(
                studio_entry(c, "filament_adaptive_volumetric_speed", tool),
                Some("1" | "true")
            ) && let Some(fitted) = studio_fitted_limit(c, path, tool)
            {
                volumetric = volumetric.min(fitted);
            }
            let maximum = if volumetric > 0. && flow > 0. {
                volumetric / flow
            } else {
                f64::INFINITY
            };
            let auto_flow = if flow > 0. { flow } else { nominal_flow };
            let auto = (volumetric > 0. && auto_flow > 0.).then(|| volumetric / auto_flow);
            return Self { maximum, auto };
        }
        let mut maximum = f64::INFINITY;
        let flow = if mica_core::rules::Rules::of(c).is_orca() {
            // Orca's Flow::mm3_per_mm returns a float32 result through its double API.
            // Wipe::calculateWipeRetractionLengths uses the resulting pre-cooling speed.
            f64::from(path.mm3_per_mm() as f32) * s.extrusion_multiplier
        } else {
            path.mm3_per_mm()
        };
        for cap in [
            c.float("max_volumetric_speed").unwrap_or(0.0),
            s.filament_max_volumetric_speed,
        ] {
            if cap > 0.0 && flow > 0.0 {
                maximum = maximum.min(cap / flow);
            }
        }
        if path.role == Role::InternalInfill {
            use mica_core::fill::Pattern;
            let crossing = matches!(
                s.fill_pattern,
                Pattern::Grid
                    | Pattern::Triangles
                    | Pattern::Stars
                    | Pattern::Cubic
                    | Pattern::AdaptiveCubic
                    | Pattern::SupportCubic
            );
            let key = if crossing {
                "filament_infill_max_crossing_speed"
            } else {
                "filament_infill_max_speed"
            };
            if let Some(limit) = c.float(key).filter(|v| *v > 0.) {
                maximum = maximum.min(limit);
            }
        }
        Self {
            maximum,
            auto: None,
        }
    }

    pub(crate) fn apply(self, speed: f64) -> f64 {
        if speed == 0. {
            self.auto.unwrap_or(speed)
        } else {
            speed.min(self.maximum)
        }
    }
}

fn studio_path_volume(path: &ExtrusionPath) -> f64 {
    // Bridges, ironing and brick walls supply a separately calculated volume.
    // Keep that volume (including brick flow modulation) in the feedrate limit.
    if path.role.is_bridge() || path.role == Role::Ironing || path.brick.is_some() {
        return f64::from(path.mm3_per_mm() as f32);
    }
    // Studio stores ordinary bead dimensions as floats, evaluates the rounded
    // rectangle formula in double precision, then returns a float-valued area.
    let flow = mica_core::flow::Flow {
        width: f64::from(path.flow.width as f32),
        height: f64::from(path.flow.height as f32),
    };
    f64::from(flow.mm3_per_mm() as f32)
}

fn studio_entry<'a>(c: &'a Config, key: &str, index: usize) -> Option<&'a str> {
    let mut entries = c.extra(key)?.split(',');
    let first = entries.clone().next();
    entries.nth(index).or(first).map(str::trim)
}

fn studio_ratio(c: &Config, key: &str, index: usize) -> f64 {
    studio_entry(c, key, index)
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.)
        .unwrap_or(1.)
}

fn studio_fitted_limit(c: &Config, path: &ExtrusionPath, tool: usize) -> Option<f64> {
    let values =
        mica_core::config::unescape_strings(c.extra("volumetric_speed_coefficients")?).ok()?;
    let text = values.get(tool).or_else(|| values.first())?;
    let mut coefficients = text
        .split_whitespace()
        .filter_map(|v| v.parse::<f64>().ok());
    let mut polynomial = [0.; 6];
    for value in &mut polynomial {
        *value = coefficients.next()?;
    }
    if coefficients.next().is_some() || polynomial.iter().all(|v| *v == 0.) {
        return None;
    }
    let [a, b, c, d, e, f] = polynomial;
    let (h, w) = (path.flow.height, path.flow.width);
    Some(a * h * h + b * w * w + c * h * w + d * h + e * w + f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mica_core::{flow::Flow, geometry::Point};
    #[test]
    fn orca_radius_limit_zero_auto_and_percentage_speed() {
        let mut c = Config::defaults();
        mica_core::rules::Rules::OrcaSlicer.set(&mut c);
        c.set_raw("outer_wall_speed", "100").unwrap();
        c.set_raw("small_perimeter_speed", "50%").unwrap();
        let mut s = PrintSettings::core_one_hf04_speed_pla();
        s.external_perimeter_speed = 100.;
        s.filament_max_volumetric_speed = 0.;
        let mut path = ExtrusionPath {
            role: Role::Perimeter,
            points: vec![Point::from_mm(0., 0.), Point::from_mm(1., 0.)],
            flow: Flow::new(0.45, 0.2),
            overhang: None,
            perimeter_index: Some(1),
            seam: Some(Box::new(mica_core::seam::PathSeam {
                loop_length_mm: Some(20.),
                ..Default::default()
            })),
            brick: None,
        };
        s.small_features.small_perimeter_threshold = 3.;
        assert_eq!(nominal_speed(&c, &s, &path, false), s.perimeter_speed);
        s.small_features.small_perimeter_threshold = 4.;
        assert_eq!(nominal_speed(&c, &s, &path, false), 50.);
        c.set_raw("small_perimeter_speed", "0").unwrap();
        assert_eq!(nominal_speed(&c, &s, &path, false), 50.);
        c.set_raw("small_perimeter_speed", "-1").unwrap();
        assert_eq!(nominal_speed(&c, &s, &path, false), s.perimeter_speed);
        s.small_features.small_perimeter_threshold = 0.;
        assert_eq!(nominal_speed(&c, &s, &path, false), s.perimeter_speed);
        c.set_raw("small_perimeter_speed", "50%").unwrap();
        path.seam = None;
        s.small_features.small_perimeter_threshold = 4.;
        assert_eq!(nominal_speed(&c, &s, &path, false), s.perimeter_speed);
        path.role = Role::BridgeInfill;
        s.small_features.small_perimeter_threshold = 10.;
        assert_eq!(nominal_speed(&c, &s, &path, false), s.bridge_speed);
    }

    #[test]
    fn orca_volumetric_cap_uses_flow_ratio_for_extrusion_and_wipe_speed() {
        let mut c = Config::defaults();
        let s = PrintSettings {
            extrusion_multiplier: 0.98,
            filament_max_volumetric_speed: 15.,
            ..PrintSettings::core_one_hf04_speed_pla()
        };
        let path = ExtrusionPath {
            points: vec![Point::from_mm(0., 0.), Point::from_mm(10., 0.)],
            flow: Flow::new(0.45, 0.2),
            role: Role::Perimeter,
            overhang: None,
            perimeter_index: Some(1),
            seam: None,
            brick: None,
        };
        let prusa = SpeedLimit::for_path(&c, &s, &path, 0, 1., false).apply(300.);
        assert_eq!(prusa, 15. / path.mm3_per_mm());
        mica_core::rules::Rules::OrcaSlicer.set(&mut c);
        let orca = SpeedLimit::for_path(&c, &s, &path, 0, 1., false).apply(300.);
        assert_eq!(orca, 15. / (f64::from(path.mm3_per_mm() as f32) * 0.98));
    }

    #[test]
    fn studio_volume_cap_matches_cube_feedrates_and_role_flow_ratios() {
        let mut c = Config::defaults();
        mica_core::rules::Rules::OrcaSlicer.set(&mut c);
        let mut s = PrintSettings::core_one_hf04_speed_pla();
        s.adhesion.studio_bbl = true;
        s.filament_max_volumetric_speed = 21.;
        s.extrusion_multiplier = 0.98;
        let mut path = ExtrusionPath {
            points: vec![Point::from_mm(0., 0.), Point::from_mm(10., 0.)],
            flow: Flow::new(0.42, 0.2),
            role: Role::TopSolidInfill,
            overhang: None,
            perimeter_index: None,
            seam: None,
            brick: None,
        };
        // Studio release G-code for P1S (below the cap) and A1 mini (at the cap).
        let feed = |c: &Config, p: &ExtrusionPath, z, speed, calib| {
            60. * SpeedLimit::for_path(c, &s, p, 0, z, calib).apply(speed)
        };
        assert_eq!(feed(&c, &path, 20., 200., false), 12000.);
        path.flow = Flow::new(0.62, 0.30);
        let base = feed(&c, &path, 20.1, 150., false);
        assert_eq!(crate::writer::num(base, 3), "7559.13");
        c.set_raw("print_flow_ratio", "1.1").unwrap();
        c.set_raw("top_solid_infill_flow_ratio", "1.2").unwrap();
        c.set_raw("initial_layer_flow_ratio", "1.3").unwrap();
        let close =
            |got: f64, expected: f64| assert!((got - expected).abs() < 1e-8, "{got} vs {expected}");
        close(feed(&c, &path, 0.30, 150., false), base / 1.1 / 1.2);
        close(feed(&c, &path, 0.30, 150., true), base / 1.2);
        path.role = Role::Perimeter;
        close(feed(&c, &path, 0.30, 150., false), base / 1.1 / 1.3);
        close(feed(&c, &path, 0.60, 0., false), base / 1.1);
        c.set_raw("filament_adaptive_volumetric_speed", "1")
            .unwrap();
        c.set_raw("volumetric_speed_coefficients", "\"0 0 0 1 0 9.7\"")
            .unwrap();
        close(feed(&c, &path, 0.60, 150., false), base / 1.1 * 10. / 21.);
        c.set_raw("volumetric_speed_coefficients", "0 0 0 0 0 0")
            .unwrap();
        close(feed(&c, &path, 0.60, 150., false), base / 1.1);
    }

    #[test]
    fn first_layer_infill_small_perimeters_and_zero_cap() {
        let mut c = Config::defaults();
        c.set_raw("first_layer_infill_speed", "100").unwrap();
        c.set_raw("first_layer_speed", "45").unwrap();
        c.set_raw("small_perimeter_speed", "50%").unwrap();
        let s = PrintSettings {
            filament_max_volumetric_speed: 0.0,
            ..PrintSettings::core_one_hf04_speed_pla()
        };
        let mut path = ExtrusionPath {
            role: Role::SolidInfill,
            points: vec![Point::from_mm(0., 0.), Point::from_mm(10., 0.)],
            flow: Flow::new(0.45, 0.2),
            overhang: None,
            perimeter_index: None,
            seam: None,
            brick: None,
        };
        assert_eq!(nominal_speed(&c, &s, &path, true), 100.);
        path.role = Role::Perimeter;
        assert_eq!(nominal_speed(&c, &s, &path, true), 45.);
        assert_eq!(nominal_speed(&c, &s, &path, false), s.perimeter_speed * 0.5);
    }
}
