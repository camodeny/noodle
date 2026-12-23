//! Gameplay objects that are also scenery: the practice-yard props you push, grab and cast at (owl guardians,
//! caskets, lotus crocks, the gold chest on the lantern house) and the runestones that Reveal reads.
//! Positions are the prototype's (js/config.js `PROP_SPOTS`, `LEDGE`; js/spellbook.js murals).
//!
//! Each prop is its own entity (it moves and has a collider), drawn with a garden.glb model and one shared Lambert
//! paint material; colours come from palette slots (`MeshTag`), so all props of a model draw as one batch.

use super::{BARREL_SPOTS, CRATE_SPOTS, DUMMY_SPOTS, LEDGE, SPAWN, WorldCtx, height, hex};
use crate::{Prop, Runestone};
use forge::bevy::mesh::MeshTag;
use forge::prelude::*;
use forge::scenery::{PaintMaterial, Palette};

/// Clear the props back to their homes and dispel every creation.
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct ResetMeadow;

/// Where a movable prop lives, so a reset can send it home: transform and mass.
#[derive(Component, Clone, Copy)]
pub struct Home(pub Transform, pub f32);

pub fn plugin(app: &mut App) {
    app.add_systems(Update, reset_meadow);
}

/// Facing the common, as js/bodies.js `placeBody` (`lookAt(0, y, 0)` turns +Z to the origin).
fn facing_origin(x: f32, z: f32) -> Quat {
    Quat::from_rotation_y((-x).atan2(-z))
}

pub fn spawn(ctx: &mut WorldCtx) {
    let mut palette = Palette::default();
    let chest_gold = palette.add(hex(0xe0b13a), Color::BLACK);
    // js/bodies.js `paintedProp`: Lambert, vertex colours, colour x 1.43.
    let mat = ctx.paints.add(PaintMaterial { base_color: Color::srgb(1.43, 1.43, 1.43), ..PaintMaterial::lambert().with_palette(palette) });
    let (owl, casket, lotus) = (ctx.model("Guardian"), ctx.model("Casket"), ctx.model("Lotus"));
    let place = |ctx: &mut WorldCtx, name: String, mesh: &Handle<Mesh>, pos: Vec3, scale: f32, collider: Collider, mass: f32, tag: u32| {
        let tf = Transform::from_translation(pos).with_rotation(facing_origin(pos.x, pos.z)).with_scale(Vec3::splat(scale));
        ctx.commands.spawn((
            Name::new(name),
            Prop,
            Home(tf, mass),
            Mesh3d(mesh.clone()),
            MeshMaterial3d(mat.clone()),
            MeshTag(tag),
            tf,
            RigidBody::Dynamic,
            collider,
            Mass(mass),
            Friction::new(0.7),
            Restitution::new(0.15),
            Grabbable::default(),
        ));
    };
    // Collider sizes follow js/bodies.js `colliderDesc` from each model's bounds (in model units; scaled with it).
    for (i, p) in DUMMY_SPOTS.iter().enumerate() {
        place(ctx, format!("Owl{i}"), &owl, Vec3::new(p.x, height(p.x, p.y) + 0.85, p.y), 1.0, Collider::capsule(0.31, 1.1), 6.0, 0);
    }
    for (i, p) in CRATE_SPOTS.iter().enumerate() {
        place(ctx, format!("Casket{i}"), &casket, Vec3::new(p.x, height(p.x, p.y) + 0.31, p.y), 0.6, Collider::cuboid(1.0, 1.02, 1.015), 3.0, 0);
    }
    for (i, p) in BARREL_SPOTS.iter().enumerate() {
        place(ctx, format!("Lotus{i}"), &lotus, Vec3::new(p.x, height(p.x, p.y) + 0.4, p.y), 1.0, Collider::cylinder(0.345, 0.58), 4.0, 0);
    }
    place(ctx, "Chest".into(), &casket, Vec3::new(LEDGE.x, 3.25, LEDGE.y), 0.5, Collider::cuboid(1.0, 1.02, 1.015), 3.0, chest_gold);

    // Runestones: the prototype's murals (js/spellbook.js `makeMural`), solid slabs facing the common. This is the
    // gameplay half (the `Runestone(i)` aim target and its collider); the carved mural and its hidden text are drawn
    // by `yard.rs`, merged with the rest of the practice yard.
    for (i, tf) in runestones().into_iter().enumerate() {
        ctx.commands.spawn((
            Name::new(format!("Runestone{i}")),
            Runestone(i),
            tf,
            RigidBody::Static,
            Collider::cuboid(2.4, 2.8, 0.45),
            crate::Ground,
        ));
    }
}

/// js/spellbook.js mural positions (x, z): each a 2.4 x 2.8 x 0.45 m slab centred 1.4 m up, facing the common.
pub const RUNESTONES: [(f32, f32); 3] = [(5.5, -8.5), (-9.5, 3.0), (2.5, 10.5)];

/// The runestone slabs' transforms (js/spellbook.js `slab.lookAt(0, 1.4, 0)`: +Z faces the common).
pub fn runestones() -> [Transform; 3] {
    RUNESTONES.map(|(x, z)| Transform::from_xyz(x, 1.4, z).with_rotation(facing_origin(x, z)))
}

#[allow(clippy::type_complexity)]
fn reset_meadow(
    mut commands: Commands,
    mut reset: MessageReader<ResetMeadow>,
    mut props: Query<(Entity, &Home, &mut Transform, &mut Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity), With<Prop>>,
    mut rig: Query<&mut Transform, (With<XrRig>, Without<Prop>)>,
) {
    if reset.read().count() == 0 {
        return;
    }
    for (e, home, mut tf, mut pos, mut rot, mut lin, mut ang) in &mut props {
        commands.entity(e).insert((Mass(home.1), Restitution::new(0.15)));
        *tf = home.0;
        pos.0 = home.0.translation;
        rot.0 = home.0.rotation;
        lin.0 = Vec3::ZERO;
        ang.0 = Vec3::ZERO;
    }
    for mut t in &mut rig {
        t.translation = SPAWN.with_y(height(SPAWN.x, SPAWN.z));
        t.rotation = Quat::IDENTITY;
    }
}
