//! Spirits of the garden (js/spirits.js): lantern hares that sit in the grass and spring toward magic, petals
//! falling round the player, gold pollen, and the flash of light where a spell lands.
//!
//! - Hares: eight entities sharing garden.glb's Hare mesh and the shared unlit material (one instanced draw, plus
//!   one in the shadow pass). A small system breathes them and lopes them toward the last spell (`GardenWake`).
//! - Petals, pollen and the spell flash: one mesh, one draw, moved entirely in `shaders/spirits_motes.wgsl`. The CPU
//!   writes five vectors per frame (eye, rig, spell point and energy, flash): no per-petal or per-mote work.
//! - The flash replaces the prototype's pooled point light (render.js `flash`): the paint material takes no point
//!   lights, so it is a soft additive halo in the spell's colour that fades over 0.4 s.
//!
//! Chimney smoke, which the stub listed here, belongs to the glades package (PORT_PLAN.md package 2).

use super::{GardenWake, WorldCtx, height, hex};
use crate::CastReleased;
use crate::fx::rand_range;
use forge::bevy::asset::RenderAssetUsages;
use forge::bevy::camera::visibility::NoFrustumCulling;
use forge::bevy::light::{NotShadowCaster, NotShadowReceiver};
use forge::bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use forge::bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use forge::bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use forge::bevy::shader::ShaderRef;
use forge::prelude::*;
use std::f32::consts::PI;

pub fn plugin(app: &mut App) {
    app.add_plugins(MaterialPlugin::<MotesMaterial>::default()).add_systems(Update, (hares, motes));
}

/// js/spirits.js:9-12: the four hares of the training garden (x, z, scale, facing).
const GARDEN_HARES: [(f32, f32, f32, f32); 4] =
    [(-1.39, -3.21, 0.81, 1.0), (2.76, -4.55, 0.65, -0.7), (1.03, -13.43, 0.97, -1.2), (15.32, -13.88, 0.94, -1.92)];

/// js/glades.js:245-246: one hare per outer garden, `home = world(-1.47, 1.08, 6)`, scale 1, facing `-angle`.
/// (x, z, scale, facing). MERGE: the glades package publishes the same list as `glades::hare_homes()`; replace this
/// function's body with that call (one line) once both packages are in.
fn glade_hares() -> Vec<(f32, f32, f32, f32)> {
    super::glades::hare_homes()
}

#[derive(Component)]
struct Hare {
    home: Vec3,
    scale: f32,
    facing: f32,
    index: f32,
}

/// The shared petals + pollen + flash mesh.
#[derive(Component)]
struct Motes(Handle<MotesMaterial>);

/// js/spirits.js `flurryCount` (the headset count, LOWEND) and the pollen count.
const FLURRY: usize = 86;
const POLLEN: usize = 170;
/// render.js `flash(pos, color, i = 2.4, dur = 0.4)`.
const FLASH_SECONDS: f32 = 0.4;
/// Halo size (three.js points units) and brightness standing in for a 2.4-intensity, 10 m point light.
const FLASH_SIZE: f32 = 3.2;
const FLASH_GAIN: f32 = 0.42;

pub fn spawn(ctx: &mut WorldCtx) {
    // ---- hares
    let hare = ctx.model("Hare");
    let unlit = ctx.mats.unlit.clone();
    for (i, (x, z, s, facing)) in GARDEN_HARES.iter().copied().chain(glade_hares()).enumerate() {
        let home = Vec3::new(x, height(x, z), z);
        ctx.commands.spawn((
            Name::new(format!("Hare{i}")),
            Hare { home, scale: s, facing, index: i as f32 },
            Mesh3d(hare.clone()),
            MeshMaterial3d(unlit.clone()),
            Transform::from_translation(home).with_rotation(Quat::from_rotation_y(facing)).with_scale(Vec3::splat(s)),
            NotShadowReceiver,
        ));
    }

    // ---- petals, pollen, flash: one mesh whose vertices carry seeds; the shader places them.
    let flecks: Vec<[f32; 4]> =
        (0..FLURRY).map(|_| [rand_range(-15.0, 15.0), rand_range(0.0, 10.0), rand_range(-23.0, 8.0), rand_range(0.3, 1.1)]).collect();
    let (mut pos, mut uv, mut data, mut col, mut idx) = (vec![], vec![], vec![], vec![], vec![]);
    let colors = [0xffcc58, 0xffea96, 0xffefe1];
    for (i, f) in flecks.iter().enumerate() {
        // CircleGeometry(1, 6): a centre and six rim points.
        let c = hex(colors[i % 3]).to_linear();
        let base = pos.len() as u32;
        let mut push = |corner: [f32; 2]| {
            pos.push([f[0], f[1], f[2]]);
            uv.push(corner);
            data.push([f[3], i as f32]);
            col.push([c.red, c.green, c.blue, 1.0]);
        };
        push([0.0, 0.0]);
        for k in 0..=6 {
            let a = k as f32 / 6.0 * 2.0 * PI;
            push([a.cos(), a.sin()]);
        }
        for k in 1..=6 {
            idx.extend_from_slice(&[base, base + k, base + k + 1]);
        }
    }
    let quad = |pos: &mut Vec<[f32; 3]>, uv: &mut Vec<[f32; 2]>, data: &mut Vec<[f32; 2]>, col: &mut Vec<[f32; 4]>, idx: &mut Vec<u32>, p: [f32; 3], d: [f32; 2], c: [f32; 4]| {
        let base = pos.len() as u32;
        for k in [[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
            pos.push(p);
            uv.push(k);
            data.push(d);
            col.push(c);
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    };
    let gold = hex(0xffde77).to_linear();
    for i in 0..POLLEN {
        let f = flecks[i % FLURRY];
        quad(&mut pos, &mut uv, &mut data, &mut col, &mut idx, [f[0], f[1], f[2]], [1.0, i as f32], [gold.red, gold.green, gold.blue, 0.0]);
    }
    quad(&mut pos, &mut uv, &mut data, &mut col, &mut idx, [0.0; 3], [0.0, 0.0], [1.0, 1.0, 1.0, 0.5]);
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, data)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
        .with_inserted_indices(Indices::U32(idx));
    let e = ctx
        .commands
        .spawn((
            Name::new("PetalsAndPollen"),
            Mesh3d(ctx.meshes.add(mesh)),
            Transform::default(),
            NoFrustumCulling,
            NotShadowCaster,
            NotShadowReceiver,
        ))
        .id();
    // WorldCtx has no store for this area's own material type: add it when the commands apply.
    ctx.commands.queue(move |world: &mut World| {
        let mat = world.resource_mut::<Assets<MotesMaterial>>().add(MotesMaterial::default());
        world.entity_mut(e).insert((Motes(mat.clone()), MeshMaterial3d(mat)));
    });
}

fn head_pos(head: &Query<&GlobalTransform, With<XrHead>>) -> Vec3 {
    head.iter().next().map(|t| t.translation()).unwrap_or(Vec3::new(0.0, 1.6, 0.0))
}

/// js/spirits.js:64-73: hares within 28 m breathe, and spring toward a spell for three seconds after it lands.
fn hares(
    time: Res<Time>,
    wake: Res<GardenWake>,
    head: Query<&GlobalTransform, With<XrHead>>,
    mut q: Query<(&Hare, &mut Transform, &mut Visibility)>,
) {
    let t = time.elapsed_secs();
    let eye = head_pos(&head);
    let energy = wake.energy(t);
    for (h, mut tf, mut vis) in &mut q {
        let show = h.home.distance_squared(eye) < 28.0 * 28.0;
        let want = if show { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
        if !show {
            continue;
        }
        let a = t * 1.57 + h.index * 2.4;
        let k = (3.0 / h.home.distance(wake.point).max(0.1)).min(0.72) * (PI * energy).sin();
        let mut p = h.home.lerp(wake.point, k);
        p.y += k * 0.92;
        tf.translation = p;
        tf.rotation = Quat::from_rotation_y(h.facing + 0.14 * (a * 0.44).sin());
        tf.scale = Vec3::new(h.scale, h.scale * (1.0 + 0.015 * (a * 2.0).sin()), h.scale);
    }
}

/// Feed the motes shader: eye, rig, spell wake and the flash.
fn motes(
    time: Res<Time>,
    wake: Res<GardenWake>,
    mut casts: MessageReader<CastReleased>,
    head: Query<&GlobalTransform, With<XrHead>>,
    rig: Query<&Transform, With<XrRig>>,
    q: Query<&Motes>,
    mut mats: ResMut<Assets<MotesMaterial>>,
    mut flash: Local<(f32, Vec3, Vec3)>,
) {
    let t = time.elapsed_secs();
    for c in casts.read() {
        // render.js `flash(c.point, curColor())`: 0.5 m above where it landed, in the last verb's colour.
        let rgb = crate::spell::verb_rgb(c.steps.last().map(|s| s.verb).unwrap_or("Reveal"));
        *flash = (t, c.aim.point + Vec3::Y * 0.5, Vec3::from_array(rgb));
    }
    let k = (1.0 - (t - flash.0) / FLASH_SECONDS).max(0.0);
    let Ok(Motes(h)) = q.single() else { return };
    let Some(mut m) = mats.get_mut(h) else { return };
    let eye = head_pos(&head);
    let feet = rig.iter().next().map(|t| t.translation).unwrap_or_default();
    m.u = MotesUniform {
        observer: eye.extend(t),
        player: feet.extend(0.0),
        wish: wake.point.extend(wake.energy(t)),
        flash: (flash.2 * FLASH_GAIN * k).extend(if k > 0.0 { FLASH_SIZE } else { 0.0 }),
        flash_at: flash.1.extend(0.0),
    };
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct MotesUniform {
    observer: Vec4,
    player: Vec4,
    wish: Vec4,
    flash: Vec4,
    flash_at: Vec4,
}

/// Petals, pollen and the spell flash (see the module docs and `shaders/spirits_motes.wgsl`).
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub struct MotesMaterial {
    #[uniform(0)]
    pub u: MotesUniform,
}

impl Material for MotesMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/spirits_motes.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/spirits_motes.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        // Petals write alpha 1 (cover), pollen and the flash alpha 0 (add): both in one premultiplied blend.
        AlphaMode::Premultiplied
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}
