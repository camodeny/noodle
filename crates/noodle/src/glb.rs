//! Model files: glTF binaries (`.glb`), as a library of meshes to place, merge and paint.
//!
//! Read: triangles with positions, normals, vertex colours and texture coordinates in any storage the format allows,
//! node transforms and names, and base colours, which are baked into the vertex colours. Left out: images (load them
//! as textures), skins, animations, morph targets and compression.

use crate::math::*;
use crate::mesh::*;

/// What a file's vertex colours mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colors {
    /// Linear light, as the format says.
    Linear,
    /// Screen colours, as tools without colour management write them.
    Screen,
}

/// One placed object of a file.
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    /// Which of [`Models::meshes`] it shows.
    pub mesh: usize,
    /// Where its origin is, and where its axes point: any turn, stretch or skew.
    pub pos: Vec3,
    pub axes: [Vec3; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Models {
    /// Each in its own space, with its name in the file.
    pub meshes: Vec<(String, Mesh)>,
    pub nodes: Vec<Node>,
}

impl Models {
    pub fn read(file: &[u8], colors: Colors) -> Result<Models, String> {
        let word = |at: usize| file.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
        if file.get(..4) != Some(b"glTF") || word(4) != Some(2) {
            return Err("not a glTF 2 binary (.glb) file".into());
        }
        let json_len = word(12).unwrap_or(0);
        let text = file.get(20..20 + json_len).and_then(|b| std::str::from_utf8(b).ok()).ok_or("the file is cut short")?;
        let json = Json::parse(text)?;
        let bin = file.get(28 + json_len..).unwrap_or(&[]);
        if let Some(Json::List(l)) = json.get("extensionsRequired")
            && !l.is_empty()
        {
            return Err(format!("needs extensions this reader doesn't have: {l:?}"));
        }
        let mut out = Models::default();
        for (i, m) in json.list("meshes").iter().enumerate() {
            let mut mesh = Mesh::default();
            for p in m.list("primitives") {
                if p.num("mode").unwrap_or(4.0) == 4.0 {
                    let part = primitive(&json, bin, p, colors)?;
                    mesh.merge(&part, &Transform::default(), Vec3::ONE);
                }
            }
            out.meshes.push((m.str("name").map_or_else(|| format!("mesh {i}"), str::to_string), mesh));
        }
        // Without a scene, everything without a parent is one.
        let nodes = json.list("nodes");
        let scene = json.list("scenes").get(json.num("scene").unwrap_or(0.0) as usize);
        let roots: Vec<usize> = match scene {
            Some(s) => s.list("nodes").iter().filter_map(Json::index).collect(),
            None => (0..nodes.len()).filter(|i| !nodes.iter().any(|n| n.list("children").iter().any(|c| c.index() == Some(*i)))).collect(),
        };
        let mut todo: Vec<_> = roots.into_iter().map(|r| (r, Vec3::ZERO, [Vec3::X, Vec3::Y, Vec3::Z])).rev().collect();
        let mut seen = 0;
        while let Some((i, pos, axes)) = todo.pop() {
            seen += 1;
            let n = nodes.get(i).filter(|_| seen <= nodes.len()).ok_or("its nodes don't form a tree")?;
            let along = |v: Vec3| axes[0] * v.x + axes[1] * v.y + axes[2] * v.z;
            let (p, a) = placement(n);
            let (pos, axes) = (pos + along(p), a.map(along));
            if let Some(mesh) = n.get("mesh").and_then(Json::index).filter(|m| *m < out.meshes.len()) {
                let name = n.str("name").unwrap_or(&out.meshes[mesh].0).to_string();
                out.nodes.push(Node { name, mesh, pos, axes });
            }
            todo.extend(n.list("children").iter().rev().filter_map(Json::index).map(|c| (c, pos, axes)));
        }
        Ok(out)
    }

    /// A model in its own space, by the name of its mesh or of an object that shows it.
    pub fn get(&self, name: &str) -> Option<&Mesh> {
        let by_node = || self.nodes.iter().find(|n| n.name == name).map(|n| &self.meshes[n.mesh].1);
        self.meshes.iter().find(|m| m.0 == name).map(|m| &m.1).or_else(by_node)
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.meshes.iter().map(|m| &m.0[..])
    }
    /// Everything where the file puts it, as one mesh.
    pub fn scene(&self) -> Mesh {
        let mut out = Mesh::default();
        for n in &self.nodes {
            out.merge_axes(&self.meshes[n.mesh].1, n.pos, n.axes, Vec3::ONE);
        }
        out
    }
}

fn placement(n: &Json) -> (Vec3, [Vec3; 3]) {
    let nums = |key: &str| -> Option<Vec<f32>> { n.get(key).map(|_| n.list(key).iter().filter_map(Json::number).map(|v| v as f32).collect()) };
    let v3 = |v: &[f32]| vec3(v[0], v[1], v[2]);
    if let Some(m) = nums("matrix").filter(|m| m.len() == 16) {
        return (v3(&m[12..]), [v3(&m[0..]), v3(&m[4..]), v3(&m[8..])]);
    }
    let pos = nums("translation").filter(|v| v.len() == 3).map_or(Vec3::ZERO, |v| v3(&v));
    let scale = nums("scale").filter(|v| v.len() == 3).map_or(Vec3::ONE, |v| v3(&v));
    let rot = nums("rotation").filter(|v| v.len() == 4).map_or(Quat::IDENTITY, |v| Quat { x: v[0], y: v[1], z: v[2], w: v[3] });
    let r = Mat3::from_quat(rot.normalize());
    (pos, [r.x * scale.x, r.y * scale.y, r.z * scale.z])
}

/// Every number of an accessor, `width` to an element, as floats. Whole numbers marked as fractions become fractions.
fn numbers(json: &Json, bin: &[u8], index: usize) -> Result<(Vec<f64>, usize), String> {
    let broken = || format!("accessor {index} is broken");
    let a = json.list("accessors").get(index).ok_or_else(broken)?;
    let width = match a.str("type") {
        Some("SCALAR") => 1,
        Some("VEC2") => 2,
        Some("VEC3") => 3,
        Some("VEC4") => 4,
        _ => return Err(broken()),
    };
    if a.get("sparse").is_some() {
        return Err("sparse accessors aren't supported".into());
    }
    let count = a.num("count").ok_or_else(broken)? as usize;
    let kind = a.num("componentType").unwrap_or(0.0) as u32;
    let size = match kind {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return Err(broken()),
    };
    let view = a.get("bufferView").and_then(Json::index).and_then(|v| json.list("bufferViews").get(v)).ok_or_else(broken)?;
    let at = |j: &Json| j.num("byteOffset").unwrap_or(0.0) as usize;
    let start = at(view) + at(a);
    let stride = view.num("byteStride").map_or(size * width, |s| s as usize);
    let fraction = a.get("normalized") == Some(&Json::Bool(true));
    let mut out = Vec::with_capacity(count.min(bin.len()) * width);
    for i in 0..count {
        for c in 0..width {
            let o = start + i * stride + c * size;
            let b = bin.get(o..o + size).ok_or_else(broken)?;
            let (v, most) = match kind {
                5120 => (b[0] as i8 as f64, 127.0),
                5121 => (b[0] as f64, 255.0),
                5122 => (i16::from_le_bytes([b[0], b[1]]) as f64, 32767.0),
                5123 => (u16::from_le_bytes([b[0], b[1]]) as f64, 65535.0),
                5125 => (u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64, 1.0),
                _ => (f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64, 1.0),
            };
            out.push(if fraction { (v / most).max(-1.0) } else { v });
        }
    }
    Ok((out, width))
}

/// Linear light to a screen colour.
fn to_screen(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

fn primitive(json: &Json, bin: &[u8], p: &Json, colors: Colors) -> Result<Mesh, String> {
    let attribute = |name: &str| p.get("attributes").and_then(|a| a.get(name)).and_then(Json::index).map(|i| numbers(json, bin, i)).transpose();
    let (pos, _) = attribute("POSITION")?.ok_or("a mesh has no positions")?;
    let normals = attribute("NORMAL")?;
    let painted = attribute("COLOR_0")?;
    let uv = attribute("TEXCOORD_0")?;
    let n = pos.len() / 3;
    let v3 = |v: &[f64], i: usize| vec3(v[i * 3] as f32, v[i * 3 + 1] as f32, v[i * 3 + 2] as f32);

    let material = p.get("material").and_then(Json::index).and_then(|m| json.list("materials").get(m));
    let base: Vec<f32> = material
        .and_then(|m| m.get("pbrMetallicRoughness"))
        .map(|m| m.list("baseColorFactor").iter().filter_map(Json::number).map(|v| v as f32).collect())
        .unwrap_or_default();
    let base = if base.len() == 4 { [to_screen(base[0]), to_screen(base[1]), to_screen(base[2]), base[3]] } else { [1.0; 4] };

    let mut m = Mesh::default();
    for i in 0..n {
        let normal = normals.as_ref().filter(|(v, _)| v.len() >= (i + 1) * 3).map_or(Vec3::Y, |(v, _)| v3(v, i));
        let mut c = [1.0f32; 4];
        if let Some((v, w)) = painted.as_ref().filter(|(v, w)| v.len() >= (i + 1) * w) {
            for (k, c) in c.iter_mut().enumerate().take(*w) {
                let v = v[i * w + k] as f32;
                *c = if colors == Colors::Linear && k < 3 { to_screen(v) } else { v };
            }
        }
        m.vertices.push(Vertex {
            pos: v3(&pos, i),
            normal: pack_normal(normal.normalize()),
            color: pack_shade(vec3(c[0] * base[0], c[1] * base[1], c[2] * base[2]), c[3] * base[3]),
        });
    }
    if let Some((uv, 2)) = uv.filter(|(v, _)| v.len() == n * 2) {
        m.uv = uv.chunks_exact(2).map(|u| [u[0] as f32, u[1] as f32]).collect();
    }
    m.indices = match p.get("indices").and_then(Json::index) {
        Some(i) => numbers(json, bin, i)?.0.into_iter().map(|i| i as u32).collect(),
        None => (0..n as u32).collect(),
    };
    m.indices.truncate(m.indices.len() / 3 * 3);
    if m.indices.iter().any(|i| *i as usize >= n) {
        return Err("a mesh points at vertices it doesn't have".into());
    }
    if normals.is_none() {
        m = m.flat_shaded();
    }
    Ok(m)
}

/// Just enough JSON.
#[derive(Clone, Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        if let Json::Object(o) = self { o.iter().find(|(k, _)| k == key).map(|(_, v)| v) } else { None }
    }
    fn list(&self, key: &str) -> &[Json] {
        if let Some(Json::List(l)) = self.get(key) { l } else { &[] }
    }
    fn number(&self) -> Option<f64> {
        if let Json::Number(n) = self { Some(*n) } else { None }
    }
    fn index(&self) -> Option<usize> {
        self.number().map(|n| n as usize)
    }
    fn num(&self, key: &str) -> Option<f64> {
        self.get(key)?.number()
    }
    fn str(&self, key: &str) -> Option<&str> {
        if let Some(Json::Text(s)) = self.get(key) { Some(s) } else { None }
    }
    fn parse(text: &str) -> Result<Json, String> {
        let mut r = Reader { s: text.as_bytes(), i: 0 };
        r.value(0)
    }
}

struct Reader<'a> {
    s: &'a [u8],
    i: usize,
}
impl Reader<'_> {
    fn peek(&mut self) -> u8 {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
        self.s.get(self.i).copied().unwrap_or(0)
    }
    fn wrong<T>(&self) -> Result<T, String> {
        Err(format!("its JSON goes wrong at byte {}", self.i))
    }
    fn expect(&mut self, c: u8) -> Result<(), String> {
        if self.peek() != c {
            return self.wrong();
        }
        self.i += 1;
        Ok(())
    }
    /// Items split by commas until `end`.
    fn items(&mut self, end: u8, mut item: impl FnMut(&mut Self) -> Result<(), String>) -> Result<(), String> {
        self.i += 1;
        if self.peek() != end {
            loop {
                item(self)?;
                if self.peek() != b',' {
                    break;
                }
                self.i += 1;
            }
        }
        self.expect(end)
    }
    fn value(&mut self, depth: u32) -> Result<Json, String> {
        if depth > 64 {
            return self.wrong();
        }
        match self.peek() {
            b'{' => {
                let mut o = Vec::new();
                self.items(b'}', |r| {
                    r.peek();
                    let k = r.string()?;
                    r.expect(b':')?;
                    o.push((k, r.value(depth + 1)?));
                    Ok(())
                })?;
                Ok(Json::Object(o))
            }
            b'[' => {
                let mut l = Vec::new();
                self.items(b']', |r| {
                    l.push(r.value(depth + 1)?);
                    Ok(())
                })?;
                Ok(Json::List(l))
            }
            b'"' => self.string().map(Json::Text),
            _ => {
                let start = self.i;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c)) {
                    self.i += 1;
                }
                match std::str::from_utf8(&self.s[start..self.i]).unwrap_or("") {
                    "null" => Ok(Json::Null),
                    "true" => Ok(Json::Bool(true)),
                    "false" => Ok(Json::Bool(false)),
                    n => n.parse().map(Json::Number).or_else(|_| self.wrong()),
                }
            }
        }
    }
    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = Vec::new();
        loop {
            let c = *self.s.get(self.i).ok_or("its JSON ends inside a string")?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).or_else(|_| self.wrong()),
                b'\\' => {
                    let e = self.s.get(self.i).copied().unwrap_or(0);
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let hex = self.s.get(self.i..self.i + 4).and_then(|h| std::str::from_utf8(h).ok());
                            let c = hex.and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32);
                            self.i += 4;
                            out.extend(c.unwrap_or('?').to_string().bytes());
                        }
                        e => out.push(e),
                    }
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with one buffer, from its JSON and bytes.
    fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
        let mut json = json.to_string();
        while !json.len().is_multiple_of(4) {
            json.push(' ');
        }
        let mut f = b"glTF".to_vec();
        for w in [2, (28 + json.len() + bin.len()) as u32, json.len() as u32, 0x4e4f_534a] {
            f.extend(w.to_le_bytes());
        }
        f.extend(json.bytes());
        f.extend((bin.len() as u32).to_le_bytes());
        f.extend(0x004e_4942u32.to_le_bytes());
        f.extend(bin);
        f
    }

    #[test]
    fn reads_a_tree_of_turned_nodes() {
        let mut bin: Vec<u8> = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        bin.extend([0, 1, 2, 0]);
        let json = r#"{"asset": {"version": "2.0"}, "nodes": [
            {"name": "arm", "translation": [1, 0, 0], "rotation": [0, 0, 0.70710678, 0.70710678], "children": [1]},
            {"name": "hand", "mesh": 0, "translation": [2, 0, 0], "scale": [1, 3, 1]}],
          "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "material": 0}]}],
          "materials": [{"pbrMetallicRoughness": {"baseColorFactor": [1.0, 0.21404114, 0, 1]}}],
          "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
                        {"bufferView": 1, "componentType": 5121, "count": 3, "type": "SCALAR"}],
          "bufferViews": [{"buffer": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 3}]}"#;
        let m = Models::read(&glb(json, &bin), Colors::Linear).unwrap();
        assert_eq!(m.nodes[0].name, "hand");
        assert_eq!(m.get("hand").unwrap().vertices[1].color, [255, 128, 0, 255]);
        // A quarter turn about Z: the hand's 2 along X becomes 2 up, and its height points back along X.
        let s = m.scene();
        let near = |a: Vec3, b: Vec3| assert!((a - b).len() < 1e-5, "{a:?} should be {b:?}");
        near(s.vertices[0].pos, vec3(1.0, 2.0, 0.0));
        near(s.vertices[1].pos, vec3(1.0, 3.0, 0.0));
        near(s.vertices[2].pos, vec3(-2.0, 2.0, 0.0));
        assert_eq!(s.vertices[0].normal, [0, 0, 127, 0], "worked out from the triangle, as the file has none");
    }

    #[test]
    fn broken_files_are_refused() {
        assert!(Models::read(b"PNG", Colors::Linear).is_err());
        assert!(Models::read(&glb("{\"meshes\": [", &[]), Colors::Linear).is_err());
        let past_the_end = r#"{"meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "count": 900000000, "type": "VEC3"}], "bufferViews": [{"byteLength": 4}]}"#;
        assert!(Models::read(&glb(past_the_end, &[0; 4]), Colors::Linear).is_err());
        let endless = r#"{"nodes": [{"children": [0]}], "scenes": [{"nodes": [0]}]}"#;
        assert!(Models::read(&glb(endless, &[]), Colors::Linear).is_err());
        assert!(Models::read(&glb(&"[".repeat(100_000), &[]), Colors::Linear).is_err());
    }

    #[test]
    fn reads_the_gallerys_toys() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/noodle_gallery/assets/models/toys.glb");
        let m = Models::read(&std::fs::read(path).unwrap(), Colors::Screen).unwrap();
        assert_eq!(m.names().collect::<Vec<_>>(), ["House", "Tree", "Skittle", "Crate", "Toadstool", "Gem"]);
        let (lo, hi) = m.scene().extent();
        assert!(lo.x == -1.0 && hi.x > 10.0 && (hi.y - 2.35).abs() < 0.01, "{lo:?} {hi:?}");
        assert!(m.get("Crate").unwrap().vertices.iter().all(|v| v.color[0] > v.color[2] && v.color[3] == 255));
    }

    /// `GLB=some.glb cargo test -p noodle --release what_is_in -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn what_is_in() {
        let m = Models::read(&std::fs::read(std::env::var("GLB").unwrap()).unwrap(), Colors::Screen).unwrap();
        for (name, mesh) in &m.meshes {
            println!("{name}: {} vertices, {} triangles, {:?}", mesh.vertices.len(), mesh.indices.len() / 3, mesh.extent());
        }
        println!("{} nodes", m.nodes.len());
    }
}
