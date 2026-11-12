// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! More filaments on a plate than the printer has tools: filaments printed at heights that do
//! not overlap share a tool. The plate starts with the lowest filament on each tool; where the
//! next one begins, the print pauses (the printer's pause G-code, with a message saying what
//! to load) and the tool carries on with the other filament. The heights come from what each
//! filament prints ([`App::filament_spans`]): a body, a part, a painted area, a modifier or a
//! height range; supports, the tower and the plate's own tool settings print at every height.
//! Where more filaments than tools print at the same height no sharing helps: the plate does
//! not slice, and the message names the heights and the filaments. See `docs/filaments.md`.

use crate::app::App;
use crate::filaments::{Swap, ToolMap};
use glam::Vec3;
use std::collections::{BTreeMap, BTreeSet};

/// Where a filament prints on a plate: its lowest and highest point (mm above the bed).
pub type Span = (f32, f32);

/// Each plate's spans, by plate id, epoch and configuration generation.
pub type SpanCache = std::collections::HashMap<(u64, u64, u64), BTreeMap<usize, Span>>;

/// More filaments print at the same height than the printer has tools.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlap {
    /// The band (mm) where they all print.
    pub from: f32,
    pub to: f32,
    /// The filaments printing there (zero-based).
    pub filaments: Vec<usize>,
}

/// Filaments `spans` (zero-based filament -> where it prints) on `tools` tools, sharing a tool
/// when one filament ends at least `gap` mm below where the next begins. A filament stays on
/// its own tool (or the one `pins` chose) when it is free, takes an empty tool before sharing
/// one (each share is a pause), and shares the tool freed last otherwise (leaving the earlier
/// ones for filaments that start lower). `filaments` and `mixes` as in
/// [`crate::filaments::assign`].
pub fn share(
    spans: &BTreeMap<usize, Span>,
    filaments: usize,
    tools: usize,
    mixes: &[usize],
    pins: &BTreeMap<usize, usize>,
    gap: f32,
) -> Result<ToolMap, Overlap> {
    let tools = tools.max(1);
    let mut order: Vec<usize> = spans.keys().copied().collect();
    order.sort_by(|a, b| spans[a].0.total_cmp(&spans[b].0).then(a.cmp(b)));
    // Per tool: the filaments on it, bottom to top, and where the last one ends.
    let mut on: Vec<Vec<usize>> = vec![vec![]; tools];
    let mut end: Vec<f32> = vec![f32::NEG_INFINITY; tools];
    for &f in &order {
        let (lo, hi) = spans[&f];
        let free = |t: usize| on[t].is_empty();
        let after = |t: usize| !on[t].is_empty() && end[t] + gap <= lo;
        let pinned = pins.get(&f).copied().filter(|&t| t < tools);
        let pick = pinned
            .filter(|&t| free(t) || after(t))
            .or_else(|| (f < tools && free(f)).then_some(f))
            .or_else(|| (0..tools).find(|&t| free(t) && !spans.contains_key(&t)))
            .or_else(|| (0..tools).find(|&t| free(t)))
            .or_else(|| {
                (0..tools)
                    .filter(|&t| after(t))
                    .max_by(|&a, &b| end[a].total_cmp(&end[b]))
            });
        match pick {
            Some(t) => {
                on[t].push(f);
                end[t] = end[t].max(hi);
            }
            None => {
                // Everything still printing at `lo`.
                let mut busy: Vec<usize> = (0..tools)
                    .filter_map(|t| on[t].last().copied())
                    .filter(|g| spans[g].1 + gap > lo)
                    .collect();
                busy.push(f);
                busy.sort_unstable();
                let to = busy.iter().map(|g| spans[g].1).fold(hi, f32::min);
                return Err(Overlap {
                    from: lo,
                    to,
                    filaments: busy,
                });
            }
        }
    }
    let used: BTreeSet<usize> = spans.keys().copied().collect();
    let slots: Vec<usize> = (0..tools)
        .map(|t| match on[t].first() {
            Some(&f) => f,
            // A tool left over keeps its own filament's settings where it can.
            None if t < filaments && !used.contains(&t) => t,
            None => 0,
        })
        .collect();
    let mut map = BTreeMap::new();
    let mut swaps = vec![];
    for (t, list) in on.iter().enumerate() {
        for (k, &f) in list.iter().enumerate() {
            if f != t {
                map.insert(f + 1, t + 1);
            }
            if k > 0 {
                swaps.push(Swap {
                    z: spans[&f].0,
                    tool: t,
                    filament: f,
                });
            }
        }
    }
    swaps.sort_by(|a, b| a.z.total_cmp(&b.z));
    let filaments = filaments.max(1);
    if filaments != tools {
        for &id in mixes.iter().filter(|&&id| id > filaments) {
            map.insert(id, id - filaments + tools);
        }
    }
    Ok(ToolMap { slots, map, swaps })
}

impl App {
    /// Where plate `i` prints each filament (zero-based filament -> lowest and highest z):
    /// object bodies by face (a model part's own tool on its faces), painted areas by their
    /// leaves, parts, modifiers and height ranges by their extent within the object, mixed
    /// colors as their components; tool settings of the print, the plate and objects at the
    /// heights they cover (supports and the tower: the whole plate).
    pub(crate) fn filament_spans(&self, i: usize) -> BTreeMap<usize, Span> {
        let plate = self.plates.plate(i);
        let mut refs: BTreeMap<usize, Span> = BTreeMap::new();
        let mut add = |t: usize, lo: f32, hi: f32| {
            if t == 0 || hi < lo {
                return;
            }
            let e = refs.entry(t).or_insert((lo, hi));
            e.0 = e.0.min(lo);
            e.1 = e.1.max(hi);
        };
        let top = plate
            .objects
            .iter()
            .map(|o| o.bounds().1.z)
            .fold(0f32, f32::max);
        for t in self.setting_tools(i) {
            add(t, 0., top);
        }
        let tool_settings = |o: &BTreeMap<String, String>| -> Vec<usize> {
            crate::mixes::TOOL_KEYS
                .iter()
                .filter_map(|k| o.get(*k)?.trim().parse().ok())
                .collect()
        };
        for o in &plate.objects {
            let m = o.transform();
            let (olo, ohi) = o.bounds();
            let (olo, ohi) = (olo.z, ohi.z);
            let body = o.tools.0[0].unwrap_or(0);
            for t in o.tools.0.iter().skip(1).flatten() {
                add(t + 1, olo, ohi);
            }
            for t in tool_settings(&o.overrides) {
                add(t, olo, ohi);
            }
            // The body, face by face: a model part with a tool of its own on its faces.
            let parts = o.part_tools();
            let z = |p: [f32; 3]| m.transform_point3(Vec3::from(p)).z;
            let mut part = 0;
            for (f, face) in o.mesh.faces.iter().enumerate() {
                while part < parts.len() && f >= parts[part].0 + parts[part].1 {
                    part += 1;
                }
                let tool = parts.get(part).filter(|p| f >= p.0).map_or(body, |p| p.2);
                let zs = face.map(|k| z(o.mesh.vertices[k as usize]));
                add(
                    tool + 1,
                    zs.into_iter().fold(f32::INFINITY, f32::min),
                    zs.into_iter().fold(f32::NEG_INFINITY, f32::max),
                );
            }
            let leaf = |s: u8, tri: [[f64; 3]; 3], add: &mut dyn FnMut(usize, f32, f32)| {
                let zs = tri.map(|p| {
                    m.transform_point3(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32))
                        .z
                });
                add(
                    usize::from(s),
                    zs.into_iter().fold(f32::INFINITY, f32::min),
                    zs.into_iter().fold(f32::NEG_INFINITY, f32::max),
                );
            };
            if o.paints() {
                o.painting
                    .material
                    .visit(&o.mesh, false, |s, tri| leaf(s, tri, &mut add));
            } else if let Some(r) = &o.region {
                for v in &r.volumes {
                    v.painting
                        .material
                        .visit(&v.mesh, false, |s, tri| leaf(s, tri, &mut add));
                }
            }
            if let Some(r) = &o.region {
                // Other tool settings of a region part (its walls, infill): the object.
                for v in &r.volumes {
                    for k in crate::mixes::TOOL_KEYS.iter().filter(|k| **k != "extruder") {
                        if let Some(t) = v.config.raw(k).and_then(|v| v.trim().parse().ok()) {
                            add(t, olo, ohi);
                        }
                    }
                }
            }
            for v in &o.volumes {
                let (a, b) = o.volume_bounds(v);
                let model = v.kind == mica_core::threemf::PartKind::Model;
                // A part prints its whole extent; a modifier changes the object inside it.
                let (lo, hi) = if model {
                    (a.z, b.z)
                } else {
                    (a.z.max(olo), b.z.min(ohi))
                };
                if model {
                    add(crate::assembly::volume_tool(v).unwrap_or(body) + 1, lo, hi);
                }
                for t in tool_settings(&v.overrides) {
                    add(t, lo, hi);
                }
            }
            for r in &o.height_ranges {
                for t in tool_settings(&r.overrides) {
                    add(t, (olo + r.min_z).max(olo), (olo + r.max_z).min(ohi));
                }
            }
        }
        // Layer tool changes print from their height up.
        for item in &plate.custom_gcode.items {
            add(item.extruder, item.print_z as f32, top);
        }
        // Mixed colors print with their components.
        let filaments = self.filament_count();
        let mut out: BTreeMap<usize, Span> = BTreeMap::new();
        let mut put = |f: usize, (lo, hi): Span| {
            if f >= filaments {
                return;
            }
            let e = out.entry(f).or_insert((lo, hi));
            e.0 = e.0.min(lo);
            e.1 = e.1.max(hi);
        };
        for (t, span) in refs {
            match self.mixes.list.iter().find(|m| m.id == t) {
                Some(mix) => {
                    for c in mix.components.iter().filter(|c| c.extruder > 0) {
                        put(c.extruder - 1, span);
                    }
                }
                None => put(t - 1, span),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(list: &[(usize, f32, f32)]) -> BTreeMap<usize, Span> {
        list.iter().map(|&(f, lo, hi)| (f, (lo, hi))).collect()
    }

    /// Six filaments on four tools: the two that start above where others end share their
    /// tools, each with a pause where it begins.
    #[test]
    fn filaments_at_separate_heights_share_a_tool() {
        let s = spans(&[
            (0, 0., 40.),
            (1, 0., 90.),
            (2, 5., 60.),
            (3, 0., 70.),
            (4, 45., 80.),
            (5, 95., 130.),
        ]);
        let m = share(&s, 6, 4, &[], &BTreeMap::new(), 0.4).unwrap();
        assert_eq!(
            m.slots,
            vec![0, 1, 2, 3],
            "each tool starts with its own filament"
        );
        // F5 follows F1 on tool 1 (the only one free at 45 mm); F6 takes the tool freed
        // last before 95 mm (F2's, at 90 mm).
        assert_eq!(m.map.get(&5), Some(&1));
        assert_eq!(m.map.get(&6), Some(&2));
        assert_eq!(
            m.swaps,
            vec![
                Swap {
                    z: 45.,
                    tool: 0,
                    filament: 4
                },
                Swap {
                    z: 95.,
                    tool: 1,
                    filament: 5
                },
            ]
        );
    }

    /// Five filaments at once on four tools: no sharing helps; the band and the filaments are
    /// named.
    #[test]
    fn five_filaments_at_one_height_do_not_fit_four_tools() {
        let s = spans(&[
            (0, 0., 72.),
            (1, 18., 89.),
            (2, 8., 72.),
            (3, 0., 74.),
            (4, 58., 101.),
        ]);
        let e = share(&s, 5, 4, &[], &BTreeMap::new(), 0.4).unwrap_err();
        assert_eq!(e.filaments, vec![0, 1, 2, 3, 4]);
        assert_eq!((e.from, e.to), (58., 72.));
    }

    /// Too close: the next filament starts within `gap` of where the other ends.
    #[test]
    fn a_tool_is_shared_only_with_a_gap() {
        let s = spans(&[(0, 0., 10.), (1, 10.2, 20.)]);
        assert!(share(&s, 2, 1, &[], &BTreeMap::new(), 0.4).is_err());
        let m = share(&s, 2, 1, &[], &BTreeMap::new(), 0.1).unwrap();
        assert_eq!(m.swaps.len(), 1);
    }
}
