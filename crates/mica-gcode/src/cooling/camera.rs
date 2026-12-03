// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/libslic3r/GCode/GCodeEditor.cpp :: GCodeEditor::parse_layer_gcode
// Source: bambustudio@23a3375893 src/libslic3r/Circle.cpp :: ArcSegment::calc_arc_radian
// Changes: Estimate the camera template’s XY detour against the current Rust cooling plan.

//! Fixed XY motion added by the BBL camera script. The normal travel plan already
//! accounts for the direct transfer between paths, so replace that leg with the
//! move from the end of the camera script. Cooling parses both firmware branches.

use mica_core::config::Config;
use mica_template::Context;

/// Only print-constant BBL camera inputs and per-layer scalars are evaluated ahead
/// of emission. Scripts depending on writer state or user-defined globals still
/// run normally at their insertion point. They have no estimated camera detour.
/// The preview context cannot change the writer or the actual template context.
pub(crate) struct CameraTiming<'a> {
    template: &'a str,
    context: Context,
}

impl<'a> CameraTiming<'a> {
    pub(crate) fn new(template: &'a str, config: &Config, print: &Context) -> Option<Self> {
        let mut context = Context::new();
        if config.native.studio_bbl_machine == Some(true) {
            context.enable_studio_float_vectors();
        }
        // Copy only referenced print inputs before the first template modifies its
        // context. Per-layer values are bound at the point of estimation below.
        for name in template.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            if matches!(
                name,
                "global"
                    | "random"
                    | "is_nil"
                    | "exists"
                    | "current_object_idx"
                    | "zhop"
                    | "position"
                    | "e_position"
                    | "e_retracted"
                    | "e_restart_extra"
                    | "extruded_volume"
                    | "extruded_volume_total"
                    | "extruded_weight"
                    | "extruded_weight_total"
            ) {
                return None;
            }
            if context.get(name).is_none()
                && let Some(value) = print.get(name)
            {
                context.set(name, value.clone());
            }
        }
        Some(Self { template, context })
    }

    pub(crate) fn detour(
        &mut self,
        layer_num: i64,
        z: f64,
        max_z: f64,
        from: (f64, f64),
        to: Option<(f64, f64)>,
        travel_speed: f64,
    ) -> f64 {
        crate::templates::set_layer_vars(&mut self.context, layer_num, z, max_z);
        mica_template::process(self.template, &mut self.context)
            .map_or(0., |text| xy_detour(&text, from, to, travel_speed))
    }
}

/// GCodeEditor recognizes motion only at column zero and interprets each XY
/// destination in absolute coordinates. It does not interpret M622/M623 or M400.
fn xy_detour(text: &str, from: (f64, f64), to: Option<(f64, f64)>, travel_speed: f64) -> f64 {
    if travel_speed <= 0. {
        return 0.;
    }
    let (mut x, mut y) = from;
    let mut speed = travel_speed;
    let mut time = 0.;
    for line in text.lines() {
        let Some((command, parameters)) = line.split_once(' ') else {
            continue;
        };
        if !matches!(command, "G0" | "G1" | "G2" | "G3" | "G92") {
            continue;
        }
        let (mut nx, mut ny) = (x, y);
        let (mut i, mut j) = (0., 0.);
        for word in parameters
            .split(';')
            .next()
            .unwrap_or_default()
            .split_ascii_whitespace()
        {
            let Some((axis, value)) = word.split_at_checked(1) else {
                continue;
            };
            let Some(v) = value.parse::<f64>().ok().filter(|v| v.is_finite()) else {
                continue;
            };
            match axis {
                "X" => nx = v,
                "Y" => ny = v,
                "I" => i = v,
                "J" => j = v,
                "F" => speed = v / 60.,
                _ => (),
            }
        }
        if command != "G92" && speed > 0. {
            let (dx, dy) = (nx - x, ny - y);
            let distance = if matches!(command, "G2" | "G3") {
                let a = (-j).atan2(-i);
                let b = (dy - j).atan2(dx - i);
                let angle = if dx.hypot(dy) < 1e-6 {
                    std::f64::consts::TAU
                } else if command == "G3" {
                    (b - a).rem_euclid(std::f64::consts::TAU)
                } else {
                    (a - b).rem_euclid(std::f64::consts::TAU)
                };
                i.hypot(j) * angle
            } else {
                dx.hypot(dy)
            };
            time += distance / speed;
        }
        (x, y) = (nx, ny);
    }
    if let Some((tx, ty)) = to {
        time += ((tx - x).hypot(ty - y) - (tx - from.0).hypot(ty - from.1)) / travel_speed;
    }
    time
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cooling::{CoolingConfig, Move, slow_down};
    use mica_template::Var;

    #[test]
    fn guarded_camera_park_and_return_count_toward_bambu_layer_cooling() {
        let config = Config::default();
        let mut print = Context::new();
        print.set("first_layer_center_no_wipe_tower", Var::floats([90., 90.]));
        let script = "{if layer_num > 1}M622 J1\nG92 E0\nG1 X0 Y{first_layer_center_no_wipe_tower[1]} F18000\nG1 X-13 F3000\nM400 P300\nG1 X0 F18000\n  G0 X187 Y178 F20000\nM623\n{endif}";
        let mut timing = CameraTiming::new(script, &config, &print).unwrap();
        let from = (97.69, 99.609);
        let to = Some((99.384, 81.705));
        assert_eq!(timing.detour(0, 0.3, 0.3, from, to, 700.), 0.);
        let extra = timing.detour(32, 9.9, 9.9, from, to, 700.);
        let direct = 1.694_f64.hypot(-17.904) / 700.;
        assert!((extra + direct - 0.773009).abs() < 1e-6);
        let cfg = CoolingConfig {
            slowdown_below_layer_time: 6.,
            ..CoolingConfig::default()
        };
        let path = Move {
            length_mm: 650.,
            speed: 125.,
            adjustable: true,
            ..Move::default()
        };
        let mut moves = [path];
        slow_down(&mut moves, 0.3, &cfg);
        assert!(moves[0].speed < path.speed);
        assert!(slow_down(&mut [path], 0.3 + extra, &cfg) > 6.006);
    }

    #[test]
    fn full_and_quarter_arcs_use_their_xy_length() {
        let t = xy_detour(
            "G2 X1 Y0 I-1 J0 F600\nG3 X0 Y1 I-1 J0",
            (1., 0.),
            None,
            100.,
        );
        assert!((t - (std::f64::consts::TAU + std::f64::consts::FRAC_PI_2) / 10.).abs() < 1e-10);
    }

    #[test]
    fn shutter_and_writer_dependent_templates_leave_xy_estimate_unchanged() {
        let c = Config::default();
        let print = Context::new();
        for script in [
            "M622 J1\nM971 S11 C10 O0\nM623",
            "G1 X{late_user_variable} F6000",
        ] {
            let mut timing = CameraTiming::new(script, &c, &print).unwrap();
            assert_eq!(
                timing.detour(4, 1., 1., (10., 10.), Some((25., 35.)), 500.),
                0.
            );
        }
        assert!(CameraTiming::new("G1 X{position[0]} F6000", &c, &print).is_none());
        let mut print = print;
        print.set("zhop", Var::float(0.));
        assert!(CameraTiming::new("G1 X{100 * zhop}", &c, &print).is_none());
        assert!(CameraTiming::new("G1 X{random(1,2)}", &c, &print).is_none());
        assert!(CameraTiming::new("{global n = 1}", &c, &print).is_none());
    }
}
