//! `*.scene.ron` levels: shapes, lights, physics and tags. They rebuild in place when the file changes.
//!
//! ```ron
//! (
//!   clear_color: (0.5, 0.7, 0.9), spawn: (0, 0, 1.5),
//!   entities: [
//!     (name: "sun", light: Sun(illuminance: 9000, shadows: true), rot: (-55, 35, 0)),
//!     (name: "floor", shape: Box((20, 0.2, 20)), pos: (0, -0.1, 0), color: (0.4, 0.4, 0.4), body: Static),
//!     (name: "crate", shape: Box((0.3, 0.3, 0.3)), pos: (0, 1, -1), body: Dynamic, grabbable: true),
//!   ],
//! )
//! ```

use crate::app::*;
use crate::math::*;
use crate::mesh::Mesh;
use crate::physics::*;
use crate::render::*;
use crate::ron::{self, Value};
use crate::shape::Shape;

fn floats<const N: usize>(v: &Value) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = v.at(i)?.num()?;
    }
    Some(out)
}
fn v3(v: &Value, key: &str) -> Option<Vec3> {
    v.get(key).and_then(floats::<3>).map(|[x, y, z]| vec3(x, y, z))
}
fn num(v: &Value, key: &str) -> Option<f32> {
    v.get(key).and_then(Value::num)
}
fn flag(v: &Value, key: &str) -> bool {
    v.get(key) == Some(&Value::Bool(true))
}

const KEYS: [&str; 17] = [
    "name", "tag", "shape", "light", "pos", "rot", "scale", "color", "emissive", "roughness", "metallic", "body", "mass",
    "grabbable", "clickable", "restitution", "friction",
];

/// Build a level from its text, replacing the one that was there.
pub fn build(engine: &mut Engine, src: &str) -> Result<usize, String> {
    let scene = ron::parse(src)?;
    let Some(Value::List(entities)) = scene.get("entities") else { return Err("a scene needs `entities: [..]`".into()) };
    // Check everything before touching the world, so a typo leaves the running level alone.
    for (i, e) in entities.iter().enumerate() {
        let name = e.get("name").and_then(Value::str).unwrap_or("unnamed");
        let Value::Node(_, fields) = e else { return Err(format!("entity {i} isn't a (..) block")) };
        for (k, _) in fields {
            let k = k.as_deref().unwrap_or("?");
            if !KEYS.contains(&k) {
                return Err(format!("entity {i} ({name}): unknown field `{k}`"));
            }
        }
        if let Some(s) = e.get("shape") {
            shape(s).ok_or_else(|| format!("entity {i} ({name}): can't read its shape"))?;
        }
    }

    let old: Vec<_> = engine.world.query::<(&FromScene,)>().map(|(e, _)| e).collect();
    old.into_iter().for_each(|e| engine.despawn(e));

    let mut env = Environment { shadows: false, sun_color: Vec3::ZERO, ..Default::default() };
    let ambient = num(&scene, "ambient").unwrap_or(300.0) / 300.0;
    if let Some(c) = v3(&scene, "clear_color") {
        env.sky = srgb(c.x, c.y, c.z) * ambient;
        let grey = env.sky.dot(Vec3::splat(1.0 / 3.0));
        env.ground = vec3(0.5, 0.46, 0.4) * grey;
    }
    if let Some(p) = v3(&scene, "spawn")
        && !engine.scene_placed
    {
        engine.input.rig.pos = p;
    }
    engine.scene_placed = true;

    for e in entities {
        let d = std::f32::consts::PI / 180.0;
        let r = v3(e, "rot").unwrap_or_default() * d;
        let t = Transform {
            pos: v3(e, "pos").unwrap_or_default(),
            rot: Quat::rot_x(r.x) * Quat::rot_y(r.y) * Quat::rot_z(r.z),
            scale: v3(e, "scale").unwrap_or(Vec3::ONE),
        };
        let c = v3(e, "color").unwrap_or(Vec3::splat(0.8));
        let mut mat = Material::rgb(c.x, c.y, c.z).metal(num(e, "metallic").unwrap_or(0.0), num(e, "roughness").unwrap_or(0.6));
        mat.emissive = v3(e, "emissive").unwrap_or_default();
        let kind = match e.get("body").map(Value::name) {
            Some("Dynamic") => Some(BodyKind::Dynamic),
            Some("Static") => Some(BodyKind::Static),
            Some("Kinematic") => Some(BodyKind::Kinematic),
            _ => None,
        };

        let id = engine.world.spawn((t, FromScene));
        if let Some((kind_of, dims)) = e.get("shape").and_then(shape) {
            let dims = dims * t.scale;
            let (mesh, size, collider) = match kind_of {
                Kind::Box => (engine.render.cube, dims, Shape::cuboid(dims)),
                Kind::Sphere => (engine.render.sphere, Vec3::splat(dims.x), Shape::Sphere(dims.x)),
                Kind::Cylinder => (engine.render.cylinder, vec3(dims.x, dims.y, dims.x), Shape::cylinder(dims.x, dims.y)),
                Kind::Capsule => {
                    (engine.capsule_mesh(dims.x, dims.y), Vec3::ONE, Shape::Capsule { half: dims.y * 0.5, radius: dims.x })
                }
            };
            // Buttons light up when pointed at, so they stay out of the merged scenery.
            let fixed = !matches!(kind, Some(BodyKind::Dynamic | BodyKind::Kinematic)) && !flag(e, "clickable");
            engine.world.insert(id, t.scaled(size));
            engine.world.insert(id, Model { fixed, ..Model::new(mesh, mat) });
            engine.render.rebake |= fixed;
            if let Some(kind) = kind {
                let mut b = Body::new(kind, collider);
                b.mass = num(e, "mass");
                b.friction = num(e, "friction").unwrap_or(b.friction);
                b.restitution = num(e, "restitution").unwrap_or(0.0);
                engine.attach_body(id, &b);
            }
        }
        if let Some(l) = e.get("light") {
            let col = l.get("color").and_then(floats::<3>).map_or(Vec3::ONE, |[r, g, b]| srgb(r, g, b));
            if l.name() == "Sun" {
                env.sun_dir = -t.forward();
                env.sun_color = vec3(1.0, 0.95, 0.86) * col * (num(l, "illuminance").unwrap_or(9000.0) / 9000.0 * 2.6);
                env.shadows = flag(l, "shadows");
            } else {
                let power = num(l, "intensity").unwrap_or(60000.0) / 60000.0 * 5.0;
                engine.world.insert(id, PointLight { color: col * power, range: num(l, "range").unwrap_or(20.0) });
            }
        }
        if let Some(tag) = e.get("tag").and_then(Value::str) {
            engine.world.insert(id, Tag(tag.to_string()));
        }
        if let Some(name) = e.get("name").and_then(Value::str) {
            engine.world.insert(id, Name(name.to_string()));
        }
        if flag(e, "grabbable") {
            engine.world.insert(id, Grabbable::default());
        }
        if flag(e, "clickable") {
            engine.world.insert(id, Clickable);
        }
    }
    engine.render.env = env;
    Ok(entities.len())
}

enum Kind {
    Box,
    Sphere,
    Capsule,
    Cylinder,
}

fn shape(s: &Value) -> Option<(Kind, Vec3)> {
    Some(match s.name() {
        "Box" => (Kind::Box, floats::<3>(s.at(0)?).map(|[x, y, z]| vec3(x, y, z))?),
        "Plane" => (Kind::Box, floats::<2>(s.at(0)?).map(|[x, z]| vec3(x, 0.01, z))?),
        "Sphere" => (Kind::Sphere, Vec3::splat(s.at(0)?.num()?)),
        "Capsule" => (Kind::Capsule, vec3(num(s, "radius")?, num(s, "length")?, 0.0)),
        "Cylinder" => (Kind::Cylinder, vec3(num(s, "radius")?, num(s, "height")?, 0.0)),
        _ => return None,
    })
}

impl Engine {
    /// One mesh per distinct capsule size.
    pub fn capsule_mesh(&mut self, radius: f32, length: f32) -> MeshId {
        let key = (radius.to_bits(), length.to_bits());
        if let Some((_, id)) = self.capsules.iter().find(|(k, _)| *k == key) {
            return *id;
        }
        let id = self.render.add_mesh(&Mesh::capsule(radius, length, 12));
        self.capsules.push((key, id));
        id
    }
}
