//! [`PaintMaterial`]: the painted (toon) look for scenery, ported from the three.js `MeshToonMaterial` patch the
//! Rune Rings prototype used, plus the unlit and Lambert variants that scene used next to it. One material type for
//! all painted scenery, so the same rules (sky, sun, shadow floor, haze, fog, wind) apply everywhere.
//!
//! - [`Shading::Toon`]: a two-step light ramp, a cool/warm split between shade and light, a warm rim, shadows that
//!   keep a floor of skylight (never black cut-outs) and a sky-coloured haze with distance.
//! - [`Shading::Lambert`]: plain diffuse (hemisphere sky + sun, sun fully shadowed). For ground and props.
//! - [`Shading::Unlit`]: colour as painted (baked lighting in vertex colours or textures), fogged. For models with
//!   baked lighting, grass cards, flowers, lanterns.
//!
//! Colour on a surface = `base_color` x vertex colour x texture x palette slot (`MeshTag`, see [`Palette`]), so
//! merged meshes (vertex colours), shared materials (palette) and textured cards all use the same material.
//!
//! **Colour space.** The look was tuned in three.js r128 without colour management: every colour, vertex colour
//! and texel was used as a display (sRGB) value and lit in that space. This material does the same maths on
//! sRGB-encoded values and converts the result to linear for Bevy, so a colour picked in the old game looks the
//! same here. Inputs follow Bevy's conventions (linear vertex colours, `Color`, sRGB textures), so call sites need
//! no conversion: write `Color::srgb_u8(..)`/hex colours as usual.
//!
//! **Lighting environment.** The sky light, sun colour, haze and wind live in the [`PaintSky`] resource and are
//! shared by every paint material (copied into each when it changes). The sun's *direction* and its shadows come
//! from the first `DirectionalLight` (spawn exactly one, with shadows on). Fog comes from the camera's
//! `DistanceFog` (linear falloff only, applied on view depth like three.js `Fog`).
//!
//! **Sway.** Meshes with sway data in `Mesh::ATTRIBUTE_TANGENT` (see [`sway_data`]) bend in the wind in the vertex
//! shader when the material has a [`Sway`]. See `foliage.rs` for building such meshes.
//!
//! **Shadows.** Opaque paint meshes cast shadows. Blended and additive ones never do. Cut-outs (`AlphaMode::Mask`,
//! [`PaintMaterial::cutout`]) cast none by default (every caster is another shadow draw, and a meadow of cards would
//! fill the map); put [`CutoutShadowCaster`] on a cut-out entity to make it cast a cut-out-shaped shadow: the shadow
//! pass then runs the material's alpha test and sway (`paint_prepass.wgsl`). Opaque paint materials keep Bevy's
//! default shadow shaders, so the opt-in costs nothing where it is not used.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::NotShadowCaster;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{
    Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin, MeshPipelineKey, PrepassFragmentShader,
    PrepassVertexShader, PreparedMaterial,
};
use bevy::prelude::*;
use bevy::render::erased_render_asset::{ErasedRenderAssets, prepare_erased_assets};
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, TextureDimension,
    TextureFormat,
};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::shader::{Shader, ShaderDefVal, ShaderRef};
use std::sync::Arc;

/// Palette slots per material (keep in step with `paint.wgsl`).
pub const PALETTE_SIZE: usize = 32;

/// How a [`PaintMaterial`] is lit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shading {
    /// Colour as painted, fogged. Receives no shadows.
    Unlit,
    /// Diffuse: hemisphere skylight plus the sun, which shadows remove completely.
    Lambert,
    /// The painted toon look: ramp, cool shade / warm light, rim, shadow floor, distance haze.
    #[default]
    Toon,
}

/// Wind sway for foliage. The defaults are the three.js meadow's. A vertex moves by `flex * bend` where `flex`
/// comes from the mesh (see [`sway_data`]) and `bend` is a travelling wave plus a faster ripple:
/// `wave = sin(t*wave_speed - dot(root, wave_dir))`, `ripple = sin(t*ripple_speed + dot(root, ripple_dir))`,
/// `bend = bias + wave_amp*wave + ripple_amp*ripple` (times [`PaintSky::wind`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sway {
    pub wave_speed: f32,
    pub ripple_speed: f32,
    pub wave_dir: Vec2,
    pub ripple_dir: Vec2,
    pub bias: f32,
    pub wave_amp: f32,
    pub ripple_amp: f32,
    /// Sideways (z) part of the bend, as a fraction of the main bend, plus `cross_ripple * ripple`.
    pub cross: f32,
    pub cross_ripple: f32,
    /// How much the tip drops as it bends: `y -= flex * bend^2 * droop`.
    pub droop: f32,
}

impl Sway {
    /// js/vegetation.js meadow grass.
    pub const MEADOW: Sway = Sway {
        wave_speed: 1.7,
        ripple_speed: 3.4,
        wave_dir: Vec2::new(0.83, 0.51),
        ripple_dir: Vec2::new(-1.52, 0.83),
        bias: 0.25,
        wave_amp: 0.47,
        ripple_amp: 0.12,
        cross: 0.38,
        cross_ripple: 0.13,
        droop: 0.28,
    };
}

impl Default for Sway {
    fn default() -> Self {
        Self::MEADOW
    }
}

/// The per-vertex sway data a mesh carries in `Mesh::ATTRIBUTE_TANGENT` (the paint material uses no tangents):
/// the root the wave phase is taken at (world x, z: give every vertex of one blade/card the same root), how far
/// the vertex moves per unit of bend (`flex`, 0 at the root: three.js used `local_y^2 * scale_y`), and a time
/// offset in seconds (`phase`, desynchronises objects that share a root).
pub fn sway_data(root: Vec2, flex: f32, phase: f32) -> [f32; 4] {
    [root.x, root.y, flex, phase]
}

/// Lighting environment shared by every [`PaintMaterial`]. Change it at runtime (a storm, the Moon Tide) and every
/// material follows. Colours are as you'd pick them (sRGB), intensities as in three.js.
#[derive(Resource, Clone, Debug)]
pub struct PaintSky {
    /// Hemisphere light: colour from above, colour from below, intensity.
    pub sky: Color,
    pub ground: Color,
    pub hemi_intensity: f32,
    /// Sun colour and intensity (direction and shadows come from the `DirectionalLight`).
    pub sun: Color,
    pub sun_intensity: f32,
    /// Light left in toon shadows (0 = black, 1 = no shadow). three.js: 0.34.
    pub shadow_floor: f32,
    /// Toon haze: colour, strength, start distance (m) and density (per m).
    pub haze: Color,
    pub haze_strength: f32,
    pub haze_start: f32,
    pub haze_density: f32,
    /// Toon light/shade tints: shade x `cool`, light x `warm`.
    pub cool: Vec3,
    pub warm: Vec3,
    /// Rim light colour.
    pub rim: Color,
    /// Multiplies every [`Sway`] bend: 0 is a still day.
    pub wind: f32,
}

impl Default for PaintSky {
    /// The Painted Wilds daylight (js/render.js).
    fn default() -> Self {
        Self {
            sky: Color::srgb_u8(0xdb, 0xea, 0xff),
            ground: Color::srgb_u8(0xc0, 0xa1, 0x81),
            hemi_intensity: 0.68,
            sun: Color::srgb_u8(0xff, 0xe6, 0xbb),
            sun_intensity: 0.64,
            shadow_floor: 0.34,
            haze: Color::srgb(0.48, 0.77, 0.87),
            haze_strength: 0.71,
            haze_start: 12.0,
            haze_density: 0.0036,
            cool: Vec3::new(0.66, 0.88, 1.24),
            warm: Vec3::new(1.04, 1.0, 0.90),
            rim: Color::srgb(1.0, 0.95, 0.82),
            wind: 1.0,
        }
    }
}

/// sRGB-encoded components of a colour (the space the material lights in).
fn enc(c: Color) -> Vec3 {
    let s = c.to_srgba();
    Vec3::new(s.red, s.green, s.blue)
}

#[derive(Clone, Copy, Debug, ShaderType)]
pub struct PaintEnv {
    sky: Vec4,
    ground: Vec4,
    sun: Vec4,
    haze: Vec4,
    haze_k: Vec4,
    cool: Vec4,
    warm: Vec4,
    rim: Vec4,
}

impl From<&PaintSky> for PaintEnv {
    fn from(s: &PaintSky) -> Self {
        Self {
            sky: (enc(s.sky) * s.hemi_intensity).extend(0.0),
            ground: (enc(s.ground) * s.hemi_intensity).extend(0.0),
            sun: (enc(s.sun) * s.sun_intensity).extend(s.shadow_floor),
            haze: enc(s.haze).extend(s.haze_strength),
            haze_k: Vec4::new(s.haze_start, s.haze_density, s.wind, 0.0),
            cool: s.cool.extend(0.0),
            warm: s.warm.extend(0.0),
            rim: enc(s.rim).extend(0.0),
        }
    }
}

impl Default for PaintEnv {
    fn default() -> Self {
        (&PaintSky::default()).into()
    }
}

/// Per-instance colours for one material: put `MeshTag(slot)` on an entity to pick its slot. Objects that share a
/// mesh and a material draw as one instanced batch whatever their colours (Bevy batches by mesh + material).
#[derive(Clone, Copy, Debug, ShaderType)]
pub struct Palette {
    /// sRGB-encoded multipliers (rgb) and alpha.
    base: [Vec4; PALETTE_SIZE],
    /// sRGB-encoded emissive, added after lighting.
    emissive: [Vec4; PALETTE_SIZE],
    len: u32,
}

impl Default for Palette {
    fn default() -> Self {
        Self { base: [Vec4::ONE; PALETTE_SIZE], emissive: [Vec4::ZERO; PALETTE_SIZE], len: 1 }
    }
}

impl Palette {
    /// Add a slot (slot 0 is white, no emissive). Returns the slot for `MeshTag(slot)`.
    pub fn add(&mut self, color: Color, emissive: Color) -> u32 {
        let i = self.len as usize;
        assert!(i < PALETTE_SIZE, "paint palette is full ({PALETTE_SIZE} slots)");
        self.set(i as u32, color, emissive);
        self.len += 1;
        i as u32
    }

    /// Change a slot's colours (e.g. to flash one object): mutate the material asset.
    pub fn set(&mut self, slot: u32, color: Color, emissive: Color) {
        let i = slot as usize;
        self.base[i] = enc(color).extend(color.alpha());
        self.emissive[i] = enc(emissive).extend(0.0);
    }
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct PaintUniform {
    base: Vec4,
    emissive: Vec4,
    /// x = shading (0 unlit, 1 lambert, 2 toon), y = rim strength, z = alpha cutoff, w = 1 to restore texel colour
    /// at cut-out edges (divide by alpha).
    mode: Vec4,
    /// xy = uv scale, zw = uv offset.
    uv: Vec4,
    sway_a: Vec4,
    sway_b: Vec4,
    sway_c: Vec4,
    env: PaintEnv,
    palette: Palette,
}

/// The painted scenery material. Build one per look (not per object) and share it: see the module docs.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[bind_group_data(PaintKey)]
#[uniform(0, PaintUniform)]
pub struct PaintMaterial {
    pub shading: Shading,
    /// Multiplies everything (sRGB colour). Alpha multiplies texture alpha.
    pub base_color: Color,
    /// Added after lighting.
    pub emissive: Color,
    /// Toon rim strength. three.js default 0.32; the old scenery used 0.025 (ornaments) and 0.07 (bark).
    pub rim: f32,
    #[texture(1)]
    #[sampler(2)]
    pub texture: Option<Handle<Image>>,
    pub uv_scale: Vec2,
    pub uv_offset: Vec2,
    /// `Opaque`, `Mask(cutoff)` (cut-out cards), `Blend` or `Add`.
    pub alpha_mode: AlphaMode,
    /// Divide filtered texel colour by its alpha (floored at the cutoff): keeps cut-out edges from darkening
    /// when transparent texels are black, as js/vegetation.js did for the meadow.
    pub restore_edges: bool,
    /// Draw back faces too (lit as the other side).
    pub double_sided: bool,
    pub sway: Option<Sway>,
    /// Fog from the camera's `DistanceFog`. Off for things that are their own distance (sky, glows).
    pub fog: bool,
    pub palette: Palette,
    /// Copied from [`PaintSky`] by [`PaintPlugin`]; you never set this.
    pub env: PaintEnv,
}

impl Default for PaintMaterial {
    fn default() -> Self {
        Self {
            shading: Shading::Toon,
            base_color: Color::WHITE,
            emissive: Color::BLACK,
            rim: 0.32,
            texture: None,
            uv_scale: Vec2::ONE,
            uv_offset: Vec2::ZERO,
            alpha_mode: AlphaMode::Opaque,
            restore_edges: false,
            double_sided: false,
            sway: None,
            fog: true,
            palette: Palette::default(),
            env: PaintEnv::default(),
        }
    }
}

impl PaintMaterial {
    pub fn toon(rim: f32) -> Self {
        Self { shading: Shading::Toon, rim, ..default() }
    }
    pub fn lambert() -> Self {
        Self { shading: Shading::Lambert, ..default() }
    }
    pub fn unlit() -> Self {
        Self { shading: Shading::Unlit, ..default() }
    }
    pub fn with_texture(mut self, image: Handle<Image>) -> Self {
        self.texture = Some(image);
        self
    }
    pub fn with_palette(mut self, palette: Palette) -> Self {
        self.palette = palette;
        self
    }
    /// Cut-out card: alpha test at `cutoff`, both sides, edge colour restored.
    pub fn cutout(mut self, cutoff: f32) -> Self {
        self.alpha_mode = AlphaMode::Mask(cutoff);
        self.double_sided = true;
        self.restore_edges = true;
        self
    }
    pub fn swaying(mut self, sway: Sway) -> Self {
        self.sway = Some(sway);
        self
    }
    pub fn double_sided(mut self) -> Self {
        self.double_sided = true;
        self
    }
}

impl From<&PaintMaterial> for PaintUniform {
    fn from(m: &PaintMaterial) -> Self {
        let cutoff = match m.alpha_mode {
            AlphaMode::Mask(c) => c,
            _ => -1.0,
        };
        let s = m.sway.unwrap_or_default();
        Self {
            base: enc(m.base_color).extend(m.base_color.alpha()),
            emissive: enc(m.emissive).extend(if m.fog { 1.0 } else { 0.0 }),
            mode: Vec4::new(
                match m.shading {
                    Shading::Unlit => 0.0,
                    Shading::Lambert => 1.0,
                    Shading::Toon => 2.0,
                },
                m.rim,
                cutoff,
                if m.restore_edges { 1.0 } else { 0.0 },
            ),
            uv: Vec4::new(m.uv_scale.x, m.uv_scale.y, m.uv_offset.x, m.uv_offset.y),
            sway_a: Vec4::new(s.wave_speed, s.ripple_speed, s.cross_ripple, s.droop),
            sway_b: Vec4::new(s.wave_dir.x, s.wave_dir.y, s.ripple_dir.x, s.ripple_dir.y),
            sway_c: Vec4::new(s.bias, s.wave_amp, s.ripple_amp, s.cross),
            env: m.env,
            palette: m.palette,
        }
    }
}

/// Pipeline key: what changes the shader or the pipeline state.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PaintKey {
    textured: bool,
    sway: bool,
    double_sided: bool,
    /// `AlphaMode::Mask`: such materials get the cut-out shadow shaders (see [`CutoutShadowCaster`]).
    cutout: bool,
}

impl From<&PaintMaterial> for PaintKey {
    fn from(m: &PaintMaterial) -> Self {
        Self {
            textured: m.texture.is_some(),
            sway: m.sway.is_some(),
            double_sided: m.double_sided,
            cutout: matches!(m.alpha_mode, AlphaMode::Mask(_)),
        }
    }
}

impl Material for PaintMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://forge/scenery/paint.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://forge/scenery/paint.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let k = key.bind_group_data;
        descriptor.primitive.cull_mode = if k.double_sided { None } else { Some(Face::Back) };
        let mut defs = Vec::new();
        if k.textured {
            defs.push("PAINT_TEXTURE".into());
        }
        if k.sway {
            defs.push("PAINT_SWAY".into());
        }
        let prepass = descriptor.vertex.shader_defs.contains(&ShaderDefVal::Bool("PREPASS_PIPELINE".into(), true));
        if prepass && k.cutout && k.sway && key.mesh_key.contains(MeshPipelineKey::MAY_DISCARD) {
            sway_in_prepass(descriptor, layout, &mut defs)?;
        }
        descriptor.vertex.shader_defs.extend(defs.iter().cloned());
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader_defs.extend(defs);
        }
        Ok(())
    }
}

/// A swaying cut-out's shadow pass runs `paint_prepass.wgsl`'s vertex stage, which needs the sway data
/// (`Mesh::ATTRIBUTE_TANGENT`, location 4). Bevy's prepass layout carries tangents only for normal prepasses, so
/// rebuild it with them (same attributes and locations as `PrepassPipeline::specialize`, plus the tangent).
fn sway_in_prepass(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
    defs: &mut Vec<ShaderDefVal>,
) -> Result<(), SpecializedMeshPipelineError> {
    if !layout.0.contains(Mesh::ATTRIBUTE_TANGENT) {
        return Ok(());
    }
    defs.push("PAINT_SWAY_DATA".into());
    let has = |name: &str| descriptor.vertex.shader_defs.contains(&ShaderDefVal::Bool(name.into(), true));
    if has("NORMAL_PREPASS_OR_DEFERRED_PREPASS") || has("SKINNED") {
        // Bevy's layout already has the tangent (normal prepass), or is one this material never uses.
        return Ok(());
    }
    let mut attributes = vec![Mesh::ATTRIBUTE_POSITION.at_shader_location(0)];
    if has("VERTEX_UVS_A") {
        attributes.push(Mesh::ATTRIBUTE_UV_0.at_shader_location(1));
    }
    if has("VERTEX_UVS_B") {
        attributes.push(Mesh::ATTRIBUTE_UV_1.at_shader_location(2));
    }
    attributes.push(Mesh::ATTRIBUTE_TANGENT.at_shader_location(4));
    if has("VERTEX_COLORS") {
        attributes.push(Mesh::ATTRIBUTE_COLOR.at_shader_location(7));
    }
    descriptor.vertex.buffers = vec![layout.0.get_layout(&attributes)?];
    Ok(())
}

/// Opt-in: this cut-out [`PaintMaterial`] mesh (`AlphaMode::Mask`, e.g. [`PaintMaterial::cutout`]) casts a
/// cut-out-shaped shadow. Without it a cut-out casts no shadow at all. The shadow pass runs the material's alpha
/// test (base, palette slot and texture alpha against the cutoff) and its [`Sway`], so the shadow matches the card.
/// Insert it together with the material. Opaque paint meshes cast without it; on other materials it does nothing.
///
/// Cost: the entity becomes one more shadow draw, with a fragment shader that samples its texture. Materials and
/// entities that do not opt in are unaffected (opaque paint keeps Bevy's default, depth-only shadow shaders).
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct CutoutShadowCaster;

/// `embedded://forge/scenery/paint_prepass.wgsl`, for the render world.
#[derive(Resource, Clone)]
struct PaintPrepassShader(Handle<Shader>);

/// Give cut-out paint materials the alpha-tested (and swaying) shadow shaders, right after they are prepared.
/// `Material::prepass_*_shader` is per type, and setting it would also take Bevy's depth-only shadow path away from
/// every opaque paint material (it marks the material as one whose prepass reads the material), so the shaders are
/// added to the prepared cut-out materials only.
fn add_cutout_prepass_shaders(shader: Res<PaintPrepassShader>, mut prepared: ResMut<ErasedRenderAssets<PreparedMaterial>>) {
    if !prepared.is_changed() {
        return;
    }
    let paint = std::any::TypeId::of::<PaintMaterial>();
    for (id, material) in prepared.bypass_change_detection().iter_mut() {
        if id.type_id() != paint || !matches!(material.properties.alpha_mode, AlphaMode::Mask(_)) {
            continue;
        }
        if material.properties.get_shader(PrepassFragmentShader).is_some() {
            continue;
        }
        let swaying = material.properties.material_key.to_key::<PaintKey>().sway;
        let Some(props) = Arc::get_mut(&mut material.properties) else {
            warn_once!("forge: a cut-out paint material is shared before its shadow shaders were added; it casts no cut-out shadow");
            continue;
        };
        props.add_shader(PrepassFragmentShader, shader.0.clone());
        if swaying {
            props.add_shader(PrepassVertexShader, shader.0.clone());
        }
    }
}

pub struct PaintPlugin;

impl Plugin for PaintPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "paint.wgsl");
        embedded_asset!(app, "paint_prepass.wgsl");
        // `#import forge::paint_common::{lin_to_srgb, three_fog, ...}` for any painted-look shader.
        bevy::shader::load_shader_library!(app, "paint_common.wgsl");
        app.add_plugins(MaterialPlugin::<PaintMaterial>::default())
            .init_resource::<PaintSky>()
            .init_resource::<PaintTextures>()
            .add_systems(PostUpdate, (sync_paint_env, cutouts_cast_no_shadows))
            .add_systems(PreUpdate, build_queued_mipmaps);
        let prepass_shader = PaintPrepassShader(app.world().resource::<AssetServer>().load("embedded://forge/scenery/paint_prepass.wgsl"));
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(prepass_shader).add_systems(
                Render,
                add_cutout_prepass_shaders
                    .in_set(RenderSystems::PrepareAssets)
                    .after(prepare_erased_assets::<MeshMaterial3d<PaintMaterial>>),
            );
        }
    }
}

/// Keep every material's copy of the lighting environment equal to [`PaintSky`].
fn sync_paint_env(
    sky: Res<PaintSky>,
    mut materials: ResMut<Assets<PaintMaterial>>,
    mut added: MessageReader<AssetEvent<PaintMaterial>>,
    mut last: Local<Option<PaintEnv>>,
) {
    let env = PaintEnv::from(&*sky);
    let new_assets: Vec<AssetId<PaintMaterial>> =
        added.read().filter_map(|e| if let AssetEvent::Added { id } = e { Some(*id) } else { None }).collect();
    if sky.is_changed() || last.is_none() {
        *last = Some(env);
        let ids: Vec<_> = materials.ids().collect();
        for id in ids {
            if let Some(mut m) = materials.get_mut(id) {
                m.env = env;
            }
        }
    } else {
        for id in new_assets {
            if let Some(m) = materials.get(id)
                && bytemuck_eq(&m.env, &env)
            {
                continue;
            }
            if let Some(mut m) = materials.get_mut(id) {
                m.env = env;
            }
        }
    }
}

fn bytemuck_eq(a: &PaintEnv, b: &PaintEnv) -> bool {
    a.sky == b.sky && a.ground == b.ground && a.sun == b.sun && a.haze == b.haze && a.haze_k == b.haze_k && a.rim == b.rim
}

/// Blended, additive and (unless marked [`CutoutShadowCaster`]) alpha-tested paint meshes stay out of shadow maps.
/// Opaque paint meshes cast as usual.
#[allow(clippy::type_complexity)]
fn cutouts_cast_no_shadows(
    mut commands: Commands,
    materials: Res<Assets<PaintMaterial>>,
    added: Query<
        (Entity, &MeshMaterial3d<PaintMaterial>, Has<CutoutShadowCaster>),
        (Changed<MeshMaterial3d<PaintMaterial>>, Without<NotShadowCaster>),
    >,
) {
    for (e, mat, cutout_caster) in &added {
        if let Some(m) = materials.get(&mat.0)
            && !matches!(m.alpha_mode, AlphaMode::Opaque)
            && !(cutout_caster && matches!(m.alpha_mode, AlphaMode::Mask(_)))
        {
            commands.entity(e).try_insert(NotShadowCaster);
        }
    }
}

// ------------------------------------------------------------------------------------------------ textures

/// Painted textures for [`PaintMaterial`]s: PNG/JPEG (sRGB) with a mip chain built on the CPU once loaded (Bevy
/// loads plain images without mips, which shimmer at a distance, worst on cut-out grass), linear filtering and
/// optional repeat. three.js generated mips for every canvas texture the same way.
#[derive(Resource, Default)]
pub struct PaintTextures {
    pending: Vec<Handle<Image>>,
}

impl PaintTextures {
    pub fn load(&mut self, assets: &AssetServer, path: impl Into<String>, repeat: bool) -> Handle<Image> {
        let path: String = path.into();
        let handle: Handle<Image> = assets.load_builder().with_settings(move |s: &mut bevy::image::ImageLoaderSettings| {
            let mode = if repeat { ImageAddressMode::Repeat } else { ImageAddressMode::ClampToEdge };
            s.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                address_mode_u: mode,
                address_mode_v: mode,
                mag_filter: ImageFilterMode::Linear,
                min_filter: ImageFilterMode::Linear,
                mipmap_filter: ImageFilterMode::Linear,
                anisotropy_clamp: 4,
                ..default()
            });
        }).load(path);
        self.pending.push(handle.clone());
        handle
    }
}

fn build_queued_mipmaps(mut queue: ResMut<PaintTextures>, mut images: ResMut<Assets<Image>>) {
    if queue.pending.is_empty() {
        return;
    }
    queue.pending.retain(|h| {
        let Some(img) = images.get(h) else { return true };
        if img.texture_descriptor.mip_level_count > 1 {
            return false;
        }
        if let Some(mipped) = with_mipmaps(img)
            && let Some(mut slot) = images.get_mut(h)
        {
            *slot = mipped;
        }
        false
    });
}

/// A copy of an RGBA8 image with a full box-filtered mip chain (other formats: `None`). Bytes are averaged as
/// stored, like WebGL's `generateMipmap` (three.js): premultiplied textures stay premultiplied, and cut-out cards
/// thin out with distance the same way they did there.
pub fn with_mipmaps(img: &Image) -> Option<Image> {
    let fmt = img.texture_descriptor.format;
    if !matches!(fmt, TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm) || img.texture_descriptor.size.depth_or_array_layers != 1 {
        return None;
    }
    let data = img.data.as_ref()?;
    let (mut w, mut h) = (img.width() as usize, img.height() as usize);
    let mut out = data.clone();
    let mut level = data.clone();
    let mut levels = 1;
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0u32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let i = ((y * 2 + dy).min(h - 1) * w + (x * 2 + dx).min(w - 1)) * 4;
                    for c in 0..4 {
                        acc[c] += level[i + c] as u32;
                    }
                }
                let o = (y * nw + x) * 4;
                for c in 0..4 {
                    next[o + c] = ((acc[c] + 2) / 4) as u8;
                }
            }
        }
        out.extend_from_slice(&next);
        level = next;
        w = nw;
        h = nh;
        levels += 1;
    }
    let mut image = Image::new_uninit(
        Extent3d { width: img.width(), height: img.height(), depth_or_array_layers: 1 },
        TextureDimension::D2,
        fmt,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(out);
    image.texture_descriptor.mip_level_count = levels;
    image.sampler = img.sampler.clone();
    Some(image)
}
