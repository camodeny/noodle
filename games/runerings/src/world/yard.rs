//! The practice yard's gameplay scenery: the carved murals on the runestones (their hidden text fades in when you
//! Reveal them), the spellbook board on its lectern, and the Lodestone Run puzzle.
//!
//! Sources: js/spellbook.js `makeMural`, `revealMural`, the book and lectern; js/puzzles.js (all).
//!
//! How it is drawn (6 draws per eye at most, 2-3 at the spawn):
//! - every static solid surface is merged into two toon meshes: the murals with the lectern (rim 0.1, the murals'
//!   0.09-0.12), and the Lodestone Run's walls, iron post and tablet (rim 0.32, the enamel and iron's default);
//! - every painted face and unlit part (mural text, the tablet in all eight "ways found" states, the bay's rune
//!   glow, medallions, the post's cap) is one mesh with one atlas (`textures/yard_atlas.png`, painted by
//!   `art/painters/yard.mjs`) and [`YardGlassMaterial`], whose per-group opacities do the Reveal fade, the glow pulse
//!   and the tablet state with a uniform write: no mesh rewrites;
//! - the spellbook board shows Forge's own spellbook page, which text.rs already bakes once with Bevy UI
//!   ([`crate::text::BookImage`]): one textured quad, Forge's content, no second copy of the text;
//! - the lodestone is a dynamic body (its box draws with the run's toon material, its rune band with the glass).
//!
//! The Lodestone Run on Forge. The prototype's three ways (magnetism, a slick slide, a gravity well) used verbs
//! Forge does not have, so the bay recognises three ways Forge's spells allow:
//! - **Gravity** (Influence): it was in an Attract field (a creation's or a prop's) within 8 s of settling;
//! - **Bound together** (Bind): it was glued (`Bind > Together`) to a lighter prop that you then moved;
//! - **Cut down to size** (Transform): it was shrunk (`Transform > Shrink`, twice is light enough to tether).
//! It is heavy as in js/puzzles.js `heavyStep`: whatever velocity spells add between physics steps is scaled by
//! `light / mass` (1/8 at full size; gravity wells excepted), and while it is heavy it refuses to be tethered or
//! possessed ("Too heavy to lift"). It is not grabbable. Seated in the bay (moving slower than 0.6 m/s for 0.6 s),
//! the tablet ticks off the way you used, and five seconds later the lodestone goes home for another try.

use super::props::{Home, runestones};
use super::ornament::{cylinder, octahedron, sphere, torus};
use super::{WorldCtx, hex};
use crate::direct::{Animated, Glue, Pinned, PropField, Tether};
use crate::fx::Burst;
use crate::weave::{FIELD_RADIUS, WeaveRoot};
use crate::{CastReleased, Ground, Notice, Prop};
use forge::bevy::asset::RenderAssetUsages;
use forge::bevy::light::{NotShadowCaster, NotShadowReceiver};
use forge::bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues};
use forge::bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use forge::bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError};
use forge::bevy::shader::ShaderRef;
use forge::prelude::*;
use forge::scenery::{MergePart, PaintMaterial, Shading, merge_meshes};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

pub fn plugin(app: &mut App) {
    app.add_plugins(MaterialPlugin::<YardGlassMaterial>::default())
        .init_resource::<Yard>()
        .add_systems(Update, (reveal_murals, attach_book, run_puzzle, update_glass).chain())
        .add_systems(FixedPostUpdate, heavy_step.in_set(PhysicsSystems::First))
        .add_systems(FixedPostUpdate, record_heavy.in_set(PhysicsSystems::Last));
}

// ------------------------------------------------------------------------------------------------ layout

/// js/puzzles.js `RUN`: the lane runs along +x at z = 0.
const RUN_X0: f32 = 8.4;
const RUN_X1: f32 = 12.6;
const RUN_BAY_X: f32 = 14.8;
const RUN_HALF: f32 = 1.1;
const RUN_WALL: f32 = 0.4;
const LODE_START: Vec3 = Vec3::new(9.2, 0.4, 0.0);
const POST: Vec2 = Vec2::new(15.7, 0.0);
/// The lodestone's physical mass (props weigh 3-6) and the mass spells treat as fully movable.
const LODE_MASS: f32 = 24.0;
const LIGHT_MASS: f32 = 3.0;

/// The ways the bay recognises (same order as `art/painters/yard.mjs` RUN_WAYS: bit i of the found mask).
const RUN_WAYS: [&str; 3] = ["Gravity", "Bound together", "Cut down to size"];

/// Atlas layout (keep in step with `art/painters/yard.mjs`).
const ATLAS: f32 = 2048.0;
const WHITE_UV: [f32; 2] = [1792.0 / ATLAS, 300.0 / ATLAS];
/// Fade groups of the glass mesh: murals 0-2, bay glow 3, tablet states 4-11, always shown 15.
const GROUP_BAY: u32 = 3;
const GROUP_TABLET: u32 = 4;
const GROUP_ON: u32 = 15;
/// js/spellbook.js: hidden text starts at opacity 0.04 and reaches 1 over 1.2 s after a Reveal.
const MURAL_HIDDEN: f32 = 0.04;

fn mural_rect(i: usize) -> [f32; 4] {
    [i as f32 * 512.0, 0.0, 512.0, 600.0]
}
fn tablet_rect(mask: usize) -> [f32; 4] {
    [(mask % 3) as f32 * 640.0, 600.0 + (mask / 3) as f32 * 480.0, 640.0, 480.0]
}

// ------------------------------------------------------------------------------------------------ state

#[derive(Resource)]
struct Yard {
    glass: Option<Handle<YardGlassMaterial>>,
    board: Option<(Entity, Handle<PaintMaterial>)>,
    reveal: [Option<f32>; 3],
    found: u8,
    seat_t: f32,
    solved_at: Option<f32>,
    well_t: f32,
    glow: f32,
    heavy_msg_t: f32,
    lode: Option<Entity>,
    lost_at: Option<f32>,
    lode_look: Option<LodeLook>,
}

impl Default for Yard {
    fn default() -> Self {
        Self {
            glass: None,
            board: None,
            reveal: [None; 3],
            found: 0,
            seat_t: 0.0,
            solved_at: None,
            well_t: f32::NEG_INFINITY,
            glow: 0.3,
            heavy_msg_t: f32::NEG_INFINITY,
            lode: None,
            lost_at: None,
            lode_look: None,
        }
    }
}

#[derive(Clone)]
struct LodeLook {
    body: Handle<Mesh>,
    band: Handle<Mesh>,
    toon: Handle<PaintMaterial>,
}

/// The lodestone (js/puzzles.js `lodestone`): a heavy body spells only nudge.
#[derive(Component)]
pub struct Lodestone {
    /// Velocity after the last physics step (js `recordHeavy`).
    v0: Vec3,
}

/// The quad showing the spellbook page.
#[derive(Component)]
struct BookBoard;

// ------------------------------------------------------------------------------------------------ building

/// Toon parts queued for a merged mesh.
#[derive(Default)]
struct Solid(Vec<(Mesh, Transform, Color)>);

impl Solid {
    fn add(&mut self, mesh: Mesh, t: Transform, c: u32) {
        self.0.push((mesh, t, hex(c)));
    }
    fn bake(&self) -> Mesh {
        let parts: Vec<MergePart> = self.0.iter().map(|(m, t, c)| MergePart::new(m, *t, *c)).collect();
        merge_meshes(&parts)
    }
}

/// The glass mesh: atlas faces and unlit parts, with a fade group per vertex.
#[derive(Default)]
struct Glass {
    pos: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    group: Vec<[f32; 2]>,
    col: Vec<[f32; 4]>,
    idx: Vec<u32>,
}

impl Glass {
    /// A three.js `PlaneGeometry(w, h)` (in XY, facing +Z) showing an atlas rectangle (px: x, y, w, h).
    fn plane(&mut self, t: Transform, w: f32, h: f32, rect: [f32; 4], group: u32, color: Color, alpha: f32) {
        let m = t.to_matrix();
        let c = color.to_linear();
        let base = self.pos.len() as u32;
        for (u, v) in [(0.0f32, 0.0f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            self.pos.push(m.transform_point3(Vec3::new((u - 0.5) * w, (0.5 - v) * h, 0.0)).to_array());
            self.uv.push([(rect[0] + u * rect[2]) / ATLAS, (rect[1] + v * rect[3]) / ATLAS]);
            self.group.push([group as f32, 0.0]);
            self.col.push([c.red, c.green, c.blue, alpha]);
        }
        self.idx.extend_from_slice(&[base, base + 3, base + 1, base + 1, base + 3, base + 2]);
    }
    /// Any mesh in a flat colour (samples the atlas's white block).
    fn solid(&mut self, mesh: &Mesh, t: Transform, group: u32, color: Color, alpha: f32) {
        let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return };
        let m = t.to_matrix();
        let c = color.to_linear();
        let base = self.pos.len() as u32;
        for v in p {
            self.pos.push(m.transform_point3(Vec3::from_array(*v)).to_array());
            self.uv.push(WHITE_UV);
            self.group.push([group as f32, 0.0]);
            self.col.push([c.red, c.green, c.blue, alpha]);
        }
        match mesh.indices() {
            Some(ix) => self.idx.extend(ix.iter().map(|i| base + i as u32)),
            None => self.idx.extend(base..base + p.len() as u32),
        }
    }
    fn build(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.group)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.col)
            .with_inserted_indices(Indices::U32(self.idx))
    }
}

fn boxm(w: f32, h: f32, d: f32) -> Mesh {
    Cuboid::new(w, h, d).mesh().build()
}

/// three.js `CylinderGeometry(r, r, height, radial, 1, false, theta_start, theta_length)`: a sector of a cylinder
/// with its two end caps (three.js adds no faces along the cut).
fn cylinder_sector(r: f32, height: f32, radial: u32, start: f32, length: f32) -> Mesh {
    let (mut pos, mut nor, mut idx) = (vec![], vec![], vec![]);
    let half = height / 2.0;
    for y in 0..=1u32 {
        for x in 0..=radial {
            let th = start + x as f32 / radial as f32 * length;
            let (s, c) = th.sin_cos();
            pos.push([r * s, half - y as f32 * height, r * c]);
            nor.push([s, 0.0, c]);
        }
    }
    for x in 0..radial {
        let (a, b, c, d) = (x, radial + 1 + x, radial + 2 + x, x + 1);
        idx.extend_from_slice(&[a, b, d, b, c, d]);
    }
    for top in [true, false] {
        let sign = if top { 1.0 } else { -1.0 };
        let centre = pos.len() as u32;
        for _ in 0..radial {
            pos.push([0.0, half * sign, 0.0]);
            nor.push([0.0, sign, 0.0]);
        }
        let ring = pos.len() as u32;
        for x in 0..=radial {
            let th = start + x as f32 / radial as f32 * length;
            pos.push([r * th.sin(), half * sign, r * th.cos()]);
            nor.push([0.0, sign, 0.0]);
        }
        for x in 0..radial {
            let (c, i) = (centre + x, ring + x);
            if top {
                idx.extend_from_slice(&[i, i + 1, c]);
            } else {
                idx.extend_from_slice(&[i + 1, i, c]);
            }
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_indices(Indices::U32(idx))
}

/// three.js `RingGeometry(inner, outer, segments)` in XY (one ring of quads).
fn ring(inner: f32, outer: f32, segments: u32) -> Mesh {
    let (mut pos, mut idx) = (vec![], vec![]);
    for k in 0..=segments {
        let a = k as f32 / segments as f32 * TAU;
        pos.push([inner * a.cos(), inner * a.sin(), 0.0]);
        pos.push([outer * a.cos(), outer * a.sin(), 0.0]);
    }
    for k in 0..segments {
        let (a, b, c, d) = (2 * k, 2 * k + 1, 2 * k + 3, 2 * k + 2);
        idx.extend_from_slice(&[a, b, d, b, c, d]);
    }
    let n = pos.len();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; n])
        .with_inserted_indices(Indices::U32(idx))
}

fn local(x: f32, y: f32, z: f32) -> Transform {
    Transform::from_xyz(x, y, z)
}

pub fn spawn(ctx: &mut WorldCtx) {
    let mut murals = Solid::default();
    let mut run = Solid::default();
    let mut glass = Glass::default();

    // ---- murals: js/spellbook.js:221-322 (the slab's collider and `Runestone(i)` are props.rs's).
    for (i, slab) in runestones().into_iter().enumerate() {
        let at = |t: Transform| slab.mul_transform(t);
        murals.add(boxm(2.4, 2.8, 0.45), slab, 0x57456e);
        for (px, py, w, h) in [(-1.08, 0.0, 0.12, 2.65), (1.08, 0.0, 0.12, 2.65), (0.0, 1.25, 2.25, 0.13), (0.0, -1.25, 2.25, 0.13)] {
            murals.add(boxm(w, h, 0.08), at(local(px, py, 0.26)), 0xab6875);
        }
        murals.add(torus(0.2, 0.032, 6, 20), at(local(0.0, 0.97, 0.31)), 0xb8ab86);
        let arch = local(0.0, 1.39, 0.0).with_rotation(Quat::from_rotation_x(-FRAC_PI_2)).with_scale(Vec3::new(1.0, 1.0, 0.62));
        murals.add(cylinder_sector(1.2, 0.44, 32, -FRAC_PI_2, PI), at(arch), 0x57456e);
        glass.plane(at(local(0.0, 0.0, 0.231)), 2.05, 2.4, mural_rect(i), i as u32, Color::WHITE, 1.0);
        let medallion = local(0.0, 0.97, 0.31).with_scale(Vec3::new(0.145 * 0.57, 0.145, 0.145));
        glass.solid(&octahedron(), at(medallion), GROUP_ON, hex(0xffcc87), 1.0);
    }
    // The lectern (js/spellbook.js:128-130).
    murals.add(cylinder(0.08, 0.12, 0.9, 8, false), local(-2.15, 0.45, -2.35), 0x7a5232);

    // ---- the Lodestone Run: js/puzzles.js:72-130.
    let mut walls = vec![];
    let mut run_wall = |run: &mut Solid, x0: f32, x1: f32, z0: f32, z1: f32, h: f32| {
        let c = local((x0 + x1) / 2.0, h / 2.0, (z0 + z1) / 2.0);
        run.add(boxm(x1 - x0, h, z1 - z0), c, 0x315074);
        run.add(boxm(x1 - x0 + 0.01, 0.045, z1 - z0 + 0.01), c.mul_transform(local(0.0, h / 2.0 - 0.03, 0.0)), 0xf6ae60);
        walls.push((c, Vec3::new(x1 - x0, h, z1 - z0)));
    };
    for s in [-1.0f32, 1.0] {
        let (z0, z1) = if s > 0.0 { (RUN_HALF, RUN_HALF + RUN_WALL) } else { (-RUN_HALF - RUN_WALL, -RUN_HALF) };
        run_wall(&mut run, RUN_X0, RUN_X1, z0, z1, 0.3);
        run_wall(&mut run, RUN_X1, RUN_BAY_X, z0, z1, 0.6);
    }
    run_wall(&mut run, RUN_BAY_X, RUN_BAY_X + RUN_WALL, -RUN_HALF - RUN_WALL, RUN_HALF + RUN_WALL, 0.6);
    // The bay's rune floor and its square ring (runeGlow: #83e4e7, opacity animated).
    let bay_x = (RUN_X1 + RUN_BAY_X) / 2.0;
    let flat = Quat::from_rotation_x(-FRAC_PI_2);
    glass.solid(&Rectangle::new(RUN_BAY_X - RUN_X1 - 0.2, RUN_HALF * 2.0 - 0.2).mesh().build(), local(bay_x, 0.02, 0.0).with_rotation(flat), GROUP_BAY, hex(0x83e4e7), 1.0);
    glass.solid(&ring(0.55, 0.65, 4), local(bay_x, 0.03, 0.0).with_rotation(Quat::from_euler(EulerRot::XYZ, -FRAC_PI_2, 0.0, FRAC_PI_4)), GROUP_BAY, hex(0x83e4e7), 1.0);
    // The iron post behind the bay, fixed: shaft (iron toon) and glowing cap.
    run.add(cylinder(0.16, 0.2, 1.6, 10, false), local(POST.x, 0.8, POST.y), 0x48416a);
    glass.solid(&sphere(12, 8), local(POST.x, 1.65, POST.y).with_scale(Vec3::splat(0.2)), GROUP_ON, hex(0x90ffed), 1.0);
    // The tablet at the lane's mouth: gold slab, painted face (one quad per "ways found" state).
    let tablet = local(7.6, 1.25, -2.1).with_rotation(Quat::from_rotation_y(-0.5));
    run.add(boxm(1.32, 1.02, 0.12), tablet, 0xf6ae60);
    for mask in 0..8 {
        glass.plane(tablet.mul_transform(local(0.0, 0.0, 0.065)), 1.2, 0.9, tablet_rect(mask), GROUP_TABLET + mask as u32, Color::WHITE, 1.0);
    }

    // ---- spawn the merged meshes
    let murals_mat = ctx.paints.add(PaintMaterial::toon(0.1));
    let run_mat = ctx.paints.add(PaintMaterial::toon(0.32));
    ctx.commands.spawn((Name::new("Murals"), Mesh3d(ctx.meshes.add(murals.bake())), MeshMaterial3d(murals_mat)));
    ctx.commands.spawn((Name::new("LodestoneRun"), Mesh3d(ctx.meshes.add(run.bake())), MeshMaterial3d(run_mat.clone())));
    for (i, (c, size)) in walls.into_iter().enumerate() {
        ctx.commands.spawn((Name::new(format!("RunWall{i}")), c, RigidBody::Static, Collider::cuboid(size.x, size.y, size.z), Ground));
    }
    ctx.commands.spawn((Name::new("RunPost"), local(POST.x, 0.8, POST.y), RigidBody::Static, Collider::cylinder(0.2, 1.6), Ground));

    let atlas = ctx.textures.load(&ctx.assets, "textures/yard_atlas.png", false);
    let glass_mesh = ctx.meshes.add(glass.build());
    let glass_e = ctx.commands.spawn((Name::new("YardFaces"), Mesh3d(glass_mesh), Transform::default(), NotShadowCaster, NotShadowReceiver)).id();

    // ---- the spellbook board (js/spellbook.js:124-137): Forge's baked spellbook page on a quad above the lectern.
    let board_mat = ctx.paints.add(PaintMaterial {
        shading: Shading::Unlit,
        alpha_mode: AlphaMode::Blend,
        double_sided: true,
        ..default()
    });
    let pos = Vec3::new(-2.15, 1.28, -2.35);
    // `lookAt(0, 1.92, 0)` turns the plane's +Z to the common.
    let board_tf = Transform::from_translation(pos).looking_at(pos * 2.0 - Vec3::new(0.0, 1.92, 0.0), Vec3::Y);
    let board = ctx
        .commands
        .spawn((
            Name::new("SpellbookBoard"),
            BookBoard,
            Mesh3d(ctx.meshes.add(Rectangle::new(1.0, 1.0))),
            MeshMaterial3d(board_mat.clone()),
            board_tf,
            Visibility::Hidden,
            NotShadowCaster,
            NotShadowReceiver,
        ))
        .id();

    // ---- the lodestone (its look is kept for respawning it after a Shatter).
    let mut body = Solid::default();
    body.add(boxm(0.8, 0.8, 0.8), Transform::IDENTITY, 0x48416a);
    let mut band = Glass::default();
    band.solid(&boxm(0.82, 0.1, 0.82), Transform::IDENTITY, GROUP_ON, hex(0x83e4e7), 0.6);
    let look = LodeLook { body: ctx.meshes.add(body.bake()), band: ctx.meshes.add(band.build()), toon: run_mat };

    ctx.commands.queue(move |world: &mut World| {
        let mat = world.resource_mut::<Assets<YardGlassMaterial>>().add(YardGlassMaterial::new(atlas));
        world.entity_mut(glass_e).insert(MeshMaterial3d(mat.clone()));
        let lode = spawn_lodestone(&mut world.commands(), &look, &mat);
        let mut yard = world.resource_mut::<Yard>();
        yard.glass = Some(mat);
        yard.board = Some((board, board_mat));
        yard.lode = Some(lode);
        yard.lode_look = Some(look);
    });
}

fn spawn_lodestone(commands: &mut Commands, look: &LodeLook, glass: &Handle<YardGlassMaterial>) -> Entity {
    let tf = Transform::from_translation(LODE_START);
    commands
        .spawn((
            Name::new("Lodestone"),
            Prop,
            Lodestone { v0: Vec3::ZERO },
            Home(tf, LODE_MASS),
            Mesh3d(look.body.clone()),
            MeshMaterial3d(look.toon.clone()),
            tf,
            RigidBody::Dynamic,
            Collider::cuboid(0.8, 0.8, 0.8),
            Mass(LODE_MASS),
            Friction::new(0.7),
            Restitution::new(0.1),
        ))
        .with_child((Name::new("LodestoneBand"), Mesh3d(look.band.clone()), MeshMaterial3d(glass.clone()), NotShadowCaster, NotShadowReceiver))
        .id()
}

// ------------------------------------------------------------------------------------------------ murals, book

/// js/spellbook.js `revealMural`: a Reveal cast at a runestone fades its hidden text in (and it stays).
fn reveal_murals(time: Res<Time>, mut casts: MessageReader<CastReleased>, mut yard: ResMut<Yard>, mut bursts: MessageWriter<Burst>) {
    for c in casts.read() {
        let reveal = c.steps.len() == 1 && c.steps[0].verb == "Reveal";
        let Some(i) = c.aim.runestone.filter(|_| reveal && c.aim.weave.is_none()) else { continue };
        if i >= 3 || yard.reveal[i].is_some() {
            continue;
        }
        yard.reveal[i] = Some(time.elapsed_secs());
        let (x, z) = super::props::RUNESTONES[i];
        let front = Vec3::new(x, 1.6, z) + Vec3::new(-x, 0.0, -z).normalize() * 1.4;
        bursts.write(Burst::new(front, hex(0xf5e15a), 50).speed(2.5).life(1.2).size(0.03));
        crate::event!("mural {i} revealed");
    }
}

/// Put text.rs's baked spellbook page on the board once it exists.
fn attach_book(
    mut yard: ResMut<Yard>,
    book: Option<Res<crate::text::BookImage>>,
    mut paints: ResMut<Assets<PaintMaterial>>,
    mut boards: Query<(&mut Transform, &mut Visibility), With<BookBoard>>,
) {
    let (Some(book), Some((e, mat))) = (book, yard.board.clone()) else { return };
    if let Some(mut m) = paints.get_mut(&mat) {
        m.texture = Some(book.0.clone());
    }
    if let Ok((mut t, mut v)) = boards.get_mut(e) {
        // three.js: a 0.74 x 1.0 page at scale 0.78. Keep its height; the width follows Forge's page.
        let h = 0.78;
        t.scale = Vec3::new(h * book.1.x / book.1.y, h, 1.0);
        *v = Visibility::Inherited;
    }
    yard.board = None;
}

// ------------------------------------------------------------------------------------------------ the puzzle

fn in_bay(p: Vec3) -> bool {
    p.x > RUN_X1 && p.x < RUN_BAY_X && p.z.abs() < RUN_HALF && p.y < 0.7
}

/// How much of a spell's push a body of this mass keeps (js `1 / b.mass` for the prototype's mass 8).
fn spell_share(mass: f32) -> f32 {
    (LIGHT_MASS / mass.max(0.01)).min(1.0)
}

/// js/puzzles.js `heavyStep`, before each physics step: scale down what spells added since the last step, unless
/// a gravity well holds it; while heavy, refuse tethers and possession.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn heavy_step(
    mut commands: Commands,
    time: Res<Time>,
    mut yard: ResMut<Yard>,
    mut tether: ResMut<Tether>,
    roots: Query<&WeaveRoot>,
    fields: Query<(&PropField, &Position)>,
    mut q: Query<(Entity, &Lodestone, &Position, &mut LinearVelocity, &Mass, Has<Animated>)>,
    mut notices: MessageWriter<Notice>,
) {
    let now = time.elapsed_secs();
    for (e, lode, pos, mut vel, mass, animated) in &mut q {
        let near = |c: Vec3| c.distance(pos.0) < FIELD_RADIUS;
        let in_well = roots.iter().any(|w| w.state.field == Some("Attract") && near(w.goal.0))
            || fields.iter().any(|(f, p)| f.field == "Attract" && near(p.0));
        if in_well {
            yard.well_t = now;
            continue;
        }
        let share = spell_share(mass.0);
        if share < 0.5 && (tether.entity == Some(e) || animated) {
            if tether.entity == Some(e) {
                tether.entity = None;
            }
            commands.entity(e).remove::<Animated>();
            if now - yard.heavy_msg_t > 3.0 {
                yard.heavy_msg_t = now;
                notices.write(Notice::new("Too heavy to lift", "Change how it moves instead", hex(0xc9cde0)));
                crate::event!("lodestone too heavy to lift");
            }
        }
        if share < 1.0 {
            let mut dv = vel.0 - lode.v0;
            dv.y = dv.y.max(0.0); // falls are not softened
            vel.0 += dv * (share - 1.0);
        }
    }
}

/// js/puzzles.js `recordHeavy`: the velocity physics left it with.
fn record_heavy(mut q: Query<(&mut Lodestone, &LinearVelocity)>) {
    for (mut l, v) in &mut q {
        l.v0 = v.0;
    }
}

/// js/puzzles.js `updatePuzzles` and `solveRun`.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn run_puzzle(
    mut commands: Commands,
    time: Res<Time>,
    mut yard: ResMut<Yard>,
    mut lodes: Query<(Entity, &Home, &mut Transform, &mut Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity), With<Lodestone>>,
    joints: Query<(Entity, &FixedJoint), With<Glue>>,
    mut notices: MessageWriter<Notice>,
    mut bursts: MessageWriter<Burst>,
) {
    let (now, dt) = (time.elapsed_secs(), time.delta_secs());
    // Shattered (or otherwise gone): a new one appears at the lane's start.
    let alive = yard.lode.is_some_and(|e| lodes.contains(e));
    if !alive && yard.lode.is_some() {
        let lost = *yard.lost_at.get_or_insert(now);
        if now - lost > 2.0
            && let (Some(look), Some(glass)) = (yard.lode_look.clone(), yard.glass.clone())
        {
            yard.lode = Some(spawn_lodestone(&mut commands, &look, &glass));
            yard.lost_at = None;
            yard.solved_at = None;
            yard.seat_t = 0.0;
        }
    }
    let Some(e) = yard.lode else { return };
    let Ok((_, home, mut tf, mut pos, mut rot, mut lin, mut ang)) = lodes.get_mut(e) else { return };
    let p = pos.0;

    if let Some(at) = yard.solved_at {
        // Reset for another attempt five seconds after it was seated.
        if now - at > 5.0 {
            *tf = home.0;
            pos.0 = home.0.translation;
            rot.0 = home.0.rotation;
            lin.0 = Vec3::ZERO;
            ang.0 = Vec3::ZERO;
            commands.entity(e).remove::<(Animated, PropField, Pinned)>().insert(Mass(LODE_MASS));
            crate::direct::set_body(&mut commands, e, RigidBody::Dynamic);
            forge::physics::wake(&mut commands, e);
            for (j, joint) in &joints {
                if joint.body1 == e || joint.body2 == e {
                    commands.entity(j).despawn();
                }
            }
            yard.solved_at = None;
            yard.seat_t = 0.0;
            crate::event!("lodestone reset");
        }
    } else {
        let seated = in_bay(p) && lin.0.length() < 0.6;
        yard.seat_t = if seated { yard.seat_t + dt } else { 0.0 };
        if yard.seat_t > 0.6 {
            // Which way was used, judged from its state as it settles (js `runWay`).
            let glued = joints.iter().any(|(_, j)| j.body1 == e || j.body2 == e);
            let way = if now - yard.well_t < 8.0 {
                Some(0)
            } else if glued {
                Some(1)
            } else if tf.scale.x < home.0.scale.x * 0.8 {
                Some(2)
            } else {
                None
            };
            let is_new = way.is_some_and(|w| yard.found & (1 << w) == 0);
            if let Some(w) = way {
                yard.found |= 1 << w;
            }
            yard.solved_at = Some(now);
            let n = yard.found.count_ones();
            let name = way.map(|w| RUN_WAYS[w]).unwrap_or("Something new");
            let cyan = hex(0x83e4e7);
            bursts.write(Burst::new(p, cyan, 60).speed(4.0).life(1.0).size(0.03));
            notices.write(Notice::new(
                "Lodestone seated",
                format!("{name}{} - {n} of {} found", if is_new { " - new way" } else { "" }, RUN_WAYS.len()),
                cyan,
            ));
            crate::event!("lodestone seated: {name} ({n} of {} ways found)", RUN_WAYS.len());
        }
    }
    // The rune floor brightens when the lodestone sits in the bay (js runeGlow.opacity).
    let glow = if yard.solved_at.is_some() {
        0.9
    } else if in_bay(p) {
        0.55
    } else {
        0.3 + (now * 2.0).sin() * 0.05
    };
    yard.glow += (glow - yard.glow) * (dt * 4.0).min(1.0);
}

/// Write the fade groups: mural reveals, the bay glow, the tablet state.
fn update_glass(time: Res<Time>, yard: Res<Yard>, mut mats: ResMut<Assets<YardGlassMaterial>>) {
    let Some(h) = &yard.glass else { return };
    let now = time.elapsed_secs();
    let mut f = [0.0f32; 16];
    for i in 0..3 {
        f[i] = yard.reveal[i].map(|t0| (MURAL_HIDDEN + (now - t0) / 1.2).min(1.0)).unwrap_or(MURAL_HIDDEN);
    }
    f[GROUP_BAY as usize] = yard.glow;
    f[GROUP_TABLET as usize + yard.found as usize] = 1.0;
    f[GROUP_ON as usize] = 1.0;
    let fades: [Vec4; 4] = std::array::from_fn(|k| Vec4::from_slice(&f[k * 4..k * 4 + 4]));
    if mats.get(h).is_some_and(|m| m.fades != fades)
        && let Some(mut m) = mats.get_mut(h)
    {
        m.fades = fades;
    }
}

// ------------------------------------------------------------------------------------------------ material

/// The yard's painted faces and unlit parts (see the module docs and `shaders/spirits_yard.wgsl`): three.js
/// `MeshBasicMaterial` (colour x texel, fogged, both sides, alpha blended), with an opacity per fade group.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct YardGlassMaterial {
    #[uniform(0)]
    pub fades: [Vec4; 4],
    #[texture(1)]
    #[sampler(2)]
    pub atlas: Handle<Image>,
}

impl YardGlassMaterial {
    fn new(atlas: Handle<Image>) -> Self {
        let mut fades = [Vec4::ZERO; 4];
        fades[3].w = 1.0;
        Self { fades, atlas }
    }
}

impl Material for YardGlassMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/spirits_yard.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/spirits_yard.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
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
