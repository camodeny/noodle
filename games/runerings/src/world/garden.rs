//! The training garden round the spawn point: the reference area for the port.
//!
//! What the player sees first in the prototype: the inlaid compass floor underfoot, a golden meadow of painted
//! grass clumps, bellflowers and glowing mushrooms, the warm stone path to the wishing tree, the broken sandstone
//! path and split-rail fence on the brow of the hill, the painted cottages, the lantern house (ledge) and the
//! gates of the four causeways. Props (owls, chests, crocks) are gameplay and live in `props.rs`.
//!
//! How it is built (the pattern for every area):
//! - static pieces go into merged meshes: ornaments via [`Ornaments`] (one mesh per look), garden.glb models via
//!   `forge::scenery::bake_models` (one mesh for all cottages, one for all gates);
//! - the meadow is `forge::scenery::Foliage`: 27,000 cards baked into ground chunks that sway in the paint
//!   material's vertex shader (no per-clump entity or CPU work);
//! - lantern glows go into the shared [`LanternLights`] (one glow field for the whole world);
//! - colliders stay on their own entities (the ledge), never on merged or swaying meshes.
//!
//! Sources: js/vegetation.js (path, compass, meadow, flowers, mushrooms, sandstone path, fence), js/orchard.js
//! `gardenCottage` and its six placements, js/glades.js gate placements, js/solids.js the ledge house.

use super::ornament::Shape;
use super::{LEDGE, LanternLights, Ornaments, WorldCtx, glades, height, on_garden_path, path_x};
use crate::Ground;
use crate::fx::rand_range;
use forge::bevy::asset::RenderAssetUsages;
use forge::bevy::light::{NotShadowCaster, NotShadowReceiver};
use forge::bevy::mesh::{Indices, PrimitiveTopology};
use forge::prelude::*;
use forge::scenery::{Flex, Foliage, PaintMaterial, Sway, bake_models};
use std::f32::consts::{PI, TAU};

pub fn plugin(_app: &mut App) {}

/// js/orchard.js cottage placements (x, z, scale). Each faces the common: yaw = atan2(-x, -z) * 0.7.
pub const COTTAGES: [(f32, f32, f32); 6] =
    [(-6.4, -17.0, 0.8), (-9.1, -18.9, 1.27), (12.12, -18.1, 0.85), (-13.0, 4.0, 1.12), (4.0, 14.0, 1.4), (-3.0, 16.0, 0.89)];

/// A cottage's transform (the model's origin is its ground point).
pub fn cottage_transform(x: f32, z: f32, s: f32) -> Transform {
    Transform::from_xyz(x, height(x, z), z).with_rotation(Quat::from_rotation_y((-x).atan2(-z) * 0.7)).with_scale(Vec3::splat(s))
}

/// Chimney tops of the garden cottages (for smoke: spirits.rs), js/orchard.js `chimneys`.
pub fn chimneys() -> Vec<Vec3> {
    COTTAGES.iter().map(|&(x, z, s)| cottage_transform(x, z, s).transform_point(Vec3::new(-0.73, 2.98, -0.23))).collect()
}

pub fn spawn(ctx: &mut WorldCtx, lights: &mut LanternLights) {
    let mut o = Ornaments::new(0.0);
    stone_path(&mut o);
    flowers(&mut o);
    mushrooms(&mut o, lights);
    brow_path_and_fence(&mut o);
    compass_floor(ctx);
    meadow(ctx);
    buildings(ctx, lights);
    ledge_house(ctx, &mut o);
    o.bake(ctx, "Garden", None);
}

fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// A trail of warm stones winding towards the door in the wishing tree.
fn stone_path(o: &mut Ornaments) {
    for i in 0..27 {
        let fi = i as f32;
        let z = -3.3 - fi * 0.66;
        let x = path_x(z) + (fi * 4.0).sin() * 0.32;
        o.add(
            Shape::Ball,
            if i % 2 == 1 { 0x887b66 } else { 0xa4927c },
            v3(x, height(x, z) - 0.07, z),
            v3(rand_range(0.58, 0.83), 0.122, rand_range(0.31, 0.43)),
            v3(0.0, fi.cos() * 0.32, 0.0),
            false,
        );
    }
}

/// Keep flowers and mushrooms off the causeways, the puzzle lane and the stone path.
fn clear_of_paths(x: f32, z: f32) -> bool {
    !(on_garden_path(x, z) || (x > 6.7 && x < 16.5 && z.abs() < 2.0) || (z < 0.0 && (x - path_x(z)).abs() < 1.1))
}

/// Bellflowers: clusters of four stems with scalloped corollas.
fn flowers(o: &mut Ornaments) {
    let colors = [0xffcd62, 0xef552f, 0xfffbee, 0xa694ed, 0xffeac4];
    for i in 0..560 {
        let a = i as f32 * 2.4;
        let r = rand_range(3.2, 22.0);
        let (x, z) = (a.cos() * r, a.sin() * r);
        if !clear_of_paths(x, z) {
            continue;
        }
        let c = colors[i % 5];
        for _ in 0..4 {
            let u = x + rand_range(-0.42, 0.42);
            let v = z + rand_range(-0.42, 0.42);
            let y = height(u, v);
            let h = rand_range(0.24, 0.53);
            o.add(Shape::Stem, 0x627532, v3(u, y + h * 0.5, v), v3(0.009, h, 0.009), Vec3::ZERO, false);
            o.add(Shape::Bloom, c, v3(u, y + h, v), v3(0.078, 0.061, 0.078), v3(0.69, 0.0, rand_range(-0.6, 0.6)), true);
        }
    }
}

/// Small clusters of luminous mushrooms.
fn mushrooms(o: &mut Ornaments, lights: &mut LanternLights) {
    for i in 0..55 {
        let a = i as f32 * 2.4;
        let r = rand_range(5.0, 21.0);
        let (x, z) = (r * a.cos(), r * a.sin());
        if !clear_of_paths(x, z) {
            continue;
        }
        for j in 0..3 {
            let u = x + rand_range(-0.39, 0.39);
            let v = z + rand_range(-0.39, 0.39);
            let y = height(u, v);
            let s = rand_range(0.35, 1.1);
            o.add(Shape::Post, 0xffdbb7, v3(u, y + s * 0.23, v), v3(0.069 * s, 0.46 * s, 0.069 * s), Vec3::ZERO, false);
            o.add(
                Shape::Ball,
                if i % 2 == 1 { 0xd26437 } else { 0xd3ab70 },
                v3(u, y + s * 0.43, v),
                v3(0.148 * s, 0.091 * s, 0.148 * s),
                v3(0.0, 0.0, 0.12),
                true,
            );
            if j == 0 {
                lights.0.push(v3(u, y + s * 0.4, v));
            }
        }
    }
}

/// Broken sandstone path and a split-rail fence along the brow of the hill.
fn brow_path_and_fence(o: &mut Ornaments) {
    for i in 0..11 {
        let fi = i as f32;
        let z = -10.9 - fi * 0.55;
        let x = 11.8 + 0.51 * z.cos();
        o.add(
            Shape::Pearl,
            if i % 2 == 1 { 0x827969 } else { 0x93826a },
            v3(x, height(x, z) - 0.09, z),
            v3(0.54, 0.16, 0.36),
            v3(0.045, fi * 0.35, -0.02),
            false,
        );
    }
    for i in 0..6 {
        let fi = i as f32;
        let x = 13.45 + fi * 0.86;
        let z = -18.35 + fi * 0.56;
        let y = height(x, z);
        o.add(Shape::Brick, 0x745139, v3(x, y + 0.32, z), v3(0.112, 0.82, 0.116), v3(0.0, -0.58, 0.06 * fi.cos()), false);
        if i == 0 {
            continue;
        }
        let prev = height(x - 0.86, z - 0.56);
        for h in [0.24, 0.54] {
            o.add(
                Shape::Brick,
                0x906342,
                v3(x - 0.43, (y + prev) * 0.5 + h, z - 0.28),
                v3(1.12, 0.09, 0.078),
                v3(0.0, -0.58, (y - prev).atan()),
                false,
            );
        }
    }
}

/// The inlaid compass floor: a painted disc (radius 2.9 m, 96 segments), unlit, just above the ground.
fn compass_floor(ctx: &mut WorldCtx) {
    let (r, n) = (2.9f32, 96u32);
    let mut pos = vec![[0.0, 0.009, 0.0]];
    let mut uv = vec![[0.5, 0.5]];
    let mut idx = vec![];
    for i in 0..=n {
        let a = i as f32 / n as f32 * TAU;
        let (x, y) = (a.cos() * r, a.sin() * r);
        // three.js CircleGeometry in XY, turned flat by rotation.x = -PI/2: local y becomes -z.
        pos.push([x, 0.009, -y]);
        uv.push([(x / r + 1.0) / 2.0, 1.0 - (y / r + 1.0) / 2.0]);
        if i > 0 {
            idx.extend_from_slice(&[0, i, i + 1]);
        }
    }
    let count = pos.len();
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; count])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx));
    let tex = ctx.textures.load(&ctx.assets, "textures/compass.png", false);
    let mat = ctx.paints.add(PaintMaterial::unlit().with_texture(tex));
    ctx.commands.spawn((Name::new("CompassFloor"), Mesh3d(ctx.meshes.add(mesh)), MeshMaterial3d(mat), NotShadowCaster, NotShadowReceiver));
}

/// js/vegetation.js meadow: 27,000 painted grass clumps (the headset count), each a 0.61 x 0.38 m card with nine
/// curved blades painted on it, unlit, tinted gold to green, swaying in the shared wind.
fn meadow(ctx: &mut WorldCtx) {
    // PlaneGeometry(0.61, 0.38, 1, 2).translate(0, 0.19, 0): two columns, three rows, facing +z.
    let (w, h) = (0.61f32, 0.38f32);
    let mut pos = vec![];
    let mut uv = vec![];
    for iy in 0..3 {
        for ix in 0..2 {
            pos.push([(ix as f32 - 0.5) * w, h - iy as f32 * h / 2.0, 0.0]);
            uv.push([ix as f32, iy as f32 / 2.0]);
        }
    }
    let mut idx = vec![];
    for iy in 0..2u32 {
        let (a, b, c, d) = (2 * iy, 2 * (iy + 1), 1 + 2 * (iy + 1), 1 + 2 * iy);
        idx.extend_from_slice(&[a, b, d, b, c, d]);
    }
    let card = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; 6])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx));

    let gold = super::hex(0xffdc67).to_srgba();
    let green = super::hex(0x77aa45).to_srgba();
    // 24 m chunks: the meadow (radius 23 m) is a 2 x 2 block round the spawn point, 3 chunks in view per eye.
    let mut f = Foliage::new(24.0);
    for i in 0..27_000 {
        let angle = i as f32 * 2.4;
        let r = rand_range(2.8, 23.0);
        let (x, z) = (angle.sin() * r, angle.cos() * r);
        let k = 0.5 + 0.25 * (z * 0.7 + x * 0.93).cos() + 0.25 * (x * 0.63 - z * 0.4).sin();
        let lane = (x > 6.9 && x < 16.3 && z.abs() < 1.62) || on_garden_path(x, z);
        let trail = (x - (11.8 + 0.51 * z.cos())).abs() < 0.53 && z < -10.0 && z > -18.0;
        let s = if lane || trail {
            0.01
        } else {
            rand_range(0.46, 1.28) * if z < 0.0 && (x - path_x(z)).abs() < 0.85 { 0.16 } else { 1.0 }
        };
        let m = rand_range(0.55, 1.0);
        let color = Color::srgb(
            (gold.red + (green.red - gold.red) * k) * m,
            (gold.green + (green.green - gold.green) * k) * m,
            (gold.blue + (green.blue - gold.blue) * k) * m,
        );
        if s < 0.02 {
            // three.js kept these as invisible specks; skip them.
            continue;
        }
        let t = Transform::from_xyz(x, height(x, z) - 0.03, z).with_rotation(Quat::from_rotation_y(angle * 3.7)).with_scale(Vec3::splat(s));
        f.add(&card, t, color, Flex::HEIGHT_SQUARED, 0.0);
    }
    let tex = ctx.textures.load(&ctx.assets, "textures/meadow_clump.png", false);
    let mat = ctx.paints.add(PaintMaterial::unlit().with_texture(tex).cutout(0.38).swaying(Sway::MEADOW));
    f.spawn(&mut ctx.commands, &mut ctx.meshes, mat, "Meadow");
}

/// The painted cottages (js/orchard.js) and the causeway gates (js/glades.js), garden.glb models with baked
/// vertex lighting, unlit. Cottages cast shadows; gates did not.
fn buildings(ctx: &mut WorldCtx, lights: &mut LanternLights) {
    let cottage = ctx.model("Cottage");
    let mut placements = vec![];
    for &(x, z, s) in &COTTAGES {
        let t = cottage_transform(x, z, s);
        for wx in [-0.899, 0.899] {
            lights.0.push(t.transform_point(Vec3::new(wx, 0.93, 1.12)));
        }
        placements.push((cottage.clone(), t, Color::WHITE));
    }
    let mesh = bake_models(&ctx.meshes, &placements);
    let unlit = ctx.mats.unlit.clone();
    ctx.commands.spawn((Name::new("Cottages"), Mesh3d(ctx.meshes.add(mesh)), MeshMaterial3d(unlit.clone()), NotShadowReceiver));
    // Cottage colliders: the prototype's cottages were sky blockers only (no physics); none here either.

    let threshold = ctx.model("Threshold");
    let mut gates = vec![];
    for g in glades() {
        for v in [14.0, 26.0] {
            let p = g.centre - g.dir * v;
            gates.push((threshold.clone(), Transform::from_xyz(p.x, height(p.x, p.y), p.y).with_rotation(Quat::from_rotation_y(-g.angle)), Color::WHITE));
        }
    }
    let mesh = bake_models(&ctx.meshes, &gates);
    ctx.commands.spawn((Name::new("Gates"), Mesh3d(ctx.meshes.add(mesh)), MeshMaterial3d(unlit), NotShadowCaster, NotShadowReceiver));
}

/// js/solids.js: the lantern house the chest sits on. A 3 m cube with a painted facade on its four sides, a flat
/// roof and cornice; solid (you can climb it).
fn ledge_house(ctx: &mut WorldCtx, o: &mut Ornaments) {
    let c = Vec3::new(LEDGE.x, 1.5, LEDGE.y);
    let half = 1.5;
    let (mut pos, mut nor, mut uv, mut idx) = (vec![], vec![], vec![], vec![]);
    for k in 0..4 {
        let yaw = k as f32 * PI / 2.0;
        let rot = Quat::from_rotation_y(yaw);
        let n = rot * Vec3::Z;
        let right = rot * Vec3::X;
        let base = pos.len() as u32;
        for (u, v) in [(0.0f32, 0.0f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let p = n * half + right * (u - 0.5) * 3.0 + Vec3::Y * (0.5 - v) * 3.0;
            pos.push(p.to_array());
            nor.push(n.to_array());
            uv.push([u, v]);
        }
        idx.extend_from_slice(&[base, base + 3, base + 1, base + 1, base + 3, base + 2]);
    }
    let walls = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx));
    let tex = ctx.textures.load(&ctx.assets, "textures/facade.png", false);
    let mat = ctx.paints.add(PaintMaterial::unlit().with_texture(tex));
    ctx.commands.spawn((
        Name::new("LedgeHouse"),
        Mesh3d(ctx.meshes.add(walls)),
        MeshMaterial3d(mat),
        Transform::from_translation(c),
        NotShadowReceiver,
        RigidBody::Static,
        Collider::cuboid(3.0, 3.0, 3.0),
        Ground,
    ));
    // Flat roof and cornice: three.js toon(0x864430) faces of the same box.
    o.add(Shape::Brick, 0x864430, c + Vec3::Y * (half - 0.005), v3(3.0, 0.01, 3.0), Vec3::ZERO, false);
    o.add(Shape::Brick, 0x864430, c + Vec3::Y * 1.38, v3(3.24, 0.22, 3.24), Vec3::ZERO, false);
}
