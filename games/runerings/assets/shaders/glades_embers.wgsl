// The ember swarms of the outer gardens (world/glades.rs `EmberMaterial`): 144 soft glows per glade spiralling
// round the landmark, rising and widening on a nearby cast. js/glades.js moved them on the CPU every frame
// (`embers.setXYZ`); here the same formula runs per vertex from each ember's index phases.
//
// Per vertex: POSITION = the glade's centre on the ground, UV_0 = quad corner (-1..1), UV_1 = (district, i % 5),
// TANGENT = (i * 2.4, i * 13, i * 71) mod 2 pi, COLOR = glade tint (linear). Drawn like forge glows (glow.wgsl:
// three.js `dotTex` points, size-attenuated, additive, fogged), with the size and opacity of js/glades.js.
#import bevy_pbr::{
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{view, globals},
}
#import forge::paint_common::{lin_to_srgb, three_fog}

struct Embers {
    pulse: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> embers: Embers;

fn district_pulse(d: f32) -> f32 {
    let i = u32(d + 0.5);
    return select(select(select(embers.pulse.w, embers.pulse.z, i == 2u), embers.pulse.y, i == 1u), embers.pulse.x, i == 0u);
}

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
    let data = vertex.uv_b;
#else
    let data = vec2(0.0);
#endif
#ifdef VERTEX_TANGENTS
    let ph = vertex.tangent.xyz;
#else
    let ph = vec3(0.0);
#endif
    let pulse = district_pulse(data.x);
    // js/glades.js: the spiral.
    let a = ph.x + t * 0.36;
    let r = 2.9 + 1.2 * sin(ph.y + t * 0.53) + pulse * 1.9;
    let h = 0.4 + 1.4 * (1.0 + sin(2.0 * a + t * 0.51)) + 0.49 * sin(ph.z + t) + pulse * (1.0 + data.y * 0.6);
    let centre = vertex.position + vec3(r * sin(a), h, r * cos(a));
    // glow.size = 0.25 + 0.3 pulse (three.js points size, see glow.wgsl for the world size).
    let radius = 0.5 * (0.25 + 0.3 * pulse) / view.clip_from_view[1][1];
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
    // x = opacity: glow.opacity = 0.76 + 0.24 pulse.
    out.uv_b = vec2(0.76 + 0.24 * pulse, 0.0);
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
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
    if r >= 1.0 {
        discard;
    }
    // three.js dotTex: 1 at the centre, 0.6 at 30% of the radius, 0 at the edge.
    let a = select(mix(0.6, 0.0, (r - 0.3) / 0.7), mix(1.0, 0.6, r / 0.3), r < 0.3);
#ifdef VERTEX_COLORS
    var c = lin_to_srgb(in.color.rgb);
#else
    var c = vec3(1.0);
#endif
#ifdef VERTEX_UVS_B
    c *= in.uv_b.x;
#endif
    c = three_fog(c, in.world_position);
    var out: FragmentOutput;
    // Additive. three.js added display values; adding in linear light needs a gain to look as bright. glow.wgsl
    // uses 1.2 (mid-bright garden); the embers are mostly seen against sky and bright crowns, where the slope of
    // the sRGB curve is about 1.7 (checked side by side at Bellwood and Buttoncap).
    out.color = vec4(c * a * 1.7, a);
    return out;
}
