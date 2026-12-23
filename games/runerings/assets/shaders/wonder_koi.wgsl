// Lantern koi (js/wonder.js `fishMat` + `swim`): swim round their school, the tail waving from the gills back,
// painted markings and shimmering scales. Unfogged, as the three.js ShaderMaterial was.
#import forge::swarm::{SwarmVertex, SwarmOutput, swarm_time, rot_x, rot_y, rot_z, swarm_place, swarm_hidden, swarm_finish}
#import wonder::koi_path::koi_at

@vertex
fn vertex(v: SwarmVertex) -> SwarmOutput {
    let k = koi_at(v.a, v.b);
    if k.size <= 0.0 {
        return swarm_hidden(v);
    }
    // three.js: rotation (0, -a, pitch) in "YZX" order, then rotateX(roll).
    let basis = rot_y(-k.angle) * rot_z(k.pitch) * rot_x(k.roll) * k.size;
    let p = v.position;
    var q = p;
    let wave = swarm_time() * 4.9 + k.pos.x * 0.41;
    let tail = 1.0 - smoothstep(-1.65, 0.38, p.x);
    q.z += tail * 0.43 * sin(wave + 3.4 * p.x);
    q.y += tail * 0.09 * sin(wave + p.x * 4.0);
    if abs(p.z) > 0.39 {
        q.y += 0.14 * sin(wave * 1.2);
    }
    return swarm_place(v, q, v.normal, k.pos, basis);
}

@fragment
fn fragment(in: SwarmOutput) -> @location(0) vec4<f32> {
    let c = in.color.rgb;
    let p = in.local;
    var col = c;
    if c.g > 0.68 && c.b > 0.54 && p.x < 0.83 {
        let mark = sin(p.x * 8.0 + p.y * 4.0) + 0.56 * sin(11.0 * p.z + 4.0 * p.x) + 0.31 * cos(18.0 * p.y);
        col = mix(col, vec3(1.0, 0.29, 0.19), smoothstep(0.33, 0.43, mark + p.y * 0.8));
        let scales = pow(0.5 + 0.5 * sin(37.0 * p.x + sin(41.0 * p.y) - swarm_time()), 8.0);
        col += vec3(0.35, 0.25, 0.08) * scales;
    }
    if p.x < -0.87 {
        col += vec3(0.2, 0.21, 0.13) * sin(38.0 * p.y + 6.0 * p.x);
    }
    return swarm_finish(in, col, 1.0);
}
