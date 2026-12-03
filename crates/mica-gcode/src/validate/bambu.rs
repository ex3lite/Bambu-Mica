// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 resources/profiles/BBL/machine/Bambu Lab A1 mini 0.4 nozzle template time_lapse_gcode.json :: time_lapse_gcode
// Source: bambustudio@23a3375893 src/libslic3r/GCode/GCodeProcessor.cpp :: process_M622, process_M623, set_skippable_type
// Changes: Recognize literal service travel in the selected printer profile. The printable
// polygon does not describe the physical limits of the camera or nozzle detection station.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Camera,
    NozzleDetection,
}

fn section(line: &str) -> Option<Section> {
    match line {
        "SKIPTYPE: timelapse" => Some(Section::Camera),
        "SKIPTYPE: head_wrap_detect" => Some(Section::NozzleDetection),
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Profile(Vec<(Section, String)>);

impl Profile {
    pub(super) fn from_template(template: &str) -> Self {
        let mut moves = Vec::new();
        let mut role = None;
        for line in template.lines().map(str::trim) {
            if let Some(comment) = line.strip_prefix(';').map(str::trim) {
                if comment.starts_with("SKIPTYPE:") || comment == "SKIPPABLE_END" {
                    role = section(comment);
                }
            } else if let Some(role) = role {
                let code = line.split(';').next().unwrap_or_default().trim();
                // Only literal linear moves can authorize an off-plate destination.
                // No dynamic coordinates, arcs, or extrusion commands qualify.
                if (code.starts_with("G0 ") || code.starts_with("G1 "))
                    && !code.contains(['{', '[', 'E'])
                {
                    moves.push((role, code.to_owned()));
                }
            }
        }
        Self(moves)
    }
}

#[derive(Default)]
pub(super) struct Service {
    skippable: bool,
    section: Option<Section>,
    judged: bool,
    active: bool,
    parked: bool,
    resume_z: Option<f64>,
}

impl Service {
    pub(super) fn comment(&mut self, text: &str, z: f64) {
        if text == "SKIPPABLE_START" || text == "SKIPPABLE_END" || text == "CHANGE_LAYER" {
            self.skippable = text == "SKIPPABLE_START";
            self.section = None;
            self.active = false;
            self.judged = false;
        } else if self.skippable && text.starts_with("SKIPTYPE:") {
            self.section = section(text);
            self.active = false;
            self.judged = false;
            if self.section == Some(Section::NozzleDetection) {
                self.resume_z = Some(z);
            }
        }
    }

    pub(super) fn command(&mut self, code: &str) {
        if code.starts_with("M1002 judge_flag ") {
            self.judged = matches!(
                (self.section, code),
                (
                    Some(Section::Camera),
                    "M1002 judge_flag timelapse_record_flag"
                ) | (
                    Some(Section::NozzleDetection),
                    "M1002 judge_flag g39_3rd_layer_detect_flag"
                )
            );
            self.active = false;
        } else if code == "M622 J1" {
            self.active = self.judged;
            self.judged = false;
        } else if code == "M623" || code.starts_with("M622 ") {
            self.active = false;
            self.judged = false;
        }
    }

    /// A recognized parked head may stay at the same XY or travel straight back onto
    /// the plate. A subsequent excursion must be authorized again by the profile.
    pub(super) fn outside(
        &mut self,
        p: &Profile,
        code: &str,
        start: [f64; 3],
        end: [f64; 3],
        bed: &[(f64, f64)],
        layer_z: Option<f64>,
        linear_travel: bool,
    ) -> bool {
        let end_on_bed = super::motion::inside((end[0], end[1]), bed);
        let authorized_start = self.parked || super::motion::inside((start[0], start[1]), bed);
        let profile_move = linear_travel
            && authorized_start
            && self.active
            && self.section.is_some_and(|s| {
                p.0.iter()
                    .any(|(section, line)| *section == s && line == code)
            });
        let same_xy = start[..2] == end[..2];
        let same_z = (start[2] - end[2]).abs() <= 0.001;
        let restore_z = [self.resume_z, layer_z]
            .into_iter()
            .flatten()
            .any(|z| (end[2] - z).abs() <= 0.002);
        let returning = self.parked
            && linear_travel
            && ((same_xy && (same_z || restore_z)) || (end_on_bed && same_z));
        self.parked = !end_on_bed && (profile_move || returning);
        profile_move || returning
    }

    pub(super) fn below_return_z(&self, z: f64) -> bool {
        !self.skippable && self.parked && self.resume_z.is_some_and(|expected| z < expected - 0.01)
    }
}
