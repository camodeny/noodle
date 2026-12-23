//! The walking surface, ported exactly from js/terrain.js: a floating garden sloping onto a walkable sea of mist,
//! with four raised causeways to the outer gardens and Windseed Ridge to the north-east. Gameplay, physics, the
//! ground mesh and every area's placement use the same one-metre height grid, as the prototype did.

use super::{RIDGE, WorldCtx, glades, hex};
use crate::Ground;
use forge::bevy::asset::RenderAssetUsages;
use forge::bevy::light::NotShadowCaster;
use forge::bevy::mesh::{Indices, PrimitiveTopology};
use forge::prelude::*;
use forge::scenery::PaintMaterial;
use std::sync::OnceLock;

/// Half the side of the terrain grid (metres); samples every metre from -100 to 100.
pub const HALF: i32 = 100;
const SIDE: usize = (2 * HALF + 1) as usize;

/// three.js `smoothGarden`: smoothstep from a to b.
pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// js/terrain.js `gardenHeight`, the analytic surface.
pub fn garden_height(x: f32, z: f32) -> f32 {
    let r = (x * x + z * z).sqrt() + 1.6 * (x * 0.34).sin() * (z * 0.45).sin();
    let hills = (x * 0.37 + z * 0.19).sin() * 0.45 + (z * 0.46).cos() * 0.48;
    let mut height = smooth(13.0, 21.0, r) * hills - 4.8 * smooth(23.0, 34.0, r);
    if r < 17.0 {
        return height;
    }
    for site in glades() {
        let (dx, dz) = (site.dir.x, site.dir.y);
        let along = x * dx + z * dz;
        if along < 16.0 {
            continue;
        }
        let distance = (x - site.centre.x).hypot(z - site.centre.y);
        let bank = smooth(6.0, 19.0, distance);
        let garden = 1.1 - bank * 5.9 + bank * (1.0 - bank) * hills * 4.0;
        let across = (x * dz - z * dx).abs();
        let route = smooth(2.0, 7.0, across);
        let trail = (0.15 + 0.75 * smooth(22.0, 41.0, along)) * (1.0 - route) - 4.8 * route;
        height = height.max(garden);
        if along < 46.0 {
            height += (trail - height).max(0.0) * smooth(17.0, 21.0, along);
        }
    }
    let u = x - RIDGE.x;
    let v = z - RIDGE.y;
    let crest = (u * 0.88).hypot(v + 3.0);
    let slope = 8.0 - 0.036 * v - 0.085 * u + 0.24 * (0.38 * u - 0.23 * v).sin() + 0.17 * (0.71 * v + 0.26 * u).sin();
    let t = smooth(9.0, 25.0, crest);
    height.max(slope + (-5.8 - slope) * t)
}

fn grid() -> &'static [f32] {
    static GRID: OnceLock<Vec<f32>> = OnceLock::new();
    GRID.get_or_init(|| {
        let mut g = vec![0.0; SIDE * SIDE];
        for z in -HALF..=HALF {
            for x in -HALF..=HALF {
                g[((z + HALF) as usize) * SIDE + (x + HALF) as usize] = garden_height(x as f32, z as f32);
            }
        }
        g
    })
}

/// js/terrain.js `terrainH`: the cached grid at whole metres, the analytic surface elsewhere.
pub fn terrain_h(x: i32, z: i32) -> f32 {
    if x.abs() <= HALF && z.abs() <= HALF {
        grid()[((z + HALF) as usize) * SIDE + (x + HALF) as usize]
    } else {
        garden_height(x as f32, z as f32)
    }
}

/// Ground height under (x, z): js/terrain.js `surfaceHeight`, the grid's triangles, exactly what the ground mesh
/// shows and the player walks on. Use this for placing anything on the ground.
pub fn height(x: f32, z: f32) -> f32 {
    let (a, b) = (x.floor(), z.floor());
    let (u, v) = (x - a, z - b);
    let (a, b) = (a as i32, b as i32);
    let left = terrain_h(a + 1, b);
    let right = terrain_h(a, b + 1);
    if u + v <= 1.0 {
        terrain_h(a, b) * (1.0 - u - v) + left * u + right * v
    } else {
        terrain_h(a + 1, b + 1) * (u + v - 1.0) + left * (1.0 - v) + right * (1.0 - u)
    }
}

/// The ground: a 200 m grid at 1 m, vertex-painted sun/shade patches fading into mist blue below the rim,
/// with the meadow brush texture tiled 44 times (Lambert, receives shadows), and a matching collider.
pub fn spawn(ctx: &mut WorldCtx) {
    let n = SIDE;
    let mut pos = Vec::with_capacity(n * n);
    let mut uv = Vec::with_capacity(n * n);
    let mut col = Vec::with_capacity(n * n);
    let sun = hex(0xfff6b2).to_srgba();
    let shade = hex(0x84b0c9).to_srgba();
    let mist = hex(0xbcd8ee).to_srgba();
    let lerp = |a: Srgba, b: Srgba, k: f32| Srgba::rgb(a.red + (b.red - a.red) * k, a.green + (b.green - a.green) * k, a.blue + (b.blue - a.blue) * k);
    for iz in 0..n {
        for ix in 0..n {
            let (x, z) = (ix as i32 - HALF, iz as i32 - HALF);
            let y = terrain_h(x, z);
            pos.push([x as f32, y, z as f32]);
            uv.push([ix as f32 / (n - 1) as f32, iz as f32 / (n - 1) as f32]);
            let (xf, zf) = (x as f32, z as f32);
            let k = 0.45 + 0.22 * (xf * 0.46 + zf * 0.5).sin() + 0.22 * (xf * 0.24 - zf * 0.78).sin();
            let c = lerp(lerp(sun, shade, k), mist, super::smooth(1.6, 4.6, -y));
            col.push(Color::Srgba(c).to_linear().to_f32_array());
        }
    }
    let mut idx = Vec::with_capacity((n - 1) * (n - 1) * 6);
    for iz in 0..n - 1 {
        for ix in 0..n - 1 {
            let a = (iz * n + ix) as u32;
            let b = a + 1;
            let c = a + n as u32;
            let d = c + 1;
            // Same split as `height`: (x,z) (x+1,z) (x,z+1), then (x+1,z+1) (x,z+1) (x+1,z). Counter-clockwise
            // seen from above.
            idx.extend_from_slice(&[a, c, b, d, b, c]);
        }
    }
    // Smooth normals: the area-weighted average of the faces round each vertex (three.js computeVertexNormals).
    let mut nor = vec![Vec3::ZERO; n * n];
    for t in idx.chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from_array(pos[i as usize]));
        let f = (b - a).cross(c - a);
        for &i in t {
            nor[i as usize] += f;
        }
    }
    let nor: Vec<[f32; 3]> = nor.into_iter().map(|v| v.normalize_or(Vec3::Y).to_array()).collect();
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
        .with_inserted_indices(Indices::U32(idx));
    let brush = ctx.textures.load(&ctx.assets, "textures/meadow.jpg", true);
    let material = ctx.paints.add(PaintMaterial { uv_scale: Vec2::splat(44.0), ..PaintMaterial::lambert().with_texture(brush) });
    // A triangle mesh, not a heightfield: avian's sphere-vs-heightfield test (the hands' near-grab probe runs it
    // every frame) cost 3.5 ms a frame on this 200 x 200 grid; the trimesh's BVH answers in microseconds.
    let collider = Collider::trimesh_from_mesh(&mesh).expect("ground collider");
    ctx.commands.spawn((
        Name::new("Ground"),
        Mesh3d(ctx.meshes.add(mesh)),
        MeshMaterial3d(material),
        RigidBody::Static,
        collider,
        Ground,
        // three.js: the ground receives shadows but casts none (the sun never grazes it steeply enough to matter).
        NotShadowCaster,
    ));
}
