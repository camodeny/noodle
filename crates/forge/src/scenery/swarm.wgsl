// Forge swarms (scenery/swarm.rs): many copies of a model baked into one mesh, each moved along its own path in the
// vertex shader. `#import forge::swarm::{...}` in a motion shader; see swarm.rs for the Rust side.
#define_import_path forge::swarm

#import bevy_pbr::{
    mesh_functions,
    mesh_view_bindings::{view, globals},
    view_transformations::position_world_to_clip,
}
#import forge::paint_common::{lin_to_srgb, srgb_to_lin, three_fog}

struct Swarm {
    params: array<vec4<f32>, 4>,
    slots: array<vec4<f32>, 128>,
    flags: vec4<f32>, // x = fog on, y = textured
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> swarm: Swarm;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var swarm_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var swarm_sampler: sampler;

/// One vertex of one copy. `position` / `normal` are in the model's own space; `a`, `b` are the copy's path
/// parameters; `id` = (copy index, random seed 0..1).
struct SwarmVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) a: vec4<f32>,
    @location(5) b: vec4<f32>,
    @location(6) id: vec2<f32>,
}

struct SwarmOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    /// sRGB-encoded (display) colour, the space three.js-era colours were picked and lit in.
    @location(2) color: vec4<f32>,
    @location(3) uv: vec2<f32>,
    /// The model-space position before any bending: for painted patterns that must not swim.
    @location(4) local: vec3<f32>,
    /// Free for the motion (pass anything from vertex to fragment).
    @location(5) data: vec4<f32>,
}

/// Seconds (`globals.time`, wraps every hour).
fn swarm_time() -> f32 {
    return globals.time;
}

/// The viewing eye, world space.
fn swarm_eye() -> vec3<f32> {
    return view.world_position.xyz;
}

/// The copy's index (its slot in `swarm.slots`).
fn swarm_index(v: SwarmVertex) -> u32 {
    return u32(v.id.x + 0.5);
}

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

/// three.js `Euler(x, y, z, "XYZ")` (the default order).
fn euler_xyz(r: vec3<f32>) -> mat3x3<f32> {
    return rot_x(r.x) * rot_y(r.y) * rot_z(r.z);
}

/// three.js `Euler(x, y, z, "YXZ")` (yaw, then pitch, then roll).
fn euler_yxz(r: vec3<f32>) -> mat3x3<f32> {
    return rot_y(r.y) * rot_x(r.x) * rot_z(r.z);
}

/// 1 up to `near`, 0 from `far` (three.js `1 - smoothGarden(near, far, d)`).
fn fade_out(d: f32, near: f32, far: f32) -> f32 {
    return 1.0 - smoothstep(near, far, d);
}

fn swarm_output(v: SwarmVertex) -> SwarmOutput {
    var out: SwarmOutput;
    out.color = vec4(lin_to_srgb(v.color.rgb), v.color.a);
    out.uv = v.uv;
    out.local = v.position;
    out.data = vec4(0.0);
    return out;
}

/// Place a (possibly bent) model-space vertex: `world = entity * (origin + basis * local)`. `basis` is the copy's
/// rotation times its (uniform) scale.
fn swarm_place(v: SwarmVertex, local: vec3<f32>, normal: vec3<f32>, origin: vec3<f32>, basis: mat3x3<f32>) -> SwarmOutput {
    var out = swarm_output(v);
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(origin + basis * local, 1.0));
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    let m = mat3x3<f32>(world_from_local[0].xyz, world_from_local[1].xyz, world_from_local[2].xyz);
    out.world_normal = normalize(m * (basis * normal) + vec3(0.0, 1e-6, 0.0));
    return out;
}

/// An eye-facing sprite: `corner` in -1..1 (store it in the model's position xy), `radius` in metres.
fn swarm_billboard(v: SwarmVertex, centre: vec3<f32>, corner: vec2<f32>, radius: f32) -> SwarmOutput {
    var out = swarm_output(v);
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let c = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(centre, 1.0)).xyz;
    let world = c + (view.world_from_view[0].xyz * corner.x + view.world_from_view[1].xyz * corner.y) * radius;
    out.world_position = vec4(world, 1.0);
    out.position = position_world_to_clip(world);
    out.world_normal = view.world_from_view[2].xyz;
    out.uv = corner;
    return out;
}

/// three.js `PointsMaterial { size, sizeAttenuation: true }` as a billboard radius in metres.
fn points_radius(size: f32) -> f32 {
    return 0.5 * size / view.clip_from_view[1][1];
}

/// Collapse this copy (every vertex at one point outside the view): it draws nothing.
fn swarm_hidden(v: SwarmVertex) -> SwarmOutput {
    var out = swarm_output(v);
    out.world_position = vec4(0.0, -1.0e4, 0.0, 1.0);
    out.position = vec4(2.0, 2.0, 2.0, 1.0);
    out.world_normal = vec3(0.0, 1.0, 0.0);
    return out;
}

/// Fragment output for an sRGB-encoded colour: three.js fog (if the material has it on), then linear for Bevy.
fn swarm_finish(in: SwarmOutput, color: vec3<f32>, alpha: f32) -> vec4<f32> {
    var c = color;
    if swarm.flags.x > 0.5 {
        c = three_fog(c, in.world_position);
    }
    return vec4(srgb_to_lin(c), alpha);
}

/// The vertex colour as painted (three.js `MeshBasicMaterial({ vertexColors })`).
fn swarm_unlit(in: SwarmOutput) -> vec4<f32> {
    return swarm_finish(in, in.color.rgb, 1.0);
}

/// three.js `dotTex` (1 at the centre, 0.6 at 30% of the radius, 0 at the edge) at sprite corner `uv`.
fn swarm_dot(uv: vec2<f32>) -> f32 {
    let r = length(uv);
    if r >= 1.0 {
        return 0.0;
    }
    return select(mix(0.6, 0.0, (r - 0.3) / 0.7), mix(1.0, 0.6, r / 0.3), r < 0.3);
}

/// Additive glow output for `AlphaMode::Add` (same rule as forge's glow fields: fog mixed in display space,
/// x1.2 for the linear-light add).
fn swarm_glow(in: SwarmOutput, color: vec3<f32>, a: f32) -> vec4<f32> {
    var c = color;
    if swarm.flags.x > 0.5 {
        c = three_fog(c, in.world_position);
    }
    return vec4(c * a * 1.2, a);
}
