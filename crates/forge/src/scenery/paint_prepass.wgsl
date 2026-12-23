// Forge PaintMaterial (scenery/paint.rs), shadow / depth prepass of a cut-out paint material (`AlphaMode::Mask`)
// on an entity marked `CutoutShadowCaster`: the same alpha test as the main pass (paint.wgsl), so cards, tufts and
// crowns cast cut-out shadows, and the same wind sway, so the shadow moves with the leaves.
//
// paint.rs gives only cut-out paint materials these shaders (opaque ones keep Bevy's default prepass, including
// its depth-only fast path), and the vertex stage only to swaying ones. The prepass view bind group is not the main
// pass one: `view` is binding 0 as usual, but the globals (time) are binding 1 here.
#import bevy_pbr::{
    prepass_io::{VertexOutput, FragmentOutput},
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
}
#import bevy_render::globals::Globals

@group(0) @binding(1) var<uniform> prepass_globals: Globals;

// Keep in step with `Paint` in paint.wgsl (the prepass reads base, mode, uv, the sway terms and the palette).
struct PaintEnv {
    sky: vec4<f32>,
    ground: vec4<f32>,
    sun: vec4<f32>,
    haze: vec4<f32>,
    haze_k: vec4<f32>,   // start, density, wind, -
    cool: vec4<f32>,
    warm: vec4<f32>,
    rim: vec4<f32>,
}

struct Palette {
    base: array<vec4<f32>, 32>,
    emissive: array<vec4<f32>, 32>,
    len: u32,
}

struct Paint {
    base: vec4<f32>,
    emissive: vec4<f32>,
    mode: vec4<f32>,     // shading, rim, alpha cutoff, restore edges
    uv: vec4<f32>,       // uv scale, uv offset
    sway_a: vec4<f32>,
    sway_b: vec4<f32>,
    sway_c: vec4<f32>,
    env: PaintEnv,
    palette: Palette,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> paint: Paint;
#ifdef PAINT_TEXTURE
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var paint_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var paint_sampler: sampler;
#endif

// Bevy's prepass vertex input, plus the sway data (`Mesh::ATTRIBUTE_TANGENT`, location 4), which paint.rs adds to
// the prepass vertex layout of swaying cut-outs (`PAINT_SWAY_DATA`).
struct PaintVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
#ifdef VERTEX_UVS_A
    @location(1) uv: vec2<f32>,
#endif
#ifdef VERTEX_UVS_B
    @location(2) uv_b: vec2<f32>,
#endif
#ifdef NORMAL_PREPASS_OR_DEFERRED_PREPASS
#ifdef VERTEX_NORMALS
    @location(3) normal: vec3<f32>,
#endif
#endif
#ifdef PAINT_SWAY_DATA
    @location(4) sway: vec4<f32>,
#endif
#ifdef VERTEX_COLORS
    @location(7) color: vec4<f32>,
#endif
}

@vertex
fn vertex(vertex: PaintVertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    var world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
#ifdef PAINT_SWAY_DATA
    // As paint.wgsl: sway = (root x, root z, flex, phase), see paint.rs `sway_data`.
    let root = vertex.sway.xy;
    let flex = vertex.sway.z * paint.env.haze_k.z;
    let t = prepass_globals.time + vertex.sway.w;
    let wave = sin(t * paint.sway_a.x - dot(root, paint.sway_b.xy));
    let ripple = sin(t * paint.sway_a.y + dot(root, paint.sway_b.zw));
    let bend = paint.sway_c.x + paint.sway_c.y * wave + paint.sway_c.z * ripple;
    world.x += flex * bend;
    world.z += flex * (bend * paint.sway_c.w + paint.sway_a.z * ripple);
    world.y -= flex * bend * bend * paint.sway_a.w;
#endif
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
#ifdef UNCLIPPED_DEPTH_ORTHO_EMULATION
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
#endif
#ifdef VERTEX_UVS_A
    // Raw uv, as Bevy's prepass vertex shader passes it: the fragment stage applies the uv transform.
    out.uv = vertex.uv;
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = vertex.uv_b;
#endif
#ifdef NORMAL_PREPASS_OR_DEFERRED_PREPASS
#ifdef VERTEX_NORMALS
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex.instance_index);
#else
    out.world_normal = vec3<f32>(0.0, 1.0, 0.0);
#endif
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
#ifdef VISIBILITY_RANGE_DITHER
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex.instance_index, world_from_local[3]);
#endif
    return out;
}

// The main pass's alpha: base alpha x palette slot alpha x texel alpha (vertex colours only tint rgb).
fn paint_alpha_test(in: VertexOutput) {
    var alpha = paint.base.a;
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    alpha *= paint.palette.base[mesh_functions::get_tag(in.instance_index) & 31u].a;
#endif
#ifdef PAINT_TEXTURE
#ifdef VERTEX_UVS_A
    alpha *= textureSample(paint_texture, paint_sampler, in.uv * paint.uv.xy + paint.uv.zw).a;
#endif
#endif
    if paint.mode.z >= 0.0 && alpha < paint.mode.z {
        discard;
    }
}

#ifdef PREPASS_FRAGMENT
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    paint_alpha_test(in);
    var out: FragmentOutput;
#ifdef NORMAL_PREPASS
    out.normal = vec4(normalize(in.world_normal) * 0.5 + vec3(0.5), 1.0);
#endif
#ifdef UNCLIPPED_DEPTH_ORTHO_EMULATION
    out.frag_depth = in.unclipped_depth;
#endif
    return out;
}
#else
@fragment
fn fragment(in: VertexOutput) {
    paint_alpha_test(in);
}
#endif
