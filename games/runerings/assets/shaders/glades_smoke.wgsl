// Chimney smoke for every cottage (world/glades.rs `SmokeMaterial`), js/glades.js:280-311 ported from GLSL points
// to eye-facing quads: seven puffs per chimney rise, drift and fade on a loop, all in one draw.
//
// Per vertex: POSITION = the chimney top (three.js `position`), UV_0 = quad corner (-1..1), UV_1 = (phase, 0).
#import bevy_pbr::{
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{view, globals},
}
#import forge::paint_common::{srgb_to_lin, view_z}

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let t = globals.time;
#ifdef VERTEX_UVS_A
    let corner = vertex.uv;
#else
    let corner = vec2(0.0);
#endif
#ifdef VERTEX_UVS_B
    let phase = vertex.uv_b.x;
#else
    let phase = 0.0;
#endif
    let position = vertex.position;
    // The prototype's vertex shader, verbatim maths.
    let age = fract(t * 0.29 + phase);
    let p = position + vec3(age * (0.69 + 0.37 * sin(t + position.x + age * 5.0)), age * 2.76, 0.36 * age * cos(t * 1.4 + phase * 7.0));
    let depth = -view_z(vec4(p, 1.0));
    let p11 = view.clip_from_view[1][1];
    // gl_PointSize (pixels), then the world size that covers as many pixels of this eye's viewport at this depth.
    let px = clamp((45.0 + 240.0 * age) * p11 / max(0.1, depth), 1.0, 140.0);
    let half_size = 0.5 * px * 2.0 * max(depth, 0.01) / (p11 * view.viewport.w);
    let strength = 0.36 * (1.0 - age) * smoothstep(0.0, 0.09, age) * (1.0 - smoothstep(22.0, 48.0, depth));
    let right = view.world_from_view[0].xyz;
    let up = view.world_from_view[1].xyz;
    let world = p + (right * corner.x + up * corner.y) * half_size;
    out.world_position = vec4(world, 1.0);
    out.position = position_world_to_clip(world);
    out.world_normal = vec3(0.0, 1.0, 0.0);
#ifdef VERTEX_UVS_A
    out.uv = corner;
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = vec2(strength, 0.0);
#endif
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
#ifdef VERTEX_UVS_A
    // gl_PointCoord - 0.5
    let r = length(in.uv * 0.5);
#else
    let r = 0.5;
#endif
#ifdef VERTEX_UVS_B
    let strength = in.uv_b.x;
#else
    let strength = 0.0;
#endif
    let a = strength * (1.0 - smoothstep(0.16, 0.5, r));
    if a <= 0.0 {
        discard;
    }
    var out: FragmentOutput;
    out.color = vec4(srgb_to_lin(vec3(1.0, 0.81, 0.85)), a);
    return out;
}
