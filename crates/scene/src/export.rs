//! GLB writer. What glTF cannot express is kept in `extras.agent_render`, which our loader reads
//! back, and reported as a warning because other programs will not see it.
use crate::*;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::path::Path;

pub struct Scene<'a> {
    /// Parents come before children. The second value overrides every material of the mesh.
    pub nodes: Vec<(&'a Node, Option<usize>)>,
    pub meshes: Vec<&'a [Primitive]>,
    pub materials: Vec<&'a Material>,
    pub active_camera: Option<usize>,
    pub environment: Option<([f32; 3], f32)>,
}

/// Shortest decimal form, so that 0.1f32 is written as 0.1.
pub fn number(v: f32) -> Value {
    json!(v.to_string().parse::<f64>().unwrap_or(0.0))
}

pub fn numbers(v: &[f32]) -> Value {
    v.iter().map(|v| number(*v)).collect()
}

#[derive(Default)]
struct Writer {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    samplers: Vec<Value>,
    textures: Vec<Value>,
    image_ids: HashMap<PathBuf, Option<usize>>,
    extensions: std::collections::BTreeSet<&'static str>,
    warnings: Vec<Warning>,
}

impl Writer {
    fn view(&mut self, bytes: impl IntoIterator<Item = u8>, target: Option<u32>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let start = self.bin.len();
        self.bin.extend(bytes);
        let mut v = json!({"buffer": 0, "byteOffset": start, "byteLength": self.bin.len() - start});
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.views.push(v);
        self.views.len() - 1
    }

    fn attribute<const N: usize>(&mut self, data: &[[f32; N]]) -> usize {
        let view = self.view(data.iter().flatten().flat_map(|v| v.to_le_bytes()), Some(34962));
        self.accessors.push(json!({"bufferView": view, "componentType": 5126, "count": data.len(),
            "type": format!("VEC{N}")}));
        self.accessors.len() - 1
    }

    fn primitive(&mut self, p: &Primitive) -> Value {
        let position = self.attribute(&p.positions);
        if let Some((lo, hi)) = p.bounds() {
            // The exact values matter here, not their shortest form.
            self.accessors[position]["min"] = json!(lo.to_array());
            self.accessors[position]["max"] = json!(hi.to_array());
        }
        let mut attributes = json!({"POSITION": position});
        if let Some(n) = &p.normals {
            attributes["NORMAL"] = json!(self.attribute(n));
        }
        for (i, uv) in p.uv.iter().enumerate() {
            if let Some(uv) = uv {
                let flipped: Vec<[f32; 2]> = uv.iter().map(|[u, v]| [*u, 1.0 - v]).collect();
                attributes[format!("TEXCOORD_{i}")] = json!(self.attribute(&flipped));
            }
        }
        let view = self.view(p.indices.iter().flat_map(|i| i.to_le_bytes()), Some(34963));
        self.accessors.push(json!({"bufferView": view, "componentType": 5125,
            "count": p.indices.len(), "type": "SCALAR"}));
        json!({"attributes": attributes, "indices": self.accessors.len() - 1})
    }

    fn texture(&mut self, t: &Option<Texture>) -> Option<Value> {
        let t = t.as_ref()?;
        if !self.image_ids.contains_key(&t.path) {
            let id = match std::fs::read(&t.path) {
                Err(e) => {
                    let message = format!("{}: {e}", t.path.display());
                    self.warnings.push(Warning::new("missing_texture", message));
                    None
                }
                Ok(bytes) => {
                    let mime = match bytes.as_slice() {
                        [0x89, b'P', ..] => "image/png",
                        [0xFF, 0xD8, ..] => "image/jpeg",
                        _ => "image/webp",
                    };
                    let view = self.view(bytes, None);
                    self.images.push(json!({"bufferView": view, "mimeType": mime}));
                    Some(self.images.len() - 1)
                }
            };
            self.image_ids.insert(t.path.clone(), id);
        }
        let image = self.image_ids[&t.path]?;
        let wrap = |w| match w {
            Wrap::Repeat => 10497,
            Wrap::Clamp => 33071,
            Wrap::Mirror => 33648,
        };
        let filter = if t.nearest { 9728 } else { 9729 };
        let sampler = json!({"magFilter": filter, "minFilter": if t.nearest { 9728 } else { 9987 },
            "wrapS": wrap(t.wrap[0]), "wrapT": wrap(t.wrap[1])});
        let sampler = position_or_push(&mut self.samplers, sampler);
        let texture = if self.images[image]["mimeType"] == "image/webp" {
            self.extensions.insert("EXT_texture_webp");
            json!({"sampler": sampler, "extensions": {"EXT_texture_webp": {"source": image}}})
        } else {
            json!({"sampler": sampler, "source": image})
        };
        let mut info = json!({"index": position_or_push(&mut self.textures, texture)});
        if t.uv > 0 {
            info["texCoord"] = json!(t.uv);
        }
        if let Some(x) = t.transform {
            self.extensions.insert("KHR_texture_transform");
            let (sin, cos) = x.rotation.sin_cos();
            info["extensions"] = json!({"KHR_texture_transform": {
                "offset": numbers(&[
                    x.offset[0] - x.scale[1] * sin,
                    1.0 - x.offset[1] - x.scale[1] * cos,
                ]),
                "rotation": number(x.rotation),
                "scale": numbers(&x.scale),
            }});
        }
        Some(info)
    }

    fn material(&mut self, m: &Material) -> Value {
        let mut pbr = json!({"baseColorFactor": numbers(&m.base), "metallicFactor": number(m.metallic),
            "roughnessFactor": number(m.roughness)});
        let mut ext = Map::new();
        put(&mut pbr, "baseColorTexture", self.texture(&m.base_tex));
        put(&mut pbr, "metallicRoughnessTexture", self.texture(&m.mr_tex));
        let mut out = json!({"name": m.name, "pbrMetallicRoughness": pbr, "doubleSided": true,
            "emissiveFactor": numbers(&m.emission)});
        let scaled = |t: Option<Value>, scale: f32| {
            t.map(|mut t| {
                t["scale"] = number(scale);
                t
            })
        };
        let normal = scaled(self.texture(&m.normal_tex), m.normal_scale);
        put(&mut out, "normalTexture", normal);
        put(&mut out, "emissiveTexture", self.texture(&m.emission_tex));
        match m.alpha {
            Alpha::Opaque => {}
            Alpha::Blend => out["alphaMode"] = json!("BLEND"),
            Alpha::Mask => {
                out["alphaMode"] = json!("MASK");
                out["alphaCutoff"] = number(m.alpha_cutoff);
            }
        }
        // Emission factors above 1 are not allowed; the strength takes the rest.
        let peak = m.emission.iter().fold(1.0f32, |a, b| a.max(*b));
        if m.emission_strength * peak != 1.0 && m.emission != [0.0; 3] {
            out["emissiveFactor"] = numbers(&m.emission.map(|v| v / peak));
            let strength = number(m.emission_strength * peak);
            ext.insert("KHR_materials_emissive_strength".into(), json!({"emissiveStrength": strength}));
        }
        if m.ior != 1.5 {
            ext.insert("KHR_materials_ior".into(), json!({"ior": number(m.ior)}));
        }
        if m.transmission != 0.0 || m.transmission_tex.is_some() {
            let mut t = json!({"transmissionFactor": number(m.transmission)});
            put(&mut t, "transmissionTexture", self.texture(&m.transmission_tex));
            ext.insert("KHR_materials_transmission".into(), t);
        }
        if m.coat != 0.0 || m.coat_tex.is_some() {
            let mut c = json!({"clearcoatFactor": number(m.coat),
                "clearcoatRoughnessFactor": number(m.coat_roughness)});
            put(&mut c, "clearcoatTexture", self.texture(&m.coat_tex));
            put(&mut c, "clearcoatRoughnessTexture", self.texture(&m.coat_roughness_tex));
            let normal = scaled(self.texture(&m.coat_normal_tex), m.coat_normal_scale);
            put(&mut c, "clearcoatNormalTexture", normal);
            ext.insert("KHR_materials_clearcoat".into(), c);
        }
        let textured = m.specular_tex.is_some() || m.specular_tint_tex.is_some();
        if m.specular != 1.0 || m.specular_tint != [1.0; 3] || textured {
            let mut s = json!({"specularFactor": number(m.specular),
                "specularColorFactor": numbers(&m.specular_tint)});
            put(&mut s, "specularTexture", self.texture(&m.specular_tex));
            put(&mut s, "specularColorTexture", self.texture(&m.specular_tint_tex));
            ext.insert("KHR_materials_specular".into(), s);
        }
        for name in [
            "KHR_materials_emissive_strength",
            "KHR_materials_ior",
            "KHR_materials_transmission",
            "KHR_materials_clearcoat",
            "KHR_materials_specular",
        ] {
            if ext.contains_key(name) {
                self.extensions.insert(name);
            }
        }
        if !ext.is_empty() {
            out["extensions"] = ext.into();
        }
        out
    }

    fn warn(&mut self, code: &'static str, message: impl Into<String>) {
        let w = Warning::new(code, message);
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }
}

fn put(to: &mut Value, key: &str, v: Option<Value>) {
    if let Some(v) = v {
        to[key] = v;
    }
}

fn position_or_push(list: &mut Vec<Value>, v: Value) -> usize {
    list.iter().position(|x| *x == v).unwrap_or_else(|| {
        list.push(v);
        list.len() - 1
    })
}

fn is_identity(t: &Trs) -> bool {
    *t == Trs::default()
}

pub fn write(path: &Path, scene: &Scene) -> Result<Vec<Warning>> {
    let mut w = Writer::default();
    let materials: Vec<Value> = scene.materials.iter().map(|m| w.material(m)).collect();

    let mut prims: HashMap<usize, Vec<Value>> = HashMap::new();
    let mut meshes: Vec<Value> = Vec::new();
    let mut mesh_ids: HashMap<(usize, Option<usize>), usize> = HashMap::new();
    let (mut lights, mut cameras) = (Vec::new(), Vec::new());
    let mut nodes: Vec<Value> = Vec::new();
    for (node, material) in &scene.nodes {
        let mut out = json!({"name": node.name});
        let t = &node.local;
        if !is_identity(t) {
            out["translation"] = numbers(&t.translation.to_array());
            out["rotation"] = json!(t.rotation.normalize().to_array());
            out["scale"] = numbers(&t.scale.to_array());
        }
        let mut extra = Map::new();
        if let Some(mesh) = node.mesh.filter(|m| scene.meshes[*m].iter().any(|p| !p.indices.is_empty())) {
            let id = *mesh_ids.entry((mesh, *material)).or_insert_with(|| {
                let source = scene.meshes[mesh];
                let base = prims.entry(mesh).or_insert_with(|| {
                    source.iter().filter(|p| !p.indices.is_empty()).map(|p| w.primitive(p)).collect()
                });
                let used = source.iter().filter(|p| !p.indices.is_empty());
                let list: Vec<Value> = base
                    .iter()
                    .zip(used)
                    .map(|(v, p)| {
                        let mut v = v.clone();
                        put(&mut v, "material", material.or(p.material).map(|m| json!(m)));
                        v
                    })
                    .collect();
                meshes.push(json!({"name": node.name, "primitives": list}));
                meshes.len() - 1
            });
            out["mesh"] = json!(id);
        }
        if let Some(l) = &node.light {
            extra.insert("light".into(), json!({"radius": number(l.radius), "sun_angle": number(l.sun_angle)}));
            // Factors above 1 are not allowed in the colour.
            let peak = l.color.iter().fold(1.0f32, |a, b| a.max(*b));
            let lumens = l.power * peak * gltf::LUMENS_PER_WATT;
            let (kind, intensity) = match l.kind {
                LightKind::Sun => ("directional", lumens),
                LightKind::Point => ("point", lumens / (4.0 * PI)),
                LightKind::Spot => ("spot", lumens / (4.0 * PI)),
                LightKind::Area => {
                    w.warn("area_light_in_extras", "glTF has no area lights; only agent-render reads them back");
                    extra.insert("light".into(), json!({"area": {"size": numbers(&l.size),
                        "color": numbers(&l.color), "power": number(l.power)}}));
                    ("", 0.0)
                }
            };
            if !kind.is_empty() {
                let mut v = json!({"type": kind, "name": node.name, "intensity": number(intensity),
                    "color": numbers(&l.color.map(|c| c / peak))});
                if l.kind == LightKind::Spot {
                    let outer = (l.spot_angle / 2.0).min(PI / 2.0);
                    v["spot"] = json!({"outerConeAngle": outer, "innerConeAngle": outer * (1.0 - l.spot_blend)});
                }
                lights.push(v);
                out["extensions"] = json!({"KHR_lights_punctual": {"light": lights.len() - 1}});
                w.extensions.insert("KHR_lights_punctual");
            }
        }
        if let Some(c) = &node.camera {
            cameras.push(match c.ortho {
                Some(y) => json!({"type": "orthographic", "orthographic": {"xmag": number(y * 16.0 / 9.0),
                    "ymag": number(y), "znear": number(c.znear), "zfar": number(c.zfar)}}),
                None => json!({"type": "perspective", "perspective": {"yfov": c.yfov,
                    "znear": number(c.znear), "zfar": number(c.zfar)}}),
            });
            out["camera"] = json!(cameras.len() - 1);
            if c.aperture_radius > 0.0 {
                w.warn("depth_of_field_in_extras", "glTF has no depth of field; only agent-render reads it back");
                extra.insert("camera".into(), json!({"aperture_radius": number(c.aperture_radius),
                    "focus_distance": number(c.focus_distance)}));
            }
        }
        if node.hidden {
            w.warn("hidden_in_extras", "hidden objects are visible in other programs");
            extra.insert("hidden".into(), json!(true));
        }
        if !extra.is_empty() {
            out["extras"] = json!({"agent_render": extra});
        }
        nodes.push(out);
        if let Some(p) = node.parent {
            let me = nodes.len() - 1;
            match nodes[p]["children"].as_array_mut() {
                Some(c) => c.push(json!(me)),
                None => nodes[p]["children"] = json!([me]),
            }
        }
    }

    let roots: Vec<usize> =
        (0..nodes.len()).filter(|i| scene.nodes[*i].0.parent.is_none()).collect();
    let mut extra = Map::new();
    if let Some((color, strength)) = scene.environment {
        w.warn("environment_in_extras", "glTF has no environment light; only agent-render reads it back");
        extra.insert("environment".into(), json!({"color": numbers(&color), "strength": number(strength)}));
    }
    if let Some(c) = scene.active_camera {
        extra.insert("active_camera".into(), json!(c));
    }
    let mut root = json!({"asset": {"version": "2.0", "generator": "agent-render"}, "scene": 0,
        "scenes": [{"extras": {"agent_render": extra}}]});
    if !lights.is_empty() {
        root["extensions"] = json!({"KHR_lights_punctual": {"lights": lights}});
    }
    if !roots.is_empty() {
        root["scenes"][0]["nodes"] = json!(roots);
    }
    while !w.bin.len().is_multiple_of(4) {
        w.bin.push(0);
    }
    if !w.bin.is_empty() {
        root["buffers"] = json!([{"byteLength": w.bin.len()}]);
    }
    let extensions: Vec<Value> = w.extensions.iter().map(|e| json!(e)).collect();
    // Empty arrays are not valid glTF.
    for (key, list) in [
        ("nodes", nodes),
        ("meshes", meshes),
        ("materials", materials),
        ("cameras", cameras),
        ("images", w.images),
        ("samplers", w.samplers),
        ("textures", w.textures),
        ("bufferViews", w.views),
        ("accessors", w.accessors),
        ("extensionsUsed", extensions),
    ] {
        if !list.is_empty() {
            root[key] = list.into();
        }
    }

    let mut text = root.to_string().into_bytes();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let total = 12 + 8 + text.len() + if w.bin.is_empty() { 0 } else { 8 + w.bin.len() };
    let total = u32::try_from(total)
        .map_err(|_| Error::new("scene_too_large", "a GLB file cannot be larger than 4 GB"))?;
    let mut data = Vec::with_capacity(total as usize);
    data.extend(b"glTF");
    data.extend(2u32.to_le_bytes());
    data.extend(total.to_le_bytes());
    data.extend((text.len() as u32).to_le_bytes());
    data.extend(b"JSON");
    data.extend(text);
    if !w.bin.is_empty() {
        data.extend((w.bin.len() as u32).to_le_bytes());
        data.extend(b"BIN\0");
        data.extend(w.bin);
    }
    // An existing file is only replaced by a complete one.
    let partial = path.with_extension("glb.partial");
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::write(&partial, data))
        .and_then(|_| std::fs::rename(&partial, path))
        .map_err(|e| Error::new("write_failed", format!("{}: {e}", path.display())))?;
    Ok(w.warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec3};

    #[test]
    fn what_is_written_reads_back_the_same() {
        let dir = std::env::temp_dir().join(format!("agent-render-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let image = dir.join("a.png");
        std::fs::write(&image, [0x89, b'P', b'N', b'G', 1, 2, 3]).unwrap();
        let glass = Material {
            name: "glass".into(),
            base: [0.1, 0.2, 0.3, 0.5],
            alpha: Alpha::Blend,
            transmission: 1.0,
            ior: 1.33,
            coat: 0.5,
            coat_roughness: 0.25,
            specular: 0.75,
            emission: [1.0, 0.5, 0.25],
            emission_strength: 4.0,
            base_tex: Some(Texture {
                path: image,
                uv: 1,
                srgb: true,
                nearest: true,
                wrap: [Wrap::Clamp, Wrap::Mirror],
                transform: Some(UvTransform { offset: [0.25, 0.5], rotation: 0.0, scale: [2.0, 4.0] }),
            }),
            ..Default::default()
        };
        let mut cube = shapes::cube([1.0, 2.0, 3.0]);
        cube.material = Some(0);
        cube.uv[1] = Some(vec![[0.25, 0.75]; cube.positions.len()]);
        let local = Trs {
            translation: Vec3::new(0.1, 2.0, -3.0),
            rotation: Quat::from_rotation_y(0.5),
            scale: Vec3::splat(2.0),
        };
        let lamp = |kind, name: &str| Node {
            name: name.into(),
            light: Some(Light { kind, power: 50.0, radius: 0.1, spot_blend: 0.25, ..Default::default() }),
            ..Default::default()
        };
        let nodes = [
            Node { name: "box".into(), local, mesh: Some(0), ..Default::default() },
            Node { name: "child".into(), parent: Some(0), mesh: Some(0), hidden: true, ..Default::default() },
            lamp(LightKind::Point, "p"),
            lamp(LightKind::Spot, "s"),
            lamp(LightKind::Sun, "sun"),
            lamp(LightKind::Area, "area"),
            Node {
                name: "cam".into(),
                camera: Some(Camera { aperture_radius: 0.02, focus_distance: 3.0, ..Default::default() }),
                ..Default::default()
            },
        ];
        let path = dir.join("out.glb");
        let scene = Scene {
            nodes: nodes.iter().map(|n| (n, None)).collect(),
            meshes: vec![std::slice::from_ref(&cube)],
            materials: vec![&glass],
            active_camera: Some(6),
            environment: Some(([0.5, 0.25, 0.125], 2.0)),
        };
        let warnings = write(&path, &scene).unwrap();
        assert_eq!(warnings.len(), 4, "{warnings:?}");

        let back = gltf::load(&path, &dir).unwrap();
        assert!(back.warnings.is_empty(), "{:?}", back.warnings);
        assert_eq!((back.active_camera, back.environment), (Some(6), scene.environment));
        let (a, b) = (&back.meshes[0][0], &cube);
        assert_eq!((&a.positions, &a.normals, &a.indices), (&b.positions, &b.normals, &b.indices));
        assert_eq!(a.uv[1], b.uv[1]);
        let mut m = back.materials[0].clone();
        m.base_tex.as_mut().unwrap().path = glass.base_tex.as_ref().unwrap().path.clone();
        assert_eq!(m, glass);
        for (a, b) in back.nodes.iter().zip(&nodes) {
            assert_eq!((&a.name, a.parent, a.hidden), (&b.name, b.parent, b.hidden));
            assert_eq!(a.camera, b.camera);
            assert!(a.local.matrix().abs_diff_eq(b.local.matrix(), 1e-5));
            if let (Some(x), Some(y)) = (&a.light, &b.light) {
                assert_eq!((x.kind, x.color), (y.kind, y.color));
                assert!((x.power - y.power).abs() < 1e-3);
                assert!(x.kind == LightKind::Area || (x.radius, x.sun_angle) == (y.radius, y.sun_angle));
                assert!((x.spot_blend - y.spot_blend).abs() < 1e-3 || x.kind != LightKind::Spot);
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
