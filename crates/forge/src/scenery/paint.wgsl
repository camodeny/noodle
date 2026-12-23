// Forge PaintMaterial (scenery/paint.rs): the painted toon / lambert / unlit look of the Rune Rings three.js
// prototype (js/render.js), lit in sRGB-encoded values as three.js r128 did and written out as linear.
#import bevy_pbr::{
    mesh_functions,
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{globals, view, lights},
    mesh_view_types,
    shadows,
}
#import forge::paint_common::{lin_to_srgb, srgb_to_lin, luma, view_z, three_fog}

struct PaintEnv {
    sky: vec4<f32>,
    ground: vec4<f32>,
    sun: vec4<f32>,      // rgb * intensity, w = toon shadow floor
    haze: vec4<f32>,     // rgb, w = strength
    haze_k: vec4<f32>,   // start, density, wind, -
    cool: vec4<f32>,
    warm: vec4<f32>,
    rim: vec4<f32>,
}

struct Palette {
    base: array<vec4<f32>, 32>,
    emissive: array<vec4<f32>, 32>,
    len: u32,
}

struct Paint {
    base: vec4<f32>,
    emissive: vec4<f32>, // w = fog on
    mode: vec4<f32>,     // shading, rim, alpha cutoff, restore edges
    uv: vec4<f32>,
    sway_a: vec4<f32>,
    sway_b: vec4<f32>,
    sway_c: vec4<f32>,
    env: PaintEnv,
    palette: Palette,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> paint: Paint;
#ifdef PAINT_TEXTURE
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var paint_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var paint_sampler: sampler;
#endif

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    var world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
#ifdef PAINT_SWAY
#ifdef VERTEX_TANGENTS
    // tangent = (root x, root z, flex, phase): see paint.rs `sway_data`.
    let root = vertex.tangent.xy;
    let flex = vertex.tangent.z * paint.env.haze_k.z;
    let t = globals.time + vertex.tangent.w;
    let wave = sin(t * paint.sway_a.x - dot(root, paint.sway_b.xy));
    let ripple = sin(t * paint.sway_a.y + dot(root, paint.sway_b.zw));
    let bend = paint.sway_c.x + paint.sway_c.y * wave + paint.sway_c.z * ripple;
    world.x += flex * bend;
    world.z += flex * (bend * paint.sway_c.w + paint.sway_a.z * ripple);
    world.y -= flex * bend * bend * paint.sway_a.w;
#endif
#endif
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
#ifdef VERTEX_NORMALS
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex.instance_index);
#else
    out.world_normal = vec3<f32>(0.0, 1.0, 0.0);
#endif
#ifdef VERTEX_UVS_A
    out.uv = vertex.uv * paint.uv.xy + paint.uv.zw;
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = vertex.uv_b;
#endif
#ifdef VERTEX_TANGENTS
    out.world_tangent = vec4<f32>(1.0, 0.0, 0.0, 1.0);
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
#ifdef VISIBILITY_RANGE_DITHER
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex.instance_index, world_from_local[3]);
#endif
    return out;
}



@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    // Diffuse colour, all in sRGB-encoded values (three.js r128 without colour management).
    var diffuse = paint.base;
#ifdef VERTEX_COLORS
    diffuse = vec4(diffuse.rgb * lin_to_srgb(in.color.rgb), diffuse.a);
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    let slot = mesh_functions::get_tag(in.instance_index) & 31u;
    diffuse *= paint.palette.base[slot];
    let slot_emissive = paint.palette.emissive[slot].rgb;
#else
    let slot_emissive = vec3(0.0);
#endif
#ifdef PAINT_TEXTURE
#ifdef VERTEX_UVS_A
    let texel = textureSample(paint_texture, paint_sampler, in.uv);
    var tex_rgb = lin_to_srgb(texel.rgb);
    if paint.mode.w > 0.5 {
        // Filtering mixes in black transparent texels; undo it so cut-out edges keep their colour.
        tex_rgb /= max(max(paint.mode.z, 0.0), texel.a);
    }
    diffuse = vec4(diffuse.rgb * tex_rgb, diffuse.a * texel.a);
#endif
#endif
    if paint.mode.z >= 0.0 && diffuse.a < paint.mode.z {
        discard;
    }

    var n = normalize(in.world_normal);
    if !is_front {
        n = -n;
    }
    let to_eye = view.world_position.xyz - in.world_position.xyz;
    let v = normalize(to_eye);
    let vz = view_z(in.world_position);

    let shading = paint.mode.x;
    var color = diffuse.rgb;
    if shading > 0.5 {
        let env = paint.env;
        let hemi = mix(env.ground.rgb, env.sky.rgb, 0.5 * n.y + 0.5);
        var sun_dir = vec3(0.0, 1.0, 0.0);
        var shadow = 1.0;
        if lights.n_directional_lights > 0u {
            sun_dir = lights.directional_lights[0].direction_to_light;
            if (lights.directional_lights[0].flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
                shadow = shadows::fetch_directional_shadow(0u, in.world_position, n, vz, in.position.xy);
            }
        }
        let ndl = dot(n, sun_dir);
        if shading < 1.5 {
            // Lambert: the sun is fully shadowed.
            color = diffuse.rgb * (hemi + env.sun.rgb * max(ndl, 0.0) * shadow);
            color += paint.emissive.rgb + slot_emissive;
        } else {
            // Toon: three.js gradient map [105,105,255,255] sampled at ndl*0.5+0.5 (linear filtered), a shadow
            // floor of skylight, then the cel pass (cool shade / warm light, rim, haze).
            let ramp = mix(105.0 / 255.0, 1.0, clamp((ndl * 0.5 + 0.5 - 0.375) / 0.25, 0.0, 1.0));
            let lit_shadow = mix(env.sun.w, 1.0, shadow);
            var light = diffuse.rgb * (hemi + env.sun.rgb * ramp * lit_shadow);
            light += paint.emissive.rgb + slot_emissive;
            let lum = luma(light);
            let base = max(luma(diffuse.rgb), 0.02);
            let lit = smoothstep(0.6, 0.95, lum / base);
            light = mix(light * env.cool.rgb, light * env.warm.rgb, lit);
            let rim = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 3.0);
            light += paint.mode.y * rim * (0.3 + 0.7 * lit) * env.rim.rgb;
            let haze = 1.0 - exp(-max(0.0, length(to_eye) - env.haze_k.x) * env.haze_k.y);
            color = mix(light, env.haze.rgb, haze * env.haze.w);
        }
    } else {
        color += paint.emissive.rgb + slot_emissive;
    }

    // three.js linear Fog: smoothstep over view depth, mixed in display space.
    if paint.emissive.w > 0.5 {
        color = three_fog(color, in.world_position);
    }

    var out: FragmentOutput;
    out.color = vec4(srgb_to_lin(color), diffuse.a);
    return out;
}
