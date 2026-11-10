// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! "My filaments": the filaments the user owns, kept across projects in `filaments.toml` next to
//! the preferences. An entry is a product (brand, name, material, its colour or colours, TD,
//! the filament profile it prints with); picking it for a project filament sets that filament's
//! profile and colour in one go. Spools (remaining weight, from Spoolman) come later.
//!
//! New entries are typed in or taken from the [catalogue]: an offline snapshot of SpoolmanDB
//! (<https://github.com/Donkie/SpoolmanDB>, MIT, © 2024 Donkie), about 6000 filaments with their
//! names and colours, rebuilt by `scripts/update-spoolmandb.py`.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// One filament the user owns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MyFilament {
    /// Stable id (`f` + hex), unique in the library.
    pub id: String,
    /// The manufacturer ("Prusament").
    pub brand: String,
    /// The product's colour name ("Galaxy Black").
    pub name: String,
    /// The material ("PLA", "PETG").
    pub material: String,
    /// `#RRGGBB` (or `#RRGGBBAA` for a translucent one), the main colour first; more than one
    /// for a multi-colour filament.
    pub colours: Vec<String>,
    /// How a multi-colour filament's colours run: `coaxial` (side by side, as a dual-colour
    /// silk) or `longitudinal` (one after the other along the strand, a gradient).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multi: Option<String>,
    /// `matte` or `glossy`, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finish: Option<String>,
    /// Lets light through.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub translucent: bool,
    /// Transmission distance (mm): how deep light gets through it (a TD meter or HueForge's
    /// value). Colour mixing uses it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub td: Option<f32>,
    /// g/cm³.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<f32>,
    /// The filament profile it prints with (a preset name).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The catalogue entry it came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// When it was last picked for a project filament (seconds since 1970): the short lists
    /// put recent ones first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used: Option<u64>,
}

impl MyFilament {
    /// "Prusament PLA Galaxy Black": brand, material and name, the parts that are set.
    pub fn title(&self) -> String {
        [&self.brand, &self.material, &self.name]
            .into_iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
    /// The main colour as RGBA (opaque grey when it has none or it does not parse).
    pub fn rgba(&self) -> [u8; 4] {
        self.colours
            .first()
            .and_then(|c| mica_core::color::parse_hex_rgba(c))
            .unwrap_or([128, 128, 128, 255])
    }
    /// Every colour as RGBA, in order.
    pub fn all_rgba(&self) -> Vec<[u8; 4]> {
        self.colours
            .iter()
            .filter_map(|c| mica_core::color::parse_hex_rgba(c))
            .collect()
    }
}

/// The user's filaments and where they are saved.
#[derive(Clone, Debug, Default)]
pub struct Library {
    pub list: Vec<MyFilament>,
    /// `None` never touches the disk (screenshots, tests).
    pub path: Option<PathBuf>,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default, rename = "filament")]
    filaments: Vec<MyFilament>,
}

impl Library {
    /// The library file next to the preferences file.
    pub fn path_for(prefs: &Path) -> PathBuf {
        prefs.with_file_name("filaments.toml")
    }

    /// Reads `path`: a missing file is an empty library, a broken one a warning (and an empty
    /// library that is not saved over it).
    pub fn load(path: Option<PathBuf>) -> (Self, Option<String>) {
        let Some(p) = path.clone() else {
            return (Self::default(), None);
        };
        match mica_core::shared_file::read_to_string(&p) {
            Ok(text) => match toml::from_str::<File>(&text) {
                Ok(f) => {
                    let mut lib = Self {
                        list: f.filaments,
                        path,
                    };
                    lib.fix_ids();
                    (lib, None)
                }
                Err(e) => (
                    Self::default(),
                    Some(format!(
                        "{}: {e}; My filaments were not loaded",
                        p.display()
                    )),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                (Self { list: vec![], path }, None)
            }
            Err(e) => (Self::default(), Some(format!("{}: {e}", p.display()))),
        }
    }

    /// Writes the file atomically (nothing without a path).
    pub fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text = toml::to_string(&File {
            filaments: self.list.clone(),
        })
        .map_err(|e| e.to_string())?;
        let text = format!("# Mica Slicer: My filaments.\n{text}");
        mica_core::shared_file::locked(path, || mica_core::shared_file::write_text(path, &text))
    }

    pub fn get(&self, id: &str) -> Option<&MyFilament> {
        self.list.iter().find(|f| f.id == id)
    }

    /// Adds `f` with a fresh id; returns the id.
    pub fn add(&mut self, mut f: MyFilament) -> String {
        f.id = self.fresh_id();
        let id = f.id.clone();
        self.list.push(f);
        id
    }

    /// Removes the entry with `id`; returns it.
    pub fn remove(&mut self, id: &str) -> Option<MyFilament> {
        let i = self.list.iter().position(|f| f.id == id)?;
        Some(self.list.remove(i))
    }

    /// The entries whose colour (and profile, when `profile` is given) match: the library
    /// entry a project filament was picked from, as far as it can be told.
    pub fn matching(&self, rgba: [u8; 4], profile: Option<&str>) -> Option<&MyFilament> {
        let same = |f: &&MyFilament| f.rgba() == rgba;
        self.list
            .iter()
            .filter(same)
            .find(|f| profile.is_some_and(|p| f.profile.as_deref() == Some(p)))
            .or_else(|| self.list.iter().find(same))
    }

    /// At most `n` entries for a short list: those whose colour is one of `loaded` (what the
    /// printer has loaded, in that order), then the most recently used, then the rest in
    /// library order.
    pub fn short_list(&self, loaded: &[[u8; 3]], n: usize) -> Vec<&MyFilament> {
        let rgb = |f: &MyFilament| {
            let [r, g, b, _] = f.rgba();
            [r, g, b]
        };
        let mut order: Vec<(usize, std::cmp::Reverse<u64>, usize, &MyFilament)> = self
            .list
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let at = loaded
                    .iter()
                    .position(|c| *c == rgb(f))
                    .unwrap_or(usize::MAX);
                (at, std::cmp::Reverse(f.used.unwrap_or(0)), i, f)
            })
            .collect();
        order.sort_by_key(|(at, used, i, _)| (*at, *used, *i));
        order.into_iter().take(n).map(|(.., f)| f).collect()
    }

    /// Marks entry `id` as used now.
    pub fn touch(&mut self, id: &str) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if let Some(f) = self.list.iter_mut().find(|f| f.id == id) {
            f.used = Some(now);
        }
    }

    /// Entries matching every word of `query` (brand, name, material, notes), in library
    /// order; all of them for an empty query.
    pub fn search(&self, query: &str) -> Vec<&MyFilament> {
        let words = words(query);
        self.list
            .iter()
            .filter(|f| {
                let hay =
                    format!("{} {} {} {}", f.brand, f.name, f.material, f.notes).to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect()
    }

    fn fresh_id(&self) -> String {
        let mut n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_micros() as u64);
        loop {
            let id = format!("f{n:x}");
            if self.get(&id).is_none() {
                return id;
            }
            n += 1;
        }
    }

    /// Gives entries without an id (or with a duplicate one, from a hand-edited file) a
    /// fresh one.
    fn fix_ids(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for i in 0..self.list.len() {
            if self.list[i].id.is_empty() || !seen.insert(self.list[i].id.clone()) {
                let id = self.fresh_id();
                seen.insert(id.clone());
                self.list[i].id = id;
            }
        }
    }
}

fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

/// Base materials a family is named after (`Silk PLA` is PLA; `PA12` is PA).
const BASES: [&str; 22] = [
    "PLA", "PETG", "PET", "PCTG", "CPE", "ABS", "ASA", "HIPS", "TPU", "TPE", "PC", "PA", "PP",
    "PE", "PVA", "PVB", "BVOH", "PEEK", "PEKK", "PEI", "PPS", "PPA",
];
/// Words that make a filled material its own family (PETG-CF is not PETG: it needs a hardened
/// nozzle and other settings).
const FILLERS: [&str; 9] = [
    "CF", "GF", "CARBON", "GLASS", "FIBER", "FIBRE", "FIBERS", "AF", "KEVLAR",
];

/// A material's family, for matching a filament to a profile's material: the base material
/// for variants of it ("PLA+", "PLA Silk", "Silk PLA", "PLA-HS", "PLA Matte" are PLA;
/// "TPU-95A" is TPU; "PA12" is PA), and the material itself, normalised, when it is filled
/// ("PETG-CF" and "PETG CF" are "PETG CF") or not a known base. Upper case.
pub fn material_family(material: &str) -> String {
    let tokens: Vec<String> = material
        .to_uppercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect();
    let base = |t: &str| {
        let t = if t == "NYLON" { "PA" } else { t };
        // PA6, PA12, PETG2: a base with a number.
        let stem = t.trim_end_matches(|c: char| c.is_ascii_digit());
        BASES
            .iter()
            .find(|b| **b == t || (**b == stem && stem.len() >= 2))
            .copied()
    };
    let found = tokens.iter().find_map(|t| base(t));
    let filled = tokens.iter().any(|t| FILLERS.contains(&t.as_str()));
    match found {
        Some(b) if !filled => b.to_string(),
        Some(b) => {
            // Carbon fibre is CF, glass GF, aramid AF; "fiber" alone is carbon.
            let mut fill: Vec<&str> = tokens
                .iter()
                .filter_map(|t| match t.as_str() {
                    "CF" | "CARBON" => Some("CF"),
                    "GF" | "GLASS" => Some("GF"),
                    "AF" | "KEVLAR" => Some("AF"),
                    _ => None,
                })
                .collect();
            if fill.is_empty() {
                fill.push("CF");
            }
            fill.sort_unstable();
            fill.dedup();
            format!("{b} {}", fill.join(" "))
        }
        None => tokens.join(" "),
    }
}

/// Whether filaments of `a` print with profiles for `b` ([`material_family`]).
pub fn same_material(a: &str, b: &str) -> bool {
    let (a, b) = (material_family(a), material_family(b));
    !a.is_empty() && a == b
}

/// A filament of the SpoolmanDB snapshot (its field names).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CatalogFilament {
    pub id: String,
    pub manufacturer: String,
    pub name: String,
    pub material: String,
    /// `RRGGBB` (no `#`).
    pub color_hex: Option<String>,
    /// A multi-colour filament's colours, `RRGGBB` each.
    pub color_hexes: Option<Vec<String>>,
    pub multi_color_direction: Option<String>,
    pub finish: Option<String>,
    /// `sparkle`, `marble`.
    pub pattern: Option<String>,
    pub translucent: bool,
    pub glow: bool,
    pub density: Option<f32>,
    pub transmission_distance: Option<f32>,
    pub extruder_temp: Option<f32>,
    pub bed_temp: Option<f32>,
}

impl CatalogFilament {
    /// `#RRGGBB` each, the main colour first.
    pub fn colours(&self) -> Vec<String> {
        match (&self.color_hexes, &self.color_hex) {
            (Some(many), _) if !many.is_empty() => many.iter().map(|c| hash(c)).collect(),
            (_, Some(one)) => vec![hash(one)],
            _ => vec![],
        }
    }
    /// The main colour as RGBA.
    pub fn rgba(&self) -> [u8; 4] {
        self.colours()
            .first()
            .and_then(|c| mica_core::color::parse_hex_rgba(c))
            .unwrap_or([128, 128, 128, 255])
    }
    /// "Prusament PLA Galaxy Black".
    pub fn title(&self) -> String {
        format!("{} {} {}", self.manufacturer, self.material, self.name)
    }
    /// What it says besides its name: "matte · sparkle · translucent".
    pub fn traits(&self) -> String {
        let mut t: Vec<&str> = vec![];
        t.extend(self.finish.as_deref());
        t.extend(self.pattern.as_deref());
        if self.translucent {
            t.push("translucent");
        }
        if self.glow {
            t.push("glows");
        }
        if self.color_hexes.as_ref().is_some_and(|c| c.len() > 1) {
            t.push("multi-colour");
        }
        t.join(" · ")
    }
    /// A library entry from it (no profile: the app suggests one).
    pub fn to_mine(&self) -> MyFilament {
        MyFilament {
            brand: self.manufacturer.clone(),
            name: self.name.clone(),
            material: self.material.clone(),
            colours: self.colours(),
            multi: self
                .color_hexes
                .as_ref()
                .filter(|c| c.len() > 1)
                .and(self.multi_color_direction.clone()),
            finish: self.finish.clone(),
            translucent: self.translucent,
            td: self.transmission_distance,
            density: self.density,
            catalog_id: Some(self.id.clone()),
            ..Default::default()
        }
    }
}

fn hash(c: &str) -> String {
    format!("#{}", c.trim().trim_start_matches('#').to_ascii_uppercase())
}

const SNAPSHOT: &[u8] = include_bytes!("../assets/spoolmandb/filaments.json.gz");

/// The SpoolmanDB snapshot, read once (sorted by manufacturer, then name).
pub fn catalog() -> &'static [CatalogFilament] {
    static CATALOG: OnceLock<Vec<CatalogFilament>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut text = String::new();
        flate2::read::GzDecoder::new(SNAPSHOT)
            .read_to_string(&mut text)
            .ok()
            .and_then(|_| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    })
}

/// The catalogue's manufacturers, sorted, each once.
pub fn catalog_brands() -> Vec<&'static str> {
    let mut b: Vec<&str> = catalog().iter().map(|f| f.manufacturer.as_str()).collect();
    b.dedup();
    b
}

/// Catalogue entries matching every word of `query` (manufacturer, name, material, finish,
/// pattern), best first, at most `limit`: names that start with a word first, then
/// manufacturers that do, then the rest, each in catalogue order. An empty query finds
/// nothing.
pub fn search_catalog(query: &str, limit: usize) -> Vec<&'static CatalogFilament> {
    let words = words(query);
    if words.is_empty() {
        return vec![];
    }
    let mut hits: Vec<(u8, usize, &CatalogFilament)> = catalog()
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let brand = f.manufacturer.to_lowercase();
            let name = f.name.to_lowercase();
            let material = f.material.to_lowercase();
            let extra = format!(
                "{} {}",
                f.finish.as_deref().unwrap_or(""),
                f.pattern.as_deref().unwrap_or("")
            );
            let hay = format!("{brand} {name} {material} {extra}");
            if !words.iter().all(|w| hay.contains(w.as_str())) {
                return None;
            }
            let starts = |s: &str| {
                s.split_whitespace()
                    .any(|p| words.iter().any(|w| p.starts_with(w.as_str())))
            };
            let rank = if starts(&name) {
                0
            } else if starts(&brand) {
                1
            } else {
                2
            };
            Some((rank, i, f))
        })
        .collect();
    hits.sort_by_key(|(r, i, _)| (*r, *i));
    hits.into_iter().take(limit).map(|(_, _, f)| f).collect()
}

/// The filament profile to suggest for `brand`'s `material` among `presets` (the names the
/// picker offers): of the same [`material_family`] (a trailing `@…`, Orca's "@System", ignored),
/// one naming the brand, else a generic one, else any; within each, the one naming most of the
/// material's own words ("PLA Silk" takes "Generic PLA Silk" over "Generic PLA"), then the
/// shortest name (the plain product, not a variant).
pub fn suggest_profile<'a>(brand: &str, material: &str, presets: &[&'a str]) -> Option<&'a str> {
    let family = material_family(material);
    if family.is_empty() {
        return None;
    }
    let lower = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let wanted = lower(material);
    let brand_words = lower(brand);
    let candidates: Vec<(&str, Vec<String>)> = presets
        .iter()
        .map(|p| (*p, p.split('@').next().unwrap_or(p)))
        .filter(|(_, base)| material_family(base) == family)
        .map(|(p, base)| (p, lower(base)))
        .collect();
    let best = |list: Vec<&(&'a str, Vec<String>)>| {
        list.into_iter()
            .min_by_key(|(n, t)| {
                let missing = wanted.iter().filter(|w| !t.contains(w)).count();
                (missing, n.len(), *n)
            })
            .map(|(n, _)| *n)
    };
    let branded: Vec<_> = candidates
        .iter()
        .filter(|(_, t)| !brand_words.is_empty() && brand_words.iter().all(|b| t.contains(b)))
        .collect();
    if let Some(n) = best(branded) {
        return Some(n);
    }
    let generic: Vec<_> = candidates
        .iter()
        .filter(|(_, t)| t.iter().any(|w| w == "generic"))
        .collect();
    best(generic).or_else(|| best(candidates.iter().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_snapshot_loads_and_finds_by_brand_name_and_material() {
        assert!(catalog().len() > 5000, "{}", catalog().len());
        let hits = search_catalog("prusament galaxy black pla", 5);
        assert!(!hits.is_empty());
        let f = hits[0];
        assert_eq!(
            (f.manufacturer.as_str(), f.material.as_str()),
            ("Prusament", "PLA")
        );
        assert!(f.name.to_lowercase().contains("galaxy black"), "{}", f.name);
        assert!(f.colours()[0].starts_with('#'));
        // Names starting with the word come before brands that do.
        let hits = search_catalog("black", 50);
        assert!(
            hits[0]
                .name
                .to_lowercase()
                .split_whitespace()
                .any(|w| w.starts_with("black"))
        );
        assert!(search_catalog("  ", 10).is_empty());
        assert!(catalog_brands().contains(&"Polymaker"));
    }

    #[test]
    fn a_catalogue_entry_becomes_a_library_entry() {
        let f = catalog()
            .iter()
            .find(|f| f.color_hexes.as_ref().is_some_and(|c| c.len() > 1))
            .expect("a multi-colour filament");
        let mine = f.to_mine();
        assert_eq!(mine.colours.len(), f.color_hexes.as_ref().unwrap().len());
        assert_eq!(mine.catalog_id.as_deref(), Some(f.id.as_str()));
        assert!(mine.profile.is_none() && mine.id.is_empty());
    }

    #[test]
    fn suggests_the_brand_profile_then_a_generic_one() {
        let presets = [
            "Prusament PLA",
            "Prusament PLA Blend",
            "Prusament PETG",
            "Generic PLA",
            "Generic PLA-CF",
            "Generic PETG @System",
            "Polymaker PolyTerra PLA",
        ];
        assert_eq!(
            suggest_profile("Prusament", "PLA", &presets),
            Some("Prusament PLA")
        );
        assert_eq!(
            suggest_profile("Sunlu", "PLA", &presets),
            Some("Generic PLA")
        );
        assert_eq!(
            suggest_profile("Sunlu", "PETG", &presets),
            Some("Generic PETG @System")
        );
        assert_eq!(
            suggest_profile("Sunlu", "PLA-CF", &presets),
            Some("Generic PLA-CF")
        );
        assert_eq!(
            suggest_profile("Polymaker", "PLA", &presets),
            Some("Polymaker PolyTerra PLA")
        );
        assert_eq!(suggest_profile("Sunlu", "PEEK", &presets), None);
        assert_eq!(suggest_profile("Sunlu", "", &presets), None);
        // Variants take the family's profile, or one naming the variant.
        assert_eq!(
            suggest_profile("Sunlu", "PLA+", &presets),
            Some("Generic PLA")
        );
        let more = [presets.as_slice(), &["Generic PLA Silk", "Generic PETG-CF"]].concat();
        assert_eq!(
            suggest_profile("Sunlu", "PLA Silk", &more),
            Some("Generic PLA Silk")
        );
        assert_eq!(
            suggest_profile("Sunlu", "PLA Matte", &more),
            Some("Generic PLA")
        );
        assert_eq!(
            suggest_profile("Sunlu", "PETG Carbon Fiber", &more),
            Some("Generic PETG-CF")
        );
    }

    #[test]
    fn variants_share_a_family_and_filled_ones_do_not() {
        for (a, b) in [
            ("PLA+", "PLA"),
            ("PLA Silk", "pla"),
            ("Silk PLA", "PLA"),
            ("PLA-HS", "PLA"),
            ("PLA Matte", "PLA"),
            ("PLA Plus", "PLA"),
            ("PETG HF", "PETG"),
            ("PETG+", "PETG"),
            ("TPU-95A", "TPU"),
            ("TPU 95A", "TPU"),
            ("ABS+", "ABS"),
            ("PA12", "PA"),
            ("Nylon", "PA"),
            ("PETG-CF", "PETG CF"),
            ("PLA CF", "PLA-CF"),
            ("GREENTEC", "greentec"),
        ] {
            assert!(same_material(a, b), "{a} ~ {b}");
        }
        for (a, b) in [
            ("PETG-CF", "PETG"),
            ("PLA-CF", "PLA"),
            ("PA-GF", "PA"),
            ("PET", "PETG"),
            ("PCTG", "PETG"),
            ("PLA", "ABS"),
            ("", ""),
        ] {
            assert!(!same_material(a, b), "{a} !~ {b}");
        }
        assert_eq!(material_family("PETG-CF"), "PETG CF");
        assert!(same_material("PETG Carbon Fiber", "PETG-CF"));
        assert!(same_material("PA Glass Fiber", "PA-GF"));
        assert_eq!(material_family("PLA Silk"), "PLA");
    }

    #[test]
    fn the_short_list_puts_loaded_then_recent_first() {
        let mut lib = Library::default();
        let mk = |c: &str, used| MyFilament {
            colours: vec![c.into()],
            used,
            ..Default::default()
        };
        let a = lib.add(mk("#111111", None));
        let b = lib.add(mk("#222222", Some(5)));
        let c = lib.add(mk("#333333", Some(9)));
        let d = lib.add(mk("#444444", None));
        let ids = |v: Vec<&MyFilament>| v.into_iter().map(|f| f.id.clone()).collect::<Vec<_>>();
        assert_eq!(
            ids(lib.short_list(&[], 10)),
            [c.clone(), b.clone(), a.clone(), d.clone()]
        );
        assert_eq!(
            ids(lib.short_list(&[[0x44; 3], [0x11; 3]], 3)),
            [d.clone(), a.clone(), c.clone()]
        );
        lib.touch(&d);
        assert_eq!(ids(lib.short_list(&[], 1)), [d]);
    }

    #[test]
    fn the_library_round_trips_through_its_file() {
        let dir = std::env::temp_dir().join(format!("mica-filaments-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("filaments.toml");
        let _ = std::fs::remove_file(&path);
        let (mut lib, warning) = Library::load(Some(path.clone()));
        assert!(warning.is_none() && lib.list.is_empty());
        let mut f = search_catalog("prusament galaxy black pla", 1)[0].to_mine();
        f.td = Some(0.6);
        f.profile = Some("Prusament PLA".into());
        let id = lib.add(f.clone());
        let second = lib.add(MyFilament {
            brand: "Sunlu".into(),
            material: "PETG".into(),
            colours: vec!["#FF000080".into()],
            translucent: true,
            ..Default::default()
        });
        assert_ne!(id, second);
        lib.save().unwrap();
        let (back, warning) = Library::load(Some(path.clone()));
        assert!(warning.is_none());
        assert_eq!(back.list, lib.list);
        assert_eq!(back.get(&id).unwrap().title(), f.title());
        assert_eq!(back.get(&second).unwrap().rgba(), [255, 0, 0, 128]);
        assert_eq!(back.search("sunlu petg").len(), 1);
        assert_eq!(back.search("").len(), 2);
        assert_eq!(
            back.matching(f.rgba(), Some("Prusament PLA"))
                .map(|f| f.id.as_str()),
            Some(id.as_str())
        );
        // A broken file is a warning and is not saved over.
        std::fs::write(&path, "[[filament]\n").unwrap();
        let (broken, warning) = Library::load(Some(path.clone()));
        assert!(warning.is_some() && broken.path.is_none());
        // Entries without ids get one.
        std::fs::write(
            &path,
            "[[filament]]\nbrand = \"A\"\n[[filament]]\nbrand = \"B\"\n",
        )
        .unwrap();
        let (lib, _) = Library::load(Some(path));
        assert!(lib.list.iter().all(|f| !f.id.is_empty()));
        assert_ne!(lib.list[0].id, lib.list[1].id);
        let _ = std::fs::remove_dir_all(dir);
    }
}
