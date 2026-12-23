// Forge painted sky dome (scenery/sky.rs): a unit sphere centred on the eye, drawn at the far plane.
#import bevy_pbr::{
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{view, lights},
}
#import forge::paint_common::{lin_to_srgb, srgb_to_lin}

struct Sky {
    map: vec4<f32>,
    zenith: vec4<f32>,
    below: vec4<f32>,
    bands: vec4<f32>,
    sun_glow: vec4<f32>,
    sun_k: vec4<f32>,
    tint_mul: vec4<f32>,
    tint_add: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> sky: Sky;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var painting: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var painting_sampler: sampler;

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let dir = vertex.position;
    let world = view.world_position.xyz + dir * 100.0;
    out.world_position = vec4(world, 1.0);
    out.world_normal = dir;
    var clip = position_world_to_clip(world);
    // Reverse-Z: a hair in front of the far plane (0), so the sky is behind everything and passes GreaterEqual.
    clip.z = clip.w * 1.0e-7;
    out.position = clip;
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
    return out;
}


@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let d = normalize(in.world_normal);
    let a = atan2(d.x, -d.z) * 0.318309886 * sky.map.x + sky.map.y;
    let u = 1.0 - abs(a - 2.0 * floor(a / 2.0) - 1.0);
    let v = sky.map.z + sky.map.w * asin(clamp(d.y, -1.0, 1.0));
    // three.js textures are flipped (v = 0 at the bottom); Bevy's v = 0 is the top row.
    let paint = lin_to_srgb(textureSampleLevel(painting, painting_sampler, vec2(u, clamp(1.0 - v, 0.0, 1.0)), 0.0).rgb);
    var c = mix(paint, sky.zenith.rgb, smoothstep(sky.bands.x, sky.bands.y, v));
    c = mix(sky.below.rgb, c, smoothstep(sky.bands.z, sky.bands.w, v));
    if lights.n_directional_lights > 0u {
        let s = max(dot(d, lights.directional_lights[0].direction_to_light), 0.0);
        c += sky.sun_glow.rgb * (sky.sun_k.x * pow(s, sky.sun_k.y) + sky.sun_k.w * pow(s, sky.sun_k.z));
    }
    c = mix(c, c * sky.tint_mul.rgb + sky.tint_add.rgb, sky.tint_add.w * 0.8);
    var out: FragmentOutput;
    out.color = vec4(srgb_to_lin(c), 1.0);
    return out;
}
