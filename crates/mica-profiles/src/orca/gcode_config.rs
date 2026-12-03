// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/libslic3r/PrintConfig.cpp :: PrintConfigDef::init_fff_params
// Changes: Preserve native Studio profile or project settings that the slicing schema does not model.
// Source: orca@8500fcdcca src/libslic3r/Config.hpp :: ConfigOption::serialize
// Source: snapmaker-orca@b1831e5dcb src/libslic3r/GCode.cpp :: serialize_gcode_config_option
// Changes: Retain resolved native option text with its canonical baseline; flow variants
// Changes: have already been selected by Bundle::full_config_with_project.
use super::{Dialect, RawConfig, schema};
use mica_core::config::{Config, serialize_value};

pub(super) fn remember(config: &mut Config, raw: &RawConfig, dialect: Dialect) {
    let mut native = mica_core::config::native::NativeConfig::default();
    for (key, value) in raw {
        let def = schema::schema(dialect).get(key);
        let ty = if dialect == Dialect::StudioBbl {
            mica_gcode::full_config::studio_option_type(key)
        } else {
            def.and_then(|d| d["type"].as_str())
        };
        let Some(ty) = ty else { continue };
        let normalized = match def {
            Some(def) if key == "small_perimeter_speed" => {
                let mut def = def.clone();
                def["min"] = serde_json::Value::from(0);
                schema::normalized(value, &def)
            }
            Some(def) if ty != "String" && def["type"].as_str() == Some(ty) => {
                schema::normalized(value, def)
            }
            // Preserve a selected Studio value even if the engine has no matching definition.
            _ => Ok(value.clone()),
        };
        if let Ok(value) = normalized
            && let Ok(text) = schema::serialize_normalized(&value, ty)
        {
            // Parse/serialize numbers like ConfigOption::serialize (removing JSON's
            // insignificant trailing zeroes); string escaping remains upstream's.
            let text = schema::typed(&value, ty).map_or(text, |v| serialize_value(&v));
            native.options.insert(key.clone(), text);
        }
    }
    native.baseline = mica_core::config::native::current(config);
    native.typed_baseline = config
        .values()
        .map(|(k, v)| (k.into(), serialize_value(v)))
        .collect();
    config.native = std::sync::Arc::new(native);
}
