// Forge glow fields (scenery/glow.rs): eye-facing soft dots, additive. Per vertex: POSITION = glow centre,
// UV_0 = quad corner (-1..1), UV_1 = (three.js points size, phase), COLOR = linear colour x opacity.
#import bevy_pbr::{
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    mesh_functions,
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{view, globals},
}
#import forge::paint_common::{lin_to_srgb, three_fog}

struct Glow {
    params: vec4<f32>,
    pulse: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> glow: Glow;

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    let centre = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0)).xyz;
#ifdef VERTEX_UVS_B
    let data = vertex.uv_b;
#else
    let data = vec2(0.1, 0.0);
#endif
#ifdef VERTEX_UVS_A
    let corner = vertex.uv;
#else
    let corner = vec2(0.0);
#endif
    // three.js points: gl_PointSize = size * (height / 2) / depth, i.e. a diameter of size / P[1][1] in world units.
    let radius = 0.5 * data.x * glow.params.w / view.clip_from_view[1][1];
    let right = view.world_from_view[0].xyz;
    let up = view.world_from_view[1].xyz;
    let world = centre + (right * corner.x + up * corner.y) * radius;
    out.world_position = vec4(world, 1.0);
    out.position = position_world_to_clip(world);
    out.world_normal = vec3(0.0, 1.0, 0.0);
#ifdef VERTEX_UVS_A
    out.uv = corner;
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = data;
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
    return out;
}


@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
#ifdef VERTEX_UVS_A
    let r = length(in.uv);
#else
    let r = 1.0;
#endif
    // three.js dotTex: 1 at the centre, 0.6 at 30% of the radius, 0 at the edge (linear stops).
    let a = select(mix(0.6, 0.0, (r - 0.3) / 0.7), mix(1.0, 0.6, r / 0.3), r < 0.3);
    if r >= 1.0 {
        discard;
    }
#ifdef VERTEX_COLORS
    var c = lin_to_srgb(in.color.rgb);
#else
    var c = vec3(1.0);
#endif
#ifdef VERTEX_UVS_B
    let tw = 1.0 - glow.params.x * (0.5 + 0.5 * sin(globals.time * glow.params.y + in.uv_b.y));
    c *= tw;
#endif
    c *= 1.0 + glow.pulse.x * sin(globals.time * glow.pulse.y);
    if glow.params.z > 0.5 {
        c = three_fog(c, in.world_position);
    }
    var out: FragmentOutput;
    // Additive. three.js added in display (sRGB) values; here the add happens in linear light. Over the mid-bright
    // garden a display-space step of x is about 1.2x in linear, so add that: glows read as bright as they did.
    // Alpha 0: Bevy draws `AlphaMode::Add` with premultiplied blending (One, OneMinusSrcAlpha), so a non-zero
    // alpha would also dim what lies behind the glow (lantern panes read 30% darker than in three.js).
    out.color = vec4(c * a * 1.2, 0.0);
    return out;
}
