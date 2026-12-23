// Shared by the koi and their sparks: js/wonder.js `swim`, the path of fish j of school i.
// a = (school x, y, z, radius), b = (school index, fish index, size, spark index).
#define_import_path wonder::koi_path

#import forge::swarm::{swarm, swarm_time, swarm_eye, fade_out}

struct Koi {
    pos: vec3<f32>,
    angle: f32,
    radius: f32,
    size: f32,
    pitch: f32,
    roll: f32,
}

fn koi_at(a: vec4<f32>, b: vec4<f32>) -> Koi {
    let t = swarm_time();
    let i = b.x;
    let j = b.y;
    let fade = fade_out(distance(swarm_eye().xz, a.xz), swarm.params[0].x, swarm.params[0].y);
    var k: Koi;
    k.angle = t * 0.31 + i * 1.42 - 0.91 - j * 0.235;
    k.radius = a.w + 0.53 * sin(j * 5.0) + 0.47 * cos(2.0 * k.angle);
    let h = a.y + 0.81 * sin(3.0 * k.angle + i) + 0.34 * cos(t * 1.6 - j) + 0.48 * sin(j * 2.0);
    k.size = b.z * fade;
    k.pos = vec3(a.x + sin(k.angle) * k.radius, h, a.z - cos(k.angle) * k.radius);
    k.pitch = 0.29 * cos(3.0 * k.angle + i) - 0.11 * sin(t * 1.6 - j);
    k.roll = 0.21 * sin(t * 1.4 + j);
    return k;
}
