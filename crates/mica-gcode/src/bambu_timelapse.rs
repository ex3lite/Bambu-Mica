// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/libslic3r/GCode.cpp :: GCode::generate_timelapse_gcode, GCode::process_layer
// Source: bambustudio@23a3375893 src/libslic3r/GCode/GCodeProcessor.cpp :: GCodeProcessor::get_last_z_from_gcode
// Source: bambustudio@23a3375893 src/libslic3r/GCodeWriter.cpp :: GCodeWriter::eager_lift, spiral_arc_within_bed, travel_to_xyz, unlift
// Changes: Single-filament traditional timelapse at layer start (CoreXY) or before the first
// filled region (i3), with a layer-end fallback. Restore physical Z after the camera script.

use crate::custom_gcode::Process;
use crate::orca_motion::{Wipe, bambu_hop_height, bambu_hop_type};
use crate::writer::Writer;
use mica_core::config::Config;
use mica_core::settings::PrintSettings;
use mica_core::toolpath::{ExtrusionPath, Role};
use mica_template::Context;

pub(crate) struct Timelapse<'a> {
    gcode: &'a str,
    before_infill: bool,
}

impl<'a> Timelapse<'a> {
    pub fn from_config(c: &'a Config, bambu: bool) -> Result<Option<Self>, String> {
        let gcode = c.string("time_lapse_gcode").unwrap_or_default();
        if !bambu || gcode.is_empty() {
            return Ok(None);
        }
        let i3 = c.string("printer_structure") == Some("i3");
        if c.string("timelapse_type") == Some("1") {
            return Err("Smooth Bambu timelapse needs coordinated wipe-tower motion".into());
        }
        if !i3 && c.raw("farthest_point_timelapse").as_deref() == Some("1") {
            return Err("Bambu farthest-point timelapse positioning is not implemented".into());
        }
        Ok(Some(Self {
            gcode,
            before_infill: i3 && !c.bool("spiral_vase").unwrap_or(false),
        }))
    }

    pub fn insertion_index(&self, paths: &[ExtrusionPath]) -> usize {
        if !self.before_infill {
            return 0;
        }
        paths
            .iter()
            .position(|p| {
                matches!(
                    p.role,
                    Role::InternalInfill
                        | Role::SolidInfill
                        | Role::TopSolidInfill
                        | Role::BridgeInfill
                        | Role::InternalBridgeInfill
                )
            })
            .unwrap_or(paths.len())
    }

    /// The camera script can relocate the head inside firmware even without explicit XY words.
    pub fn emit(
        &self,
        before_fill: bool,
        first_layer: bool,
        process: &Process<'_>,
        ctx: &mut Context,
        w: &mut Writer,
        c: &Config,
        settings: &PrintSettings,
        wipe: &mut Wipe,
    ) -> Result<(), String> {
        if (self.before_infill && before_fill) || c.bool("retract_layer_change").unwrap_or(true) {
            wipe.retract(w, c, settings);
            let height = bambu_hop_height(c, w);
            let rise = height - w.lifted();
            if settings.retract_length > 0. && rise >= 1e-4 {
                let key = if first_layer {
                    "initial_layer_travel_acceleration"
                } else {
                    "travel_acceleration"
                };
                w.set_travel_acceleration(c.float(key).unwrap_or(0.));
                let speed = if settings.travel_speed_z == 0. {
                    settings.travel_speed
                } else {
                    settings.travel_speed_z
                };
                let ij = match bambu_hop_type(c) {
                    "Auto Lift" | "Spiral Lift" | "Slope Lift" => spiral_offset(c, w, rise),
                    _ => None,
                };
                w.bambu_eager_lift(height, ij, speed);
            }
        }
        // Studio captures its writer's position after the template's writable
        // placeholders have been processed. The raw restore must preserve m_lifted.
        let text = process("time_lapse_gcode", self.gcode, ctx, w)?;
        let z = w.z();
        let physical_z = z + w.z_offset();
        let last_z = text
            .lines()
            .filter_map(|line| {
                let code = line.split(';').next().unwrap_or_default();
                let mut words = code.split_whitespace();
                if !matches!(words.next(), Some("G0" | "G1" | "G2" | "G3" | "M9711")) {
                    return None;
                }
                words.find_map(|word| word.strip_prefix('Z')?.parse::<f64>().ok())
            })
            .last();
        w.raw_nonempty(&text);
        let mut final_z = z;
        if let Some(last) = last_z {
            if (last - physical_z).abs() > 1e-4 {
                w.raw(&format!("G1 Z{physical_z:.3}"));
            } else {
                final_z = last - w.z_offset();
            }
        }
        w.forget_position(final_z);
        Ok(())
    }
}

/// Studio uses a one-turn G3 for the eager hop irrespective of extrusion arc fitting.
/// The fixed slope threshold is 3 degrees. Try both X directions, then both Y directions.
fn spiral_offset(c: &Config, w: &Writer, rise: f64) -> Option<(f64, f64)> {
    let (x, y) = w.position()?;
    let (ox, oy) = w.tool_offset();
    let radius = rise / (std::f64::consts::TAU * 3f64.to_radians().atan());
    let points = c.points("bed_shape").unwrap_or_default();
    let bounds = points.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[x0, y0, x1, y1], &(x, y)| [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
    );
    [(radius, 0.), (-radius, 0.), (0., radius), (0., -radius)]
        .into_iter()
        .find(|&(i, j)| {
            let (cx, cy) = (x - ox + i, y - oy + j);
            points.len() < 3
                || (cx - radius >= bounds[0]
                    && cy - radius >= bounds[1]
                    && cx + radius <= bounds[2]
                    && cy + radius <= bounds[3])
        })
}

/// GCodeWriter::travel_to_xyz when the camera or startup G-code left XY unknown.
/// An eager lift is already physical. A lazy lift is measured from the preceding
/// physical Z and resolved on the first travel, even across a layer change.
pub(crate) fn travel_from_unknown(
    w: &mut Writer,
    c: &Config,
    to: [f64; 3],
    retract: bool,
    speed: f64,
    z_speed: f64,
) {
    let [x, y, z] = to;
    if w.lifted() > 0. {
        w.travel_to(x, y, speed);
        w.unlift_to(z, z_speed);
        return;
    }
    let lift = if retract { bambu_hop_height(c, w) } else { 0. };
    let travel_z = if lift > 0. { (w.z() + lift).max(z) } else { z };
    if lift > 0. && travel_z > w.z() && bambu_hop_type(c) == "Normal Lift" {
        w.move_z(travel_z, z_speed);
    }
    w.travel_to(x, y, speed);
    w.move_z(travel_z, z_speed);
    w.move_z(z, z_speed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Flavor;
    use crate::templates;
    use mica_core::config::{ConfigValue, Value};

    #[test]
    fn firmware_guarded_camera_moves_restore_z_and_force_the_next_xy_travel() {
        let c = Config::default();
        let mut w = Writer::with_config(Flavor::BambuMarlin, &c);
        w.travel_to_xyz_force([90., 90., 0.6], 100., 10.);
        let camera = Timelapse {
            gcode: "M622 J1\nG0 Z{max_layer_z + 0.4}\nG1 X-13 F3000\nM623",
            before_infill: true,
        };
        let mut ctx = Context::new();
        templates::set_layer_vars(&mut ctx, 2, 0.6, 0.6);
        let process = |name: &str, tpl: &str, ctx: &mut Context, _: &mut Writer| {
            templates::run(name, tpl, ctx)
        };
        let mut s = PrintSettings::core_one_hf04_speed_pla();
        s.retract_length = 0.;
        camera
            .emit(
                true,
                false,
                &process,
                &mut ctx,
                &mut w,
                &c,
                &s,
                &mut Wipe::default(),
            )
            .unwrap();
        assert!(w.position().is_none());
        assert_eq!(w.z(), 0.6);
        assert!(
            w.into_string()
                .contains("M622 J1\nG0 Z1\nG1 X-13 F3000\nM623\nG1 Z0.600\n")
        );
    }

    fn camera_profile() -> (Config, PrintSettings) {
        let mut c = Config::default();
        mica_core::rules::Rules::OrcaSlicer.set(&mut c);
        for (key, value) in [
            ("retract_lift", "0.4"),
            ("retract_lift_above", "0"),
            ("retract_lift_below", "179"),
            ("z_hop_types", "Auto Lift"),
            ("bed_shape", "0x0,180x0,180x180,0x180"),
            ("wipe", "1"),
            ("wipe_distance", "2"),
            ("retract_before_wipe", "0%"),
        ] {
            c.set_raw(key, value).unwrap();
        }
        let settings = PrintSettings {
            retract_length: 1.4,
            retract_speed: 30.,
            travel_speed: 700.,
            travel_speed_z: 0.,
            ..PrintSettings::core_one_hf04_speed_pla()
        };
        (c, settings)
    }

    fn emit_literal(
        camera: &Timelapse<'_>,
        w: &mut Writer,
        c: &Config,
        st: &PrintSettings,
        wipe: &mut Wipe,
    ) {
        camera
            .emit(
                true,
                false,
                &|_, tpl, _, _| Ok(tpl.into()),
                &mut Context::new(),
                w,
                c,
                st,
                wipe,
            )
            .unwrap();
    }

    #[test]
    fn a1_mini_finishes_wiping_before_the_hop_and_returns_at_clearance() {
        let (c, s) = camera_profile();
        let mut w = Writer::with_config(Flavor::BambuMarlin, &c);
        w.apply_template_state(Some([99.69, 99.609, 0.3]), 0., 0.);
        let mut wipe = Wipe::default();
        wipe.set_path(&[[99.69, 99.609], [97.69, 99.609]], 0);
        let camera = Timelapse {
            gcode: "M622 J1\nG1 Z0.7\nG1 X-13\nM623",
            before_infill: true,
        };
        emit_literal(&camera, &mut w, &c, &s, &mut wipe);
        travel_from_unknown(&mut w, &c, [98., 82., 0.3], true, 700., 700.);
        w.unretract(30.);
        assert!(w.as_str().contains(
            "G1 X97.69 Y99.609 E-1.33\n; WIPE_END\nG1 E-.07 F1800\nG17\nG3 Z.7 I1.217 J0 P1 F42000"
        ));
        assert!(
            w.as_str()
                .contains("M623\nG1 X98 Y82 F42000\nG1 Z.3 F42000\nG1 E1.4 F1800")
        );
    }

    #[test]
    fn p1s_shutter_alone_invalidates_xy_and_layer_change_consumes_part_of_the_hop() {
        let (c, s) = camera_profile();
        let mut w = Writer::with_config(Flavor::BambuMarlin, &c);
        let mut wipe = Wipe::default();
        let camera = Timelapse {
            gcode: "M971 S11 C10 O0",
            before_infill: false,
        };
        emit_literal(&camera, &mut w, &c, &s, &mut wipe);
        assert!(w.as_str().contains("G1 Z.4 F42000\nM971 S11 C10 O0"));
        travel_from_unknown(&mut w, &c, [80., 80., 0.2], true, 700., 700.);
        w.unretract(30.);
        emit_literal(&camera, &mut w, &c, &s, &mut wipe);
        assert!(w.position().is_none());
        travel_from_unknown(&mut w, &c, [80., 80., 0.4], true, 700., 700.);
        assert!(w.as_str().ends_with(
            "G3 Z.6 I1.217 J0 P1 F42000\nM971 S11 C10 O0\nG1 X80 Y80 F42000\nG1 Z.4 F42000\n"
        ));
        assert_eq!(w.lifted(), 0.);
    }

    #[test]
    fn camera_respects_hop_limits_top_up_and_bed_edges() {
        let (mut c, s) = camera_profile();
        let camera = Timelapse {
            gcode: "G0 Z20",
            before_infill: true,
        };
        for (x, y, z, partial, lift_line, restore) in [
            (180., 90., 0.3, 0., "G3 Z.7 I-1.217 J0 P1", "G1 Z0.700"),
            (180., 180., 0.3, 0., "G1 Z.7 F42000", "G1 Z0.700"),
            (90., 90., 0.3, 0.2, "G3 Z.7 I.608 J0 P1", "G1 Z0.700"),
            (90., 90., 180., 0., "G1 E-1.4 F1800\nG0 Z20", "G1 Z180.000"),
        ] {
            let mut w = Writer::with_config(Flavor::BambuMarlin, &c);
            w.apply_template_state(Some([x, y, z]), 0., 0.);
            w.lift(partial, 700.);
            emit_literal(&camera, &mut w, &c, &s, &mut Wipe::default());
            assert!(w.as_str().contains(lift_line), "{}", w.as_str());
            assert!(w.as_str().contains(restore));
        }
        c.set_raw("retract_lift_below", "0").unwrap();
        let mut w = Writer::with_config(Flavor::BambuMarlin, &c);
        w.apply_template_state(Some([90., 90., 0.3]), 0., 0.);
        emit_literal(&camera, &mut w, &c, &s, &mut Wipe::default());
        assert_eq!(w.lifted(), 0.);
    }

    #[test]
    fn zero_retraction_still_wipes_without_lifting_and_layer_end_honors_the_toggle() {
        let (mut c, mut s) = camera_profile();
        c.set_raw("retract_layer_change", "0").unwrap();
        s.retract_length = 0.;
        let mut w = Writer::with_config(Flavor::BambuMarlin, &c);
        w.apply_template_state(Some([90., 90., 0.3]), 0., 0.);
        let mut wipe = Wipe::default();
        wipe.set_path(&[[90., 90.], [92., 90.]], 0);
        let camera = Timelapse {
            gcode: "M971",
            before_infill: true,
        };
        emit_literal(&camera, &mut w, &c, &s, &mut wipe);
        assert!(w.as_str().contains("G1 X92 Y90 E0\n; WIPE_END\nM971"));
        assert_eq!(w.lifted(), 0.);

        s.retract_length = 1.4;
        w.apply_template_state(Some([90., 90., 0.3]), 0., 0.);
        wipe.set_path(&[[90., 90.], [92., 90.]], 0);
        camera
            .emit(
                false,
                false,
                &|_, tpl, _, _| Ok(tpl.into()),
                &mut Context::new(),
                &mut w,
                &c,
                &s,
                &mut wipe,
            )
            .unwrap();
        assert!(w.as_str().ends_with("; WIPE_END\nM971\nM971\n"));
        assert_eq!(w.retracted(), 0.);
        assert_eq!(w.lifted(), 0.);
    }

    #[test]
    fn camera_restore_uses_the_position_left_by_writable_template_variables() {
        let (c, mut s) = camera_profile();
        s.retract_length = 0.;
        let mut w = Writer::with_config(Flavor::BambuMarlin, &c);
        w.apply_template_state(Some([90., 90., 0.3]), 0., 0.);
        let camera = Timelapse {
            gcode: "M9711 Z2",
            before_infill: true,
        };
        let process = |_: &str, tpl: &str, _: &mut Context, w: &mut Writer| {
            w.apply_template_state(Some([90., 90., 0.71]), 0., 0.);
            Ok(tpl.into())
        };
        camera
            .emit(
                true,
                false,
                &process,
                &mut Context::new(),
                &mut w,
                &c,
                &s,
                &mut Wipe::default(),
            )
            .unwrap();
        assert_eq!(w.z(), 0.71);
        assert!(w.as_str().ends_with("M9711 Z2\nG1 Z0.710\n"));
    }

    #[test]
    fn unsupported_camera_routes_are_reported_only_for_bambu_with_a_camera_script() {
        let mut c = Config::default();
        c.set(
            "time_lapse_gcode",
            ConfigValue::Scalar(Value::String("M971".into())),
        );
        c.set(
            "timelapse_type",
            ConfigValue::Scalar(Value::Enum("1".into())),
        );
        assert!(Timelapse::from_config(&c, true).is_err());
        assert!(Timelapse::from_config(&c, false).unwrap().is_none());
        c.set(
            "time_lapse_gcode",
            ConfigValue::Scalar(Value::String(String::new())),
        );
        assert!(Timelapse::from_config(&c, true).unwrap().is_none());
    }
}
