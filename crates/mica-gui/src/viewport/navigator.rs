// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/slic3r/GUI/GLCanvas3D.cpp :: GLCanvas3D::_render_3d_navigator, GLCanvas3D::_render_fit_camera_toolbar
// Source: bambustudio@23a3375893 src/imguizmo/ImGuizmo.cpp :: ImGuizmo::ViewManipulate
// Changes: Project the cube and its font meshes in egui; pick face, edge and corner views in printer coordinates.

use crate::scene::camera::Camera;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use glam::Vec3;

// Normal, horizontal and vertical text axes in the printer's Z-up coordinate space.
const FACES: [(&str, Vec3, Vec3, Vec3); 6] = [
    ("Top", Vec3::Z, Vec3::X, Vec3::Y),
    ("Bottom", Vec3::NEG_Z, Vec3::X, Vec3::NEG_Y),
    ("Front", Vec3::NEG_Y, Vec3::X, Vec3::Z),
    ("Back", Vec3::Y, Vec3::NEG_X, Vec3::Z),
    ("Left", Vec3::NEG_X, Vec3::NEG_Y, Vec3::Z),
    ("Right", Vec3::X, Vec3::Y, Vec3::Z),
];

struct Projection {
    center: Pos2,
    scale: f32,
    right: Vec3,
    up: Vec3,
    eye: Vec3,
}

impl Projection {
    fn point(&self, world: Vec3) -> Pos2 {
        self.center + self.scale * Vec2::new(world.dot(self.right), -world.dot(self.up))
    }

    /// Each visible face has a central half-width panel and two quarter-width borders.
    fn pick(&self, pointer: Pos2) -> Option<Vec3> {
        let d = (pointer - self.center) / self.scale;
        let ray = self.right * d.x - self.up * d.y;
        for (_, normal, across, up) in FACES {
            let facing = self.eye.dot(normal);
            if facing < 1e-4 {
                continue;
            }
            let hit = ray + self.eye * ((0.5 - normal.dot(ray)) / facing);
            let (x, y) = (across.dot(hit), up.dot(hit));
            if x.abs().max(y.abs()) <= 0.5001 {
                let border = |d: f32| if d.abs() > 0.25 { d.signum() } else { 0. };
                return Some(normal + across * border(x) + up * border(y));
            }
        }
        None
    }

    fn face_label(
        &self,
        painter: &egui::Painter,
        name: &str,
        center: Vec3,
        across: Vec3,
        up: Vec3,
        color: Color32,
    ) {
        let galley = painter.layout_no_wrap(name.into(), FontId::proportional(14.), color);
        let atlas = painter.ctx().fonts(|fonts| fonts.font_image_size());
        for row in &galley.rows {
            let mut mesh = row.visuals.mesh.clone();
            for vertex in &mut mesh.vertices {
                let offset = row.pos.to_vec2() + vertex.pos.to_vec2() - galley.size() * 0.5;
                vertex.pos = self.point(center + (across * offset.x - up * offset.y) / self.scale);
                vertex.uv.x /= atlas[0] as f32;
                vertex.uv.y /= atlas[1] as f32;
            }
            painter.add(mesh);
        }
    }

    fn axes(&self, painter: &egui::Painter) {
        let corner = Vec3::splat(-0.5);
        for (i, (axis, name, rgb)) in [
            (Vec3::X, "x", [191, 128, 128]),
            (Vec3::Y, "y", [128, 191, 128]),
            (Vec3::Z, "z", [128, 128, 191]),
        ]
        .into_iter()
        .enumerate()
        {
            let visible = (0..3).any(|j| i != j && self.eye[j] < -1e-4);
            let color = Color32::from_rgba_unmultiplied(
                rgb[0],
                rgb[1],
                rgb[2],
                if visible { 255 } else { 77 },
            );
            let start = self.point(corner);
            let end = self.point(corner + axis);
            let delta = end - start;
            if delta.length_sq() >= 0.01 {
                painter.line_segment([start, end], Stroke::new(3., color));
                let dir = 6. * delta.normalized();
                painter.add(Shape::convex_polygon(
                    vec![end + dir, end - dir + dir.rot90(), end - dir - dir.rot90()],
                    color,
                    Stroke::NONE,
                ));
            }
            painter.text(
                self.point(corner + 1.3 * axis),
                Align2::CENTER_CENTER,
                name,
                FontId::proportional(14.),
                color,
            );
        }
    }
}

fn snap(camera: &mut Camera, direction: Vec3, pivot: Vec3) {
    let (right, up) = camera.basis();
    let offset = camera.target - pivot;
    let local = Vec3::new(
        offset.dot(right),
        offset.dot(up),
        offset.dot(camera.direction()),
    );
    if direction.truncate().length_squared() > 0. {
        camera.yaw = direction.y.atan2(direction.x);
    } else {
        camera.yaw = -std::f32::consts::FRAC_PI_2;
    }
    camera.pitch = direction.z.atan2(direction.truncate().length());
    let (right, up) = camera.basis();
    camera.target = pivot + right * local.x + up * local.y + camera.direction() * local.z;
}

#[derive(Clone, Copy, Default)]
struct Turn {
    previous: Vec3,
    goal: Vec3,
    frames_left: u8,
}

/// Returns true when the neighbouring button requests the scene or selection to be fitted.
pub(super) fn show(ui: &mut egui::Ui, viewport: Rect, camera: &mut Camera, pivot: Vec3) -> bool {
    let rect = Rect::from_min_size(
        viewport.left_bottom() - Vec2::new(0., 128.),
        Vec2::splat(128.),
    );
    let (right, up) = camera.basis();
    let view = Projection {
        center: rect.center(),
        scale: 64.,
        right,
        up,
        eye: camera.direction(),
    };
    let cube_size = view.scale * Vec2::new(right.abs().element_sum(), up.abs().element_sum());
    let cube_bounds = Rect::from_center_size(rect.center(), cube_size);
    let response = ui.interact(
        cube_bounds,
        ui.scope_id().with("Studio orientation cube"),
        Sense::click_and_drag(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Camera views"));
    let hover = response.hover_pos().and_then(|pos| view.pick(pos));
    let painter = ui.painter_at(rect);
    let dark = ui.visuals().dark_mode;
    let fill = Color32::from_gray(if dark { 59 } else { 196 });
    let ink = Color32::from_gray(if dark { 224 } else { 51 });
    for (name, normal, across, up) in FACES {
        if normal.dot(view.eye) < 1e-4 {
            continue;
        }
        let center = 0.5 * normal;
        let quad = |x0: f32, x1: f32, y0: f32, y1: f32| {
            [(x0, y1), (x1, y1), (x1, y0), (x0, y0)]
                .map(|(x, y)| view.point(center + across * x + up * y))
                .to_vec()
        };
        painter.add(Shape::convex_polygon(
            quad(-0.5, 0.5, -0.5, 0.5),
            fill,
            Stroke::NONE,
        ));
        if let Some(dir) = hover.filter(|dir| dir.dot(normal) > 0.5) {
            let range = |v: f32| {
                if v < -0.5 {
                    (-0.5, -0.25)
                } else if v > 0.5 {
                    (0.25, 0.5)
                } else {
                    (-0.25, 0.25)
                }
            };
            let (x0, x1) = range(dir.dot(across));
            let (y0, y1) = range(dir.dot(up));
            painter.add(Shape::convex_polygon(
                quad(x0, x1, y0, y1),
                Color32::from_rgba_unmultiplied(240, 160, 96, 128),
                Stroke::NONE,
            ));
        }
        view.face_label(&painter, name, center, across, up, ink);
    }
    view.axes(&painter);
    let turn_id = response.id.with("turn");
    let mut turn = ui.ctx().data_mut(|data| data.remove_temp::<Turn>(turn_id));
    if response.dragged_by(egui::PointerButton::Primary) {
        turn = None;
        let d = response.drag_delta();
        camera.orbit_around(
            glam::Vec2::new(d.x, d.y) * (0.4f32.to_radians() / 0.008),
            pivot,
        );
    } else if response.clicked_by(egui::PointerButton::Primary)
        && let Some(direction) = response.interact_pointer_pos().and_then(|p| view.pick(p))
    {
        turn = Some(Turn {
            previous: camera.direction(),
            goal: direction.normalize(),
            frames_left: 40,
        });
    }
    // Studio eases one fifth of the remaining angle vector per frame. A new keyboard view or
    // a drag elsewhere changes the camera independently and immediately takes over.
    if let Some(mut turn) = turn.filter(|turn| turn.previous.abs_diff_eq(camera.direction(), 1e-5))
    {
        turn.frames_left -= 1;
        let direction = if turn.frames_left == 0 {
            turn.goal
        } else {
            camera.direction().lerp(turn.goal, 0.2).normalize()
        };
        snap(camera, direction, pivot);
        if turn.frames_left > 0 {
            turn.previous = camera.direction();
            ui.ctx().data_mut(|data| data.insert_temp(turn_id, turn));
        }
        ui.ctx().request_repaint();
    }
    // Keyboard and accessibility activation opens the six face views as labelled buttons.
    let open = response.secondary_clicked()
        || (response.clicked() && !response.clicked_by(egui::PointerButton::Primary));
    egui::Popup::menu(&response)
        .open_memory(open.then_some(egui::SetOpenCommand::Toggle))
        .show(|ui| {
            for (name, normal, _, _) in FACES {
                if ui.button(name).clicked() {
                    snap(camera, normal, pivot);
                    ui.close();
                }
            }
        });
    let fit_rect = Rect::from_center_size(
        viewport.left_bottom() + Vec2::new(158., -35.),
        Vec2::splat(44.),
    );
    let fit = ui
        .interact(
            fit_rect,
            ui.scope_id().with("Studio fit camera"),
            Sense::click(),
        )
        .on_hover_text("Fit camera to scene or selected object.");
    fit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Fit camera"));
    macro_rules! icon {
        ($name:literal) => {
            (
                $name,
                include_bytes!(concat!("../../assets/studio-ui/", $name, ".svg")).as_slice(),
            )
        };
    }
    let (name, svg) = match (dark, fit.hovered() || fit.has_focus()) {
        (false, false) => icon!("fit_camera"),
        (false, true) => icon!("fit_camera_hover"),
        (true, false) => icon!("fit_camera_dark"),
        (true, true) => icon!("fit_camera_dark_hover"),
    };
    super::icons::studio_icon(ui.painter(), fit_rect, name, svg, None, true);
    fit.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_panels_reach_all_26_camera_directions_and_keep_the_pivot_fixed() {
        let mut directions = std::collections::BTreeSet::new();
        let pivot = Vec3::new(70., 95., 12.);
        for (_, normal, across, up) in FACES {
            let view = Projection {
                center: Pos2::ZERO,
                scale: 64.,
                right: across,
                up,
                eye: normal,
            };
            for x in [-1, 0, 1] {
                for y in [-1, 0, 1] {
                    let point = normal * 0.5 + (across * x as f32 + up * y as f32) * 0.375;
                    let hit = view.pick(view.point(point)).unwrap();
                    assert_eq!(hit, normal + across * x as f32 + up * y as f32);
                    directions.insert(hit.as_ivec3().to_array());
                    let mut camera = Camera::default();
                    let before = camera.project(pivot, 1.5).unwrap();
                    snap(&mut camera, hit, pivot);
                    assert!(camera.direction().abs_diff_eq(hit.normalize(), 1e-5));
                    assert!(
                        camera
                            .project(pivot, 1.5)
                            .unwrap()
                            .abs_diff_eq(before, 1e-5)
                    );
                }
            }
        }
        assert_eq!(directions.len(), 26);
    }
}
