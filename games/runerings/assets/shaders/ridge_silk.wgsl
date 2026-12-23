// Windseed Ridge seed silks (world/ridge.rs `SilkMaterial`): js/ridge.js `scatter`, which wrote every seed's
// thread and parachute matrix on the CPU each frame, moved into the vertex shader. Per vertex: position (the
// thread's or parachute's own geometry), normal = the seed's direction on the head, uv, uv_b = (length, delay),
// tangent = (head centre, hill-local; radius), color = (phase, speed, tip tint factor, -).
//
//   age = time - struck; u = dir.x < -0.53 ? 0 : max(0, age - delay)   (the sheltered side stays)
//   lift = smooth(0, 0.91, u); grow = smooth(4.15, 5.46, u); fly = u < 4.15 ? u : 0; drifting = fly ? lift : 0
//   pos = centre + dir * radius * 0.14 + fly * (speed * 1.62, 0.49 + 0.33 sin(phase), -1.03 + 0.82 cos(phase))
//         + drifting * (0.54 sin(phase + 2u) + dir.x, 0.64 + 0.3 cos(3u + phase) + 0.62 dir.y, dir.z)
//   axis = normalize(lerp(normalize(0.37 sin(phase + 3u), 1, 0.29 cos(phase + 2u)), dir, 1 - drifting))
//   rotation = setFromUnitVectors(up, axis); scale = length * 2.6 * (1 - smooth(2.7, 4.12, u) + grow) * (1 - 0.48 drifting)
// Basic material: colour x texture (tips: fluff map, opacity 0.76, instance tint), fogged.
#import bevy_pbr::{
    mesh_functions,
    view_transformations::position_world_to_clip,
    mesh_view_bindings::globals,
}
#import forge::paint_common::{srgb_to_lin, three_fog}

struct Params {
    color: vec4<f32>, // display rgb, opacity
    mode: vec4<f32>,  // strike time, textured
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> params: Params;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var fluff: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var fluff_sampler: sampler;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) dir: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) seed: vec2<f32>,
    @location(4) head: vec4<f32>,
    @location(5) motion: vec4<f32>,
}

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) tint: f32,
}

@vertex
fn vertex(v: Vertex) -> Out {
    let dir = v.dir;
    let seed_length = v.seed.x;
    let delay = v.seed.y;
    let phase = v.motion.x;
    let speed = v.motion.y;
    let age = globals.time - params.mode.x;
    var u = max(0.0, age - delay);
    if dir.x < -0.53 {
        u = 0.0;
    }
    let lift = smoothstep(0.0, 0.91, u);
    let grow = smoothstep(4.15, 5.46, u);
    let fly = select(0.0, u, u < 4.15);
    let drifting = select(0.0, lift, fly != 0.0);
    var pos = v.head.xyz + dir * (v.head.w * 0.14);
    pos.x += fly * speed * 1.62 + drifting * (0.54 * sin(phase + u * 2.0) + dir.x);
    pos.y += fly * (0.49 + 0.33 * sin(phase)) + drifting * (0.64 + 0.3 * cos(u * 3.0 + phase) + dir.y * 0.62);
    pos.z += fly * (-1.03 + 0.82 * cos(phase)) + drifting * dir.z;
    let wobble = normalize(vec3(0.37 * sin(phase + u * 3.0), 1.0, 0.29 * cos(phase + u * 2.0)));
    let axis = normalize(mix(wobble, dir, 1.0 - drifting));
    let size = 1.0 - smoothstep(2.7, 4.12, u) + grow;
    let scale = seed_length * 2.6 * size * (1.0 - 0.48 * drifting);
    // Quaternion.setFromUnitVectors((0, 1, 0), axis) = normalize(cross(up, axis), 1 + dot(up, axis)).
    let q = normalize(vec4(axis.z, 0.0, -axis.x, 1.0 + axis.y));
    let s = v.position * scale;
    let local = pos + s + 2.0 * cross(q.xyz, cross(q.xyz, s) + q.w * s);

    var out: Out;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(local, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    out.uv = v.uv;
    out.tint = v.motion.z;
    return out;
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    let texel = textureSample(fluff, fluff_sampler, in.uv);
    var color = params.color.rgb;
    var alpha = params.color.a;
    if params.mode.y > 0.5 {
        color *= texel.rgb * in.tint;
        alpha *= texel.a;
    }
    color = three_fog(color, in.world_position);
    return vec4(srgb_to_lin(color), alpha);
}
