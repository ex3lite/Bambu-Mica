// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: original

//! Small pictures of the plates for the plate lists (Preview's plate list, the plate bar's
//! list, the project summary's timeline): the picture a saved project carries for the plate
//! (`mica_core::threemf::plate_picture`: its objects in their filament colours from the iso
//! camera, colour painting, translucent filaments). Drawn off the UI thread and kept per plate
//! until its objects, their placement, tools, painting or the filament colours change; while
//! one is drawn the plate keeps its old picture, or shows a placeholder. Empty plates have none.

use crate::scene::Object;
use eframe::egui;
use mica_core::mesh::TriangleMesh;
use mica_core::painting::FacetPainting;
use mica_core::regions::RegionModel;
use mica_core::threemf::PartKind;
use mica_core::thumbnail::Camera;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, mpsc};

/// Pixels of a picture (shown at about 40 points, sharp on a 2x screen).
pub const PX: u16 = 96;
/// The Studio plate selector displays each image at 100 points.
const STUDIO_PX: u16 = 200;

/// A plate's picture as the lists show it.
#[derive(Clone, Default)]
pub enum Thumb {
    /// No objects: nothing to picture.
    #[default]
    Empty,
    /// Being drawn.
    Pending,
    Ready(egui::TextureHandle),
}

impl Thumb {
    pub fn texture(&self) -> Option<&egui::TextureHandle> {
        match self {
            Thumb::Ready(t) => Some(t),
            _ => None,
        }
    }
}

struct Entry {
    /// What the shown picture was drawn from.
    key: u64,
    texture: Option<egui::TextureHandle>,
    /// The key being drawn now.
    drawing: Option<u64>,
}

/// The pictures, by plate id.
pub struct PlateThumbs {
    entries: HashMap<u64, Entry>,
    tx: mpsc::Sender<(u64, u64, Vec<u8>)>,
    rx: mpsc::Receiver<(u64, u64, Vec<u8>)>,
    /// This frame's pictures in plate order.
    pub list: Vec<Thumb>,
}

impl Default for PlateThumbs {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            entries: HashMap::new(),
            tx,
            rx,
            list: Vec::new(),
        }
    }
}

/// What a plate's picture depends on.
fn key(objects: &[Object], colours: &[[u8; 4]], studio: bool) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    colours.hash(&mut h);
    studio.hash(&mut h);
    for o in objects {
        o.id.hash(&mut h);
        (Arc::as_ptr(&o.mesh) as usize).hash(&mut h);
        (Arc::as_ptr(&o.painting) as usize).hash(&mut h);
        o.tools.0[0].hash(&mut h);
        o.part_tools().hash(&mut h);
        for volume in o.volumes.iter().filter(|v| v.kind == PartKind::Model) {
            (Arc::as_ptr(&volume.mesh) as usize).hash(&mut h);
            volume.overrides.get("extruder").hash(&mut h);
            volume
                .local_transform()
                .to_cols_array()
                .map(f32::to_bits)
                .hash(&mut h);
        }
        for v in o.transform().to_cols_array() {
            v.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

/// What a picture needs of an object (shared meshes: cheap to hand to the drawing thread).
struct Item {
    mesh: Mesh,
    painting: Arc<FacetPainting>,
    transform: glam::Mat4,
    tool: usize,
}

enum Mesh {
    Object(Arc<TriangleMesh>),
    Region(Arc<RegionModel>, usize),
}

impl Mesh {
    fn get(&self) -> &TriangleMesh {
        match self {
            Self::Object(mesh) => mesh,
            Self::Region(region, index) => &region.volumes[*index].mesh,
        }
    }
}

fn items(objects: &[Object]) -> Vec<Item> {
    let mut items = Vec::new();
    for object in objects {
        let transform = object.transform();
        let tool = object.tools.0[0].unwrap_or(0) + 1;
        if let Some(region) = &object.region
            && !object.part_tools().is_empty()
        {
            let mut first = 0;
            for (index, volume) in region
                .volumes
                .iter()
                .enumerate()
                .filter(|(_, v)| v.kind == PartKind::Model && !v.mesh.faces.is_empty())
            {
                let end = first + volume.mesh.faces.len();
                items.push(Item {
                    mesh: Mesh::Region(region.clone(), index),
                    painting: Arc::new(object.painting.triangle_range(first, end - 1)),
                    transform,
                    tool: volume
                        .config
                        .raw("extruder")
                        .and_then(|v| v.trim().parse().ok())
                        .filter(|n| *n > 0)
                        .unwrap_or(tool),
                });
                first = end;
            }
        } else {
            items.push(Item {
                mesh: Mesh::Object(object.mesh.clone()),
                painting: object.painting.clone(),
                transform,
                tool,
            });
        }
        for volume in object.volumes.iter().filter(|v| v.kind == PartKind::Model) {
            items.push(Item {
                mesh: Mesh::Object(volume.mesh.clone()),
                painting: Arc::default(),
                transform: transform * volume.local_transform(),
                tool: volume
                    .overrides
                    .get("extruder")
                    .and_then(|v| v.trim().parse().ok())
                    .filter(|n| *n > 0)
                    .unwrap_or(tool),
            });
        }
    }
    items
}

/// Draws the placed meshes in their project colours, using the selected printer's camera.
fn draw_items(items: &[Item], colours: &[[u8; 4]], studio: bool) -> Vec<u8> {
    let parts: Vec<mica_core::threemf::PicturePart> = items
        .iter()
        .map(|o| {
            let m = o.transform;
            let c = |i: usize| m.col(i);
            let row = |r: usize| {
                [
                    f64::from(c(0)[r]),
                    f64::from(c(1)[r]),
                    f64::from(c(2)[r]),
                    f64::from(c(3)[r]),
                ]
            };
            mica_core::threemf::PicturePart {
                mesh: o.mesh.get(),
                painting: &o.painting,
                transform: mica_core::threemf::Transform([row(0), row(1), row(2)]),
                tool: o.tool,
            }
        })
        .collect();
    if studio {
        mica_core::threemf::plate_picture_with_camera(&parts, colours, STUDIO_PX, Camera::Bambu)
    } else {
        mica_core::threemf::plate_picture(&parts, colours, PX)
    }
}

impl PlateThumbs {
    /// Brings the pictures up to date with the plates (`(id, objects)` in plate order) and the
    /// tools' colours: takes finished pictures, starts the ones missing. `wait` draws them
    /// before returning (headless screenshots, tests).
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        plates: &[(u64, &[Object])],
        colours: &[[u8; 4]],
        wait: bool,
        studio: bool,
    ) {
        self.receive(ctx);
        let mut list = Vec::with_capacity(plates.len());
        for &(id, objects) in plates {
            if objects.is_empty() {
                self.entries.remove(&id);
                list.push(Thumb::Empty);
                continue;
            }
            let k = key(objects, colours, studio);
            let entry = self.entries.entry(id).or_insert(Entry {
                key: 0,
                texture: None,
                drawing: None,
            });
            if entry.texture.is_none() || entry.key != k {
                if wait {
                    let rgba = draw_items(&items(objects), colours, studio);
                    entry.texture = Some(texture(ctx, id, &rgba));
                    entry.key = k;
                    entry.drawing = None;
                } else if entry.drawing != Some(k) {
                    entry.drawing = Some(k);
                    let items = items(objects);
                    let colours = colours.to_vec();
                    let tx = self.tx.clone();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let rgba = draw_items(&items, &colours, studio);
                        let _ = tx.send((id, k, rgba));
                        ctx.request_repaint();
                    });
                }
            }
            list.push(match &entry.texture {
                Some(t) => Thumb::Ready(t.clone()),
                None => Thumb::Pending,
            });
        }
        // Plates removed since.
        let ids: Vec<u64> = plates.iter().map(|(id, _)| *id).collect();
        self.entries.retain(|id, _| ids.contains(id));
        self.list = list;
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok((id, k, rgba)) = self.rx.try_recv() {
            if let Some(e) = self.entries.get_mut(&id)
                && e.drawing == Some(k)
            {
                e.texture = Some(texture(ctx, id, &rgba));
                e.key = k;
                e.drawing = None;
            }
        }
    }
}

fn texture(ctx: &egui::Context, id: u64, rgba: &[u8]) -> egui::TextureHandle {
    let size = (rgba.len() / 4).isqrt();
    ctx.load_texture(
        format!("plate picture {id}"),
        egui::ColorImage::from_rgba_unmultiplied([size, size], rgba),
        egui::TextureOptions::LINEAR,
    )
}

/// Paints a plate's picture into `rect`: the picture, a quiet placeholder while it is drawn,
/// nothing for an empty plate.
pub fn paint(painter: &egui::Painter, rect: egui::Rect, thumb: &Thumb) {
    let p = crate::theme::of_ctx(painter.ctx());
    match thumb {
        Thumb::Empty => {}
        Thumb::Pending => {
            painter.rect_filled(rect.shrink(2.), 5., p.raised);
        }
        Thumb::Ready(t) => {
            painter.image(
                t.id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mica_core::config::Config;
    use mica_core::input::InputObject;
    use mica_core::print_job::ToolAssignments;
    use std::time::{Duration, Instant};

    fn model(name: &str, data: &[u8]) -> Object {
        let mesh = TriangleMesh::from_stl_bytes(data).unwrap();
        let mut object = Object::new(InputObject::plain(
            name,
            0,
            0,
            mesh,
            ToolAssignments([None; 5]),
            Config::defaults(),
        ));
        object.drop_to_bed();
        object
    }

    fn uploaded(plates: &[(u64, &[Object])], wait: bool) -> Vec<Arc<egui::ColorImage>> {
        let ctx = egui::Context::default();
        let mut cache = PlateThumbs::default();
        let green = [[0, 174, 66, 255]];
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            cache.update(&ctx, plates, &green, wait, true);
            if cache.list.iter().all(|t| t.texture().is_some()) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "plate texture worker did not finish"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut delta = ctx.tex_manager().write().take_delta();
        let uploaded = cache
            .list
            .iter()
            .map(|t| {
                let id = t.texture().unwrap().id();
                let update = delta.set[&id].last().unwrap();
                let egui::ImageData::Color(pixels) = &update.image;
                pixels.clone()
            })
            .collect();
        delta.clear();
        uploaded
    }

    #[test]
    fn studio_plate_images_match_in_the_worker_and_headless_capture() {
        let cube = [model(
            "cube",
            include_bytes!("../../../tests/models/cube20.stl"),
        )];
        let block = [model(
            "hole",
            include_bytes!("../../../tests/models/hole_block.stl"),
        )];
        let plates = [(1, cube.as_slice()), (2, block.as_slice())];
        let synchronous = uploaded(&plates, true);
        let asynchronous = uploaded(&plates, false);
        assert!(synchronous == asynchronous);
        let [cube, hole] = synchronous.as_slice() else {
            panic!("two plate images")
        };
        // Same green filament, same Iso_3 camera. The open bore exposes a shaded
        // inside wall where the cube shows its flat top face.
        let top = |image: &egui::ColorImage| {
            let [w, h] = image.size;
            image[(w / 2, h * 42 / 100)]
        };
        assert_eq!(cube.size, [usize::from(STUDIO_PX); 2]);
        assert!(top(cube).g() > top(hole).g() + 30);
        assert_eq!(top(cube).r(), 0);
        assert_eq!(cube[(0, 0)].a(), 0);
    }
}
