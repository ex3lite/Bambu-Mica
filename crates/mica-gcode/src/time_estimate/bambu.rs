// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/libslic3r/ExtrusionEntity.cpp :: ExtrusionEntity::role_to_string
// Source: bambustudio@23a3375893 src/libslic3r/GCode/GCodeProcessor.cpp :: TimeMachine::calculate_time, TimeMachine::handle_time_block, GCodeProcessor::process_G1
// Changes: Bounded normal-mode counters share the M73 planner pass and the exporter filament accounting.

/// Studio feature names in the order of the Preview role bits. Travel has its own move bucket.
pub const NAMES: [&str; 24] = [
    "Skirt",
    "Brim",
    "Outer wall",
    "Overhang wall",
    "Inner wall",
    "Sparse infill",
    "Internal solid infill",
    "Bridge",
    "Internal Bridge",
    "Top surface",
    "Ironing",
    "Gap infill",
    "Support",
    "Support interface",
    "Travel",
    "Prime tower",
    "Bottom surface",
    "Floating vertical shell",
    "Support transition",
    "Support ironing",
    "Flush",
    "Custom",
    "Multiple",
    "Unknown",
];
pub(crate) const CUSTOM: usize = 21;
pub(crate) const TRAVEL: usize = 14;
pub(crate) const FLUSH: usize = 20;
pub(crate) const UNKNOWN: usize = 23;

pub fn role(name: &str) -> Option<usize> {
    NAMES.iter().position(|&s| s == name)
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Material {
    pub mm: f64,
    pub grams: f64,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Statistics {
    /// Normal planner seconds by extrusion role, plus non-preparation travel.
    pub seconds: [f64; NAMES.len()],
    /// Deposited filament by explicit FEATURE and active tool, retractions excluded.
    pub material: [Material; NAMES.len()],
    /// Time with each filament slot active, including startup for the initial tool.
    pub tool_seconds: [f64; 16],
    /// Motion time inside SKIPTYPE: timelapse. Studio excludes dwell additions from this subtotal.
    pub timelapse_s: f64,
}
