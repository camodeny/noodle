// The moving landmarks of the outer gardens (world/glades.rs `MotionMaterial`): Starfall Court's astrolabe rings
// and star, Bellwood's swinging bells, Lotus Spring's ripple rings. Every piece turns rigidly about a pivot, so one
// mesh per district carries all of them and the turn happens here (js/glades.js moved them with CPU matrices).
//
// Per vertex: POSITION = pivot + the vertex's offset from it in the piece's rest frame, NORMAL = rest normal,
// TANGENT = (pivot xyz, yaw), UV_0 = (a, b), UV_1 = (kind, district), COLOR = colour (linear).
//   kind 0, spin (js/glades.js `spin`): rotation YXZ (tilt, yaw + speed t, 0.13 t), scale 1 + 0.17 pulse;
//           a = speed, b = tilt. Unlit (three.js `basic`).
//   kind 1, bell toon / kind 2, bell unlit: rotation YXZ (0, yaw, (0.035 + 0.55 pulse) sin(3.6 t - b)).
//           Kind 1 is three.js `toon(colour)` (rim 0.32, no shadows: the bell batch did not receive them).
// The pulse of each district (cast energy near it) comes in `motion.pulse`.
#import bevy_pbr::{
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{globals, view, lights},
}
#import forge::paint_common::{lin_to_srgb, srgb_to_lin, luma, three_fog}

struct Motion {
    pulse: vec4<f32>,
    // The paint material's lighting environment (forge PaintSky), sRGB-encoded, as paint.wgsl reads it.
    sky: vec4<f32>,
    ground: vec4<f32>,
    sun: vec4<f32>,
    haze: vec4<f32>,
    haze_k: vec4<f32>,
    cool: vec4<f32>,
    warm: vec4<f32>,
    rim: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> motion: Motion;

fn rot_x(a: f32) -> mat3x3<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat3x3<f32>(vec3(1.0, 0.0, 0.0), vec3(0.0, c, s), vec3(0.0, -s, c));
}
fn rot_y(a: f32) -> mat3x3<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat3x3<f32>(vec3(c, 0.0, -s), vec3(0.0, 1.0, 0.0), vec3(s, 0.0, c));
}
fn rot_z(a: f32) -> mat3x3<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat3x3<f32>(vec3(c, s, 0.0), vec3(-s, c, 0.0), vec3(0.0, 0.0, 1.0));
}

fn district_pulse(d: f32) -> f32 {
    let i = u32(d + 0.5);
    return select(select(select(motion.pulse.w, motion.pulse.z, i == 2u), motion.pulse.y, i == 1u), motion.pulse.x, i == 0u);
}

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let t = globals.time;
#ifdef VERTEX_TANGENTS
    let pivot = vertex.tangent.xyz;
    let yaw = vertex.tangent.w;
#else
    let pivot = vec3(0.0);
    let yaw = 0.0;
#endif
#ifdef VERTEX_UVS_A
    let ab = vertex.uv;
#else
    let ab = vec2(0.0);
#endif
#ifdef VERTEX_UVS_B
    let kd = vertex.uv_b;
#else
    let kd = vec2(0.0);
#endif
    let pulse = district_pulse(kd.y);
    var r: mat3x3<f32>;
    var s = 1.0;
    if kd.x < 0.5 {
        r = rot_y(yaw + ab.x * t) * rot_x(ab.y) * rot_z(t * 0.13);
        s = 1.0 + pulse * 0.17;
    } else {
        r = rot_y(yaw) * rot_z((0.035 + pulse * 0.55) * sin(t * 3.6 - ab.y));
    }
    let world = pivot + r * ((vertex.position - pivot) * s);
    out.world_position = vec4(world, 1.0);
    out.position = position_world_to_clip(world);
#ifdef VERTEX_NORMALS
    out.world_normal = r * vertex.normal;
#else
    out.world_normal = vec3(0.0, 1.0, 0.0);
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = kd;
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
    return out;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
#ifdef VERTEX_COLORS
    let diffuse = lin_to_srgb(in.color.rgb);
#else
    let diffuse = vec3(1.0);
#endif
#ifdef VERTEX_UVS_B
    let toon = abs(in.uv_b.x - 1.0) < 0.5;
#else
    let toon = false;
#endif
    var color = diffuse;
    if toon {
        // forge paint.wgsl, Shading::Toon, without the shadow lookup (see the header), rim 0.32.
        var n = normalize(in.world_normal);
        if !is_front {
            n = -n;
        }
        let to_eye = view.world_position.xyz - in.world_position.xyz;
        let v = normalize(to_eye);
        let hemi = mix(motion.ground.rgb, motion.sky.rgb, 0.5 * n.y + 0.5);
        var sun_dir = vec3(0.0, 1.0, 0.0);
        if lights.n_directional_lights > 0u {
            sun_dir = lights.directional_lights[0].direction_to_light;
        }
        let ndl = dot(n, sun_dir);
        let ramp = mix(105.0 / 255.0, 1.0, clamp((ndl * 0.5 + 0.5 - 0.375) / 0.25, 0.0, 1.0));
        var light = diffuse * (hemi + motion.sun.rgb * ramp);
        let lum = luma(light);
        let base = max(luma(diffuse), 0.02);
        let lit = smoothstep(0.6, 0.95, lum / base);
        light = mix(light * motion.cool.rgb, light * motion.warm.rgb, lit);
        let rim = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 3.0);
        light += 0.32 * rim * (0.3 + 0.7 * lit) * motion.rim.rgb;
        let haze = 1.0 - exp(-max(0.0, length(to_eye) - motion.haze_k.x) * motion.haze_k.y);
        color = mix(light, motion.haze.rgb, haze * motion.haze.w);
    }
    color = three_fog(color, in.world_position);
    var out: FragmentOutput;
    out.color = vec4(srgb_to_lin(color), 1.0);
    return out;
}
