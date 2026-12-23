// The Moon Tide (world/tide.rs), ported from js/tide.js. One file, one material, three looks picked by a shader def:
//   TIDE_WHALE  the migrant whale and the visitor pod (skin, fins, gold/dark beads), with the portal clip
//   TIDE_GORGE  the Cloudfall gorge painting seen through the gate in the sky
//   TIDE_AIR    everything additive: wind-streak curtains, glitter, the gate's haze and spark, crown halos, wakes
// Every animation is a function of the event's age (`globals.time - tide.clock.x`), so nothing is written per frame
// on the CPU: the pod's path (a centripetal Catmull-Rom, coefficients in `tide.path`), the wake ribbons (the tail
// tip's recent path, recomputed from the same function) and every envelope are evaluated here.
// Colour maths runs on sRGB-encoded values like three.js r128 did (see forge::paint_common).
#import bevy_pbr::{
    mesh_functions,
    mesh_view_bindings::{view, globals},
    view_transformations::position_world_to_clip,
}
#import forge::paint_common::{lin_to_srgb, srgb_to_lin}

struct Tide {
    // gate_from_world: js/tide.js `toGate` (fixed when the tide begins).
    to_gate: mat4x4<f32>,
    // x = globals.time when the tide began, y = 1 while it runs, z, w = unused.
    clock: vec4<f32>,
    // The pod's path: 7 segments x (x, y, z) cubic coefficients (c0, c1, c2, c3).
    path: array<vec4<f32>, 21>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> tide: Tide;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var valley: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var valley_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(3) var cliff: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(4) var cliff_sampler: sampler;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) uv_b: vec2<f32>,
    @location(5) color: vec4<f32>,
};

// ------------------------------------------------------------------------------------------------ clock

/// Seconds since the tide began (js/tide.js `age`), -1 when it is not running.
fn age() -> f32 {
    if tide.clock.y < 0.5 {
        return -1.0;
    }
    var a = globals.time - tide.clock.x;
    // globals.time wraps every hour.
    if a < -1.0 {
        a += 3600.0;
    }
    return a;
}

/// js/sky.js `tideLight`: soft(0, 1.8, age) * (1 - soft(12, 16.5, age)).
fn tide_light(a: f32) -> f32 {
    if a < 0.0 {
        return 0.0;
    }
    return smoothstep(0.0, 1.8, a) * (1.0 - smoothstep(12.0, 16.5, a));
}

/// js/tide.js `open`: the gate's aperture.
fn aperture(a: f32) -> f32 {
    if a < 0.0 {
        return 0.0;
    }
    return smoothstep(0.0, 1.45, a) * (1.0 - smoothstep(7.8, 10.7, a));
}

// ------------------------------------------------------------------------------------------------ shared

/// js/tide.js `gateEdge` openingRadius: > 1 outside the irregular, breathing opening.
fn opening_radius(p: vec2<f32>, ap: f32, t: f32) -> f32 {
    let q = p / vec2(8.48, 6.42);
    let a = atan2(q.y, q.x);
    let edge = 1.0 + 0.055 * sin(3.0 * a + t * 0.24) + 0.024 * sin(7.0 * a - t * 0.38) + 0.009 * cos(13.0 * a + t * 0.52);
    return length(q) / (max(0.0001, ap) * edge);
}

/// js/sky.js `skyPaint` (the sky dome's mapping, with the tide's warm tint).
fn sky_paint(d: vec3<f32>, tl: f32) -> vec3<f32> {
    let a = atan2(d.x, -d.z) * 0.318309886 + 0.655;
    let u = 1.0 - abs(a - 2.0 * floor(a / 2.0) - 1.0);
    let v = 0.283 + 0.91 * asin(clamp(d.y, -1.0, 1.0));
    // three.js textures are flipped (v = 0 at the bottom); Bevy's v = 0 is the top row.
    let paint = lin_to_srgb(textureSampleLevel(valley, valley_sampler, vec2(u, clamp(1.0 - v, 0.0, 1.0)), 0.0).rgb);
    var sky = mix(paint, vec3(0.14, 0.426, 0.76), smoothstep(0.89, 1.0, v));
    sky = mix(vec3(0.69, 0.79, 0.82), sky, smoothstep(-0.06, 0.14, v));
    let sun = max(dot(d, normalize(vec3(-27.0, 24.0, 17.0))), 0.0);
    sky += vec3(1.0, 0.83, 0.55) * (0.44 * pow(sun, 10.0) + pow(sun, 380.0));
    sky = mix(sky, sky * vec3(1.08, 0.97, 0.84) + vec3(0.08, 0.034, 0.01), tl * 0.8);
    return sky;
}

fn cubic(c: vec4<f32>, w: f32) -> f32 {
    return c.x + w * (c.y + w * (c.z + w * c.w));
}

fn dcubic(c: vec4<f32>, w: f32) -> f32 {
    return c.y + w * (2.0 * c.z + 3.0 * w * c.w);
}

/// THREE.CatmullRomCurve3.getPoint / getTangent of the pod's path (8 points, 7 segments).
fn path_at(p: f32, tangent: bool) -> vec3<f32> {
    let x = p * 7.0;
    var s = floor(x);
    var w = x - s;
    if s >= 7.0 {
        s = 6.0;
        w = 1.0;
    }
    let i = u32(max(s, 0.0)) * 3u;
    if tangent {
        return vec3(dcubic(tide.path[i], w), dcubic(tide.path[i + 1u], w), dcubic(tide.path[i + 2u], w));
    }
    return vec3(cubic(tide.path[i], w), cubic(tide.path[i + 1u], w), cubic(tide.path[i + 2u], w));
}

struct Place {
    pos: vec3<f32>,
    rot: mat3x3<f32>,
    size: f32,
}

/// js/tide.js `place(group, time, i)`: where visitor `i` swims at its own `time`, in the tide's root frame.
fn place(time: f32, i: u32) -> Place {
    let p = clamp(time / 11.0, 0.0, 1.0);
    var pos = path_at(p, false);
    var fwd = normalize(path_at(p, true));
    // The whole family is already swimming beyond the window at t = 0.
    if time < 0.0 {
        let d = -time;
        var bend = -0.55;
        var lift = 0.44;
        if i == 1u {
            bend = 0.15;
            lift = 0.57;
        } else if i == 2u {
            bend = -0.48;
            lift = 0.69;
        }
        let speed = 4.7 + 1.68 * d;
        pos += fwd * (-d * (4.7 + 0.84 * d));
        pos.x += bend * d * d;
        pos.y += lift * d * d;
        fwd = fwd * speed;
        fwd.x -= 2.0 * bend * d;
        fwd.y -= 2.0 * lift * d;
        fwd = normalize(fwd);
    }
    let right = normalize(cross(fwd, vec3(0.0, 1.0, 0.0)));
    let up = cross(right, fwd);
    // makeBasis(forward, up, right), then rotateX.
    let r = 0.21 + 0.23 * sin(time * 1.3);
    let c = cos(r);
    let s = sin(r);
    let rot = mat3x3<f32>(fwd, up * c + right * s, right * c - up * s);
    pos.y += 0.46 * sin(time * 1.45);
    if i > 0u {
        pos += right * select(3.4, -4.5, i == 1u) * (0.74 + 0.26 * smoothstep(0.0, 2.0, time));
        pos.y += select(-1.42, 2.35, i == 1u);
    }
    var base = 1.48;
    if i == 1u {
        base = 0.58;
    } else if i == 2u {
        base = 0.41;
    }
    return Place(pos, rot, base * (1.0 - smoothstep(8.1, 10.7, time)));
}

/// js/tide.js `place` time of visitor `i` at tide age `a`.
fn visitor_time(a: f32, i: f32) -> f32 {
    return a - 3.58 - i * 0.97;
}

/// Somewhere no triangle is drawn.
const NOWHERE: vec4<f32> = vec4<f32>(2.0, 2.0, 2.0, 1.0);

// =========================================================================================== whales
#ifdef TIDE_WHALE

struct WhaleOut {
    @builtin(position) position: vec4<f32>,
    // Unflexed local position (the skin's painting coordinates).
    @location(0) loc: vec3<f32>,
    @location(1) n_view: vec3<f32>,
    // Vertex to eye, view space (three.js `eye`).
    @location(2) eye_view: vec3<f32>,
    // Eye to vertex, world space (aerial perspective direction).
    @location(3) ray: vec3<f32>,
    // Where the sightline crosses the gate (xy) and the vertex's depth behind it (z < 0); zero when unclipped.
    @location(4) sight: vec3<f32>,
    @location(5) uv: vec2<f32>,
    // x = kind (0 skin, 1 fin, 2 bead), y = the shader clock t, z = is pod.
    @location(6) info: vec3<f32>,
    @location(7) color: vec3<f32>,
};

/// js/tide.js `flex`: the spine wave starts behind the shoulders.
fn flex(p0: vec3<f32>, t: f32) -> vec3<f32> {
    var p = p0;
    let tail = smoothstep(0.0, 5.4, -p.x);
    p.y += tail * (1.04 * sin(t * 2.15 + p.x * 0.79) + 0.35);
    p.z += tail * 0.28 * cos(t * 1.8 + p.x * 0.74);
    return p;
}

@vertex
fn vertex(v: Vertex) -> WhaleOut {
    let kind = v.uv_b.x;
    let vis = v.uv_b.y;
    let pod = vis < 2.5;
    let a = age();
    // The migrant's clock runs on its own (js/tide.js `drift`), so the portal never clips it.
    var t = 10.0 + globals.time * 0.39;
    if pod {
        t = a;
    }
    var p = v.position;
    if kind > 0.5 && kind < 1.5 && p.x > -3.4 {
        let ang = 0.31 * sin(t * 1.74 - v.uv.x * 1.55) - 0.47;
        let side = sign(p.z);
        let span = abs(p.z) - 1.0;
        p.y += span * sin(ang);
        p.z = side * (1.0 + span * cos(ang));
    }
    if kind < 1.5 {
        p = flex(p, t);
    }
    var nrm = v.normal;
    if pod {
        let pl = place(visitor_time(a, vis), u32(vis));
        p = pl.rot * (p * pl.size) + pl.pos;
        nrm = pl.rot * nrm;
    }
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let world = (world_from_local * vec4(p, 1.0)).xyz;
    var n_world = mesh_functions::mesh_normal_local_to_world(nrm, v.instance_index);
    let cam = view.world_position;
    var clip = position_world_to_clip(world);
    // js/tide.js `crossGate`: behind the threshold, clip each eye's sightline to the opening and keep a thin slice of
    // depth in front of the painted gorge for the swimmers (monotone, so fins, eyes and crowns stay sorted).
    var sight = vec3(0.0);
    if pod && t <= 7.7 {
        let eg = (tide.to_gate * vec4(cam, 1.0)).xyz;
        let delta = (tide.to_gate * vec4(world - cam, 0.0)).xyz;
        let depth = eg.z + delta.z;
        if eg.z > 0.0 && delta.z < -0.001 {
            let ratio = -eg.z / delta.z;
            sight = vec3(eg.xy + ratio * delta.xy, depth);
            if depth < 1.0 {
                let z = 1.0 / (2.0 - depth);
                let k = (eg.z - z) / (-delta.z);
                let cc = position_world_to_clip(cam + (world - cam) * k);
                clip.z = clip.w * cc.z / cc.w;
            }
        }
    }
    var out: WhaleOut;
    out.position = clip;
    out.loc = v.position;
    out.n_view = (view.view_from_world * vec4(n_world, 0.0)).xyz;
    out.eye_view = (view.view_from_world * vec4(cam - world, 0.0)).xyz;
    out.ray = world - cam;
    out.sight = sight;
    out.uv = v.uv;
    out.info = vec3(kind, t, select(0.0, 1.0, pod));
    out.color = v.color.rgb;
    return out;
}

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.54);
}

/// js/tide.js `aerial`: borrow the actual cloud colour along each eye ray.
fn aerial(col: vec3<f32>, in: WhaleOut, tl: f32) -> vec3<f32> {
    var air = mix(vec3(0.46, 0.70, 0.94), sky_paint(normalize(in.ray), tl), 0.51);
    let depth = max(0.0, -in.sight.z);
    air = mix(air, vec3(1.0, 0.86, 0.68), smoothstep(0.0, 14.0, depth));
    return mix(col, air, 1.0 - exp(-length(in.eye_view) * 0.0104 - depth * 0.011));
}

fn skin(in: WhaleOut, tl: f32) -> vec3<f32> {
    let t = in.info.y;
    let N = normalize(in.n_view);
    let rim = pow(1.0 - abs(dot(N, normalize(in.eye_view))), 2.1);
    let x = in.loc.x;
    let y = in.loc.y;
    let z = abs(in.loc.z);
    let h = atan2(y, z + 0.0001);
    let l = 0.5 + 0.5 * dot(N, normalize(vec3(-0.4, 0.83, 0.37)));
    let teal = vec3(0.41, 0.56, 0.62);
    let ink = vec3(0.11, 0.21, 0.33);
    var col = mix(ink, vec3(0.27, 0.43, 0.55), smoothstep(0.0, 1.6, y));
    let w = h + 0.12 * sin(2.0 * x + 1.4 * h) + 0.07 * sin(4.0 * x + h);
    col = mix(col, teal, 0.74 * exp(-4.0 * abs(w - 0.31)));
    let jaw = h + 0.33 + 0.072 * cos(x * 1.26) - 0.34 * smoothstep(2.8, 4.46, x);
    let pleat = 0.5 + 0.5 * cos(38.0 * jaw + 2.0 * sin(x * 0.9));
    let belly = mix(vec3(0.49, 0.55, 0.61), vec3(1.0, 0.95, 0.81), 0.48 + 0.28 * pleat + 0.23 * l);
    col = mix(col, belly, 1.0 - smoothstep(-0.035, 0.03, jaw));
    // Broken brush marks follow the curvature of the back.
    var daub = vec2(x * 5.0, h * 13.0);
    daub.y += sin(daub.x * 0.53) + sin(daub.x * 0.81 + daub.y * 0.31);
    let grain = hash(floor(daub)) + 0.5 * hash(floor(daub * 2.7));
    col += smoothstep(-0.45, 0.17, h) * (0.26 * grain - 0.124);
    col += 0.13 * max(0.0, sin(3.0 * x + sin(7.0 * h))) * grain;
    col *= 0.66 + 0.4 * l;
    let honey = vec3(1.0, 0.79, 0.38);
    col *= 1.0 - 0.64 * exp(-50.0 * abs(jaw)) * smoothstep(2.0, 3.0, x);
    let pupil = length(vec2(x - 2.99, y + 0.14));
    col = mix(col, vec3(0.035, 0.072, 0.12), 1.0 - smoothstep(0.073, 0.109, pupil));
    col += honey * 0.6 * exp(-80.0 * abs(pupil - 0.115));
    // Gold filigree and a field of luminous plankton across the back.
    let line = h - 0.27 - 0.24 * sin(x * 1.63 + 0.4);
    let band = smoothstep(0.0, 0.18, h) * smoothstep(0.0, 0.5, 2.2 - x);
    col += 0.18 * band * (honey * exp(-60.0 * abs(line)) + 0.38 * vec3(0.4, 1.0, 1.0) * exp(-52.0 * abs(line - 0.09)));
    let uv = vec2(x * 6.0, h * 8.0);
    let id = floor(uv);
    let r = hash(id);
    let d = fract(uv) - 0.2 - 0.6 * vec2(r, hash(id + 9.0));
    let dots = 1.0 - smoothstep(0.025, 0.085 + 0.09 * r, length(d));
    col += 0.62 * smoothstep(-0.17, 0.12, h) * dots * (0.3 + 0.7 * r) * (0.78 + 0.22 * sin(t * 3.0 + r * 30.0)) * vec3(0.8, 1.0, 1.0);
    col += rim * vec3(0.27, 0.31, 0.32);
    return aerial(col, in, tl);
}

fn fin(in: WhaleOut, tl: f32) -> vec3<f32> {
    let q = in.uv;
    let v = q.y;
    let rib = 0.5 + 0.5 * cos(53.0 * v + 3.0 * sin(q.x * 3.0));
    var c = mix(vec3(0.13, 0.23, 0.35), vec3(0.4, 0.55, 0.66), q.x);
    c = mix(c, vec3(0.96, 0.89, 0.72), smoothstep(0.54, 1.0, v));
    c += 0.19 * pow(rib, 6.0) * q.x;
    c += vec3(0.23, 0.19, 0.13) * (1.0 - smoothstep(0.01, 0.05, min(v, 1.0 - v)));
    return aerial(c, in, tl);
}

@fragment
fn fragment(in: WhaleOut) -> @location(0) vec4<f32> {
    let a = age();
    // js/tide.js `maskGate`.
    if in.sight.z < 0.0 && opening_radius(in.sight.xy, aperture(a), in.info.y) > 1.0 {
        discard;
    }
    let tl = tide_light(a);
    var col: vec3<f32>;
    if in.info.x < 0.5 {
        col = skin(in, tl);
    } else if in.info.x < 1.5 {
        col = fin(in, tl);
    } else {
        // gold / dark beads: unlit basic colours, unfogged.
        col = lin_to_srgb(in.color);
    }
    return vec4(srgb_to_lin(col), 1.0);
}
#endif

// =========================================================================================== gorge
#ifdef TIDE_GORGE

struct GorgeOut {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec3<f32>,
    @location(1) eye: vec3<f32>,
    @location(2) paint_uv: vec2<f32>,
    // Eye to vertex, world space.
    @location(3) ray: vec3<f32>,
};

@vertex
fn vertex(v: Vertex) -> GorgeOut {
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let cam = view.world_position;
    let eye = (tide.to_gate * vec4(cam, 1.0)).xyz;
    let local = v.position;
    // Rasterise behind the pod but in front of distant garden scenery: draw each vertex where its sightline crosses
    // the gate, scaled so the painting still interpolates with its true perspective.
    let delta = local - eye;
    let cut = eye + delta * (-eye.z / delta.z);
    let projected = position_world_to_clip((world_from_local * vec4(cut, 1.0)).xyz);
    var out: GorgeOut;
    out.position = projected * (delta.z / -max(eye.z, 0.001));
    out.local = local;
    out.eye = eye;
    out.paint_uv = (v.uv - 0.5) * 1.44 + 0.5;
    out.ray = (world_from_local * vec4(delta, 0.0)).xyz;
    return out;
}

@fragment
fn fragment(in: GorgeOut) -> @location(0) vec4<f32> {
    let a = age();
    let t = a;
    let uv = in.paint_uv;
    var rock = lin_to_srgb(textureSample(cliff, cliff_sampler, vec2(uv.x, 1.0 - uv.y)).rgb);
    let delta = in.local - in.eye;
    let p = in.eye.xy - delta.xy * (in.eye.z / delta.z);
    let rim = opening_radius(p, aperture(a), t);
    if rim > 1.0 || in.eye.z <= 0.0 {
        discard;
    }
    // Light on falling spray follows the two painted cataracts.
    let fall = abs(uv.x - (0.314 - 0.066 * uv.y));
    let ribbon = 1.0 - smoothstep(0.004, 0.021, fall);
    let spray = ribbon * smoothstep(0.29, 0.49, uv.y) * (1.0 - smoothstep(0.66, 0.69, uv.y));
    let glint = sin(uv.y * 113.0 + uv.x * 52.0 + t * 7.0) * sin(uv.x * 385.0 + uv.y * 32.0 + t * 3.0);
    rock += vec3(0.14, 0.17, 0.18) * spray * (0.55 + 0.45 * glint);
    let air = sky_paint(normalize(in.ray), tide_light(a));
    let margin = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
    let mist = smoothstep(0.74, 1.0, rim);
    var col = mix(rock, air, max(mist, smoothstep(0.45, 0.5, margin)));
    let gleam = exp(-abs(rim - 0.89) * 40.0);
    col += vec3(1.0, 0.73, 0.36) * (0.11 * gleam + 0.065 * sin(mist * 3.14159));
    return vec4(srgb_to_lin(col), 1.0);
}
#endif

// =========================================================================================== additive air
#ifdef TIDE_AIR

struct AirOut {
    @builtin(position) position: vec4<f32>,
    @location(0) q: vec2<f32>,
    // Colour (sRGB-encoded) and strength, for kinds whose colour is decided per vertex.
    @location(1) tint: vec4<f32>,
    // x = kind, y = the shader clock.
    @location(2) info: vec2<f32>,
};

const CURTAIN: f32 = 0.0;
const GLITTER: f32 = 1.0;
const SPRITE: f32 = 2.0;
const HALO: f32 = 3.0;
const WAKE: f32 = 4.0;
/// The display colour additive parts are matched against (see the end of `fragment`).
const SKY_BEHIND: vec3<f32> = vec3<f32>(0.3, 0.55, 0.85);

/// A camera-facing quad of `size` metres round `world` (a three.js Sprite).
fn sprite(world: vec3<f32>, corner: vec2<f32>, size: f32) -> vec4<f32> {
    var mv = view.view_from_world * vec4(world, 1.0);
    mv = vec4(mv.xy + corner * size * 0.5, mv.zw);
    return view.clip_from_view * mv;
}

@vertex
fn vertex(v: Vertex) -> AirOut {
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let kind = v.uv_b.x;
    let a = age();
    let t = a;
    let fade = tide_light(a);
    var out: AirOut;
    out.q = v.uv;
    out.info = vec2(kind, t);
    out.tint = vec4(0.0);
    out.position = NOWHERE;
    if a < 0.0 {
        return out;
    }
    if kind < CURTAIN + 0.5 {
        // js/tide.js `arc` curtains.
        var p = v.position;
        p.y += sin(p.x * 0.19 + t * 0.8) * 2.8 + sin(p.x * 0.47 - t * 0.62) * 1.15;
        out.position = position_world_to_clip((world_from_local * vec4(p, 1.0)).xyz);
        out.tint = vec4(1.0, 0.81, 0.42, fade);
    } else if kind < GLITTER + 0.5 {
        // js/tide.js glitter Points: rising spiral, then a column streaming behind the whales.
        let u = v.position.x;
        let vv = v.position.y;
        let h = v.position.z;
        let p = fract(u + t * 0.11);
        let ang = 6.283 * vv + p * 3.0;
        var pos = vec3(24.0 * (vv - 0.5), p * 17.0 - 1.0, -2.0 - h * 21.0);
        if h < 0.57 {
            let r = (0.35 + 5.2 * smoothstep(0.0, 1.0, p)) * (0.82 + 0.27 * h);
            pos = vec3(-6.0 * p + r * cos(ang), 10.0 * p + r * sin(ang), -4.0 - 18.0 * p);
        }
        let world = (world_from_local * vec4(pos, 1.0)).xyz;
        let mv = view.view_from_world * vec4(world, 1.0);
        let power = 0.43 * fade * sin(p * 3.14159) * (0.63 + 0.37 * sin(t * 4.0 + u * 73.0));
        out.tint = vec4(mix(vec3(1.0, 0.69, 0.25), vec3(1.0, 0.96, 0.71), vv), power);
        // gl_PointSize in framebuffer pixels.
        let px = clamp((30.0 + 80.0 * h) / -mv.z, 2.0, 28.0);
        var clip = view.clip_from_view * mv;
        clip = vec4(clip.xy + v.uv * px / view.viewport.zw * clip.w, clip.zw);
        out.position = clip;
    } else if kind < SPRITE + 0.5 {
        // The gate's haze (v.uv_b.y = 0) and spark (1), only while the gate is open.
        let open = aperture(a);
        if open <= 0.001 {
            return out;
        }
        var size = 21.0;
        var opacity = 0.07 * open;
        if v.uv_b.y > 0.5 {
            size = 10.0 * open;
            opacity = open * (1.0 - smoothstep(0.35, 1.48, a));
        }
        out.position = sprite((world_from_local * vec4(v.position, 1.0)).xyz, v.uv, size);
        out.tint = vec4(lin_to_srgb(v.color.rgb), opacity);
    } else if kind < HALO + 0.5 {
        // Crown halos: the visitor's place, unclipped by the portal.
        let i = v.uv_b.y;
        let vt = visitor_time(a, i);
        let pl = place(vt, u32(i));
        if pl.size <= 0.001 {
            return out;
        }
        let root = pl.rot * (v.position * pl.size) + pl.pos;
        out.position = sprite((world_from_local * vec4(root, 1.0)).xyz, v.uv, 1.7 * pl.size);
        out.tint = vec4(lin_to_srgb(v.color.rgb), 0.82 * smoothstep(0.0, 0.55, vt));
    } else {
        // Wakes from the leader's flukes: vertex (i, row) of the ribbon on side v.uv_b.y is where the fluke tip was
        // i/30 s ago (js/tide.js trails sampled it at 30 Hz from the moment the ribbon appeared).
        let lead = place(visitor_time(a, 0.0), 0u);
        if lead.size <= 0.001 || a <= 5.8 {
            return out;
        }
        let i = v.position.x;
        let row = v.position.y;
        let side = v.uv_b.y;
        var tau = a;
        if i > 0.5 {
            tau = max(a - i / 30.0, 5.8);
        }
        let x = -5.99;
        let tip = vec3(x, 0.22 + 1.04 * sin(tau * 2.15 + x * 0.79) + 0.35, side * 2.48 + 0.28 * cos(tau * 1.8 + x * 0.74));
        let then = place(visitor_time(tau, 0.0), 0u);
        var root = then.rot * (tip * then.size) + then.pos;
        root.y += row * (0.41 + i * 0.007) * lead.size;
        out.position = position_world_to_clip((world_from_local * vec4(root, 1.0)).xyz);
    }
    return out;
}

@fragment
fn fragment(in: AirOut) -> @location(0) vec4<f32> {
    let kind = in.info.x;
    let t = in.info.y;
    let q = in.q;
    var rgb = vec3(0.0);
    var alpha = 0.0;
    if kind < CURTAIN + 0.5 {
        // Long, broken streaks of gold sweep out horizontally with the breeze.
        let a = q.x * 15.0 - t * 0.69;
        let v = q.y - 0.22 - 0.032 * sin(a) - 0.015 * sin(2.7 * a + t);
        let wisp = exp(-abs(v) * 22.0) + 0.49 * exp(-abs(v + 0.06 * sin(a * 1.6 + t)) * 97.0);
        let gap = smoothstep(0.0, 0.58, 0.46 + 0.54 * cos(a * 0.79));
        rgb = in.tint.rgb;
        alpha = in.tint.a * wisp * gap * 0.18 * smoothstep(0.0, 0.17, min(q.x, 1.0 - q.x));
    } else if kind < GLITTER + 0.5 {
        let p = abs(q);
        let b = max(0.0, 1.0 - length(p));
        rgb = in.tint.rgb;
        alpha = in.tint.a * b * (0.47 + exp(-29.0 * p.x * p.y));
    } else if kind < HALO + 0.5 {
        // three.js dotTex: 1 at the centre, 0.6 at 30% of the radius, 0 at the edge.
        let r = length(q);
        let d = select(mix(0.6, 0.0, (r - 0.3) / 0.7), mix(1.0, 0.6, r / 0.3), r < 0.3);
        rgb = in.tint.rgb;
        alpha = in.tint.a * max(d, 0.0);
    } else {
        let v = q.y * 2.0 - 1.0;
        let line = exp(-abs(v) * 18.0) + 0.4 * exp(-abs(v - 0.46 * sin(q.x * 17.0 + t * 3.0)) * 32.0);
        let mist = exp(-v * v * 5.0);
        let col = mix(vec3(1.0, 0.89, 0.62), vec3(0.81, 0.79, 0.54), q.x);
        rgb = col * 0.42 * mist + vec3(1.0, 0.88, 0.52) * line;
        alpha = pow(max(1.0 - q.x, 0.0), 1.4);
    }
    // three.js AdditiveBlending (src * srcAlpha + dst) of a clamped fragment adds display values; the blend here adds
    // linear light. Add the linear step that adding in display values makes over the sky these parts are seen
    // against (a mid sky blue, per channel): faint edges stay faint and keep their hue, bright cores saturate.
    let add = clamp(rgb, vec3(0.0), vec3(1.0)) * clamp(alpha, 0.0, 1.0);
    let b = SKY_BEHIND;
    return vec4(srgb_to_lin(b + add) - srgb_to_lin(b), 0.0);
}
#endif
