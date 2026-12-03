// SPDX-License-Identifier: AGPL-3.0-only
// Provenance: adapted
// Source: bambustudio@23a3375893 src/slic3r/GUI/GLModel.cpp :: diamond
// Source: bambustudio@23a3375893 src/slic3r/GUI/GCodeRenderer/LegacyRenderer.cpp :: add_vertices_as_model_batch
// Source: bambustudio@23a3375893 resources/shaders/140/gcode_options.vs :: main
// Source: bambustudio@23a3375893 resources/shaders/140/gcode_options.fs :: main
// Changes: Synthesize the indexed diamond in the vertex shader and shade it in the common preview pass.
fn studio_marker(vertex: u32, m: Move) -> Tube {
    let edge = vertex / 6u;
    let corner = vertex % 6u;
    let next = corner == 1u || corner == 5u;
    let angle = f32((edge + select(0u, 1u, next)) % 16u) * 0.3926990817;
    var unit = vec3(cos(angle), sin(angle), 0.0);
    if corner == 2u { unit = vec3(0.0, 0.0, 1.0); }
    if corner == 4u { unit = vec3(0.0, 0.0, -1.0); }
    let dimensions = vec3(m.width, m.width, m.height);
    let center = m.b - vec3(0.0, 0.0, 0.5 * m.height);
    let world = (u.model * vec4(center + unit * 0.75 * dimensions, 1.0)).xyz;
    let normal = normalize((u.model * vec4(unit / dimensions, 0.0)).xyz);
    let role = m.attributes & 31u;
    var color = vec3(0.900, 0.900, 0.900);
    if role == 25u { color = vec3(0.803, 0.135, 0.839); }
    if role == 26u { color = vec3(0.287, 0.679, 0.810); }
    return Tube(u.vp * vec4(world, 1.0), normal, color, world, 0.25);
}
