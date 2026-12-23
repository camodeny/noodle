// Windseed Ridge ground cover (world/ridge.rs `MeadowMaterial`): js/ridge.js `windMaterial` for the grass, poppy
// and daisy fields, baked into one mesh. Per vertex: position (hill-local, at rest), uv (texture), tangent = (card
// root x, z, breeze, prefix fraction), color = (display colour, texture layer).
//
// The prototype's vertex patch, verbatim in meaning (root = instanceMatrix[3].xz, uv.y = 1 at the card's top):
//   offset = root - gustCentre; front = length(offset) - (time - struck) * 5.2
//   pulse = max(0, 1 - abs(front) * 0.82) * smoothstep(0.07, 0.09, breeze)
//   p.xz += pulse * 0.27 * uv.y * offset / max(0.2, length(offset))
//   wave = sin(time * 1.83 - dot(root, (0.81, 0.36))); ripple = sin(time * 3.6 + dot(root, (-1.34, 0.62)))
//   p.xz += (1, 0.34) * breeze * uv.y^2 * (wave + 0.32 ripple)
// and its fragment patch: rgb /= max(0.43, a) (premultiplied canvas), x instance colour, += pulse (0.41, 0.24, 0.055),
// alpha test 0.43, fog. js/ridge.js `update` drew only the first floor(total * density) cards of each field,
// density = 1 - smoothstep(16, 39, distance(eye, trailhead)): done here per card from the eye position.
#import bevy_pbr::{
    mesh_functions,
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{view, globals},
}
#import forge::paint_common::{srgb_to_lin, three_fog}

struct Params {
    gust: vec4<f32>, // strike time, gust centre xz
    hill: vec4<f32>, // trailhead world xz, thinning start, end
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> params: Params;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var cards: texture_2d_array<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var cards_sampler: sampler;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(4) wind: vec4<f32>,
    @location(5) color: vec4<f32>,
}

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec3<f32>,
    @location(3) pulse: f32,
    @location(4) @interpolate(flat) layer: u32,
}

@vertex
fn vertex(v: Vertex) -> Out {
    var out: Out;
    let density = 1.0 - smoothstep(params.hill.z, params.hill.w, distance(view.world_position.xz, params.hill.xy));
    if v.wind.w > density {
        // Thinned out: collapse the card to a point (no triangle is rasterised).
        out.position = vec4(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let time = globals.time;
    let root = v.wind.xy;
    let breeze = v.wind.z;
    let up = 1.0 - v.uv.y;
    var p = v.position;
    let offset = root - params.gust.yz;
    let front = length(offset) - (time - params.gust.x) * 5.2;
    let pulse = max(0.0, 1.0 - abs(front) * 0.82) * smoothstep(0.07, 0.09, breeze);
    let push = pulse * 0.27 * up * offset / max(0.2, length(offset));
    let wave = sin(time * 1.83 - dot(root, vec2(0.81, 0.36)));
    let ripple = sin(time * 3.6 + dot(root, vec2(-1.34, 0.62)));
    let sway = vec2(1.0, 0.34) * breeze * up * up * (wave + 0.32 * ripple);
    p.x += push.x + sway.x;
    p.z += push.y + sway.y;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(p, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    out.uv = v.uv;
    out.color = v.color.rgb;
    out.pulse = pulse;
    out.layer = u32(v.color.a + 0.5);
    return out;
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    let texel = textureSample(cards, cards_sampler, in.uv, in.layer);
    if texel.a < 0.43 {
        discard;
    }
    var color = texel.rgb / max(0.43, texel.a) * in.color + in.pulse * vec3(0.41, 0.24, 0.055);
    color = three_fog(color, in.world_position);
    return vec4(srgb_to_lin(color), 1.0);
}
