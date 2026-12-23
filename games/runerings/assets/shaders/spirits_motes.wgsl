// Falling petals (js/spirits.js `flurry`), gold pollen (`pollen`) and the spell flash (render.js `flashLight`),
// all moved here from the CPU, in one premultiplied-alpha draw (world/spirits.rs `MotesMaterial`):
// petals write (colour, 1) and cover what is behind them, pollen and the flash write (colour, 0) and add.
//
// Per vertex: POSITION = the fleck's seed (x, y, z: js `flecks[i]`), UV_0 = quad corner (-1..1),
// UV_1 = (speed v, index i), COLOR = colour (linear), alpha = kind (1 petal, 0 pollen, 0.5 flash).
#import bevy_pbr::{
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{view, globals},
}
#import forge::paint_common::{lin_to_srgb, srgb_to_lin, three_fog}

struct Motes {
    observer: vec4<f32>,  // eye position (xyz), w = time (s)
    player: vec4<f32>,    // rig (feet) position
    wish: vec4<f32>,      // last spell point (xyz), w = energy (1 when it lands, 0 three seconds later)
    flash: vec4<f32>,     // flash colour (sRGB, rgb) x intensity, w = size
    flash_at: vec4<f32>,  // flash centre
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> motes: Motes;

const PI: f32 = 3.14159265;

// js `wrap = (n, center) => n - 32 * Math.floor((n - center + 16) / 32)`
fn wrap(n: f32, center: f32) -> f32 {
    return n - 32.0 * floor((n - center + 16.0) / 32.0);
}

// JS % on non-negative values.
fn jmod(a: f32, b: f32) -> f32 {
    return a - b * floor(a / b);
}

fn rot_x(a: f32) -> mat3x3<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat3x3(vec3(1.0, 0.0, 0.0), vec3(0.0, c, s), vec3(0.0, -s, c));
}
fn rot_y(a: f32) -> mat3x3<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat3x3(vec3(c, 0.0, -s), vec3(0.0, 1.0, 0.0), vec3(s, 0.0, c));
}
fn rot_z(a: f32) -> mat3x3<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat3x3(vec3(c, s, 0.0), vec3(-s, c, 0.0), vec3(0.0, 0.0, 1.0));
}

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let t = motes.observer.w;
    let seed = vertex.position;
#ifdef VERTEX_UVS_A
    let corner = vertex.uv;
#else
    let corner = vec2(0.0);
#endif
#ifdef VERTEX_UVS_B
    let v = vertex.uv_b.x;
    let i = vertex.uv_b.y;
#else
    let v = 1.0;
    let i = 0.0;
#endif
#ifdef VERTEX_COLORS
    let kind = vertex.color.a;
#else
    let kind = 1.0;
#endif
    let right = view.world_from_view[0].xyz;
    let up = view.world_from_view[1].xyz;
    var world: vec3<f32>;
    if kind > 0.75 {
        // Petal: js/spirits.js:74-93.
        let a = t * v + i;
        var p = vec3(
            wrap(seed.x + 1.84 * sin(a * 0.7), motes.observer.x),
            jmod(seed.y + 10.0 - jmod(t * v, 10.0), 10.0) + motes.player.y,
            wrap(seed.z + cos(a), motes.observer.z),
        );
        let energy = motes.wish.w;
        if energy > 0.0 {
            let d = distance(p, motes.wish.xyz);
            if d < 5.0 {
                p.y += sin(PI * energy) * (5.0 - d) * 0.63;
            }
        }
        // rotation.set(a, 2a, i) (order XYZ), scale (0.047, 0.023, 1) on CircleGeometry(1, 6).
        let r = rot_x(a) * rot_y(2.0 * a) * rot_z(i);
        world = p + r * vec3(corner.x * 0.047, corner.y * 0.023, 0.0);
    } else if kind > 0.25 {
        // Spell flash: a soft halo where the spell landed, pulled toward the eye so the ground does not cut it.
        let radius = 0.5 * motes.flash.w / view.clip_from_view[1][1];
        let to_eye = view.world_position.xyz - motes.flash_at.xyz;
        let pull = min(radius, length(to_eye) * 0.5);
        world = motes.flash_at.xyz + normalize(to_eye) * pull + (right * corner.x + up * corner.y) * radius;
    } else {
        // Pollen: js/spirits.js:94-104, points of size 0.075 (three.js size attenuation, as forge glows).
        let p = vec3(
            seed.x + cos(t + i) + motes.player.x,
            seed.y * 0.5 + sin(t * 0.8 + i) * 0.28 + motes.player.y,
            seed.z + sin(i + t * 0.5) + motes.player.z,
        );
        let radius = 0.5 * 0.075 / view.clip_from_view[1][1];
        world = p + (right * corner.x + up * corner.y) * radius;
    }
    out.world_position = vec4(world, 1.0);
    out.position = position_world_to_clip(world);
    out.world_normal = vec3(0.0, 1.0, 0.0);
#ifdef VERTEX_UVS_A
    out.uv = corner;
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
#ifdef VERTEX_COLORS
    let kind = in.color.a;
    var c = lin_to_srgb(in.color.rgb);
#else
    let kind = 1.0;
    var c = vec3(1.0);
#endif
    var out: FragmentOutput;
    if kind > 0.75 {
        // Petal: basic colour, fogged, opaque.
        out.color = vec4(srgb_to_lin(three_fog(c, in.world_position)), 1.0);
        return out;
    }
#ifdef VERTEX_UVS_A
    let r = length(in.uv);
#else
    let r = 0.0;
#endif
    if r >= 1.0 {
        discard;
    }
    // three.js dotTex: 1 at the centre, 0.6 at 30% of the radius, 0 at the edge.
    let a = select(mix(0.6, 0.0, (r - 0.3) / 0.7), mix(1.0, 0.6, r / 0.3), r < 0.3);
    if kind > 0.25 {
        c = motes.flash.rgb;
    } else {
        c = three_fog(c, in.world_position);
    }
    // Additive, exactly as forge glows (scenery/glow.wgsl): the display value x 1.2 added in linear light.
    out.color = vec4(c * a * 1.2, 0.0);
    return out;
}
