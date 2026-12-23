// Gold sparks trailing each koi (js/wonder.js `motes`: 16 per fish, PointsMaterial size 0.12, #ffcf70, dotTex,
// additive, fogged). b.w = spark index k.
#import forge::swarm::{SwarmVertex, SwarmOutput, swarm_time, swarm_billboard, swarm_hidden, points_radius, swarm_dot, swarm_glow}
#import wonder::koi_path::koi_at

@vertex
fn vertex(v: SwarmVertex) -> SwarmOutput {
    let k = koi_at(v.a, v.b);
    if k.size <= 0.0 {
        return swarm_hidden(v);
    }
    let t = swarm_time();
    let m = v.b.w;
    let f = fract(m / 16.0 + t * 0.67);
    let b = k.angle - (1.28 + f * 2.4) * k.size / k.radius;
    let centre = vec3(
        v.a.x + sin(b) * k.radius + 0.23 * sin(51.0 * m + t),
        k.pos.y + 0.26 * cos(m * 27.0 + t) + f * 0.39,
        v.a.z - cos(b) * k.radius + 0.21 * sin(m * 9.0 + t),
    );
    return swarm_billboard(v, centre, v.position.xy, points_radius(0.12));
}

@fragment
fn fragment(in: SwarmOutput) -> @location(0) vec4<f32> {
    let a = swarm_dot(in.uv);
    if a <= 0.0 {
        discard;
    }
    return swarm_glow(in, vec3(1.0, 0.8118, 0.4392), a);
}
