// Shared helpers for painted-look shaders (`#import forge::paint_common::{...}`): the colour-space and fog rules every
// Forge scenery shader follows, so an area's own material (koi, moths, smoke, tide curtains) matches the paint
// material. See scenery/paint.rs for why the maths runs on sRGB-encoded values.
#define_import_path forge::paint_common

#import bevy_pbr::{
    mesh_view_bindings::{view, fog},
    mesh_view_types,
}

/// Linear (Bevy) to sRGB-encoded (three.js-era display values).
fn lin_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3(0.0031308));
}

/// sRGB-encoded back to linear, for the fragment output.
fn srgb_to_lin(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((max(c, vec3(0.0)) + 0.055) / 1.055, vec3(2.4));
    return select(hi, lo, c <= vec3(0.04045));
}

/// three.js luminance weights.
fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3(0.3, 0.59, 0.11));
}

/// View-space z of a world position (negative in front of the eye).
fn view_z(world_position: vec4<f32>) -> f32 {
    return dot(vec4<f32>(
        view.view_from_world[0].z,
        view.view_from_world[1].z,
        view.view_from_world[2].z,
        view.view_from_world[3].z
    ), world_position);
}

/// three.js linear `Fog` on an sRGB-encoded colour: smoothstep over view depth from the camera's `DistanceFog`
/// (linear falloff) start to end, mixed in display space. No fog component: unchanged.
fn three_fog(color: vec3<f32>, world_position: vec4<f32>) -> vec3<f32> {
    if fog.mode != mesh_view_types::FOG_MODE_LINEAR {
        return color;
    }
    let f = smoothstep(fog.be.x, fog.be.y, -view_z(world_position));
    return mix(color, lin_to_srgb(fog.base_color.rgb), f * fog.base_color.a);
}

/// The fog amount alone (0..1), for additive materials that fade out instead of mixing.
fn three_fog_amount(world_position: vec4<f32>) -> f32 {
    if fog.mode != mesh_view_types::FOG_MODE_LINEAR {
        return 0.0;
    }
    return smoothstep(fog.be.x, fog.be.y, -view_z(world_position));
}
