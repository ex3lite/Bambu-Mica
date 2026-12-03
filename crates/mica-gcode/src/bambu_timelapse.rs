// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/libslic3r/GCode.cpp :: GCode::generate_timelapse_gcode, GCode::process_layer
// Source: bambustudio@23a3375893 src/libslic3r/GCode/GCodeProcessor.cpp :: GCodeProcessor::get_last_z_from_gcode
// Changes: Single-filament traditional timelapse at layer start (CoreXY) or before the first
// filled region (i3), with a layer-end fallback. Restore physical Z after the camera script.

use crate::custom_gcode::Process;
use crate::orca_motion::Wipe;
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

    /// The firmware may skip part of a conditional camera script. Make the next XY travel
    /// absolute even when it would otherwise be elided at an apparently unchanged position.
    pub fn emit(
        &self,
        before_fill: bool,
        process: &Process<'_>,
        ctx: &mut Context,
        w: &mut Writer,
        c: &Config,
        settings: &PrintSettings,
        wipe: &mut Wipe,
    ) -> Result<bool, String> {
        if (self.before_infill && before_fill) || c.bool("retract_layer_change").unwrap_or(true) {
            wipe.retract(w, c, settings);
        }
        let z = w.z();
        let physical_z = z + w.z_offset();
        let text = process("time_lapse_gcode", self.gcode, ctx, w)?;
        let mut moves_xy = false;
        let mut last_z = None;
        for line in text.lines() {
            let code = line.split(';').next().unwrap_or_default();
            let mut words = code.split_whitespace();
            if !matches!(words.next(), Some("G0" | "G1" | "G2" | "G3" | "M9711")) {
                continue;
            }
            for word in words {
                if let Some(value) = word.strip_prefix('Z').and_then(|v| v.parse::<f64>().ok()) {
                    last_z = Some(value);
                }
                moves_xy |= word.starts_with(['X', 'Y']);
            }
        }
        w.raw_nonempty(&text);
        if last_z.is_some_and(|last| (last - physical_z).abs() > 1e-4) {
            w.raw(&format!("G1 Z{physical_z:.3}"));
        }
        if moves_xy {
            w.forget_position(z);
        }
        Ok(moves_xy)
    }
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
        let moved = camera
            .emit(
                true,
                &process,
                &mut ctx,
                &mut w,
                &c,
                &s,
                &mut Wipe::default(),
            )
            .unwrap();
        assert!(moved);
        assert!(w.position().is_none());
        assert_eq!(w.z(), 0.6);
        assert!(
            w.into_string()
                .contains("M622 J1\nG0 Z1\nG1 X-13 F3000\nM623\nG1 Z0.600\n")
        );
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
