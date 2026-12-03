// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! Profile bundles (Prusa INI, Orca/Snapmaker JSON), the user's own Mica profiles, the
//! current printer/print/filament selection and the composed configuration.

use crate::state::{Prefs, printers};
use mica_core::config::{Config, ConfigValue, Scope, option_defs};
use mica_profiles::{
    orca,
    prusa::{Bundle, Kind},
    user::{Store, UserProfile},
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The printer `mica slice` uses without `--printer`, and headless runs (tests, screenshots,
/// the monkey test) start on when its profiles are here. The real window never starts on it
/// unless the user chose it (`App::create`).
pub const DEFAULT_PRINTER: &str = "Prusa CORE One HF0.4 nozzle";

/// Why there is no configuration without a printer.
pub const NO_PRINTER: &str = "No printer selected. Add printer… first.";

pub const SNAPMAKER_BEDS: [&str; 4] = [
    "High Temp Plate",
    "Textured PEI Plate",
    "Cool Plate",
    "Engineering Plate",
];

/// A loaded profile bundle: PrusaSlicer's (INI) or one OrcaSlicer vendor's (JSON: Snapmaker,
/// RatRig, Voron, …; loaded on first use, see `Profiles::ensure_vendor`).
pub enum Vendor {
    Prusa(Bundle),
    Orca(orca::Bundle),
}

impl Vendor {
    /// The `inherits_source` written into Mica user profiles derived from this vendor.
    pub fn source_name(&self, source_key: &str) -> String {
        match self {
            Vendor::Prusa(b) => b
                .vendor
                .get("name")
                .cloned()
                .unwrap_or_else(|| "PrusaResearch".into()),
            Vendor::Orca(_) => source_key.to_string(),
        }
    }
    /// Directory name under a slicer's `profiles/` that holds this vendor's bed models,
    /// textures and pictures.
    pub fn asset_dir(&self) -> &str {
        match self {
            Vendor::Prusa(_) => "PrusaResearch",
            Vendor::Orca(b) => b.primary_vendor(),
        }
    }
    /// The bed model and texture file names of a printer model, as the bundle states them.
    pub fn bed_asset_names(&self, printer_model: &str) -> (Option<String>, Option<String>) {
        match self {
            Vendor::Prusa(b) => {
                let m = b.printer_models.get(printer_model);
                (
                    m.and_then(|m| m.get("bed_model").cloned()),
                    m.and_then(|m| m.get("bed_texture").cloned()),
                )
            }
            Vendor::Orca(b) => {
                let m = b.machine_model(printer_model);
                let s = |k: &str| {
                    m.and_then(|m| m.get(k))
                        .and_then(|v| v.as_str())
                        .map(str::to_owned)
                };
                (s("bed_model"), s("bed_texture"))
            }
        }
    }
    pub fn version(&self) -> String {
        match self {
            Vendor::Prusa(b) => b.vendor.get("config_version").cloned().unwrap_or_default(),
            Vendor::Orca(b) => b
                .vendors
                .values()
                .next()
                .and_then(|v| v.get("version"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        }
    }
}

/// Which preset list a kind belongs to, shared by both bundle types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetKind {
    Printer,
    Print,
    Filament,
}

impl PresetKind {
    pub fn prusa(self) -> Kind {
        match self {
            PresetKind::Printer => Kind::Printer,
            PresetKind::Print => Kind::Print,
            PresetKind::Filament => Kind::Filament,
        }
    }
    fn orca(self) -> orca::Kind {
        match self {
            PresetKind::Printer => orca::Kind::Machine,
            PresetKind::Print => orca::Kind::Process,
            PresetKind::Filament => orca::Kind::Filament,
        }
    }
}

/// The settings of the selected Mica user profiles (canonical names → text), per scope.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserSettings {
    pub print: BTreeMap<String, String>,
    pub printer: BTreeMap<String, String>,
    /// One entry per tool.
    pub filaments: Vec<BTreeMap<String, String>>,
}

#[cfg(test)]
thread_local! {
    /// Tests: discover profiles as a packaged Mica does before the Prusa printer profiles are
    /// downloaded (no Prusa bundle anywhere), on this test's thread only.
    pub(crate) static WITHOUT_PRUSA: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub struct Profiles {
    pub vendors: Vec<(String, Vendor)>,
    pub vendor: usize,
    pub printer: String,
    pub process: String,
    /// The project's filaments, one preset each: at least one per tool of the printer, and
    /// more when the project has more colors than the printer has tools (each plate maps the
    /// filaments it uses onto tools, `crate::filaments`).
    pub filaments: Vec<String>,
    /// The printer's tools (extruders).
    tools: usize,
    /// Resolved when the preset changes; the sidebar reads its label every frame.
    nozzle_flow: Option<String>,
    nozzle_flows: Vec<String>,
    pub bed: String,
    pub printers: Vec<String>,
    pub processes: Vec<String>,
    pub materials: Vec<String>,
    pub warnings: Vec<String>,
    /// Mica user profiles derived from the loaded Orca bundles: imported Orca presets
    /// (registered in the bundle as user presets) and Mica's own (overlays on their parent).
    pub(crate) orca_user: Vec<UserProfile>,
    /// Every profile in the store, read once (and updated by Mica's own changes), so pickers
    /// can tell system, own and imported profiles apart without reading files every frame.
    pub(crate) user: Vec<UserProfile>,
    /// The other slicers' user preset folders (`import::source_dirs` of the home folder; none
    /// in tests unless a test points it at a fake home).
    pub import_dirs: Vec<mica_profiles::import::SourceDir>,
    /// The home folder (and Windows' `APPDATA`) those folders were found in, where the other
    /// slicers' app settings (their visible filaments) are read; `None` in tests unless set.
    pub import_home: Option<(PathBuf, Option<PathBuf>)>,
    /// The print and filament lists also hold presets made for other printers ("Show all").
    pub show_incompatible: bool,
    /// Which listed print / filament presets are not made for the selected printer.
    pub incompatible: BTreeSet<(Kind, String)>,
    pub store: Store,
    /// The OrcaSlicer `profiles` folder the Orca vendors come from (`MICA_ORCA_PROFILES`, an
    /// installed OrcaSlicer, or the pinned checkout); `None` when there is none.
    pub orca_root: Option<PathBuf>,
    /// No Prusa bundle was found: it needs downloading from Prusa (`prusa_download.rs`).
    pub prusa_missing: bool,
    /// The slicers whose printers the first run's [`Self::detect`] added to My printers
    /// ("PrusaSlicer", "Snapmaker Orca"): Welcome says what was found.
    pub detected_from: Vec<&'static str>,
}

impl Profiles {
    pub fn discover_with_store(store: Store) -> Self {
        let mut vendors = Vec::new();
        let mut warnings = Vec::new();
        let mut orca_user = Vec::new();
        let user_profiles: Vec<UserProfile> = [Kind::Printer, Kind::Print, Kind::Filament]
            .into_iter()
            .filter_map(|k| match store.list(k) {
                Ok(list) => Some(list),
                Err(e) => {
                    warnings.push(e.to_string());
                    None
                }
            })
            .flatten()
            .collect();
        // The Prusa bundle (`vendor_profiles::prusa::find_bundle`); when there is none yet it is
        // downloaded from Prusa (`prusa_download.rs`), never silently missing.
        let mut prusa_missing = false;
        let bundle = mica_profiles::vendor_profiles::prusa::find_bundle(None);
        #[cfg(test)]
        let bundle = bundle.filter(|_| !WITHOUT_PRUSA.get());
        if let Some(p) = bundle {
            match std::fs::read_to_string(&p) {
                Ok(s) => vendors.push((
                    "Prusa".into(),
                    Vendor::Prusa(Self::prusa_bundle(&s, &user_profiles)),
                )),
                Err(e) => warnings.push(format!("{}: {e}", p.display())),
            }
        } else {
            prusa_missing = true;
        }
        let root = std::env::var_os("MICA_ORCA_PROFILES").map(PathBuf::from);
        let mut orca_root = root.clone();
        match orca::discovery::load_installed(root.as_deref(), "Snapmaker") {
            Ok((mut b, found)) => {
                orca_root = Some(found);
                // OrcaSlicer's and Snapmaker Orca's own user presets are not read here: they
                // are imported on request (Settings › Profiles), and only Mica's copies load.
                let mine: Vec<&UserProfile> = user_profiles
                    .iter()
                    .filter(|p| mica_profiles::user::on_orca_vendor(p, "Snapmaker", &b))
                    .collect();
                warnings.extend(mica_profiles::user::register_orca(
                    &mut b,
                    mine.iter().copied(),
                ));
                orca_user.extend(mine.into_iter().cloned());
                vendors.push(("Snapmaker".into(), Vendor::Orca(b)));
            }
            Err(e) => warnings.push(e.to_string()),
        }
        // The CLI's default printer (`mica slice`) when its profiles are here; else none: never
        // another vendor's first printer in its place.
        let prusa = vendors.iter().position(|(k, _)| k == "Prusa");
        let mut p = Self {
            vendors,
            vendor: prusa.unwrap_or(0),
            printer: String::new(),
            process: String::new(),
            filaments: vec![String::new()],
            tools: 1,
            nozzle_flow: None,
            nozzle_flows: Vec::new(),
            bed: "High Temp Plate".into(),
            printers: vec![],
            processes: vec![],
            materials: vec![],
            warnings,
            orca_user,
            user: user_profiles,
            import_dirs: vec![],
            import_home: None,
            show_incompatible: false,
            incompatible: BTreeSet::new(),
            store,
            orca_root: orca_root.filter(|r| r.is_dir()),
            prusa_missing,
            detected_from: vec![],
        };
        if let Some(home) = mica_core::user_data::home() {
            let appdata = mica_core::user_data::var_dir("APPDATA");
            p.look_in(&home, appdata.as_deref());
        }
        if prusa.is_some() {
            p.printer = DEFAULT_PRINTER.into();
            p.process = "0.20mm SPEED @COREONE HF0.4".into();
            p.filaments = vec!["Prusament PLA @COREONE HF0.4".into()];
        }
        p.refresh();
        p
    }

    /// Whether a printer is selected. Without one (a first launch, or a remembered printer
    /// whose profiles are not here yet) there is no configuration and nothing slices.
    pub fn has_printer(&self) -> bool {
        !self.printer.is_empty() && self.vendors.get(self.vendor).is_some()
    }

    /// No printer selected: the user chooses one (`App::no_printer`).
    pub fn clear_printer(&mut self) {
        self.printer.clear();
        self.process.clear();
        self.filaments = vec![String::new()];
        self.refresh();
    }

    /// Where to look for the other slicers' presets and settings: the home folder `home`
    /// (tests point it at a fake one).
    pub fn look_in(&mut self, home: &Path, appdata: Option<&Path>) {
        self.import_dirs = mica_profiles::import::source_dirs(home, appdata);
        self.import_home = Some((home.to_path_buf(), appdata.map(Path::to_path_buf)));
    }

    /// Parses the Prusa bundle with Mica's own Prusa-based user profiles registered on it.
    fn prusa_bundle(text: &str, user_profiles: &[UserProfile]) -> Bundle {
        let mut b = Bundle::parse(text);
        let vendor_name = b.vendor.get("name").cloned().unwrap_or_default();
        for p in user_profiles {
            if p.orca.is_none()
                && (p.inherits_source.is_empty() || p.inherits_source == vendor_name)
            {
                b.add_user_preset(p.kind, &p.name, &p.inherits, &p.settings);
            }
        }
        b
    }

    /// Adds the Prusa bundle once it has been downloaded (`prusa_download.rs`).
    pub fn install_prusa(&mut self, path: &Path) -> Result<(), String> {
        if self.vendor_index("Prusa").is_some() {
            self.prusa_missing = false;
            return Ok(());
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let b = Self::prusa_bundle(&text, &self.user);
        self.vendors.push(("Prusa".into(), Vendor::Prusa(b)));
        self.prusa_missing = false;
        Ok(())
    }

    /// Loads one OrcaSlicer vendor's full bundle (`Ratrig`, `Voron`, …) with the shared
    /// filament library. Slow for big vendors: call it off the UI thread where possible.
    pub fn load_orca_vendor(root: Option<&Path>, key: &str) -> Result<orca::Bundle, String> {
        let root = if key == orca::discovery::STUDIO_BBL {
            None
        } else {
            root
        };
        orca::discovery::load_installed(root, key)
            .map(|(b, _)| b)
            .map_err(|e| format!("{key} profiles could not be loaded: {e}"))
    }

    /// Adds a loaded Orca vendor bundle (and the Mica user profiles derived from it); returns
    /// its index. A vendor that is already loaded stays as it is.
    pub fn install_vendor(&mut self, key: &str, mut bundle: orca::Bundle) -> usize {
        if let Some(vi) = self.vendor_index(key) {
            return vi;
        }
        let mine: Vec<UserProfile> = self
            .user
            .iter()
            .filter(|p| mica_profiles::user::on_orca_vendor(p, key, &bundle))
            .cloned()
            .collect();
        self.warnings
            .extend(mica_profiles::user::register_orca(&mut bundle, &mine));
        // Shared-library filaments are listed once, whichever vendors load them.
        for p in mine {
            if !self
                .orca_user
                .iter()
                .any(|o| o.kind == p.kind && o.name == p.name)
            {
                self.orca_user.push(p);
            }
        }
        self.vendors.push((key.to_string(), Vendor::Orca(bundle)));
        self.vendors.len() - 1
    }

    /// The index of vendor `key`, loading its Orca bundle first when needed (on this thread).
    pub fn ensure_vendor(&mut self, key: &str) -> Result<usize, String> {
        if let Some(vi) = self.vendor_index(key) {
            return Ok(vi);
        }
        if key == "Prusa" || !orca::discovery::is_index_name(orca::discovery::vendor_index(key)) {
            return Err(format!("No {key} profiles are installed."));
        }
        let bundle = Self::load_orca_vendor(self.orca_root.as_deref(), key)?;
        Ok(self.install_vendor(key, bundle))
    }

    /// Finds an exact preset in both loaded bundles and lazy vendor indexes. The qualified
    /// form matches the `vendor/preset` keys stored in Mica's printer preferences.
    pub fn resolve_printer(&mut self, requested: &str) -> Result<(usize, String), String> {
        let (vendor, name) = if let Some((vendor, name)) = requested.split_once('/')
            && (vendor == orca::discovery::STUDIO_BBL
                || self.vendor_index(vendor).is_some()
                || orca::discovery::find_profiles(self.orca_root.as_deref(), vendor).is_ok())
        {
            (vendor.to_string(), name)
        } else {
            let mut candidates: BTreeSet<String> = self
                .vendors
                .iter()
                .enumerate()
                .filter(|(index, _)| self.printer_exists(*index, requested))
                .map(|(_, (key, _))| key.clone())
                .collect();
            if let Some(root) = &self.orca_root
                && let Some(keys) = orca::discovery::preset_vendors(root)
                    .get(&(orca::Kind::Machine, requested.into()))
            {
                for key in keys {
                    candidates.insert(if key == "Prusa" {
                        "Orca:Prusa".into()
                    } else {
                        key.clone()
                    });
                }
            }
            // Existing Mica/Orca choices retain precedence. A Studio-only installation
            // can still resolve an unqualified machine without loading all its presets.
            if candidates.is_empty()
                && let Some(root) = orca::discovery::studio_profiles()
                && orca::discovery::preset_vendors(&root)
                    .get(&(orca::Kind::Machine, requested.into()))
                    .is_some_and(|vendors| vendors.iter().any(|key| key == "BBL"))
            {
                candidates.insert(orca::discovery::STUDIO_BBL.into());
            }
            if candidates.len() > 1 {
                let choices: Vec<_> = candidates
                    .iter()
                    .map(|key| format!("{key}/{requested}"))
                    .collect();
                return Err(format!(
                    "Printer preset {requested} is ambiguous; use {}",
                    choices.join(" or ")
                ));
            }
            (
                candidates
                    .into_iter()
                    .next()
                    .ok_or_else(|| format!("No printer preset named {requested}"))?,
                requested,
            )
        };
        let index = self.ensure_vendor(&vendor)?;
        if !self.printer_exists(index, name) {
            return Err(format!("No printer preset named {name} in {vendor}"));
        }
        Ok((index, name.to_string()))
    }

    /// At startup: loads the Orca vendors that remembered printers name (My printers, the
    /// last selection, the default printer, printers.toml links), so they restore. Other
    /// vendors wait until the Add printer gallery picks one.
    pub fn load_referenced<'a>(&mut self, keys: impl IntoIterator<Item = &'a str>) {
        let mut seen: Vec<&str> = vec![];
        for key in keys {
            if key.is_empty() || seen.contains(&key) || self.vendor_index(key).is_some() {
                continue;
            }
            seen.push(key);
            if let Err(e) = self.ensure_vendor(key) {
                self.warnings.push(e);
            }
        }
    }

    /// The Orca dialect of the selected vendor's bundle (`None` for PrusaSlicer bundles).
    pub fn orca_dialect(&self) -> Option<orca::Dialect> {
        match self.vendors.get(self.vendor)? {
            (_, Vendor::Orca(b)) => Some(b.dialect),
            (_, Vendor::Prusa(_)) => None,
        }
    }

    pub fn vendor_name(&self) -> &str {
        self.vendors
            .get(self.vendor)
            .map_or("", |(name, _)| name.as_str())
    }

    fn orca_machine(&self) -> Option<(&orca::Bundle, orca::RawConfig)> {
        let (_, Vendor::Orca(bundle)) = self.vendors.get(self.vendor)? else {
            return None;
        };
        let base = self
            .orca_user
            .iter()
            .find(|p| p.kind == Kind::Printer && p.name == self.printer)
            .map_or(self.printer.as_str(), |p| p.orca_base());
        Some((bundle, bundle.flatten(orca::Kind::Machine, base).ok()?))
    }

    /// One label per nozzle, in the order declared by the Bambu machine preset.
    /// Studio's nozzle_volume_type and default_nozzle_volume_type both default to Standard.
    pub fn nozzle_flow_label(&self) -> Option<&str> {
        self.nozzle_flow.as_deref()
    }

    pub fn nozzle_flow_options(&self) -> &[String] {
        &self.nozzle_flows
    }

    pub fn set_nozzle_flow(&mut self, flow: &str) -> bool {
        if self.nozzle_flow_label() == Some(flow) || !self.nozzle_flows.iter().any(|f| f == flow) {
            return false;
        }
        self.nozzle_flow = Some(flow.to_owned());
        true
    }

    pub fn reset_nozzle_flow(&mut self) {
        self.nozzle_flow = None;
        self.refresh_nozzle_flow();
    }

    fn selected_flow(&self) -> Option<&str> {
        self.nozzle_flow_label()
            .filter(|_| !self.nozzle_flows.is_empty())
    }

    fn refresh_nozzle_flow(&mut self) {
        let Some((bundle, machine)) = self
            .orca_machine()
            .filter(|(b, _)| b.primary_vendor() == "BBL")
        else {
            self.nozzle_flow = None;
            self.nozzle_flows.clear();
            return;
        };
        let options = if bundle.dialect == orca::Dialect::StudioBbl {
            orca::studio_nozzle_flow_options(&machine)
        } else {
            Vec::new()
        };
        let default = machine
            .get("nozzle_volume_type")
            .or_else(|| machine.get("default_nozzle_volume_type"))
            .and_then(|v| {
                v.as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join(" / ")
                    })
                    .or_else(|| v.as_str().map(str::to_owned))
            })
            .unwrap_or_else(|| "Standard".into());
        if !self
            .nozzle_flow
            .as_ref()
            .is_some_and(|s| options.contains(s))
        {
            self.nozzle_flow = Some(default);
        }
        self.nozzle_flows = options;
    }

    /// Prepare uses the physical machine even when its process or filament cannot yet slice.
    /// This configuration is only for loading geometry and drawing the plate.
    pub fn machine_geometry(&self) -> Option<Config> {
        let (bundle, mut raw) = self.orca_machine()?;
        raw.retain(|k, _| {
            matches!(
                k.as_str(),
                "printer_model"
                    | "printable_area"
                    | "printable_height"
                    | "bed_exclude_area"
                    | "nozzle_diameter"
            )
        });
        let c = orca::mapping::map_sparse(&raw, bundle.dialect).config;
        c.points("bed_shape").filter(|p| p.len() >= 3)?;
        Some(c)
    }

    /// Settings for inspection when a valid vendor preset contains a value the slicing
    /// engine cannot translate. The raw preset stays intact for round-tripping, and the
    /// strict configuration is still the only input to slicing and G-code validation.
    pub fn inspect_presets(&self) -> Option<Config> {
        let dialect = self.orca_dialect()?;
        let colours = self
            .filaments
            .iter()
            .map(|name| self.filament_colour_text(name).unwrap_or_default())
            .collect::<Vec<_>>();
        let (raw, user) = self.orca_project_config(&colours)?.ok()?;
        let mut c = orca::map_config(&raw, dialect).config;
        let mut changes = crate::overlays::Overlays::new(self.filament_count());
        changes.print = user.print;
        changes.printer = user.printer;
        changes.filaments = user.filaments;
        changes.apply(&mut c);
        Some(c)
    }

    /// The same bed for Prepare, preview and offscreen rendering. A valid composed config
    /// takes precedence so project-specific bed shapes and printer edits still apply.
    pub fn build_bed(&self, config: Option<&Config>) -> Option<crate::scene::bed::Bed> {
        let geometry;
        let c = match config {
            Some(c) => c,
            None => {
                geometry = self.machine_geometry()?;
                &geometry
            }
        };
        let mut bed = self.vendor_bed(self.vendor, c);
        if self.is_orca() {
            bed.bed_type = self.bed.clone();
        }
        Some(bed)
    }

    /// Build a physical bed for any resolved preset, including a G-code document from
    /// another machine while the active printer remains selected in Prepare.
    pub fn vendor_bed(&self, index: usize, config: &Config) -> crate::scene::bed::Bed {
        let mut bed = crate::scene::bed::Bed::from_config(config);
        if let Some((_, vendor)) = self.vendors.get(index) {
            bed.profile_vendor = vendor.asset_dir().to_string();
            if let Vendor::Orca(b) = vendor
                && let Some(model) = config
                    .string("printer_model")
                    .and_then(|n| b.machine_model(n))
                && let Some(offset) = model.get("right_icon_offset_bed").and_then(|v| v.as_str())
            {
                for (i, value) in offset.split(';').take(2).enumerate() {
                    if let Ok(value) = value.trim().parse::<f32>()
                        && value.is_finite()
                        && (i > 0 || value != 0.)
                    {
                        bed.right_icon_offset_mm[i] = value;
                    }
                }
            }
        }
        bed.assets = self.bed_assets_of(index, config);
        bed
    }

    /// `bed_assets` for a printer of another vendor (an opened G-code file's).
    pub fn bed_assets_of(
        &self,
        vendor: usize,
        config: &Config,
    ) -> crate::scene::bed_assets::AssetFiles {
        let Some((source, vendor)) = self.vendors.get(vendor) else {
            return Default::default();
        };
        let Some(model) = config.string("printer_model").map(str::trim) else {
            return Default::default();
        };
        let (bed_model, bed_texture) = vendor.bed_asset_names(model);
        let profile_dir = match vendor {
            Vendor::Orca(_) if source == orca::discovery::STUDIO_BBL => {
                orca::discovery::studio_profiles().map(|dir| dir.join(vendor.asset_dir()))
            }
            Vendor::Orca(_) => {
                orca::discovery::find_profiles(self.orca_root.as_deref(), vendor.asset_dir())
                    .ok()
                    .map(|r| r.join(vendor.asset_dir()))
            }
            Vendor::Prusa(_) => None,
        };
        let mut assets = crate::scene::bed_assets::resolve_for_profile(
            vendor.asset_dir(),
            bed_model.as_deref(),
            bed_texture.as_deref(),
            profile_dir.as_deref(),
        );
        if assets.layout.is_some()
            && let Vendor::Orca(bundle) = vendor
        {
            assets.marking_profile = crate::scene::bed_assets::MarkingProfile::from_machine(
                model,
                bundle.machine_model(model),
                config.vector_len("nozzle_diameter"),
            );
        }
        if let Some(path) = config
            .string("bed_custom_texture")
            .map(std::path::Path::new)
            .filter(|path| {
                path.is_absolute()
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
                    && path.is_file()
            })
        {
            assets.texture = Some(path.to_owned());
        }
        assets
    }

    /// The slicer the selected printer's profile was made for: PrusaSlicer for a Prusa bundle
    /// printer, OrcaSlicer for an Orca vendor profile. The default of `mica_slicing_rules`.
    pub fn profile_rules(&self) -> mica_core::rules::Rules {
        if self.is_orca() {
            mica_core::rules::Rules::OrcaSlicer
        } else {
            mica_core::rules::Rules::PrusaSlicer
        }
    }

    pub fn is_bambu(&self) -> bool {
        self.vendors
            .get(self.vendor)
            .is_some_and(|(_, source)| source.asset_dir() == "BBL")
    }

    pub fn is_orca(&self) -> bool {
        matches!(self.vendors.get(self.vendor), Some((_, Vendor::Orca(_))))
    }

    pub fn vendor_index(&self, name: &str) -> Option<usize> {
        self.vendors.iter().position(|(n, _)| n == name)
    }

    /// First run: scan PrusaSlicer and Snapmaker Orca for the user's printers (their system
    /// presets) and last selections, and remember them in `prefs`. The other slicers' own
    /// presets are not imported here: Mica asks first (`App::offer_imports`).
    pub fn detect(&mut self, prefs: &mut Prefs) {
        prefs.detected = true;
        if let Some(dir) = printers::prusaslicer_dir()
            && let Ok(text) = std::fs::read_to_string(dir.join("PrusaSlicer.ini"))
            && let Some(vi) = self.vendor_index("Prusa")
        {
            let state = printers::parse_prusaslicer_ini(&text);
            if let Vendor::Prusa(b) = &mut self.vendors[vi].1 {
                let found = printers::presets_for_models(b, &state.models);
                if !found.is_empty() {
                    self.detected_from.push("PrusaSlicer");
                }
                for name in found {
                    prefs.add_printer("Prusa", &name);
                }
            }
            if !state.printer.is_empty() {
                self.vendor = vi;
                self.printer = state.printer.clone();
                self.refresh();
                if self.processes.contains(&state.print) {
                    self.process = state.print.clone();
                    self.refresh();
                }
                if self.materials.contains(&state.filament) {
                    self.filaments.fill(state.filament.clone());
                }
            }
        }
        if self.vendor_index("Snapmaker").is_some() && printers::snapmaker_orca_installed() {
            prefs.add_printer("Snapmaker", "Snapmaker U1 (0.4 nozzle)");
            self.detected_from.push("Snapmaker Orca");
        }
        if prefs.my_printers.is_empty() && self.has_printer() {
            prefs.add_printer(self.vendor_name(), &self.printer);
        }
        self.store_selection(prefs);
    }

    /// Restores the remembered selection, if that printer still exists; returns whether it
    /// did (else the selection is left as it was, never another printer of the vendor).
    pub fn restore(&mut self, prefs: &Prefs) -> bool {
        let s = &prefs.selection;
        if let Some(vi) = self.vendor_index(&s.vendor)
            && self.printer_exists(vi, &s.printer)
        {
            self.vendor = vi;
            self.printer = s.printer.clone();
            self.nozzle_flow = s.nozzle_flow.clone();
            self.refresh();
            if self.processes.contains(&s.print) {
                self.process = s.print.clone();
                self.refresh();
            }
            for (i, f) in s.filaments.iter().enumerate() {
                if i < self.filaments.len() && self.materials.contains(f) {
                    self.filaments[i] = f.clone();
                }
            }
            if SNAPMAKER_BEDS.contains(&s.bed.as_str()) {
                self.bed = s.bed.clone();
            }
            return true;
        }
        false
    }

    /// Remembers the selection; without a printer the remembered one stays (a Prusa printer
    /// waiting for its profiles is selected again once they are here).
    pub fn store_selection(&self, prefs: &mut Prefs) {
        if !self.has_printer() {
            return;
        }
        prefs.selection = crate::state::Selection {
            vendor: self.vendor_name().to_string(),
            printer: self.printer.clone(),
            print: self.process.clone(),
            filaments: self.filaments.clone(),
            bed: self.bed.clone(),
            nozzle_flow: self.selected_flow().map(str::to_owned),
        };
    }

    /// The remembered printers that exist in the loaded bundles: `(vendor index, name)`.
    pub fn my_printers(&self, prefs: &Prefs) -> Vec<(usize, String)> {
        prefs
            .printers()
            .filter_map(|(vendor, name)| {
                let vi = self.vendor_index(vendor)?;
                self.printer_exists(vi, name)
                    .then(|| (vi, name.to_string()))
            })
            .collect()
    }

    pub fn printer_exists(&self, vendor: usize, name: &str) -> bool {
        match &self.vendors[vendor].1 {
            Vendor::Prusa(b) => b.preset_names(Kind::Printer).contains(&name),
            Vendor::Orca(b) => b.preset_names(orca::Kind::Machine).contains(&name),
        }
    }

    /// All printer presets of every vendor: `(vendor index, vendor name, preset name)`.
    pub fn all_printers(&self) -> Vec<(usize, String, String)> {
        let mut out = Vec::new();
        for (vi, (vendor, v)) in self.vendors.iter().enumerate() {
            let names: Vec<&str> = match v {
                Vendor::Prusa(b) => b.preset_names(Kind::Printer),
                Vendor::Orca(b) => {
                    let mut n = b.preset_names(orca::Kind::Machine);
                    n.sort_unstable();
                    n
                }
            };
            out.extend(
                names
                    .into_iter()
                    .map(|n| (vi, vendor.clone(), n.to_string())),
            );
        }
        out
    }

    /// Switches to a printer and picks sensible print/filament defaults for it.
    pub fn select_printer(&mut self, vendor: usize, name: &str) {
        let changed_vendor = vendor != self.vendor;
        let changed_printer = changed_vendor || name != self.printer;
        self.vendor = vendor;
        self.printer = name.to_string();
        if changed_vendor {
            self.process.clear();
            self.filaments = vec![String::new()];
        }
        if changed_printer {
            self.nozzle_flow = None;
            self.select_defaults("", "", !changed_vendor);
            // The app adds back any project colours beyond the physical tool count.
            self.filaments.truncate(self.tools.max(1));
        } else {
            self.refresh();
        }
    }

    fn available_default(&self, kind: PresetKind, name: &str) -> bool {
        let options = match kind {
            PresetKind::Print => &self.processes,
            PresetKind::Filament => &self.materials,
            PresetKind::Printer => &self.printers,
        };
        options.iter().any(|n| n == name) && !self.is_incompatible(kind, name)
    }

    /// The print profile Mica picks for the current printer: a 0.20 mm SPEED / Standard one.
    fn default_process(&self) -> Option<String> {
        let ok = |p: &&String| !self.is_incompatible(PresetKind::Print, p);
        self.processes
            .iter()
            .filter(ok)
            .find(|p| p.contains("0.20") && (p.contains("SPEED") || p.contains("Standard")))
            .or_else(|| {
                self.processes
                    .iter()
                    .filter(ok)
                    .find(|p| p.contains("0.20"))
            })
            .cloned()
    }

    /// The filament Mica picks for the current printer and print profile: a PLA.
    fn default_material(&self) -> Option<String> {
        self.materials
            .iter()
            .filter(|f| !self.is_incompatible(PresetKind::Filament, f))
            .find(|f| f.starts_with("Prusament PLA") || f.starts_with("Generic PLA"))
            .cloned()
    }

    /// New project: the current printer with its default print and filament profiles, or the
    /// ones Preferences name (`print`, `filament`; empty = automatic) when the printer offers
    /// them. The bed type goes back to the printer's first.
    pub fn reset_to_defaults(&mut self, print: &str, filament: &str) {
        self.select_defaults(print, filament, false);
    }

    /// Preferences win over the machine defaults. When switching within one vendor, keep
    /// compatible previous choices if the new machine does not declare its own.
    fn select_defaults(&mut self, print: &str, filament: &str, keep_previous: bool) {
        let previous_print = self.process.clone();
        let previous_filaments = self.filaments.clone();
        self.refresh();
        let machine = self
            .orca_machine()
            .filter(|(bundle, _)| bundle.primary_vendor() == "BBL")
            .map(|(_, m)| m);
        let declared_print = machine
            .as_ref()
            .and_then(|m| m.get("default_print_profile"))
            .and_then(|v| v.as_str());
        let process = [
            Some(print),
            declared_print,
            keep_previous.then_some(previous_print.as_str()),
        ]
        .into_iter()
        .flatten()
        .find(|p| self.available_default(PresetKind::Print, p))
        .map(str::to_owned)
        .or_else(|| self.default_process());
        if let Some(process) = process
            && self.process != process
        {
            self.process = process;
            self.refresh();
        }
        let defaults = machine
            .as_ref()
            .and_then(|m| m.get("default_filament_profile"))
            .and_then(|v| v.as_array());
        for i in 0..self.filaments.len() {
            let declared = defaults
                .and_then(|v| v.get(i).or_else(|| v.first()))
                .and_then(|v| v.as_str());
            let previous = previous_filaments
                .get(i)
                .filter(|_| keep_previous)
                .map(String::as_str);
            if let Some(f) = [Some(filament), declared, previous]
                .into_iter()
                .flatten()
                .find(|f| self.available_default(PresetKind::Filament, f))
                .map(str::to_owned)
                .or_else(|| self.default_material())
            {
                self.filaments[i] = f;
            }
        }
        if self.is_orca() {
            self.bed = self.default_bed();
        }
        self.refresh();
    }

    /// The selected printer's own bed plate (Orca `default_bed_type`, e.g. the U1's Textured
    /// PEI Plate). A machine without one gets Orca's default, the Cool Plate, as the CLI does
    /// (`orca::Bundle::single_tool_config`); a plate Mica does not offer, the first known.
    pub fn default_bed(&self) -> String {
        if let Some((b, m)) = self.orca_machine() {
            let bed = b.default_bed(&m);
            if SNAPMAKER_BEDS.contains(&bed) {
                return bed.to_string();
            }
        }
        SNAPMAKER_BEDS[0].to_string()
    }

    pub fn refresh(&mut self) {
        let Some((_, v)) = self.vendors.get(self.vendor) else {
            return;
        };
        self.printers = match v {
            Vendor::Prusa(b) => b.preset_names(Kind::Printer),
            Vendor::Orca(b) => {
                let mut n = b.preset_names(orca::Kind::Machine);
                n.sort_unstable();
                n
            }
        }
        .into_iter()
        .map(str::to_owned)
        .collect();
        if self.printer.is_empty() {
            // No printer: no print or filament profiles either.
            self.processes.clear();
            self.materials.clear();
            self.nozzle_flow = None;
            self.nozzle_flows.clear();
            return;
        }
        ensure(&mut self.printer, &self.printers);
        self.refresh_nozzle_flow();
        self.processes = self.listed(PresetKind::Print);
        ensure(&mut self.process, &self.processes);
        self.materials = self.listed(PresetKind::Filament);
        for f in &mut self.filaments {
            ensure(f, &self.materials);
        }
        let tools = self
            .config()
            .ok()
            .map(|c| c.vector_len("nozzle_diameter"))
            .or_else(|| {
                let (_, machine) = self.orca_machine()?;
                Some(machine.get("nozzle_diameter")?.as_array()?.len())
            });
        if let Some(tools) = tools {
            // A machine's tool count remains available if a filament cannot yet slice.
            self.tools = tools.max(1);
            if self.filaments.len() < self.tools {
                let first = self.filaments[0].clone();
                self.filaments.resize(self.tools, first);
            }
        }
    }

    /// Compatible presets of a kind for the current printer (and print, for filaments),
    /// including Mica user profiles derived from Orca presets.
    fn compatible(&self, kind: PresetKind) -> Vec<String> {
        let Some((_, v)) = self.vendors.get(self.vendor) else {
            return vec![];
        };
        let mut names: Vec<String> = match v {
            Vendor::Prusa(b) => b
                .compatible_presets(
                    kind.prusa(),
                    &self.printer,
                    (kind == PresetKind::Filament).then_some(self.process.as_str()),
                )
                .into_iter()
                .map(str::to_owned)
                .collect(),
            Vendor::Orca(b) => {
                let base = |kind: Kind, name: &str| {
                    self.orca_user
                        .iter()
                        .find(|p| p.kind == kind && p.name == name)
                        .map_or(name.to_string(), |p| p.orca_base().to_string())
                };
                let printer = base(Kind::Printer, &self.printer);
                let process = base(Kind::Print, &self.process);
                let mut n: Vec<String> = b
                    .compatible_presets(
                        kind.orca(),
                        &printer,
                        (kind == PresetKind::Filament).then_some(process.as_str()),
                    )
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                n.sort_unstable();
                // Mica's own profiles follow their parent; imported Orca presets are in the
                // bundle's list already.
                let user: Vec<String> = self
                    .orca_user
                    .iter()
                    .filter(|p| {
                        p.kind == kind.prusa() && p.orca.is_none() && n.contains(&p.inherits)
                    })
                    .map(|p| p.name.clone())
                    .collect();
                n.extend(user);
                n
            }
        };
        names.dedup();
        names
    }

    /// Every selectable preset of a kind in the selected vendor, compatible or not.
    pub(crate) fn all_presets(&self, kind: PresetKind) -> Vec<String> {
        let Some((_, v)) = self.vendors.get(self.vendor) else {
            return vec![];
        };
        let mut names: Vec<String> = match v {
            Vendor::Prusa(b) => b
                .preset_names(kind.prusa())
                .into_iter()
                .map(str::to_owned)
                .collect(),
            Vendor::Orca(b) => {
                let mut n: Vec<String> = b
                    .preset_names(kind.orca())
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                n.sort_unstable();
                n.extend(
                    self.orca_user
                        .iter()
                        .filter(|p| p.kind == kind.prusa() && p.orca.is_none())
                        .map(|p| p.name.clone()),
                );
                n
            }
        };
        names.dedup();
        names
    }

    /// The compatible presets, then (with "Show all") the others, which are remembered in
    /// `incompatible`.
    fn listed(&mut self, kind: PresetKind) -> Vec<String> {
        let mut names = self.compatible(kind);
        self.incompatible.retain(|(k, _)| *k != kind.prusa());
        if self.show_incompatible {
            for n in self.all_presets(kind) {
                if !names.contains(&n) {
                    self.incompatible.insert((kind.prusa(), n.clone()));
                    names.push(n);
                }
            }
        }
        names
    }

    /// Whether a listed print or filament preset is not made for the selected printer.
    pub fn is_incompatible(&self, kind: PresetKind, name: &str) -> bool {
        self.incompatible
            .contains(&(kind.prusa(), name.to_string()))
    }

    /// The Mica user profile of this kind and name, if it is one.
    pub fn user_profile(&self, kind: PresetKind, name: &str) -> Option<&UserProfile> {
        self.user
            .iter()
            .find(|p| p.kind == kind.prusa() && p.name == name)
    }

    /// Whether a preset is one of the user's own (editable) profiles: made in Mica or imported.
    pub fn is_user_preset(&self, kind: PresetKind, name: &str) -> bool {
        self.user_profile(kind, name).is_some()
    }

    /// Where a listed preset comes from (pickers group and badge by it).
    pub fn origin(&self, kind: PresetKind, name: &str) -> Origin {
        match self.user_profile(kind, name) {
            None => Origin::System,
            Some(p) => match p.source() {
                Some(source) => Origin::Imported(source),
                None => Origin::Mine,
            },
        }
    }

    /// The parent of a Mica user profile, or the preset itself.
    pub fn system_parent(&self, kind: PresetKind, name: &str) -> String {
        self.user_profile(kind, name)
            .map_or(name.to_string(), |p| p.inherits.clone())
    }

    /// Saves `settings` as a user profile named `name` inheriting from `parent`, registers it
    /// and returns it.
    pub fn save_user_profile(
        &mut self,
        kind: PresetKind,
        name: &str,
        parent: &str,
        settings: &BTreeMap<String, String>,
    ) -> Result<UserProfile, String> {
        let (source, vendor) = self.vendors.get(self.vendor).ok_or("no profile bundle")?;
        let parent = self.system_parent(kind, parent);
        let existing = self.store.load(kind.prusa(), name).ok();
        let mut merged = existing
            .as_ref()
            .map(|p| p.settings.clone())
            .unwrap_or_default();
        merged.extend(settings.iter().map(|(k, v)| (k.clone(), v.clone())));
        let profile = UserProfile {
            kind: kind.prusa(),
            name: name.to_string(),
            inherits: parent,
            inherits_source: vendor.source_name(source),
            inherits_version: vendor.version(),
            imported_from: existing.as_ref().and_then(|p| p.imported_from.clone()),
            settings: merged,
            import: existing.as_ref().and_then(|p| p.import.clone()),
            orca: existing.and_then(|p| p.orca),
        };
        self.store.save(&profile).map_err(|e| e.to_string())?;
        self.user
            .retain(|p| !(p.kind == profile.kind && p.name == profile.name));
        self.user.push(profile.clone());
        match &mut self.vendors[self.vendor].1 {
            Vendor::Prusa(b) => {
                b.add_user_preset(
                    profile.kind,
                    &profile.name,
                    &profile.inherits,
                    &profile.settings,
                );
            }
            Vendor::Orca(_) => {
                self.orca_user
                    .retain(|p| !(p.kind == profile.kind && p.name == profile.name));
                self.orca_user.push(profile.clone());
            }
        }
        Ok(profile)
    }

    /// Colour of a filament preset (`#RRGGBB`), from the preset or the tool's extruder colour.
    pub fn filament_colour(&self, name: &str) -> Option<[u8; 3]> {
        self.filament_colour_rgba(name)
            .map(|[r, g, b, _]| [r, g, b])
    }

    /// [`Self::filament_colour`] with its alpha (255 unless the preset says `#RRGGBBAA`).
    pub fn filament_colour_rgba(&self, name: &str) -> Option<[u8; 4]> {
        mica_core::color::parse_hex_rgba(&self.filament_colour_text(name)?)
    }

    /// The material of a filament preset (`filament_type`: PLA, PETG, …), as the preset says.
    pub fn filament_type(&self, name: &str) -> Option<String> {
        let (_, v) = self.vendors.get(self.vendor)?;
        let raw = match v {
            Vendor::Prusa(b) => b
                .flatten(Kind::Filament, name)
                .ok()?
                .get("filament_type")
                .cloned(),
            Vendor::Orca(b) => b
                .flatten(orca::Kind::Filament, name)
                .ok()?
                .get("filament_type")
                .and_then(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .or_else(|| v.as_array()?.first()?.as_str().map(str::to_string))
                }),
        }?;
        let t = raw.trim().trim_matches('"').trim();
        (!t.is_empty()).then(|| t.to_string())
    }

    /// The preset's colour text as written (unquoted, trimmed), hex or not.
    pub fn filament_colour_text(&self, name: &str) -> Option<String> {
        let (_, v) = self.vendors.get(self.vendor)?;
        let raw = match v {
            Vendor::Prusa(b) => b
                .flatten(Kind::Filament, name)
                .ok()?
                .get("filament_colour")
                .cloned(),
            Vendor::Orca(b) => {
                let flat = b.flatten(orca::Kind::Filament, name).ok()?;
                ["default_filament_colour", "filament_colour"]
                    .iter()
                    .filter_map(|k| flat.get(*k))
                    .find_map(|v| {
                        let text = v.as_str().or_else(|| v.as_array()?.first()?.as_str())?;
                        (!text.trim().is_empty()).then(|| text.to_owned())
                    })
                    .or_else(|| {
                        (b.dialect == orca::Dialect::StudioBbl)
                            .then(|| orca::STUDIO_FILAMENT_COLOUR.to_owned())
                    })
            }
        }?;
        Some(raw.trim().trim_matches('"').trim().to_string())
    }

    /// The printer's tools.
    pub fn tool_count(&self) -> usize {
        self.tools.max(1)
    }

    /// The project's filaments: never fewer than the tools.
    pub fn filament_count(&self) -> usize {
        self.filaments.len().max(1)
    }

    /// The selected Snapmaker presets composed the way OrcaSlicer writes a project's
    /// `project_settings.config`: every option of the machine, the process and the per-tool
    /// filaments (one entry per slot), the project state (bed type, filament colours) and the
    /// preset names. `None` for a Prusa vendor. Mica user profiles derived from Orca presets
    /// are named as selected with their system parent in `inherits_group`; their own settings
    /// come back as canonical overlays per scope, to be applied on top and listed as changes.
    pub fn orca_project_config(
        &self,
        colours: &[String],
    ) -> Option<Result<(orca::RawConfig, UserSettings), String>> {
        use serde_json::Value;
        let Some((_, Vendor::Orca(b))) = self.vendors.get(self.vendor) else {
            return None;
        };
        let user = |kind: Kind, name: &str| {
            self.orca_user
                .iter()
                .find(|p| p.kind == kind && p.name == name)
        };
        let printer = user(Kind::Printer, &self.printer);
        let process = user(Kind::Print, &self.process);
        let filaments: Vec<Option<&UserProfile>> = self
            .filaments
            .iter()
            .map(|f| user(Kind::Filament, f))
            .collect();
        let filament_names: Vec<&str> = self
            .filaments
            .iter()
            .zip(&filaments)
            .map(|(name, u)| u.map_or(name.as_str(), |p| p.orca_base()))
            .collect();
        let mut raw = match mica_profiles::project::selected_orca_with_flow(
            b,
            printer.map_or(self.printer.as_str(), |p| p.orca_base()),
            process.map_or(self.process.as_str(), |p| p.orca_base()),
            &filament_names,
            &self.bed,
            colours,
            self.selected_flow(),
        ) {
            Ok(raw) => raw,
            Err(e) => return Some(Err(e)),
        };
        // Name the presets as selected (user profiles under their own names) so a reopened
        // project matches them again; Orca falls back to the parents in `inherits_group`.
        raw.insert(
            "printer_settings_id".into(),
            Value::String(self.printer.clone()),
        );
        raw.insert(
            "print_settings_id".into(),
            Value::String(self.process.clone()),
        );
        raw.insert(
            "filament_settings_id".into(),
            Value::Array(self.filaments.iter().cloned().map(Value::String).collect()),
        );
        let mut inherits: Vec<Value> = std::iter::once(process)
            .chain(filaments.iter().copied())
            .chain(std::iter::once(printer))
            .map(|u| Value::String(u.map_or(String::new(), |p| p.inherits.clone())))
            .collect();
        if let Some(Value::Array(group)) = raw.get("inherits_group") {
            for (slot, old) in inherits.iter_mut().zip(group) {
                if slot.as_str() == Some("") {
                    *slot = old.clone();
                }
            }
        }
        if inherits
            .iter()
            .any(|v| v.as_str().is_some_and(|s| !s.is_empty()))
        {
            raw.insert("inherits_group".into(), Value::Array(inherits));
        }
        let settings = UserSettings {
            print: process.map(|p| p.settings.clone()).unwrap_or_default(),
            printer: printer.map(|p| p.settings.clone()).unwrap_or_default(),
            filaments: filaments
                .iter()
                .map(|u| u.map(|p| p.settings.clone()).unwrap_or_default())
                .collect(),
        };
        Some(Ok((raw, settings)))
    }

    /// The printer presets of a vendor whose `printer_model` is `code` (`COREONE`), with their
    /// `printer_variant` (nozzle): how an opened G-code file that only names its model code
    /// (`M862.3`, binary printer metadata) finds its preset.
    pub fn presets_of_model(&self, code: &str) -> Vec<(usize, String, String)> {
        let mut out = Vec::new();
        for (vi, (_, v)) in self.vendors.iter().enumerate() {
            if let Vendor::Prusa(b) = v {
                for name in b.preset_names(Kind::Printer) {
                    let Ok(flat) = b.flatten(Kind::Printer, name) else {
                        continue;
                    };
                    if flat.get("printer_model").map(|m| m.trim()) == Some(code) {
                        let variant = flat.get("printer_variant").cloned().unwrap_or_default();
                        out.push((vi, name.to_string(), variant));
                    }
                }
            }
        }
        out
    }

    /// A printer preset's configuration with Mica's default print and filament profiles for
    /// it (what an opened G-code file for another printer is checked against).
    pub fn printer_defaults_config(&self, vendor: usize, printer: &str) -> Result<Config, String> {
        let (_, v) = self.vendors.get(vendor).ok_or("No such profile vendor")?;
        let pick = |names: Vec<&str>, prefer: &dyn Fn(&str) -> bool| -> Option<String> {
            names
                .iter()
                .find(|n| prefer(n))
                .or(names.first())
                .map(|s| s.to_string())
        };
        let print_pref =
            |p: &str| p.contains("0.20") && (p.contains("SPEED") || p.contains("Standard"));
        let pla = |f: &str| f.contains("PLA");
        match v {
            Vendor::Prusa(b) => {
                let print = pick(
                    b.compatible_presets(Kind::Print, printer, None),
                    &print_pref,
                )
                .ok_or("the printer has no print profiles")?;
                let filament = pick(
                    b.compatible_presets(Kind::Filament, printer, Some(&print)),
                    &pla,
                )
                .ok_or("the printer has no filament profiles")?;
                b.full_config(printer, &print, &filament)
                    .map_err(|e| e.to_string())
            }
            Vendor::Orca(b) => {
                let process = pick(
                    b.compatible_presets(orca::Kind::Process, printer, None),
                    &print_pref,
                )
                .ok_or("the printer has no process profiles")?;
                let filament = pick(
                    b.compatible_presets(orca::Kind::Filament, printer, Some(&process)),
                    &pla,
                )
                .ok_or("the printer has no filament profiles")?;
                b.single_tool_config(printer, &process, &filament, None)
                    .map_err(|e| e.to_string())
            }
        }
    }

    /// The composed configuration of the selected presets (no editor overlays).
    pub fn config(&self) -> Result<Config, String> {
        self.config_for_bed(&self.bed)
    }

    /// The configuration with another bed type (a plate's own, see `plate_settings`); only
    /// Snapmaker / Orca bundles have bed types, Prusa ones ignore it.
    pub fn config_for_bed(&self, bed: &str) -> Result<Config, String> {
        self.config_for_bed_and_process(bed, &self.process)
    }

    /// Compose a second saved process against exactly the same printer, plate and filaments.
    pub(super) fn config_for_bed_and_process(
        &self,
        bed: &str,
        process: &str,
    ) -> Result<Config, String> {
        let (_, v) = self
            .vendors
            .get(self.vendor)
            .ok_or("No profile bundles available")?;
        if self.printer.is_empty() {
            return Err(NO_PRINTER.into());
        }
        let resolve = |f: &str| -> Result<Config, String> {
            match v {
                Vendor::Prusa(b) => b
                    .full_config(&self.printer, process, f)
                    .map_err(|e| e.to_string()),
                Vendor::Orca(b) => {
                    // The same composition as the CLI (`user::orca_config`).
                    let user = |kind: Kind, name: &str| {
                        self.orca_user
                            .iter()
                            .find(|p| p.kind == kind && p.name == name)
                    };
                    mica_profiles::user::orca_config_with_flow(
                        b,
                        (&self.printer, user(Kind::Printer, &self.printer)),
                        (process, user(Kind::Print, process)),
                        (f, user(Kind::Filament, f)),
                        Some(bed),
                        self.selected_flow(),
                    )
                }
            }
        };
        let mut c = resolve(&self.filaments[0])?;
        // Orca-only filament options (`pressure_advance`…) are typed vectors too; they are
        // composed per filament like the canonical ones.
        let orca_dialect = match v {
            Vendor::Orca(b) => Some(b.dialect),
            Vendor::Prusa(_) => None,
        };
        // One entry per filament: more than the printer's tools when the project has more
        // colors (each plate takes its tools' entries, `crate::filaments::to_tools`).
        if self.filaments.len() > c.vector_len("nozzle_diameter") {
            crate::filaments::resize(&mut c, self.filaments.len(), orca_dialect);
        }
        for (i, f) in self.filaments.iter().enumerate().skip(1) {
            let tool = resolve(f)?;
            for (key, value) in tool.values() {
                let filament_key = option_defs().get(key).map_or_else(
                    || {
                        orca_dialect
                            .is_some_and(|d| orca::option_scope(key, d) == Some(Scope::Filament))
                    },
                    |d| d.scope == Scope::Filament,
                ) || key == "filament_settings_id";
                if filament_key
                    && let ConfigValue::Vector(source) = value
                    && let Some(value) = source.first()
                {
                    let mut values = match c.get(key) {
                        Some(ConfigValue::Vector(v)) => v.clone(),
                        _ => continue,
                    };
                    if let Some(entry) = values.get_mut(i) {
                        *entry = value.clone();
                    }
                    c.set(key, ConfigValue::Vector(values));
                }
            }
            // Orca filament options Mica keeps as text (`nozzle_temperature_range_low/high`,
            // …) are per tool too: without this every tool carried the first filament's, and
            // the validator judged a PLA tool against a PETG range.
            // The bundle's own schema (`discovery::load_installed` detects Snapmaker Orca's
            // flow-variant set), as the CLI composes it.
            if let Some(dialect) = orca_dialect {
                for (key, raw) in tool.extras() {
                    let numeric = orca::option_type(key, dialect).is_some_and(|t| {
                        matches!(
                            t,
                            "Ints" | "Floats" | "Percents" | "Bools" | "FloatsOrPercents"
                        )
                    });
                    if !numeric || orca::option_scope(key, dialect) != Some(Scope::Filament) {
                        continue;
                    }
                    let Some(first) = raw.split(',').next() else {
                        continue;
                    };
                    let Some(current) = c.extra(key) else {
                        continue;
                    };
                    let mut values: Vec<String> =
                        current.split(',').map(|s| s.to_string()).collect();
                    if let Some(entry) = values.get_mut(i) {
                        *entry = first.to_string();
                        let joined = values.join(",");
                        c.set_raw(key, &joined).map_err(|e| e.to_string())?;
                    }
                }
            }
        }
        // Preset bookkeeping is kept as raw text; name every tool's filament for the summary.
        c.set_raw(
            "filament_settings_id",
            &mica_core::config::escape_strings(&self.filaments),
        )
        .map_err(|e| e.to_string())?;
        Ok(c)
    }
}

/// Where a preset comes from: the vendor bundle, Mica (made by the user), or another slicer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    System,
    Mine,
    Imported(mica_profiles::import::Source),
}

fn ensure(value: &mut String, options: &[String]) {
    if !options.contains(value) {
        *value = options.first().cloned().unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn test_store(name: &str) -> Store {
        let dir =
            std::env::temp_dir().join(format!("mica-gui-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Store::open(dir)
    }
    fn profiles(bundle: &str, store: Store) -> Profiles {
        let mut b = Bundle::parse(bundle);
        let _ = store.register_all(&mut b);
        let mut p = Profiles {
            vendors: vec![("Prusa".into(), Vendor::Prusa(b))],
            vendor: 0,
            printer: "P".into(),
            process: "Q".into(),
            filaments: vec!["A".into(), "B".into()],
            tools: 2,
            nozzle_flow: None,
            nozzle_flows: Vec::new(),
            bed: String::new(),
            printers: vec![],
            processes: vec![],
            materials: vec![],
            warnings: vec![],
            orca_user: vec![],
            user: store.list_all().unwrap_or_default(),
            import_dirs: vec![],
            import_home: None,
            show_incompatible: false,
            incompatible: BTreeSet::new(),
            orca_root: None,
            prusa_missing: false,
            detected_from: vec![],
            store,
        };
        p.refresh();
        p
    }
    const BUNDLE: &str = "[vendor]\nname = TestVendor\nconfig_version = 1.0.0\n[printer:P]\nnozzle_diameter = 0.4,0.4\nprinter_model = X\n[printer:Single]\nnozzle_diameter = 0.4\nprinter_model = Y\n[print:Q]\nlayer_height = 0.2\n[print:Only Y]\nlayer_height = 0.3\ncompatible_printers_condition = printer_model==\"Y\"\n[filament:A]\ntemperature = 210\nfilament_type = PLA\nfilament_colour = #FF8000\n[filament:B]\ntemperature = 240\nfilament_type = PETG\ncompatible_printers_condition = printer_model==\"X\"\n";

    #[test]
    fn lazy_vendor_uses_machine_defaults_and_geometry_in_prepare() {
        use serde_json::json;
        use std::fs;

        let mut p = profiles(BUNDLE, test_store("lazy-prepare"));
        let root = p.store.root.join("catalog");
        let models = [
            (
                "Bambu Lab P1S",
                "0.4",
                256,
                250,
                "0.20mm Standard @BBL X1C",
                "PLA Basic P1S",
            ),
            (
                "Bambu Lab A1 mini",
                "0.4",
                180,
                180,
                "0.20mm Standard @BBL A1M",
                "PLA Basic A1M",
            ),
            (
                "Bambu Lab A1 mini",
                "0.6",
                180,
                180,
                "0.30mm Standard @BBL A1M 0.6 nozzle",
                "PLA Basic A1M",
            ),
        ];
        let vendor = root.join("BBL");
        fs::create_dir_all(&vendor).unwrap();
        let mut index = json!({});
        for (model, nozzle, mm, height, process, filament) in models {
            let printer = format!("{model} {nozzle} nozzle");
            let presets = [
                (
                    "machine_model",
                    json!({"name":model, "default_bed_type":"Textured PEI Plate"}),
                ),
                (
                    "machine",
                    json!({"name":printer, "instantiation":"true", "printer_model":model,
                    "nozzle_diameter":[nozzle], "printable_height": height.to_string(),
                    "printable_area":["0x0",format!("{mm}x0"),format!("{mm}x{mm}"),format!("0x{mm}")],
                    "default_print_profile":process, "default_filament_profile":[filament]}),
                ),
                (
                    "process",
                    json!({"name":process, "instantiation":"true",
                    "layer_height": if nozzle == "0.6" { "0.3" } else { "0.2" },
                    "tree_support_wall_count":"-1"}),
                ),
                ("filament", json!({"name":filament, "instantiation":"true"})),
            ];
            for (kind, mut preset) in presets {
                if model == "Bambu Lab P1S" {
                    let variants = json!(["Direct Drive Standard", "Direct Drive High Flow"]);
                    match kind {
                        "machine" => {
                            preset["extruder_variant_list"] =
                                json!(["Direct Drive Standard,Direct Drive High Flow"]);
                            preset["printer_extruder_variant"] = variants;
                            preset["printer_extruder_id"] = json!(["1", "1"]);
                        }
                        "process" => {
                            preset["print_extruder_variant"] = variants;
                            preset["print_extruder_id"] = json!(["1", "1"]);
                            preset["outer_wall_speed"] = json!(["200", "350"]);
                        }
                        "filament" => {
                            preset["filament_extruder_variant"] = variants;
                        }
                        _ => {}
                    }
                }
                let name = preset["name"].as_str().unwrap();
                let file = format!("{name}.json");
                if vendor.join(&file).exists() {
                    continue;
                }
                fs::write(vendor.join(&file), preset.to_string()).unwrap();
                let list = index
                    .as_object_mut()
                    .unwrap()
                    .entry(format!("{kind}_list"))
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .unwrap();
                list.push(json!({"name": name, "sub_path": file}));
            }
        }
        fs::write(root.join("BBL.json"), index.to_string()).unwrap();
        p.orca_root = Some(root.clone());
        assert!(p.vendor_index("BBL").is_none());
        for (model, nozzle, mm, height, process, filament) in models {
            let printer = format!("{model} {nozzle} nozzle");
            let (vendor, preset) = p.resolve_printer(&printer).unwrap();
            p.select_printer(vendor, &preset);
            assert_eq!(p.vendor_name(), "BBL");
            assert_eq!(p.process, process);
            assert_eq!(p.filaments, [filament]);
            assert_eq!(p.bed, "Textured PEI Plate");
            let bed = p.build_bed(None).unwrap();
            assert!(bed.is_bambu());
            assert_eq!(p.nozzle_flow_label(), Some("Standard"));
            assert_eq!(bed.right_icon_offset_mm, [3., 0.]);
            assert_eq!(bed.name, model);
            assert_eq!(bed.size().to_array(), [mm as f32; 2]);
            assert_eq!(bed.height, height as f32);
            assert_eq!(bed.bed_type, "Textured PEI Plate");
            assert_eq!(
                p.resolve_printer(&format!("BBL/{printer}")).unwrap().0,
                vendor
            );
        }
        // The same index under its official Studio source key accepts the native Auto value.
        let key = orca::discovery::STUDIO_BBL;
        let (studio, _) = orca::discovery::load_installed(Some(&root), key).unwrap();
        p.install_vendor(key, studio);
        for (model, nozzle, _, _, process, filament) in models {
            let printer = format!("{model} {nozzle} nozzle");
            let (vendor, preset) = p.resolve_printer(&format!("{key}/{printer}")).unwrap();
            p.select_printer(vendor, &preset);
            assert_eq!(p.vendor_name(), key);
            assert_eq!(p.process, process);
            assert_eq!(p.filaments, [filament]);
            let editor = p.config().unwrap();
            if model == "Bambu Lab P1S" {
                assert_eq!(p.nozzle_flow_options(), ["Standard", "High Flow"]);
                assert!(p.set_nozzle_flow("High Flow"));
                let mapped = p.config().unwrap();
                assert_eq!(mapped.float("external_perimeter_speed"), Some(350.));
                let (raw, _) = p.orca_project_config(&[]).unwrap().unwrap();
                assert_eq!(raw["nozzle_volume_type"], serde_json::json!(["High Flow"]));
                let mut prefs = Prefs::default();
                p.store_selection(&mut prefs);
                assert!(p.set_nozzle_flow("Standard"));
                assert!(p.restore(&prefs));
                assert_eq!(p.nozzle_flow_label(), Some("High Flow"));
                assert!(p.set_nozzle_flow("Standard"));
            } else {
                assert_eq!(p.nozzle_flow_options(), ["Standard"]);
                assert!(!p.set_nozzle_flow("High Flow"));
            }
            let expected_height = if nozzle == "0.6" { 0.3 } else { 0.2 };
            assert_eq!(editor.float("layer_height"), Some(expected_height));
            assert_eq!(editor.int("tree_support_wall_count"), Some(-1));
            let (project, _) = p.orca_project_config(&[]).unwrap().unwrap();
            assert_eq!(project["tree_support_wall_count"], "-1");
        }
        let other = root.join("Another");
        fs::create_dir(&other).unwrap();
        let duplicate = "Bambu Lab P1S 0.4 nozzle";
        fs::write(
            root.join("Another.json"),
            json!({"machine_list":[{"name":duplicate,
            "sub_path":"duplicate.json"}]})
            .to_string(),
        )
        .unwrap();
        assert!(
            p.resolve_printer(duplicate)
                .unwrap_err()
                .contains("ambiguous")
        );
        assert!(p.resolve_printer(&format!("BBL/{duplicate}")).is_ok());
        let (legacy, single) = p.resolve_printer("Single").unwrap();
        p.select_printer(legacy, &single);
        assert_eq!(p.vendor_name(), "Prusa");
        assert_eq!(p.filaments, ["A"]);
        fs::remove_dir_all(&p.store.root).unwrap();
    }

    #[test]
    fn selected_filaments_are_composed_per_tool() {
        let profiles = profiles(BUNDLE, test_store("compose"));
        let c = profiles.config().unwrap();
        assert_eq!(c.vector_len("temperature"), 2);
        assert_eq!(
            mica_core::print_job::tool_config(&c, 0).float_at("temperature", 0),
            Some(210.)
        );
        assert_eq!(
            mica_core::print_job::tool_config(&c, 1).float_at("temperature", 0),
            Some(240.)
        );
        assert_eq!(
            mica_core::config::unescape_strings(&c.raw("filament_settings_id").unwrap()).unwrap(),
            ["A", "B"]
        );
        assert_eq!(profiles.filament_colour("A"), Some([255, 128, 0]));
        assert_eq!(profiles.filament_colour("B"), None);
    }

    #[test]
    fn compatibility_filters_follow_the_printer() {
        let mut p = profiles(BUNDLE, test_store("compat"));
        assert_eq!(p.processes, ["Q"]);
        assert_eq!(p.materials, ["A", "B"]);
        p.select_printer(0, "Single");
        assert_eq!(p.processes, ["Only Y", "Q"]);
        assert_eq!(p.materials, ["A"]);
        assert_eq!(p.filaments, ["A"]);
        assert_eq!((p.tool_count(), p.filament_count()), (1, 1));
    }

    #[test]
    fn user_profiles_save_register_and_remember() {
        let mut p = profiles(BUNDLE, test_store("save"));
        let settings = BTreeMap::from([("temperature".to_string(), "205".to_string())]);
        let saved = p
            .save_user_profile(PresetKind::Filament, "A tweaked", "A", &settings)
            .unwrap();
        assert_eq!(saved.inherits, "A");
        assert_eq!(saved.inherits_source, "TestVendor");
        p.refresh();
        assert!(p.materials.contains(&"A tweaked".to_string()));
        assert!(p.is_user_preset(PresetKind::Filament, "A tweaked"));
        assert_eq!(p.system_parent(PresetKind::Filament, "A tweaked"), "A");
        // Saving a tweak of the tweak inherits from the system parent and keeps old overrides.
        let more = BTreeMap::from([("filament_type".to_string(), "PLA+".to_string())]);
        let again = p
            .save_user_profile(PresetKind::Filament, "A tweaked", "A tweaked", &more)
            .unwrap();
        assert_eq!(again.inherits, "A");
        assert_eq!(again.settings.len(), 2);
        p.filaments = vec!["A tweaked".into(), "A tweaked".into()];
        let c = p.config().unwrap();
        assert_eq!(c.float("temperature"), Some(205.));
        let mut prefs = Prefs::default();
        p.store_selection(&mut prefs);
        assert_eq!(prefs.selection.filaments, ["A tweaked", "A tweaked"]);
        let mut fresh = profiles(BUNDLE, Store::open(p.store.root.clone()));
        fresh.restore(&prefs);
        assert_eq!(fresh.filaments, ["A tweaked", "A tweaked"]);
        let _ = std::fs::remove_dir_all(&p.store.root);
    }

    #[test]
    fn my_printers_only_lists_existing_presets() {
        let p = profiles(BUNDLE, test_store("mine"));
        let mut prefs = Prefs::default();
        prefs.add_printer("Prusa", "P");
        prefs.add_printer("Prusa", "Gone");
        prefs.add_printer("Bambu", "P");
        assert_eq!(p.my_printers(&prefs), vec![(0, "P".to_string())]);
        assert_eq!(p.all_printers().len(), 2);
    }
}
