//! Bake static scenery into one mesh: fewer entities to cull, extract and batch, and one draw per merged mesh
//! instead of one per (mesh, material) bin plus one per 23 instances. Merge only what never moves (or moves as a
//! whole), and keep colliders on their own entities: this only builds a `Mesh`.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;

/// One piece of a merged mesh.
pub struct MergePart<'a> {
    /// Triangle-list mesh with positions (normals, UVs and colours are used when present).
    pub mesh: &'a Mesh,
    /// Where the part sits in the merged mesh's space (non-uniform scale is fine: normals use the inverse transpose).
    pub transform: Transform,
    /// Multiplies the part's own vertex colours (white if it has none) into the merged vertex colour. With a white
    /// material the part shows exactly this colour, as it would with its own material of that colour.
    pub color: Color,
}

impl<'a> MergePart<'a> {
    pub fn new(mesh: &'a Mesh, transform: Transform, color: Color) -> Self {
        Self { mesh, transform, color }
    }
}

/// Bake `parts` into one triangle-list mesh with POSITION, NORMAL and COLOR (u32 indices), plus UV_0 if every part
/// has UVs and TANGENT (paint sway data, see `paint::sway_data`) if every part has it.
pub fn merge_meshes(parts: &[MergePart]) -> Mesh {
    let all = |a| parts.iter().all(|p| p.mesh.attribute(a).is_some());
    let keep_uv = !parts.is_empty() && all(Mesh::ATTRIBUTE_UV_0);
    let keep_tangent = !parts.is_empty() && all(Mesh::ATTRIBUTE_TANGENT);
    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut nor: Vec<[f32; 3]> = Vec::new();
    let mut col: Vec<[f32; 4]> = Vec::new();
    let mut uv: Vec<[f32; 2]> = Vec::new();
    let mut tan: Vec<[f32; 4]> = Vec::new();
    let mut idx: Vec<u32> = Vec::new();
    for part in parts {
        assert_eq!(part.mesh.primitive_topology(), PrimitiveTopology::TriangleList, "merge_meshes needs triangle lists");
        let Some(VertexAttributeValues::Float32x3(p)) = part.mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
            continue;
        };
        let n = match part.mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(n)) => Some(n),
            _ => None,
        };
        let own_colors = part.mesh.attribute(Mesh::ATTRIBUTE_COLOR).map(colors_rgba);
        let m = part.transform.to_matrix();
        let normal_m = Mat3::from_mat4(m).inverse().transpose();
        let c = Vec4::from(part.color.to_linear().to_f32_array());
        let base = pos.len() as u32;
        for (i, v) in p.iter().enumerate() {
            pos.push(m.transform_point3(Vec3::from_array(*v)).to_array());
            let nv = n.map(|n| (normal_m * Vec3::from_array(n[i])).normalize_or_zero()).unwrap_or(Vec3::Y);
            nor.push(nv.to_array());
            let own = own_colors.as_ref().map(|o| Vec4::from(o[i])).unwrap_or(Vec4::ONE);
            col.push((c * own).to_array());
        }
        if keep_uv && let Some(VertexAttributeValues::Float32x2(u)) = part.mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
            uv.extend_from_slice(u);
        }
        if keep_tangent && let Some(VertexAttributeValues::Float32x4(t)) = part.mesh.attribute(Mesh::ATTRIBUTE_TANGENT) {
            tan.extend_from_slice(t);
        }
        match part.mesh.indices() {
            Some(ix) => idx.extend(ix.iter().map(|i| base + i as u32)),
            None => idx.extend(base..base + p.len() as u32),
        }
    }
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
        .with_inserted_indices(Indices::U32(idx));
    if keep_uv {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
    }
    if keep_tangent {
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tan);
    }
    mesh
}

/// A mesh's vertex colours as linear RGBA floats, whatever their storage.
pub fn colors_rgba(values: &VertexAttributeValues) -> Vec<[f32; 4]> {
    match values {
        VertexAttributeValues::Float32x4(v) => v.clone(),
        VertexAttributeValues::Float32x3(v) => v.iter().map(|c| [c[0], c[1], c[2], 1.0]).collect(),
        VertexAttributeValues::Unorm16x4(v) => v.iter().map(|c| c.map(|x| x as f32 / 65535.0)).collect(),
        VertexAttributeValues::Unorm8x4(v) => v.iter().map(|c| c.map(|x| x as f32 / 255.0)).collect(),
        _ => Vec::new(),
    }
}
