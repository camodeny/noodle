// Moths on the causeway verges (js/wonder.js `mothMaterial` + `flutterBy`): each circles its home, lifts and
// scatters when someone passes within 3 m, fades 12-16 m away; wings beat round their spine.
// a = (home x, y, z, size), b.x = moth index; tint = vertex colour.
#import forge::swarm::{SwarmVertex, SwarmOutput, swarm_time, swarm_eye, euler_yxz, fade_out, swarm_place, swarm_hidden, swarm_finish}

@vertex
fn vertex(v: SwarmVertex) -> SwarmOutput {
    let t = swarm_time();
    let eye = swarm_eye();
    let home = v.a.xyz;
    let i = v.b.x;
    let d = distance(home.xz, eye.xz);
    if d > 16.0 {
        return swarm_hidden(v);
    }
    let lift = 1.0 - smoothstep(0.72, 3.1, d);
    let a = t * 1.52 + i * 7.0;
    let s = v.a.w * fade_out(d, 12.0, 16.0);
    let origin = vec3(
        home.x + 0.42 * sin(a) + lift * (home.x - eye.x) * 0.2,
        home.y + 0.73 + 0.26 * cos(a * 1.43) + lift * 0.88 + 0.069 * sin(t * 7.0 + i),
        home.z + 0.49 * cos(a),
    );
    let basis = euler_yxz(vec3(-0.61 + 0.29 * sin(a), a * 0.69, 0.46 * sin(a * 1.8))) * s;
    let p = v.position;
    let beat = 0.57 + 0.73 * sin(t * 14.0 + origin.x * 2.0);
    var q = p;
    q.z += abs(p.x) * sin(beat);
    q.x *= cos(beat);
    var out = swarm_place(v, q, v.normal, origin, basis);
    out.data = vec4(abs(p.x), p.y, 0.0, 0.0);
    return out;
}

@fragment
fn fragment(in: SwarmOutput) -> @location(0) vec4<f32> {
    let pattern = in.data.xy;
    let r = length(pattern);
    let dot_a = length(pattern - vec2(0.49, 0.34));
    let dot_b = length(pattern - vec2(0.31, -0.25));
    var glow = 1.0 - smoothstep(0.0, 0.34, r) + smoothstep(0.62, 0.82, r);
    glow += 1.0 - smoothstep(0.063, 0.081, min(dot_a, dot_b));
    glow += 0.26 * pow(0.5 + 0.5 * cos(17.0 * atan2(pattern.y, pattern.x)), 6.0);
    return swarm_finish(in, mix(in.color.rgb, vec3(1.0, 1.0, 0.8), min(1.0, glow)), 1.0);
}
