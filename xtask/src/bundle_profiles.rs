// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! `cargo xtask bundle-profiles <out-dir>`: the OrcaSlicer vendor profiles a packaged Mica
//! ships, copied from the pinned `upstream/orca` checkout into `<out-dir>/orca/` (the vendors
//! in `mica_profiles::vendor_profiles::SHIPPED_ORCA_VENDORS`, everything they inherit from,
//! and their printers' bed models, textures and gallery covers), with OrcaSlicer's license
//! and a NOTICE naming the source. `scripts/release.sh` runs it and puts the folder into each
//! package. Prusa's profiles are never bundled (PROVENANCE.md): Mica downloads them.

use mica_profiles::vendor_profiles::{SHIPPED_ORCA_VENDORS, write_orca_subset};
use std::path::Path;
use std::process::{Command, ExitCode};

pub fn run(root: &Path, out: Option<&str>) -> ExitCode {
    let Some(out) = out else {
        eprintln!("usage: cargo xtask bundle-profiles <out-dir>");
        return ExitCode::from(2);
    };
    match bundle(root, Path::new(out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bundle-profiles: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Check the release input against its pin before copying vendor resources.
fn checked_pin(root: &Path, id: &str) -> Result<String, String> {
    let checkout = root.join("upstream").join(id);
    let lock = std::fs::read_to_string(root.join("upstream/UPSTREAM.lock"))
        .map_err(|e| format!("upstream/UPSTREAM.lock: {e}"))?;
    let commit = lock
        .lines()
        .map(str::split_whitespace)
        .find_map(|mut w| (w.next() == Some(id)).then(|| w.nth(2).map(str::to_string))?)
        .ok_or_else(|| format!("upstream/UPSTREAM.lock has no {id} line"))?;
    // A checkout with its git data must be at the pinned commit (fetch-upstream.sh's sparse
    // copies are checked when they are fetched).
    if checkout.join(".git").exists() {
        let head = Command::new("git")
            .arg("-C")
            .arg(&checkout)
            .args(["rev-parse", "HEAD"])
            .output()
            .map_err(|e| format!("git: {e}"))?;
        let head = String::from_utf8_lossy(&head.stdout).trim().to_string();
        if head != commit {
            return Err(format!(
                "upstream/{id} is at {head}, UPSTREAM.lock pins {commit}"
            ));
        }
    }
    Ok(commit)
}

fn bundle(root: &Path, out: &Path) -> Result<(), String> {
    let checkout = root.join("upstream/orca");
    let src = checkout.join("resources/profiles");
    if !src.join("OrcaFilamentLibrary.json").is_file() {
        return Err(format!(
            "{} is missing: scripts/fetch-upstream.sh orca",
            src.display()
        ));
    }
    let commit = checked_pin(root, "orca")?;
    let dst = out.join("orca");
    if dst.exists() {
        std::fs::remove_dir_all(&dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    let copied = write_orca_subset(&src, &dst, &SHIPPED_ORCA_VENDORS)?;
    std::fs::copy(checkout.join("LICENSE.txt"), dst.join("LICENSE.txt"))
        .map_err(|e| format!("OrcaSlicer LICENSE.txt: {e}"))?;
    std::fs::write(
        dst.join("NOTICE.txt"),
        format!(
            "These printer, process and filament profiles and their bed models, textures and\n\
             pictures are from OrcaSlicer (https://github.com/OrcaSlicer/OrcaSlicer, commit\n\
             {commit}, resources/profiles), licensed under the GNU Affero General Public\n\
             License v3.0 (LICENSE.txt). Copyright their respective authors and printer\n\
             vendors. Mica Slicer ships them unchanged; vendors: {}.\n",
            copied.vendors.join(", ")
        ),
    )
    .map_err(|e| format!("NOTICE.txt: {e}"))?;
    println!(
        "bundle-profiles: {} files, {:.1} MB from orca@{} into {} ({})",
        copied.files,
        copied.bytes as f64 / 1e6,
        &commit[..10],
        dst.display(),
        copied.vendors.join(", ")
    );
    let studio = root.join("upstream/bambustudio");
    let source = studio.join("resources/profiles");
    if !source.join("BBL.json").is_file() {
        return Err(
            "Missing official BBL catalog: scripts/fetch-upstream.sh --profiles bambustudio".into(),
        );
    }
    let pin = checked_pin(root, "bambustudio")?;
    let dst = out.join("bambu-studio");
    if dst.exists() {
        std::fs::remove_dir_all(&dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    let models = dst.join("BBL");
    copy_catalog_dir(&source.join("BBL"), &models).map_err(|e| format!("BBL catalog: {e}"))?;
    std::fs::copy(source.join("BBL.json"), dst.join("BBL.json")).map_err(|e| e.to_string())?;
    std::fs::copy(studio.join("LICENSE"), dst.join("LICENSE")).map_err(|e| e.to_string())?;
    std::fs::write(dst.join("NOTICE.txt"), format!(
        "Printer, filament and process presets, images and meshes from Bambu Studio.\nCopyright Bambu Lab and contributors. See LICENSE.\nhttps://github.com/bambulab/BambuStudio/tree/{pin}/resources/profiles/BBL\n"
    )).map_err(|e| e.to_string())?;
    println!(
        "bundle-profiles: official Bambu Studio BBL catalog at {pin} in {}",
        dst.display()
    );
    Ok(())
}

fn copy_catalog_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for item in std::fs::read_dir(src)? {
        let item = item?;
        let path = dst.join(item.file_name());
        let kind = item.file_type()?;
        if kind.is_dir() {
            copy_catalog_dir(&item.path(), &path)?;
        } else if kind.is_file() {
            std::fs::copy(item.path(), path)?;
        } else {
            return Err(std::io::Error::other(format!(
                "Unexpected catalog entry at {}",
                item.path().display()
            )));
        }
    }
    Ok(())
}
