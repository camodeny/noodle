// Windmill sails (js/wonder.js `sails`): every rotor turns about its hub, `rotation.z = -t * 0.74 + i`.
// a = (island position, island scale), b = (island yaw, rotor index).
#import forge::swarm::{SwarmVertex, SwarmOutput, swarm_time, rot_y, rot_z, swarm_place, swarm_unlit}

@vertex
fn vertex(v: SwarmVertex) -> SwarmOutput {
    let size = v.a.w;
    let yaw = rot_y(v.b.x);
    let spin = rot_z(-swarm_time() * 0.74 + v.b.y);
    let origin = v.a.xyz + yaw * (vec3(0.0, 4.32, 1.72) * size);
    return swarm_place(v, v.position, v.normal, origin, yaw * spin * size);
}

@fragment
fn fragment(in: SwarmOutput) -> @location(0) vec4<f32> {
    return swarm_unlit(in);
}
