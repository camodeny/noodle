// The practice yard's painted faces and unlit parts in one draw (world/yard.rs `YardGlassMaterial`): the murals'
// hidden text (fades in on Reveal), the Lodestone Run tablet (one quad per "ways found" state, only the current one
// shown), the bay's rune glow, and the small unlit pieces (mural medallions, the iron post's cap).
// Per vertex: POSITION (world), UV_0 = atlas uv, UV_1.x = fade group, COLOR = colour (linear) and base opacity.
// Like three.js MeshBasicMaterial: colour x texel, fogged, alpha blended, both sides.
#import bevy_pbr::{
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    mesh_functions,
    view_transformations::position_world_to_clip,
}
#import forge::paint_common::{lin_to_srgb, srgb_to_lin, three_fog}

struct Yard {
    // Opacity per fade group (16 groups).
    fades: array<vec4<f32>, 4>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> yard: Yard;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var atlas: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var atlas_sampler: sampler;

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    let world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    out.world_normal = vec3(0.0, 1.0, 0.0);
#ifdef VERTEX_UVS_A
    out.uv = vertex.uv;
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = vertex.uv_b;
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    var c = vec4(1.0);
#ifdef VERTEX_COLORS
    c = vec4(lin_to_srgb(in.color.rgb), in.color.a);
#endif
#ifdef VERTEX_UVS_A
    let texel = textureSample(atlas, atlas_sampler, in.uv);
    c = vec4(c.rgb * lin_to_srgb(texel.rgb), c.a * texel.a);
#endif
#ifdef VERTEX_UVS_B
    let g = u32(in.uv_b.x + 0.5);
    c.a *= yard.fades[g / 4u][g % 4u];
#endif
    if c.a < 0.004 {
        discard;
    }
    var out: FragmentOutput;
    out.color = vec4(srgb_to_lin(three_fog(c.rgb, in.world_position)), c.a);
    return out;
}
