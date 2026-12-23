//! "Thousands of small things that sway": grass clumps, flowers, leaves, petals, seed heads.
//!
//! three.js drew these as an `InstancedMesh` (one draw for 27,000 clumps). On Bevy/WebGL2 instancing splits every
//! 23 instances, and entities cost CPU each, so here every copy is baked into the vertices of a few big meshes,
//! one per square chunk of the ground (so chunks outside the view are culled), and moved in the vertex shader of a
//! swaying [`PaintMaterial`](super::PaintMaterial) (see [`Sway`](super::Sway)). No per-blade CPU work, ever.
//!
//! ```ignore
//! let mut f = Foliage::new(24.0);
//! for clump in clumps { f.add(&card, clump.transform, clump.color, Flex::HEIGHT_SQUARED, 0.0); }
//! f.spawn(&mut commands, &mut meshes, material, "Meadow");
//! ```
//!
//! Chunk size trade-off (measured with the old meadow: 10 m chunks = 22 draws per eye, 20 m = 10, 40 m = 4): bigger
//! chunks mean fewer draws but more off-screen triangles. 20-25 m suits a 50 m wide meadow.

use super::paint::sway_data;
use super::merge::colors_rgba;
use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use std::collections::BTreeMap;

/// How far each vertex of a copy moves per unit of wind bend.
#[derive(Clone, Copy, Debug)]
pub enum Flex {
    /// Doesn't move (a stem base, a rock under the grass).
    Rigid,
    /// `local_y^2 * scale_y * k`: the three.js meadow rule (k = 1). Roots stay put, tips swing.
    HeightSquared(f32),
    /// The same amount for every vertex (petals, leaves that flutter as a whole).
    Uniform(f32),
}

impl Flex {
    pub const HEIGHT_SQUARED: Flex = Flex::HeightSquared(1.0);
    fn at(self, local: Vec3, scale: Vec3) -> f32 {
        match self {
            Flex::Rigid => 0.0,
            Flex::HeightSquared(k) => local.y * local.y * scale.y * k,
            Flex::Uniform(k) => k,
        }
    }
}

/// Foliage being baked, bucketed into square chunks by root position.
pub struct Foliage {
    chunk: f32,
    chunks: BTreeMap<(i32, i32), FoliageChunk>,
}

/// One chunk's vertex data. Use [`Foliage::chunk_at`] to write procedural blades straight into it.
#[derive(Default)]
pub struct FoliageChunk {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    uv: Vec<[f32; 2]>,
    sway: Vec<[f32; 4]>,
    idx: Vec<u32>,
    copies: usize,
}

impl FoliageChunk {
    /// Add a vertex (world position, normal, linear colour, uv, sway root, flex, phase); returns its index.
    #[allow(clippy::too_many_arguments)]
    pub fn vert(&mut self, p: Vec3, n: Vec3, color: LinearRgba, uv: Vec2, root: Vec2, flex: f32, phase: f32) -> u32 {
        self.pos.push(p.to_array());
        self.nor.push(n.to_array());
        self.col.push(color.to_f32_array());
        self.uv.push(uv.to_array());
        self.sway.push(sway_data(root, flex, phase));
        (self.pos.len() - 1) as u32
    }
    pub fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.idx.extend_from_slice(&[a, b, c]);
    }
    /// Count one more object (for the log line only).
    pub fn count(&mut self) {
        self.copies += 1;
    }
    pub fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }

    fn into_mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.nor)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.col)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
            .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, self.sway)
            .with_inserted_indices(Indices::U32(self.idx))
    }
}

impl Foliage {
    /// `chunk`: side of the square chunks in metres (one mesh, one draw per eye, per chunk in view).
    pub fn new(chunk: f32) -> Self {
        Self { chunk, chunks: BTreeMap::new() }
    }

    /// The chunk that owns objects rooted at `root` (world x, z).
    pub fn chunk_at(&mut self, root: Vec2) -> &mut FoliageChunk {
        let key = ((root.x / self.chunk).floor() as i32, (root.y / self.chunk).floor() as i32);
        self.chunks.entry(key).or_default()
    }

    /// Bake one copy of `mesh` (local space, root at the origin, y up) placed by `transform` and tinted by `color`
    /// (multiplied with the mesh's own vertex colours). `flex` sets how it bends, `phase` offsets its wind time.
    pub fn add(&mut self, mesh: &Mesh, transform: Transform, color: Color, flex: Flex, phase: f32) {
        let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return };
        let n = match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(n)) => Some(n),
            _ => None,
        };
        let uv = match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
            Some(VertexAttributeValues::Float32x2(u)) => Some(u),
            _ => None,
        };
        let own = mesh.attribute(Mesh::ATTRIBUTE_COLOR).map(colors_rgba);
        let root = transform.translation.xz();
        let m = transform.to_matrix();
        let nm = Mat3::from_mat4(m).inverse().transpose();
        let c = Vec4::from(color.to_linear().to_f32_array());
        let chunk = self.chunk_at(root);
        let base = chunk.pos.len() as u32;
        for (i, v) in p.iter().enumerate() {
            let local = Vec3::from_array(*v);
            let normal = n.map(|n| (nm * Vec3::from_array(n[i])).normalize_or_zero()).unwrap_or(Vec3::Y);
            let col = c * own.as_ref().map(|o| Vec4::from(o[i])).unwrap_or(Vec4::ONE);
            chunk.vert(
                m.transform_point3(local),
                normal,
                LinearRgba::from_f32_array(col.to_array()),
                uv.map(|u| Vec2::from_array(u[i])).unwrap_or_default(),
                root,
                flex.at(local, transform.scale),
                phase,
            );
        }
        match mesh.indices() {
            Some(ix) => chunk.idx.extend(ix.iter().map(|i| base + i as u32)),
            None => chunk.idx.extend(base..base + p.len() as u32),
        }
        chunk.copies += 1;
    }

    /// Objects baked so far.
    pub fn len(&self) -> usize {
        self.chunks.values().map(|c| c.copies).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The baked meshes, one per non-empty chunk.
    pub fn into_meshes(self) -> Vec<Mesh> {
        self.chunks.into_values().filter(|c| !c.is_empty()).map(FoliageChunk::into_mesh).collect()
    }

    /// Spawn one entity per chunk with `material` (a swaying paint material). Foliage casts no shadows (three.js
    /// foliage did not, and swaying shadows would need the sway in the shadow pass too). Returns the entities.
    pub fn spawn<M: Material>(
        self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        material: Handle<M>,
        name: &str,
    ) -> Vec<Entity> {
        let n = self.len();
        let out: Vec<Entity> = self
            .into_meshes()
            .into_iter()
            .map(|mesh| {
                commands
                    .spawn((Name::new(name.to_string()), Mesh3d(meshes.add(mesh)), MeshMaterial3d(material.clone()), NotShadowCaster))
                    .id()
            })
            .collect();
        info!("forge foliage: {name}: {n} objects in {} meshes", out.len());
        out
    }
}
