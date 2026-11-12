// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! Filament cost with its currency: `0.32 €`, `$0.32`, `2.40 kr.`. The symbol is the one set in
//! Settings › General › Currency, else the region's (from the locale), else none. The amount
//! itself is whatever the filament presets' price per kg says; Mica converts nothing.

use std::sync::OnceLock;

/// The symbol for a two-letter region code (`DK`, `US`), for the regions whose filament
/// prices people commonly enter; `None` elsewhere.
pub fn region_symbol(region: &str) -> Option<&'static str> {
    let r = region.to_ascii_uppercase();
    Some(match r.as_str() {
        "AT" | "BE" | "CY" | "DE" | "EE" | "ES" | "FI" | "FR" | "GR" | "HR" | "IE" | "IT"
        | "LT" | "LU" | "LV" | "MT" | "NL" | "PT" | "SI" | "SK" => "€",
        "US" | "CA" | "AU" | "NZ" | "SG" | "HK" | "MX" => "$",
        "GB" => "£",
        "JP" | "CN" => "¥",
        "CH" => "CHF",
        "DK" => "kr.",
        "SE" | "NO" | "IS" => "kr",
        "PL" => "zł",
        "CZ" => "Kč",
        "HU" => "Ft",
        "IN" => "₹",
        "BR" => "R$",
        "KR" => "₩",
        _ => return None,
    })
}

/// The region of a locale name: `da_DK.UTF-8` → `DK`, `en-US` → `US`, `de_DE@euro` → `DE`.
pub fn locale_region(locale: &str) -> Option<String> {
    let base = locale.split(['.', '@']).next()?;
    let region = base.split(['_', '-']).nth(1)?;
    (region.len() == 2 && region.chars().all(|c| c.is_ascii_alphabetic()))
        .then(|| region.to_ascii_uppercase())
}

/// The region's currency symbol, read once: the locale variables, else (macOS, where an app
/// started from the Finder has none) the system's `AppleLocale`.
fn system_symbol() -> Option<&'static str> {
    static SYMBOL: OnceLock<Option<&'static str>> = OnceLock::new();
    *SYMBOL.get_or_init(|| {
        let from_env = ["LC_ALL", "LC_MONETARY", "LANG"]
            .iter()
            .filter_map(|v| std::env::var(v).ok())
            .find(|v| !v.is_empty() && v != "C" && v != "POSIX");
        #[cfg(target_os = "macos")]
        let from_env = from_env.or_else(|| {
            let out = std::process::Command::new("/usr/bin/defaults")
                .args(["read", "-g", "AppleLocale"])
                .output()
                .ok()?;
            Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
        });
        region_symbol(&locale_region(&from_env?)?)
    })
}

/// Symbols written before the amount (`$0.32`); the rest follow it (`0.32 €`).
fn leads(symbol: &str) -> bool {
    matches!(symbol, "$" | "£" | "¥" | "₹" | "R$" | "₩")
}

/// `amount` with two decimals and `symbol` (`None` or empty: no symbol).
pub fn format_with(amount: f64, symbol: Option<&str>) -> String {
    match symbol.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) if leads(s) => format!("{s}{amount:.2}"),
        Some(s) => format!("{amount:.2} {s}"),
        None => format!("{amount:.2}"),
    }
}

/// `amount` in the currency of Settings (`setting`; empty: the region's).
pub fn format(amount: f64, setting: &str) -> String {
    let set = setting.trim();
    format_with(
        amount,
        if set.is_empty() {
            system_symbol()
        } else {
            Some(set)
        },
    )
}

/// The symbol the region suggests, for the Settings field's hint (`None`: unknown).
pub fn region_default() -> Option<&'static str> {
    system_symbol()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales_give_regions_and_symbols() {
        assert_eq!(locale_region("da_DK.UTF-8").as_deref(), Some("DK"));
        assert_eq!(locale_region("en-US").as_deref(), Some("US"));
        assert_eq!(locale_region("de_DE@euro").as_deref(), Some("DE"));
        assert_eq!(locale_region("C"), None);
        assert_eq!(locale_region("en"), None);
        assert_eq!(region_symbol("de"), Some("€"));
        assert_eq!(region_symbol("DK"), Some("kr."));
        assert_eq!(region_symbol("ZZ"), None);
    }

    #[test]
    fn amounts_carry_their_symbol_on_the_right_side() {
        assert_eq!(format_with(0.315, Some("€")), "0.32 €");
        assert_eq!(format_with(0.32, Some("$")), "$0.32");
        assert_eq!(format_with(2.4, Some("kr.")), "2.40 kr.");
        assert_eq!(format_with(0.32, Some(" ")), "0.32");
        assert_eq!(format_with(0.32, None), "0.32");
        // A symbol set in Settings wins over the region.
        assert_eq!(format(1., "CHF"), "1.00 CHF");
    }
}
