// Forge sparks (particles.rs): a pooled mesh of spark discs that fly entirely on the GPU from their spawn data.
// Per vertex (the same for every corner of one spark except NORMAL):
//   POSITION = start, NORMAL = (corner cos, corner sin, 0), TANGENT = (velocity, drag rate),
//   UV = (spawn time on globals.time, life), UV_B = (size, end size fraction), COLOR = linear colour.
// A spark is drawn as a disc facing the eye: an unlit additive sphere renders as a flat disc anyway.
#import bevy_pbr::{
    forward_io::VertexOutput,
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{globals, view},
}

struct SparkVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) start: vec3<f32>,
    @location(1) corner: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) uv_b: vec2<f32>,
    @location(4) vel: vec4<f32>,
    @location(5) color: vec4<f32>,
}

// Time::elapsed_secs_wrapped (globals.time) wraps every hour.
const WRAP: f32 = 3600.0;

@vertex
fn vertex(v: SparkVertex) -> VertexOutput {
    var out: VertexOutput;
    var age = globals.time - v.uv.x;
    if age < -1.0 {
        age += WRAP;
    }
    age = max(age, 0.0);
    let life = v.uv.y;
    // Shrinks linearly to end size over its life, then vanishes (zero radius: no triangles).
    let k = clamp(1.0 - age / max(life, 1e-4), 0.0, 1.0);
    let end = v.uv_b.y;
    let r = select(0.0, v.uv_b.x * (end + (1.0 - end) * k), age < life);
    // Drag: velocity decays as exp(-d t), so the distance flown is v (1 - exp(-d t)) / d.
    let d = v.vel.w;
    let flown = select(age, (1.0 - exp(-d * age)) / max(d, 1e-6), d > 1e-6);
    let centre = v.start + v.vel.xyz * flown;
    let to_eye = normalize(view.world_position - centre);
    let helper = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(to_eye.y) > 0.99);
    let right = normalize(cross(helper, to_eye));
    let up = cross(to_eye, right);
    let world = centre + (right * v.corner.x + up * v.corner.y) * r;
    out.world_position = vec4<f32>(world, 1.0);
    out.position = position_world_to_clip(world);
    out.world_normal = to_eye;
#ifdef VERTEX_UVS_A
    out.uv = v.uv;
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = v.uv_b;
#endif
#ifdef VERTEX_TANGENTS
    out.world_tangent = vec4<f32>(right, 1.0);
#endif
#ifdef VERTEX_COLORS
    out.color = v.color;
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = v.instance_index;
#endif
    return out;
}
