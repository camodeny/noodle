// Walking blossoms (js/wonder.js `walk`): footprints the CPU writes into the live slots when a step happens;
// slot i = (position, born on globals.time), slot 64 + i = (scale). Each grows, rises, turns and fades in 2.65 s.
#import forge::swarm::{SwarmVertex, SwarmOutput, swarm, swarm_time, swarm_index, euler_xyz, swarm_place, swarm_hidden, swarm_unlit}

@vertex
fn vertex(v: SwarmVertex) -> SwarmOutput {
    let i = swarm_index(v);
    let print = swarm.slots[i];
    let t = swarm_time();
    let age = t - print.w;
    if age > 2.65 || age < 0.0 {
        return swarm_hidden(v);
    }
    let grow = smoothstep(0.0, 0.28, age) * (1.0 - smoothstep(1.24, 2.65, age));
    let origin = print.xyz + vec3(0.0, 0.05 + age * 0.18, 0.0);
    let basis = euler_xyz(vec3(age * 0.37, age * 0.86, 0.23 * sin(t * 3.0 + print.x))) * (swarm.slots[64u + i].x * grow);
    return swarm_place(v, v.position, v.normal, origin, basis);
}

@fragment
fn fragment(in: SwarmOutput) -> @location(0) vec4<f32> {
    return swarm_unlit(in);
}
