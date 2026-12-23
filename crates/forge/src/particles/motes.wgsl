// Forge ambient motes (particles.rs, MoteField): one mesh holds every mote, each a small icosahedron, and the
// vertex stage moves them forever. Per vertex:
//   POSITION = home / start point, NORMAL = unit corner offset, UV = (phase, size), UV_B.x = kind (0 orbit, 1 rise),
//   TANGENT = orbit (radius, bob, blink size, -) or rise (speed, floor, ceiling, sway), COLOR = linear colour.
#import bevy_pbr::{
    mesh_functions,
    forward_io::{Vertex, VertexOutput},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::globals,
}

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let t = globals.time;
    let p = vertex.uv.x;
    var centre = vertex.position;
    var scale = vertex.uv.y;
    let m = vertex.tangent;
    if vertex.uv_b.x < 0.5 {
        // Orbit around home with a little bob, blinking by pulsing in size.
        let r = m.x;
        centre += vec3<f32>(sin(t * 0.4 + p) * r, sin(t * 0.9 + p * 2.0) * m.y, cos(t * 0.31 + p * 1.7) * r);
        let blink = 0.5 + 0.5 * sin(t * 2.3 + p * 3.0);
        scale += (m.z - scale) * blink * blink;
    } else {
        // Rise at m.x m/s, wrap from the ceiling (m.z) back to the floor (m.y), and sway along x: the integral
        // of a sideways drift of sin(0.3 t + phase) * m.w m/s.
        let span = m.z - m.y;
        let rise = centre.y - m.y + m.x * t;
        centre.y = m.y + rise - floor(rise / span) * span;
        centre.x += (cos(p) - cos(t * 0.3 + p)) * (m.w / 0.3);
    }
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    let world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(centre + vertex.normal * scale, 1.0));
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex.instance_index);
    out.uv = vertex.uv;
    out.uv_b = vertex.uv_b;
    out.world_tangent = vec4<f32>(1.0, 0.0, 0.0, 1.0);
    out.color = vertex.color;
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
#ifdef VISIBILITY_RANGE_DITHER
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex.instance_index, world_from_local[3]);
#endif
    return out;
}
