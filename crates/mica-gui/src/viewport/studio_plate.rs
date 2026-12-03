// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/slic3r/GUI/PartPlate.cpp :: PartPlateList::calc_vertex_for_icons, PartPlateList::calc_vertex_for_number, PartPlate::calc_vertex_for_plate_name_edit_icon, PartPlate::render_icons
// Changes: Studio's plate-space rectangles drive both GPU quads and egui picking. The editor
// supplies the plate names, lock state and command availability; bundled SVGs retain their colours.

use super::{Content, Options, PlateTag, PlateTool, TagCache, TagKind, contains, rgba};
use crate::render::{TagDraw, TagImage};
use crate::scene::{bed::Bed, plates::Plate};
use eframe::egui::{self, Color32, Pos2, Rect};
use glam::Vec3;
use std::sync::Arc;

const ICON_SIZE: f32 = 16.;
const ICON_GAP_Y: f32 = 5.;
const ICON_GAP_TOP: f32 = 3.;
const NAME_OFFSET: f32 = 10.;
const PENCIL_SIZE: f32 = 12.;
const GREEN: Color32 = Color32::from_rgb(0, 174, 66);

#[derive(Clone, Copy, Hash, Debug)]
enum Glyph {
    Delete,
    LastPlate,
    Orient,
    Arrange,
    Lock,
    Unlock,
    Settings,
    Pencil,
}

#[derive(Clone, Copy, Hash, Debug)]
pub(super) struct Artwork {
    glyph: Glyph,
    dark: bool,
    hover: bool,
}

impl Artwork {
    pub(super) fn bytes(self) -> &'static [u8] {
        macro_rules! svg {
            ($name:literal, $suffix:literal) => {
                include_bytes!(concat!(
                    "../../assets/studio-ui/plate_",
                    $name,
                    $suffix,
                    ".svg"
                ))
                .as_slice()
            };
        }
        macro_rules! variants {
            ($name:literal) => {
                match (self.dark, self.hover) {
                    (false, false) => svg!($name, ""),
                    (true, false) => svg!($name, "_dark"),
                    (false, true) => svg!($name, "_hover"),
                    (true, true) => svg!($name, "_hover_dark"),
                }
            };
        }
        match self.glyph {
            Glyph::LastPlate if self.dark => svg!("close_ban", "_dark"),
            Glyph::LastPlate => svg!("close_ban", ""),
            Glyph::Delete => variants!("close"),
            Glyph::Orient => variants!("orient"),
            Glyph::Arrange => variants!("arrange"),
            Glyph::Lock => variants!("locked"),
            Glyph::Unlock => variants!("unlocked"),
            Glyph::Settings => variants!("settings"),
            Glyph::Pencil => variants!("name_edit"),
        }
    }
}

/// The two-digit index and custom name are generated in Studio from a font rather than SVGs.
fn lettering(text: String, max_width: f32) -> Content {
    Content::Chip {
        text,
        em: 0.94,
        pad: 0.,
        min_width: 0.,
        max_width,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn layout(
    ctx: &egui::Context,
    cache: &mut TagCache,
    bed: &Bed,
    plates: &[Plate],
    options: &Options,
    view: Rect,
    project: impl Fn(Vec3) -> Option<Pos2>,
    pointer: Option<Pos2>,
    occluded: impl FnOnce() -> bool,
) -> Vec<PlateTag> {
    let mut tags = Vec::new();
    let mut used = Vec::new();
    if !options.tools {
        cache.images.clear();
        return tags;
    }
    // The topmost projected tag under the pointer wins unless hidden by an object.
    let mut hit = None;
    for plate in plates {
        let min = bed.min.truncate() + plate.origin;
        let max = bed.max.truncate() + plate.origin;
        let [base, inactive_shift] = bed.right_icon_offset_mm;
        let right = max.x + base + if plate.current { 0. } else { inactive_shift };
        let mut push =
            |kind, rect: [f32; 4], img: Arc<TagImage>, art: Option<Artwork>, enabled, opacity| {
                let [x0, y0, x1, y1] = rect;
                let [Some(a), Some(b), Some(c), Some(d)] = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                    .map(|(x, y)| project(Vec3::new(x, y, 0.05)))
                else {
                    return;
                };
                let screen = [a, b, c, d];
                if !view.intersects(Rect::from_points(&screen)) {
                    return;
                }
                let fill = if art.is_some() {
                    [1., 1., 1., opacity]
                } else {
                    [0.; 4]
                };
                if pointer.is_some_and(|p| contains(&screen, p)) {
                    hit = Some((tags.len(), art));
                }
                tags.push(PlateTag {
                    plate: plate.index,
                    kind,
                    screen,
                    enabled,
                    hovered: false,
                    draw: TagDraw {
                        rect,
                        image: img,
                        fill,
                        text: rgba(GREEN, 1.),
                        rim: [0.; 4],
                    },
                });
            };
        let delete = if plates.len() == 1 {
            Glyph::LastPlate
        } else {
            Glyph::Delete
        };
        let lock = if plate.locked {
            Glyph::Lock
        } else {
            Glyph::Unlock
        };
        let free = options.editable && !plate.locked;
        let tools = [
            (
                TagKind::DeletePlate,
                delete,
                options.editable && plates.len() > 1,
            ),
            (
                TagKind::Tool(PlateTool::Orient),
                Glyph::Orient,
                free && plate.objects > 0,
            ),
            (
                TagKind::Tool(PlateTool::Arrange),
                Glyph::Arrange,
                free && plate.objects > 0,
            ),
            (TagKind::Tool(PlateTool::Lock), lock, options.editable),
            (TagKind::Tool(PlateTool::Settings), Glyph::Settings, true),
        ];
        for (i, (kind, glyph, enabled)) in tools.into_iter().enumerate() {
            let top = max.y - ICON_GAP_TOP - i as f32 * (ICON_SIZE + ICON_GAP_Y);
            let art = Artwork {
                glyph,
                dark: options.dark,
                hover: false,
            };
            let image = cache.image(ctx, &mut used, Content::StudioIcon(art));
            // Studio keeps its normal Orient/Arrange artwork on an empty plate.
            let dim = !enabled
                && !matches!(glyph, Glyph::LastPlate)
                && (!options.editable || plate.locked);
            push(
                kind,
                [right, top - ICON_SIZE, right + ICON_SIZE, top],
                image,
                Some(art),
                enabled,
                if dim { 0.42 } else { 1. },
            );
        }
        let number = cache.image(
            ctx,
            &mut used,
            lettering(format!("{:02}", plate.index + 1), 4.),
        );
        push(
            TagKind::Number,
            [
                right + 1.,
                min.y + 1.,
                right + ICON_SIZE - 1.,
                min.y + ICON_SIZE - 1.,
            ],
            number,
            None,
            true,
            1.,
        );
        let mut x = min.x + 4.;
        let y = max.y + NAME_OFFSET;
        if let Some(name) = plate.name.as_ref().filter(|n| !n.is_empty()) {
            let text_scale = 16. * bed.size().y / 200.;
            let max_width = ((max.x - x - PENCIL_SIZE - 1.) / text_scale).max(1.);
            let image = cache.image(ctx, &mut used, lettering(name.clone(), max_width));
            let width = text_scale * image.width as f32 / image.height as f32;
            push(
                TagKind::Name,
                [x, y, x + width, y + 20.],
                image,
                None,
                true,
                1.,
            );
            x += width + 1.;
        }
        let art = Artwork {
            glyph: Glyph::Pencil,
            dark: options.dark,
            hover: false,
        };
        let image = cache.image(ctx, &mut used, Content::StudioIcon(art));
        push(
            TagKind::Rename,
            [x, y, x + PENCIL_SIZE, y + PENCIL_SIZE],
            image,
            Some(art),
            options.editable,
            if options.editable { 1. } else { 0.42 },
        );
    }
    if let Some((i, art)) = hit
        && !occluded()
    {
        let tag = &mut tags[i];
        tag.hovered = true;
        if tag.enabled
            && let Some(mut art) = art
        {
            art.hover = true;
            tag.draw.image = cache.image(ctx, &mut used, Content::StudioIcon(art));
        }
    }
    cache.images.retain(|k, _| used.contains(k));
    tags
}
