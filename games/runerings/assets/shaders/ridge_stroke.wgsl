// Windseed Ridge strokes (world/ridge.rs `StrokeMaterial`): js/ridge.js `pigment`, a double-sided
// MeshLambertMaterial with vertex colours and a brush grain patched in after <color_fragment>:
//   axis = abs(cross(dFdx(brushPos), dFdy(brushPos))) normalised to sum 1; p = brushPos * 0.49;
//   g = dot(axis, (grain(p.zy).g, grain(p.xz).g, grain(p.xy).g)); diffuse *= clamp(1.09 + 1.06 (g - 0.71), 0.76, 1.29)
// brushPos is the hill-local position (the mesh's own space). Lit like the paint material's Lambert, in
// sRGB-encoded values as three.js r128 did. Vertex colours are display values; alpha 0 = no grain (stems, cores).
#import bevy_pbr::{
    mesh_functions,
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{view, lights},
    mesh_view_types,
    shadows,
}
#import forge::paint_common::{srgb_to_lin, view_z, three_fog}

struct Light {
    sky: vec4<f32>,
    ground: vec4<f32>,
    sun: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> light: Light;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var grain: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var grain_sampler: sampler;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(5) color: vec4<f32>,
}

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) brush: vec3<f32>,
}

@vertex
fn vertex(v: Vertex) -> Out {
    var out: Out;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(v.position, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal, v.instance_index);
    out.color = v.color;
    out.brush = v.position;
    return out;
}

@fragment
fn fragment(in: Out, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    // three.js samples canvases flipped (flipY): canvas row = 1 - v. With repeat wrapping, -v.
    var axis = abs(cross(dpdx(in.brush), dpdy(in.brush)));
    axis /= max(0.000001, axis.x + axis.y + axis.z);
    let p = in.brush * 0.49;
    let g = dot(axis, vec3(
        textureSample(grain, grain_sampler, vec2(p.z, -p.y)).g,
        textureSample(grain, grain_sampler, vec2(p.x, -p.z)).g,
        textureSample(grain, grain_sampler, vec2(p.x, -p.y)).g,
    ));
    var diffuse = in.color.rgb;
    if in.color.a > 0.5 {
        diffuse *= clamp(1.09 + 1.06 * (g - 0.71), 0.76, 1.29);
    }

    var n = normalize(in.world_normal);
    if !is_front {
        n = -n;
    }
    let hemi = mix(light.ground.rgb, light.sky.rgb, 0.5 * n.y + 0.5);
    var sun_dir = vec3(0.0, 1.0, 0.0);
    var shadow = 1.0;
    if lights.n_directional_lights > 0u {
        sun_dir = lights.directional_lights[0].direction_to_light;
        if (lights.directional_lights[0].flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            shadow = shadows::fetch_directional_shadow(0u, in.world_position, n, view_z(in.world_position), in.position.xy);
        }
    }
    var color = diffuse * (hemi + light.sun.rgb * max(dot(n, sun_dir), 0.0) * shadow);
    color = three_fog(color, in.world_position);
    return vec4(srgb_to_lin(color), 1.0);
}
