// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: orca@8500fcdcca src/libslic3r/PresetBundle.cpp :: PresetBundle::load_vendor_configs_from_json, PresetBundle::full_fff_config
// Source: orca@8500fcdcca src/libslic3r/Preset.cpp :: PresetCollection::load_presets, Preset::normalize
// Source: orca@8500fcdcca src/libslic3r/Preset.cpp :: is_compatible_with_printer, is_compatible_with_print
// Source: snapmaker-orca@b1831e5dcb src/libslic3r/PresetBundle.cpp :: PresetBundle::full_fff_config
// Source: bambustudio@23a3375893 src/libslic3r/PresetBundle.cpp :: load_vendor_configs_from_json
// Source: bambustudio@23a3375893 src/libslic3r/Config.cpp :: ConfigBase::diff
// Source: bambustudio@23a3375893 src/libslic3r/PrintConfig.cpp :: filament_options_with_variant, DynamicPrintConfig::get_index_for_extruder
// Changes: Resolve Studio vendor includes lazily, in declaration order, within their vendor and kind.
// Changes: Read-only importer, lazy name-based inheritance, explicit errors, retained unknown keys;
// Source: bambustudio@23a3375893 src/slic3r/GUI/Plater.cpp :: Sidebar::update_presets
// Changes: Prepare selects the single physical nozzle flow, projects printer/process/filament rows and keeps both machine-limit modes.
// Changes: one filament per tool, no GUI/cloud state; Snapmaker flow variants reduce to each tool's selected segment.
// Source: snapmaker-orca@b1831e5dcb src/libslic3r/PrintConfig.cpp :: get_config_idx, filament_flow_variant_options
// Changes: default_raw (Orca's full defaults); an empty default_bed_type falls back to Cool Plate.
// Source: orca@8500fcdcca src/libslic3r/Preset.cpp :: Preset::get_default_bed_type
// Changes: a numeric default_bed_type names Orca's BedType plate.
// Changes: machine-only vendor loading for the printer gallery; compatibility lists flatten
// Changes: and map the printer / process once (original Mica code).

//! Orca vendor/user JSON profiles. See `orca/README.md` for source evidence and limits.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Component, Path};

use serde_json::Value;

pub mod discovery;
mod flow_variant;
mod gcode_config;
mod legacy;
pub mod mapping;
mod schema;
pub use mapping::{MappingReport, MappingResult, map_config};
pub use schema::{accepts, option_scope, option_text, option_type, set_option_text};

/// JSON-shaped option values: strings or arrays of strings. Unknown values remain lossless.
pub type RawConfig = BTreeMap<String, Value>;

/// Initial filament colour of a new Bambu Studio project (PrintConfigDef).
pub const STUDIO_FILAMENT_COLOUR: &str = "#00AE42";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Orca242,
    Snapmaker240,
    /// Studio BBL catalogs use the Orca importer with verified Studio-specific options.
    StudioBbl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Machine,
    Process,
    Filament,
}
impl Kind {
    pub fn directory(self) -> &'static str {
        match self {
            Self::Machine => "machine",
            Self::Process => "process",
            Self::Filament => "filament",
        }
    }
}

#[derive(Debug)]
pub struct Error(pub String);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

enum ResolveError {
    Missing(Kind, String),
    Cycle(String),
}

/// A printer or process many presets are checked against: flattened once, mapped on first need.
struct Target<'a> {
    name: &'a str,
    /// A user machine's system parent (Orca accepts it in `compatible_printers`).
    parent: Option<&'a str>,
    raw: RawConfig,
    config: std::cell::OnceCell<mica_core::config::Config>,
    printer: bool,
}

/// Metadata is not inherited. `filament_id` is the one upstream exception, handled on resolution.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub vendor: String,
    pub kind: Kind,
    pub inherits: Option<String>,
    pub instantiated: bool,
    pub from: String,
    pub is_user: bool,
    pub metadata: RawConfig,
    /// Only the file's overrides, including unknown keys.
    pub values: RawConfig,
}

#[derive(Clone, Debug)]
pub struct Bundle {
    pub dialect: Dialect,
    pub vendors: BTreeMap<String, Value>,
    /// `machine_model_list` entries by model name (`bed_model`, `bed_texture`, nozzles…).
    pub machine_models: BTreeMap<String, Value>,
    presets: BTreeMap<(Kind, String, String), Preset>,
    primary_vendor: String,
}

fn read_json(path: &Path) -> Result<Value, Error> {
    let text =
        std::fs::read_to_string(path).map_err(|e| Error(format!("{}: {e}", path.display())))?;
    serde_json::from_str(&text).map_err(|e| Error(format!("{}: {e}", path.display())))
}
fn metadata(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "name"
            | "type"
            | "from"
            | "version"
            | "instantiation"
            | "inherits"
            | "setting_id"
            | "filament_id"
            | "description"
            | "url"
            | "is_custom_defined"
            | "renamed_from"
    )
}

const FLOW_SUPPORT_KEYS: [&str; 3] = [
    "filament_flow_support",
    "process_flow_support",
    "printer_flow_support",
];

/// Snapmaker Orca's filament options that hold one value per declared flow variant
/// (snapmaker-orca `filament_flow_variant_options`).
const FILAMENT_FLOW_VARIANT_OPTIONS: [&str; 19] = [
    "filament_flow_ratio",
    "enable_pressure_advance",
    "pressure_advance",
    "nozzle_temperature_initial_layer",
    "nozzle_temperature",
    "filament_max_volumetric_speed",
    "fan_min_speed",
    "fan_max_speed",
    "additional_cooling_fan_speed",
    "filament_retraction_length",
    "filament_retraction_speed",
    "filament_deretraction_speed",
    "filament_z_hop_types",
    "filament_wipe_distance",
    "filament_retract_length_toolchange",
    "filament_multitool_ramming",
    "filament_multitool_ramming_volume",
    "filament_multitool_ramming_flow",
    "filament_minimal_purge_on_wipe_tower",
];

fn first_text<'a>(cfg: &'a RawConfig, key: &str) -> Option<&'a str> {
    let v = cfg.get(key)?;
    v.as_str().or_else(|| v.as_array()?.first()?.as_str())
}

/// Project nozzle flow is independent of the named machine preset. The Prepare selector
/// addresses one physical nozzle. A multi-extruder inventory needs separate assignments.
pub fn studio_nozzle_flow_options(machine: &RawConfig) -> Vec<String> {
    if machine
        .get("nozzle_diameter")
        .and_then(Value::as_array)
        .is_some_and(|tools| tools.len() != 1)
    {
        return Vec::new();
    }
    let drive = first_text(machine, "extruder_type").unwrap_or("Direct Drive");
    let Some(variants) = first_text(machine, "extruder_variant_list") else {
        return vec![
            first_text(machine, "default_nozzle_volume_type")
                .unwrap_or("Standard")
                .to_owned(),
        ];
    };
    let diameter = first_text(machine, "nozzle_diameter").and_then(|d| d.parse::<f64>().ok());
    variants
        .split(',')
        .filter_map(|v| v.trim().strip_prefix(drive)?.strip_prefix(' '))
        .filter(|&flow| {
            matches!(flow, "Standard" | "High Flow")
                && !(diameter == Some(0.2) && flow == "High Flow")
        })
        .map(str::to_owned)
        .collect()
}

fn select_studio_row(
    cfg: &mut RawConfig,
    variants_key: &str,
    id_key: Option<&str>,
    selected: &str,
    keys: &[&str],
    pairs: &[&str],
) -> Result<(), Error> {
    let Some(variants) = cfg.get(variants_key).and_then(Value::as_array) else {
        // Old presets without a variant table describe the standard hotend only.
        if selected.ends_with(" Standard") {
            return Ok(());
        }
        return Err(Error(format!("{variants_key} has no row for {selected:?}")));
    };
    let ids = id_key
        .and_then(|key| cfg.get(key))
        .and_then(Value::as_array);
    let Some(row) = variants.iter().enumerate().position(|(i, v)| {
        v.as_str() == Some(selected)
            && ids.is_none_or(|a| a.get(i).and_then(Value::as_str) == Some("1"))
    }) else {
        return Err(Error(format!("{variants_key} has no row for {selected:?}")));
    };
    for (&key, stride) in keys
        .iter()
        .map(|k| (k, 1))
        .chain(pairs.iter().map(|k| (k, 2)))
    {
        if let Some(values) = cfg.get_mut(key).and_then(Value::as_array_mut)
            && !values.is_empty()
        {
            // Preset::normalize resizes short inherited vectors by repeating their first
            // value. Two machine-limit entries per variant represent normal and silent mode.
            let projected = (0..stride)
                .map(|k| {
                    values
                        .get(row * stride + k)
                        .or_else(|| values.get(k))
                        .unwrap_or(&values[0])
                        .clone()
                })
                .collect();
            *values = projected;
        }
    }
    Ok(())
}

fn select_extruder_rows(
    dialect: Dialect,
    machine: &mut RawConfig,
    print: &mut RawConfig,
    project: &RawConfig,
    filaments: &mut [RawConfig],
    tools: usize,
) -> Result<(), Error> {
    if dialect != Dialect::StudioBbl || tools != 1 {
        if filaments.iter().any(|f| {
            f.get("filament_extruder_variant")
                .and_then(Value::as_array)
                .is_some_and(|v| v.len() > 1)
        }) {
            return Err(Error("filament_extruder_variant: multiple extruder variants are not supported for this configuration".into()));
        }
        return Ok(());
    }
    let drive = first_text(machine, "extruder_type").unwrap_or("Direct Drive");
    let volume = first_text(project, "nozzle_volume_type")
        .or_else(|| first_text(machine, "default_nozzle_volume_type"))
        .unwrap_or("Standard");
    let selected = format!("{drive} {volume}");
    if !studio_nozzle_flow_options(machine)
        .iter()
        .any(|v| v == volume)
    {
        return Err(Error(format!(
            "printer does not support nozzle flow {volume:?}"
        )));
    }
    select_studio_row(
        machine,
        "printer_extruder_variant",
        Some("printer_extruder_id"),
        &selected,
        STUDIO_PRINTER_OPTIONS_WITH_VARIANT_1,
        STUDIO_PRINTER_OPTIONS_WITH_VARIANT_2,
    )?;
    select_studio_row(
        print,
        "print_extruder_variant",
        Some("print_extruder_id"),
        &selected,
        STUDIO_PRINT_VARIANT_OPTIONS,
        &[],
    )?;
    // Studio's interface stores alternate process rows. Its effective full print
    // config serializes scalar options (e.g. outer_wall_speed) as scalar values.
    for &key in STUDIO_PRINT_VARIANT_OPTIONS {
        if let Some(def) = schema::schema(dialect).get(key)
            && !def["default"].is_array()
            && let Some(value) = print.get_mut(key)
            && let Some(first) = value.as_array().and_then(|a| a.first())
        {
            *value = schema::normalized(first, def).unwrap_or_else(|_| first.clone());
        }
    }
    for filament in filaments {
        select_studio_row(
            filament,
            "filament_extruder_variant",
            None,
            &selected,
            STUDIO_FILAMENT_VARIANT_OPTIONS,
            &[],
        )?;
    }
    Ok(())
}

const STUDIO_PRINTER_OPTIONS_WITH_VARIANT_1: &[&str] = &[
    "nozzle_volume",
    "retraction_length",
    "z_hop",
    "retract_lift_above",
    "retract_lift_below",
    "z_hop_types",
    "retraction_speed",
    "deretraction_speed",
    "retraction_minimum_travel",
    "retract_when_changing_layer",
    "wipe",
    "wipe_distance",
    "retract_before_wipe",
    "retract_length_toolchange",
    "retract_restart_extra",
    "retract_restart_extra_toolchange",
    "long_retractions_when_cut",
    "retraction_distances_when_cut",
    "printer_extruder_id",
    "printer_extruder_variant",
    "hotend_cooling_rate",
    "hotend_cooling_rate_on_rack",
    "hotend_heating_rate",
    "nozzle_flush_dataset",
];

const STUDIO_PRINTER_OPTIONS_WITH_VARIANT_2: &[&str] = &[
    "machine_max_acceleration_x",
    "machine_max_acceleration_y",
    "machine_max_acceleration_z",
    "machine_max_acceleration_e",
    "machine_max_acceleration_extruding",
    "machine_max_acceleration_retracting",
    "machine_max_acceleration_travel",
    "machine_max_speed_x",
    "machine_max_speed_y",
    "machine_max_speed_z",
    "machine_max_speed_e",
    "machine_max_jerk_x",
    "machine_max_jerk_y",
    "machine_max_jerk_z",
    "machine_max_jerk_e",
];

const STUDIO_PRINT_VARIANT_OPTIONS: &[&str] = &[
    "initial_layer_speed",
    "initial_layer_infill_speed",
    "outer_wall_speed",
    "inner_wall_speed",
    "small_perimeter_speed",
    "small_perimeter_threshold",
    "sparse_infill_speed",
    "internal_solid_infill_speed",
    "vertical_shell_speed",
    "top_surface_speed",
    "enable_overhang_speed",
    "overhang_1_4_speed",
    "overhang_2_4_speed",
    "overhang_3_4_speed",
    "overhang_4_4_speed",
    "overhang_totally_speed",
    "enable_height_slowdown",
    "slowdown_start_height",
    "slowdown_start_speed",
    "slowdown_start_acc",
    "slowdown_end_height",
    "slowdown_end_speed",
    "slowdown_end_acc",
    "bridge_speed",
    "gap_infill_speed",
    "support_speed",
    "support_interface_speed",
    "travel_speed",
    "travel_speed_z",
    "default_acceleration",
    "travel_acceleration",
    "travel_short_distance_acceleration",
    "initial_layer_travel_acceleration",
    "initial_layer_acceleration",
    "outer_wall_acceleration",
    "inner_wall_acceleration",
    "sparse_infill_acceleration",
    "top_surface_acceleration",
    "print_extruder_id",
    "print_extruder_variant",
    "top_solid_infill_flow_ratio",
];

const STUDIO_FILAMENT_VARIANT_OPTIONS: &[&str] = &[
    "filament_extruder_id",
    "filament_flow_ratio",
    "filament_max_volumetric_speed",
    "filament_ramming_volumetric_speed",
    "filament_pre_cooling_temperature",
    "filament_ramming_travel_time",
    "filament_ramming_volumetric_speed_nc",
    "filament_pre_cooling_temperature_nc",
    "filament_ramming_travel_time_nc",
    "filament_extruder_variant",
    "filament_retraction_length",
    "filament_retract_length_nc",
    "filament_retract_length_toolchange",
    "filament_retract_restart_extra_toolchange",
    "filament_z_hop",
    "filament_z_hop_types",
    "filament_retract_restart_extra",
    "filament_retraction_speed",
    "filament_deretraction_speed",
    "filament_retraction_minimum_travel",
    "filament_retract_when_changing_layer",
    "filament_wipe",
    "filament_wipe_distance",
    "filament_retract_before_wipe",
    "filament_long_retractions_when_cut",
    "filament_retraction_distances_when_cut",
    "long_retractions_when_ec",
    "retraction_distances_when_ec",
    "nozzle_temperature_initial_layer",
    "nozzle_temperature",
    "filament_flush_volumetric_speed",
    "filament_flush_temp",
    "filament_flush_temp_fast",
    "filament_enable_overhang_speed",
    "filament_bridge_speed",
    "filament_overhang_1_4_speed",
    "filament_overhang_2_4_speed",
    "filament_overhang_3_4_speed",
    "filament_overhang_4_4_speed",
    "filament_overhang_totally_speed",
    "override_process_overhang_speed",
    "volumetric_speed_coefficients",
    "filament_adaptive_volumetric_speed",
    "filament_preheat_temperature_delta",
    "filament_cooling_before_tower",
    "slow_down_min_speed",
];

/// A machine's `default_bed_type` as a plate name: Elegoo and WonderMaker profiles give
/// Orca's `BedType` number ("4"), which `Preset::get_default_bed_type` reads with `atoi`.
pub fn bed_type_name(value: &str) -> &str {
    match value.trim() {
        "1" => "Cool Plate",
        "2" => "Engineering Plate",
        "3" => "High Temp Plate",
        "4" => "Textured PEI Plate",
        "5" => "Textured Cool Plate",
        "6" => "Supertack Plate",
        _ => value,
    }
}

/// OrcaSlicer's full default configuration (what a profile without values would hold).
pub fn default_raw(dialect: Dialect) -> RawConfig {
    let mut out = schema::defaults(dialect, None);
    out.extend(schema::defaults(dialect, Some("filament")));
    out
}

impl Bundle {
    pub fn new(dialect: Dialect) -> Self {
        Self {
            dialect,
            vendors: BTreeMap::new(),
            machine_models: BTreeMap::new(),
            presets: BTreeMap::new(),
            primary_vendor: String::new(),
        }
    }

    /// A vendor's `machine_model` description (the file named by `machine_model_list`).
    pub fn machine_model(&self, name: &str) -> Option<&Value> {
        self.machine_models.get(name)
    }

    /// Read `<profiles>/<Vendor>.json` and only the subfiles listed by that index.
    /// Load a shared library first with `add_vendor` when a vendor inherits library presets.
    pub fn load_vendor(index: impl AsRef<Path>, dialect: Dialect) -> Result<Self, Error> {
        let mut b = Self::new(dialect);
        b.add_vendor(index)?;
        Ok(b)
    }

    pub fn add_vendor(&mut self, index: impl AsRef<Path>) -> Result<(), Error> {
        self.add_vendor_kinds(index, &[Kind::Machine, Kind::Process, Kind::Filament])
    }

    /// Only a vendor's printers (`machine_list` and `machine_model_list`): what a printer
    /// gallery needs, without reading the vendor's process and filament files.
    pub fn load_vendor_machines(index: impl AsRef<Path>, dialect: Dialect) -> Result<Self, Error> {
        let mut b = Self::new(dialect);
        b.add_vendor_kinds(index, &[Kind::Machine])?;
        Ok(b)
    }

    /// The vendor whose index was added last (its file stem, e.g. `Ratrig`).
    pub fn primary_vendor(&self) -> &str {
        &self.primary_vendor
    }

    fn add_vendor_kinds(&mut self, index: impl AsRef<Path>, kinds: &[Kind]) -> Result<(), Error> {
        let index = index.as_ref();
        let root = read_json(index)?;
        let vendor = index
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| Error("vendor index needs a filename".into()))?;
        let dir = index.with_extension("");
        let mut pending = Vec::new();
        for &kind in kinds {
            let key = format!("{}_list", kind.directory());
            if let Some(entries) = root.get(&key) {
                for entry in entries
                    .as_array()
                    .ok_or_else(|| Error(format!("{key}: expected array")))?
                {
                    let subpath = entry["sub_path"]
                        .as_str()
                        .ok_or_else(|| Error(format!("{key}: missing sub_path")))?;
                    if Path::new(subpath)
                        .components()
                        .any(|c| !matches!(c, Component::Normal(_)))
                    {
                        return Err(Error(format!("unsafe vendor sub_path: {subpath}")));
                    }
                    let json = read_json(&dir.join(subpath))?;
                    let index_name = entry["name"].as_str();
                    let mut preset = self.parse_preset(kind, &json, false, index_name)?;
                    preset.vendor = vendor.into();
                    if entry["name"].as_str() != Some(&preset.name) {
                        return Err(Error(format!("index/file name mismatch: {subpath}")));
                    }
                    pending.push(preset);
                }
            }
        }
        self.insert_presets(pending)?;
        if let Some(models) = root.get("machine_model_list").and_then(Value::as_array) {
            for entry in models {
                let Some(subpath) = entry["sub_path"].as_str() else {
                    continue;
                };
                if Path::new(subpath)
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
                {
                    return Err(Error(format!("unsafe vendor sub_path: {subpath}")));
                }
                let model = read_json(&dir.join(subpath))?;
                let name = model["name"]
                    .as_str()
                    .or(entry["name"].as_str())
                    .unwrap_or_default()
                    .to_string();
                if !name.is_empty() {
                    self.machine_models.insert(name, model);
                }
            }
        }
        self.vendors.insert(vendor.into(), root);
        self.primary_vendor = vendor.into();
        Ok(())
    }

    /// Accept an application directory, its `user/default`, or the directory containing the three
    /// preset folders. Files are never rewritten; `.info`/cloud credentials are not imported.
    pub fn load_user_presets(&mut self, path: impl AsRef<Path>) -> Result<(), Error> {
        let path = path.as_ref();
        let root = if path.join("user/default").is_dir() {
            path.join("user/default")
        } else {
            path.to_path_buf()
        };
        if !root.is_dir() {
            return Err(Error(format!("missing user directory {}", root.display())));
        }
        let mut pending = Vec::new();
        for kind in [Kind::Machine, Kind::Process, Kind::Filament] {
            let folder = root.join(kind.directory());
            if !folder.exists() {
                continue;
            }
            let mut paths = std::fs::read_dir(&folder)
                .map_err(|e| Error(e.to_string()))?
                .map(|e| e.map(|e| e.path()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| Error(e.to_string()))?;
            paths.sort();
            for path in paths {
                if path.extension().is_some_and(|e| e == "json") {
                    pending.push(self.parse_preset(kind, &read_json(&path)?, true, None)?);
                }
            }
        }
        // Transactional: bad references must not partially install a user bundle.
        let mut candidate = self.clone();
        candidate.insert_presets(pending.clone())?;
        for p in pending {
            candidate.flatten(p.kind, &p.name)?;
        }
        *self = candidate;
        Ok(())
    }

    /// Adds one user preset (a Mica profile imported from Orca's `user/` folder): `values` are
    /// the preset file's own keys, on top of `inherits`. Replaces a user preset of the same name;
    /// a system preset of that name, a missing parent or a bad value is refused and nothing
    /// changes.
    pub fn add_user_preset(
        &mut self,
        kind: Kind,
        name: &str,
        inherits: &str,
        values: &RawConfig,
    ) -> Result<(), Error> {
        let mut json: serde_json::Map<String, Value> = values
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "name" | "inherits" | "type" | "instantiation"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        json.insert("name".into(), Value::String(name.into()));
        if !inherits.is_empty() {
            json.insert("inherits".into(), Value::String(inherits.into()));
        }
        let preset = self.parse_preset(kind, &Value::Object(json), true, None)?;
        let key = (kind, String::new(), name.to_string());
        if self
            .presets
            .get(&key)
            .or_else(|| self.preset(kind, name))
            .is_some_and(|p| !p.is_user)
        {
            return Err(Error(format!("a system preset is named {name}")));
        }
        let old = self.presets.insert(key.clone(), preset);
        if let Err(e) = self.flatten(kind, name) {
            match old {
                Some(old) => self.presets.insert(key, old),
                None => self.presets.remove(&key),
            };
            return Err(e);
        }
        Ok(())
    }

    /// Removes a user preset added by `load_user_presets` or `add_user_preset`.
    pub fn remove_user_preset(&mut self, kind: Kind, name: &str) {
        self.presets
            .retain(|(k, _, n), p| !(*k == kind && n == name && p.is_user));
    }

    fn insert_presets(&mut self, pending: Vec<Preset>) -> Result<(), Error> {
        let mut names = BTreeMap::new();
        for p in &pending {
            let key = (p.kind, p.vendor.clone(), p.name.clone());
            if self.presets.get(&key).is_some_and(|old| old != p)
                || names.insert(key, p).is_some_and(|old| old != p)
            {
                return Err(Error(format!("duplicate {:?} preset {}", p.kind, p.name)));
            }
        }
        for p in pending {
            self.presets
                .insert((p.kind, p.vendor.clone(), p.name.clone()), p);
        }
        Ok(())
    }

    fn parse_preset(
        &self,
        kind: Kind,
        json: &Value,
        is_user: bool,
        index_name: Option<&str>,
    ) -> Result<Preset, Error> {
        let obj = json
            .as_object()
            .ok_or_else(|| Error("preset must be a JSON object".into()))?;
        let studio_vendor = self.dialect == Dialect::StudioBbl && !is_user;
        let file_name = obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        // Studio permits an unnamed, index-addressed fragment with no instantiation flag.
        let fragment = studio_vendor && file_name.is_none_or(|s| s.contains("gcode"));
        let name = file_name
            .or(index_name.filter(|_| fragment))
            .ok_or_else(|| Error("preset missing name".into()))?
            .to_string();
        if let Some(ty) = obj.get("type")
            && ty != kind.directory()
        {
            return Err(Error(format!("{name}: wrong preset type {ty}")));
        }
        let instantiated = match obj.get("instantiation").and_then(Value::as_str) {
            Some("true") => true,
            Some("false") => false,
            None if is_user => true,
            None if fragment => false,
            _ => {
                return Err(Error(format!(
                    "{name}: instantiation must be string true/false"
                )));
            }
        };
        let mut md = RawConfig::new();
        let mut values = RawConfig::new();
        for (k, v) in obj {
            if metadata(k) || studio_vendor && k.eq_ignore_ascii_case("include") {
                md.insert(k.to_ascii_lowercase(), v.clone());
            } else {
                values.insert(k.clone(), v.clone());
            }
        }
        let inherits = match obj.get("inherits") {
            None => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(Value::String(s)) => Some(s.clone()),
            _ => return Err(Error(format!("{name}: inherits must be a single name"))),
        };
        let from = match obj.get("from") {
            None => if is_user { "user" } else { "system" }.to_string(),
            Some(Value::String(s)) => s.clone(),
            _ => return Err(Error(format!("{name}: from must be a string"))),
        };
        Ok(Preset {
            name,
            vendor: String::new(),
            kind,
            inherits,
            instantiated,
            from,
            is_user,
            metadata: md,
            values,
        })
    }

    /// Snapmaker Orca's profile format: presets declare their flow variants with
    /// `filament_flow_support` / `process_flow_support` / `printer_flow_support` and arrays of
    /// one value per variant (`docs/snapmaker-profile-format.md`). OrcaSlicer's own Snapmaker
    /// folder never uses these keys, so their presence identifies the Snapmaker fork's set.
    pub fn uses_flow_variants(&self) -> bool {
        self.presets
            .values()
            .any(|p| !p.is_user && FLOW_SUPPORT_KEYS.iter().any(|k| p.values.contains_key(*k)))
    }

    pub fn preset(&self, kind: Kind, name: &str) -> Option<&Preset> {
        self.presets
            .get(&(kind, String::new(), name.into()))
            .or_else(|| {
                self.presets
                    .get(&(kind, self.primary_vendor.clone(), name.into()))
            })
            .or_else(|| {
                self.presets
                    .values()
                    .find(|p| p.kind == kind && p.name == name)
            })
    }
    pub fn preset_names(&self, kind: Kind) -> Vec<&str> {
        self.presets
            .values()
            .filter(|p| p.kind == kind && p.instantiated)
            .map(|p| p.name.as_str())
            .collect()
    }

    pub fn flatten(&self, kind: Kind, name: &str) -> Result<RawConfig, Error> {
        let preset = self
            .preset(kind, name)
            .ok_or_else(|| Error(format!("unknown {kind:?} preset {name}")))?;
        self.flatten_inner(preset, &mut BTreeSet::new())
            .map_err(|e| match e {
                ResolveError::Missing(kind, name) => {
                    Error(format!("unknown {kind:?} preset {name}"))
                }
                ResolveError::Cycle(name) => Error(format!("inheritance/include cycle at {name}")),
            })
    }

    /// Explicit lists take precedence over conditions. Like Orca and Prusa, malformed conditions
    /// count as compatible. Orca also accepts a user machine's immediate system parent.
    pub fn is_compatible_with_printer(
        &self,
        kind: Kind,
        name: &str,
        printer: &str,
    ) -> Result<bool, Error> {
        let target = self.printer_target(printer)?;
        self.compatible(&self.flatten(kind, name)?, "compatible_printers", &target)
    }

    pub fn is_compatible_with_print(&self, filament: &str, process: &str) -> Result<bool, Error> {
        let target = self.process_target(process)?;
        self.compatible(
            &self.flatten(Kind::Filament, filament)?,
            "compatible_prints",
            &target,
        )
    }

    fn printer_target<'a>(&'a self, printer: &'a str) -> Result<Target<'a>, Error> {
        Ok(Target {
            name: printer,
            parent: self
                .preset(Kind::Machine, printer)
                .filter(|p| p.is_user)
                .and_then(|p| p.inherits.as_deref()),
            raw: self.flatten(Kind::Machine, printer)?,
            config: std::cell::OnceCell::new(),
            printer: true,
        })
    }

    fn process_target<'a>(&'a self, process: &'a str) -> Result<Target<'a>, Error> {
        Ok(Target {
            name: process,
            parent: None,
            raw: self.flatten(Kind::Process, process)?,
            config: std::cell::OnceCell::new(),
            printer: false,
        })
    }

    fn compatible(&self, preset: &RawConfig, key: &str, target: &Target) -> Result<bool, Error> {
        let list = preset.get(key).and_then(Value::as_array);
        if let Some(list) = list.filter(|a| !a.is_empty()) {
            return Ok(list.iter().any(|v| {
                v.as_str() == Some(target.name)
                    || target.parent.is_some_and(|p| v.as_str() == Some(p))
            }));
        }
        let condition = preset
            .get(&format!("{key}_condition"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if condition.trim().is_empty() {
            return Ok(true);
        }
        let config = target
            .config
            .get_or_init(|| map_config(&target.raw, self.dialect).config);
        let mut ctx = mica_gcode::templates::config_context(config);
        if target.printer {
            ctx.set("printer_preset", mica_template::Var::string(target.name));
            ctx.set(
                "num_extruders",
                mica_template::Var::int(config.vector_len("nozzle_diameter") as i64),
            );
        }
        Ok(mica_template::evaluate_boolean(condition, &mut ctx).unwrap_or(true))
    }

    /// The instantiated presets of `kind` compatible with `printer` (and, for filaments, with
    /// `process`). The printer and process are flattened and mapped once for the whole list.
    pub fn compatible_presets(
        &self,
        kind: Kind,
        printer: &str,
        process: Option<&str>,
    ) -> Vec<&str> {
        let Ok(machine) = self.printer_target(printer) else {
            return vec![];
        };
        let print = match process.filter(|_| kind == Kind::Filament) {
            Some(p) => match self.process_target(p) {
                Ok(t) => Some(t),
                Err(_) => return vec![],
            },
            None => None,
        };
        self.preset_names(kind)
            .into_iter()
            .filter(|name| {
                let Ok(flat) = self.flatten(kind, name) else {
                    return false;
                };
                self.compatible(&flat, "compatible_printers", &machine)
                    .unwrap_or(false)
                    && print.as_ref().is_none_or(|t| {
                        self.compatible(&flat, "compatible_prints", t)
                            .unwrap_or(false)
                    })
            })
            .collect()
    }
    fn flatten_inner<'a>(
        &'a self,
        p: &'a Preset,
        visiting: &mut BTreeSet<(&'a str, &'a str)>,
    ) -> Result<RawConfig, ResolveError> {
        let marker = (p.vendor.as_str(), p.name.as_str());
        if !visiting.insert(marker) {
            return Err(ResolveError::Cycle(p.name.clone()));
        }
        let resolved = self.resolve_preset(p, visiting);
        visiting.remove(&marker);
        resolved
    }

    fn resolve_preset<'a>(
        &'a self,
        p: &'a Preset,
        visiting: &mut BTreeSet<(&'a str, &'a str)>,
    ) -> Result<RawConfig, ResolveError> {
        let kind = p.kind;
        let studio_vendor = self.dialect == Dialect::StudioBbl && !p.is_user;
        let local = |name: &str| self.presets.get(&(kind, p.vendor.clone(), name.into()));
        // A pure fragment ultimately yields config_src alone, even if it mentions a
        // parent. Still walk nonempty dependencies to report malformed cycles.
        let pure_fragment = studio_vendor
            && !p.instantiated
            && (p.vendor != "Template" || !p.metadata.contains_key("instantiation"))
            && (p
                .metadata
                .get("name")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
                || p.name.contains("gcode"));
        let mut flat = match &p.inherits {
            Some(name) => {
                let parent = local(name)
                    .or_else(|| {
                        if studio_vendor {
                            None
                        } else {
                            self.preset(kind, name)
                        }
                    })
                    .ok_or_else(|| ResolveError::Missing(kind, name.clone()))?;
                self.flatten_inner(parent, visiting)?
            }
            None if pure_fragment => RawConfig::new(),
            None => schema::defaults(self.dialect, Some(kind.directory())),
        };
        if let Some(include) = p.metadata.get("include") {
            let names = include.as_str().into_iter().chain(
                include
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            );
            for name in names {
                let Some(fragment) = local(name) else {
                    continue;
                };
                match self.flatten_inner(fragment, visiting) {
                    Ok(included) => flat.extend(
                        included
                            .into_iter()
                            .filter(|(k, v)| schema::differs_from_studio_default(kind, k, v)),
                    ),
                    // Studio skips absent or unloadable includes. Cycles are diagnosed.
                    Err(ResolveError::Missing(..)) => continue,
                    Err(cycle) => return Err(cycle),
                }
            }
        }
        let mut own = legacy::parsed(&p.values, self.dialect);
        if self.dialect == Dialect::StudioBbl && kind == Kind::Process {
            // The mapping schema describes the effective scalar. A Studio preset can
            // supply a row for each flow before one has been chosen for the project.
            for &key in STUDIO_PRINT_VARIANT_OPTIONS {
                if let Some(rows) = p.values.get(key).filter(|v| v.is_array()) {
                    own.insert(key.into(), rows.clone());
                }
            }
        }
        if pure_fragment {
            return Ok(own);
        }
        flat.extend(own);
        // Metadata is not inherited as option data. System inheritance is flattened by Orca;
        // user inheritance is retained for the cumulative project fields.
        flat.insert(
            "inherits".into(),
            Value::String(if p.is_user {
                p.inherits.clone().unwrap_or_default()
            } else {
                String::new()
            }),
        );
        if let Some(id) = p.metadata.get("filament_id").or_else(|| {
            if self.dialect == Dialect::Snapmaker240 && kind == Kind::Filament {
                p.metadata.get("setting_id")
            } else {
                None
            }
        }) {
            flat.insert("filament_id".into(), id.clone());
        }
        if kind == Kind::Machine && (!studio_vendor || p.instantiated) {
            self.normalize_machine(&mut flat);
        }
        Ok(flat)
    }

    fn normalize_machine(&self, raw: &mut RawConfig) {
        let n = raw
            .get("nozzle_diameter")
            .and_then(Value::as_array)
            .map_or(1, Vec::len);
        for (k, d) in schema::schema(self.dialect) {
            // Variant-indexed fields are sized by row, not physical tool count.
            // A single P1S extruder can carry distinct Standard and High Flow rows.
            if self.dialect == Dialect::StudioBbl
                && STUDIO_PRINTER_OPTIONS_WITH_VARIANT_1.contains(&k.as_str())
            {
                continue;
            }
            if d["extruder"] != true || k == "default_filament_profile" {
                continue;
            }
            if let Some(v) = raw.get_mut(k)
                && let Ok(Value::Array(mut a)) = schema::normalized(v, d)
            {
                let first = a
                    .first()
                    .cloned()
                    .or_else(|| d["default"].as_array()?.first().cloned());
                if let Some(first) = first {
                    a.resize(n, first);
                    *v = Value::Array(a);
                }
            }
        }
    }

    /// Orca presets keep the initial plate on the machine. Bambu also declares it on the
    /// model shared by the nozzle variants. Resolve both GUI and CLI from the same source.
    pub fn default_bed<'a>(&'a self, machine: &'a RawConfig) -> &'a str {
        let model_default = || {
            if self.primary_vendor() != "BBL" {
                return None;
            }
            let model = self.machine_model(machine.get("printer_model")?.as_str()?)?;
            model.get("default_bed_type")?.as_str()
        };
        machine
            .get("default_bed_type")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(model_default)
            .filter(|s| !s.is_empty())
            .map(bed_type_name)
            .unwrap_or("Cool Plate")
    }

    /// Orca precedence: full defaults → process → filament defaults → printer → filaments.
    /// `filaments` is ordered by tool; each vector contributes its first element per tool.
    pub fn full_config(
        &self,
        printer: &str,
        process: &str,
        filaments: &[&str],
    ) -> Result<RawConfig, Error> {
        self.full_config_with_project(printer, process, filaments, &RawConfig::new())
    }

    /// CLI's one-filament selection fills all slots, while the exporter only prints with T0.
    /// A supplied plate overrides the machine's default plate (Orca's application state).
    pub fn single_tool_config(
        &self,
        printer: &str,
        process: &str,
        filament: &str,
        bed: Option<&str>,
    ) -> Result<mica_core::config::Config, Error> {
        self.single_tool_config_with_flow(printer, process, filament, bed, None)
    }

    pub fn single_tool_config_with_flow(
        &self,
        printer: &str,
        process: &str,
        filament: &str,
        bed: Option<&str>,
        flow: Option<&str>,
    ) -> Result<mica_core::config::Config, Error> {
        let machine = self.flatten(Kind::Machine, printer)?;
        let n = machine
            .get("nozzle_diameter")
            .and_then(Value::as_array)
            .map_or(1, Vec::len);
        let bed = match bed {
            Some("") => "Cool Plate",
            Some(bed) => bed_type_name(bed),
            None => self.default_bed(&machine),
        };
        let mut project = RawConfig::from([("curr_bed_type".into(), Value::String(bed.into()))]);
        if let Some(flow) = flow {
            project.insert("nozzle_volume_type".into(), serde_json::json!([flow]));
        }
        let raw = self.full_config_with_project(printer, process, &vec![filament; n], &project)?;
        let mapped = map_config(&raw, self.dialect);
        let rejected: Vec<_> = mapped
            .report
            .entries
            .iter()
            .filter(|e| e.disposition == mapping::Disposition::Rejected)
            .map(|e| format!("{}: {}", e.key, e.reason))
            .collect();
        if !rejected.is_empty() {
            return Err(Error(rejected.join("\n")));
        }
        Ok(mapped.config)
    }

    /// Project state (bed selection, colors, placement, flush matrix) overlays the printer before filaments.
    pub fn full_config_with_project(
        &self,
        printer: &str,
        process: &str,
        filaments: &[&str],
        project: &RawConfig,
    ) -> Result<RawConfig, Error> {
        if filaments.is_empty() {
            return Err(Error("select at least one filament".into()));
        }
        for (kind, name) in [(Kind::Machine, printer), (Kind::Process, process)]
            .into_iter()
            .chain(filaments.iter().map(|n| (Kind::Filament, *n)))
        {
            if !self.preset(kind, name).is_some_and(|p| p.instantiated) {
                return Err(Error(format!("preset {name} is missing or abstract")));
            }
        }
        for (kind, name) in std::iter::once((Kind::Process, process))
            .chain(filaments.iter().map(|n| (Kind::Filament, *n)))
        {
            if !self.is_compatible_with_printer(kind, name, printer)? {
                return Err(Error(format!(
                    "{kind:?} preset {name:?} is not compatible with {printer:?}"
                )));
            }
            if kind == Kind::Filament && !self.is_compatible_with_print(name, process)? {
                return Err(Error(format!(
                    "filament preset {name:?} is not compatible with {process:?}"
                )));
            }
        }
        let mut machine = self.flatten(Kind::Machine, printer)?;
        let mut print = self.flatten(Kind::Process, process)?;
        let mut fs = filaments
            .iter()
            .map(|n| self.flatten(Kind::Filament, n))
            .collect::<Result<Vec<_>, _>>()?;
        let n = machine
            .get("nozzle_diameter")
            .and_then(Value::as_array)
            .map_or(1, Vec::len);
        // A project may have more filaments than the printer has tools (OrcaSlicer's U1
        // projects: six filaments on four tools); never fewer.
        if n > 1 && filaments.len() < n {
            return Err(Error(format!("{n} tools require {n} filament selections")));
        }
        select_extruder_rows(self.dialect, &mut machine, &mut print, project, &mut fs, n)?;
        // Snapmaker flow variants: each tool reads the segment of its project flow type
        // (`filament_volume_type`, "standard" unless the project says otherwise), falling back
        // to the filament's first variant (snapmaker-orca `get_config_idx`, Filament domain).
        let volume_types = project
            .get("filament_volume_type")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let flow_index: Vec<usize> = fs
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let wanted = volume_types
                    .get(i)
                    .and_then(Value::as_str)
                    .unwrap_or("standard");
                f.get("filament_flow_support")
                    .and_then(Value::as_array)
                    .and_then(|a| a.iter().position(|v| v.as_str() == Some(wanted)))
                    .unwrap_or(0)
            })
            .collect();
        let flow_variants = self.dialect == Dialect::Snapmaker240;
        let mut out = schema::defaults(self.dialect, None);
        out.extend(print.clone());
        out.extend(schema::defaults(self.dialect, Some("filament")));
        out.extend(machine.clone());
        out.extend(project.clone());
        let keys: BTreeSet<_> = fs.iter().flat_map(|f| f.keys().cloned()).collect();
        for k in keys {
            if matches!(
                k.as_str(),
                "compatible_printers" | "compatible_prints" | "filament_id"
            ) {
                continue;
            }
            let def = schema::schema(self.dialect).get(&k);
            let vector = def.map_or_else(
                || fs[0].get(&k).is_some_and(Value::is_array),
                |d| d["default"].is_array(),
            );
            let flow_option = flow_variants
                && (FILAMENT_FLOW_VARIANT_OPTIONS.contains(&k.as_str())
                    || k == "filament_flow_support");
            if vector {
                let mut a = Vec::new();
                // Options this Orca version does not define never reach its G-code (Orca drops
                // them on load); Mica keeps them as extras, one element per tool, and an absent
                // one is empty, so they cannot fail the composition.
                let empty = Value::String(String::new());
                for (i, f) in fs.iter().enumerate() {
                    let v = f
                        .get(&k)
                        .or_else(|| def.map(|d| &d["default"]))
                        .unwrap_or(&empty);
                    let value = if let Some(d) = def {
                        schema::normalized(v, d).unwrap_or_else(|_| v.clone())
                    } else {
                        v.clone()
                    };
                    let index = if flow_option { flow_index[i] } else { 0 };
                    let element = value
                        .as_array()
                        .and_then(|a| a.get(index).or_else(|| a.first()))
                        .cloned()
                        .unwrap_or(value);
                    a.push(element);
                }
                out.insert(k, Value::Array(a));
            } else if let Some(v) = fs[0].get(&k) {
                out.insert(k, v.clone());
            }
        }
        for (source, target, values) in [
            (
                "compatible_printers_condition",
                "compatible_machine_expression_group",
                std::iter::once(&print).chain(fs.iter()).collect::<Vec<_>>(),
            ),
            (
                "compatible_prints_condition",
                "compatible_process_expression_group",
                fs.iter().collect(),
            ),
            (
                "inherits",
                "inherits_group",
                std::iter::once(&print)
                    .chain(fs.iter())
                    .chain(std::iter::once(&machine))
                    .collect(),
            ),
        ] {
            let a: Vec<_> = values
                .iter()
                .map(|f| {
                    f.get(source)
                        .cloned()
                        .unwrap_or(Value::String(String::new()))
                })
                .collect();
            if a.iter().any(|v| v.as_str().is_some_and(|s| !s.is_empty())) {
                out.insert(target.into(), Value::Array(a));
            }
        }
        if let Some(v) = print.get("compatible_printers") {
            out.insert("print_compatible_printers".into(), v.clone());
        }
        for k in [
            "compatible_printers",
            "compatible_prints",
            "compatible_printers_condition",
            "compatible_prints_condition",
            "inherits",
            "filament_id",
            "different_settings_to_system",
            "alias",
        ] {
            out.remove(k);
        }
        for k in [
            "support_filament",
            "support_interface_filament",
            "wipe_tower_filament",
        ] {
            if let Some(i) = out
                .get(k)
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<i64>().ok())
            {
                out.insert(
                    k.into(),
                    Value::String(i.clamp(0, filaments.len() as i64).to_string()),
                );
            }
        }
        out.insert("printer_settings_id".into(), Value::String(printer.into()));
        out.insert("print_settings_id".into(), Value::String(process.into()));
        out.insert(
            "filament_settings_id".into(),
            Value::Array(
                filaments
                    .iter()
                    .map(|s| Value::String((*s).into()))
                    .collect(),
            ),
        );
        out.insert(
            "filament_ids".into(),
            Value::Array(
                fs.iter()
                    .map(|f| {
                        f.get("filament_id")
                            .cloned()
                            .unwrap_or(Value::String(String::new()))
                    })
                    .collect(),
            ),
        );
        if self.dialect == Dialect::Snapmaker240 {
            out.insert(
                "filament_flow_step_size".into(),
                Value::Array(vec![Value::String("1".into()); filaments.len()]),
            );
        }
        // Firmware compatibility is a printer-profile default; saved/user values win.
        if machine.get("printer_model").and_then(Value::as_str) == Some("Snapmaker U1") {
            out.entry("mica_gcode_identity".into())
                .or_insert_with(|| Value::String("orca_compatible".into()));
        }
        // PresetBundle::full_fff_config: one selected variant for each tool's filament.
        out.insert(
            "filament_self_index".into(),
            Value::Array(
                (1..=filaments.len())
                    .map(|i| Value::String(i.to_string()))
                    .collect(),
            ),
        );
        out.insert("printer_technology".into(), Value::String("FFF".into()));
        Ok(out)
    }
}
