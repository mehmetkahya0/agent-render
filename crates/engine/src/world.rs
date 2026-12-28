use crate::args::Args;
use crate::ffi::Cycles;
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use scene::export::{number, numbers};
use scene::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

mod modeling;

const DEFAULT_ENVIRONMENT: ([f32; 3], f32) = ([0.05; 3], 1.0);
const STUDIO_ENVIRONMENT: ([f32; 3], f32) = ([0.3; 3], 1.0);

/// Which mesh, which primitive of it, and which material it is drawn with.
type MeshKey = (usize, usize, usize);

struct Item {
    node: Node,
    material: Option<usize>,
    /// Engine object per primitive, with the engine mesh it uses.
    parts: Vec<(MeshKey, i32)>,
    light_id: i32,
}

struct MaterialSlot {
    data: Material,
    id: i32,
}

struct MeshSlot {
    prims: Vec<Primitive>,
    bounds: Option<(Vec3, Vec3)>,
}

#[derive(Default)]
pub struct World {
    items: Vec<Item>,
    names: HashMap<String, usize>,
    materials: Vec<MaterialSlot>,
    fallback_material: Option<usize>,
    meshes: Vec<MeshSlot>,
    free_meshes: Vec<usize>,
    uploaded: HashMap<MeshKey, (i32, u32)>,
    camera: Option<usize>,
    environment: Option<([f32; 3], f32)>,
    sent_environment: Option<([f32; 3], f32)>,
    /// Engine ids of the studio lights and the bounds they were placed for.
    studio: Vec<i32>,
    studio_bounds: Option<(Vec3, Vec3)>,
    /// Retain import warnings across checkpoints, including missing images.
    source_warnings: Vec<Warning>,
}

/// A camera and where it stands.
pub struct View {
    pub name: String,
    pub camera: Camera,
    pub matrix: Mat4,
}

impl View {
    /// One-shot perspective camera, independent of the document and active camera.
    pub fn temporary(a: &mut Args) -> Result<Option<Self>> {
        let eye = a.point("eye")?;
        let aim = a.point("aim")?;
        let vfov = a.number("vfov", 0.1, 179.0)?;
        let (eye, aim) = match (eye, aim, vfov) {
            (None, None, None) => return Ok(None),
            (Some(eye), Some(aim), _) => (eye, aim),
            _ => return Err(Error::new("missing_field", "temporary views need both eye and aim")),
        };
        let rotation = look_rotation(eye, aim)
            .map_err(|_| Error::new("bad_value", "eye and aim must be distinct, finite points"))?;
        let distance = eye.distance(aim);
        if !distance.is_finite() || distance > f32::MAX / 1000.0 {
            return Err(Error::new("bad_value", "view distance is too large"));
        }
        let camera = Camera {
            yfov: vfov.unwrap_or(40.0).to_radians(),
            znear: (distance * 1e-4).clamp(1e-8, 0.01),
            zfar: (distance * 1000.0).max(1e5),
            ..Default::default()
        };
        Ok(Some(Self {
            name: "viewport".into(),
            camera,
            matrix: Mat4::from_rotation_translation(rotation, eye),
        }))
    }
}

/// Rotation that points local -Z from `from` towards `to`, keeping +Y up.
fn look_rotation(from: Vec3, to: Vec3) -> Result<Quat> {
    let back = (from - to)
        .try_normalize()
        .ok_or_else(|| Error::new("bad_value", "look_at must differ from the position"))?;
    let up = if back.y.abs() > 0.9999 { Vec3::NEG_Z * back.y.signum() } else { Vec3::Y };
    let right = up.cross(back).normalize();
    Ok(Quat::from_mat3(&Mat3::from_cols(right, back.cross(right), back)))
}

#[derive(Default)]
struct MaterialEdit {
    color: Option<[f32; 3]>,
    alpha: Option<f32>,
    metallic: Option<f32>,
    roughness: Option<f32>,
    ior: Option<f32>,
    specular: Option<f32>,
    transmission: Option<f32>,
    coat: Option<f32>,
    coat_roughness: Option<f32>,
    emission: Option<[f32; 3]>,
    emission_strength: Option<f32>,
    /// Some(None) removes the texture.
    base_texture: Option<Option<std::path::PathBuf>>,
}

impl MaterialEdit {
    fn parse(a: &mut Args, cwd: &Path) -> Result<Self> {
        let base_texture = match a.take("base_texture") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(s)) => {
                let path = cwd.join(s);
                if !path.is_file() {
                    return Err(Error::new("file_not_found", path.display().to_string()));
                }
                Some(Some(path))
            }
            Some(v) => {
                return Err(Error::new("bad_value", format!("base_texture must be a path or null, got {v}")));
            }
        };
        Ok(Self {
            color: a.color("color")?,
            alpha: a.number("alpha", 0.0, 1.0)?,
            metallic: a.number("metallic", 0.0, 1.0)?,
            roughness: a.number("roughness", 0.0, 1.0)?,
            ior: a.number("ior", 1.0, 10.0)?,
            specular: a.number("specular", 0.0, 2.0)?,
            transmission: a.number("transmission", 0.0, 1.0)?,
            coat: a.number("coat", 0.0, 1.0)?,
            coat_roughness: a.number("coat_roughness", 0.0, 1.0)?,
            emission: a.color("emission")?,
            emission_strength: a.number("emission_strength", 0.0, 1e9)?,
            base_texture,
        })
    }

    fn is_empty(&self) -> bool {
        self.color.is_none()
            && self.emission.is_none()
            && self.base_texture.is_none()
            && [
                self.alpha,
                self.metallic,
                self.roughness,
                self.ior,
                self.specular,
                self.transmission,
                self.coat,
                self.coat_roughness,
                self.emission_strength,
            ]
            .iter()
            .all(Option::is_none)
    }

    fn apply(&self, m: &mut Material, warnings: &mut Vec<Warning>) {
        let put = |slot: &mut f32, v: Option<f32>| {
            if let Some(v) = v {
                *slot = v;
            }
        };
        put(&mut m.metallic, self.metallic);
        put(&mut m.roughness, self.roughness);
        put(&mut m.ior, self.ior);
        put(&mut m.specular, self.specular);
        put(&mut m.transmission, self.transmission);
        put(&mut m.coat, self.coat);
        put(&mut m.coat_roughness, self.coat_roughness);
        put(&mut m.emission_strength, self.emission_strength);
        if let Some(texture) = &self.base_texture {
            m.base_tex = texture.as_ref().map(|path| Texture {
                path: path.clone(),
                uv: 0,
                srgb: true,
                nearest: false,
                wrap: [Wrap::Repeat; 2],
                transform: None,
            });
        }
        if let Some(c) = self.color {
            m.base[..3].copy_from_slice(&c);
        }
        if let Some(c) = self.emission {
            m.emission = c;
        }
        if let Some(alpha) = self.alpha {
            m.base[3] = alpha;
            m.alpha = if alpha < 1.0 { Alpha::Blend } else { Alpha::Opaque };
        }
        let multiplied = [
            (self.color.is_some() && m.base_tex.is_some(), "color", "base"),
            (
                (self.metallic.is_some() || self.roughness.is_some()) && m.mr_tex.is_some(),
                "metallic/roughness",
                "metallic-roughness",
            ),
            (self.emission.is_some() && m.emission_tex.is_some(), "emission", "emission"),
        ];
        for (_, key, texture) in multiplied.iter().filter(|(on, _, _)| *on) {
            warnings.push(Warning::new(
                "multiplied_by_texture",
                format!("{key} multiplies the {texture} texture of material {}", m.name),
            ));
        }
    }
}

fn edit_light(a: &mut Args, l: &mut Light) -> Result<()> {
    if let Some(c) = a.color("color")? {
        l.color = c;
    }
    if let Some(v) = a.number("power", 0.0, 1e12)? {
        l.power = v;
    }
    match l.kind {
        LightKind::Point | LightKind::Spot => {
            if let Some(v) = a.number("radius", 0.0, 1e6)? {
                l.radius = v;
            }
        }
        LightKind::Sun => {
            if let Some(v) = a.number("angle", 0.0, 180.0)? {
                l.sun_angle = v.to_radians();
            }
        }
        LightKind::Area => {
            if let Some(v) = a.floats::<2>("size")? {
                if v.iter().any(|x| *x <= 0.0) {
                    return Err(Error::new("bad_value", "area light size must be positive"));
                }
                l.size = v;
            }
        }
    }
    if l.kind == LightKind::Spot {
        if let Some(v) = a.number("angle", 0.1, 180.0)? {
            l.spot_angle = v.to_radians();
        }
        if let Some(v) = a.number("blend", 0.0, 1.0)? {
            l.spot_blend = v;
        }
    }
    Ok(())
}

fn edit_camera(a: &mut Args, c: &mut Camera) -> Result<()> {
    if let Some(v) = a.number("fov", 0.1, 179.0)? {
        c.yfov = v.to_radians();
        c.ortho = None;
    }
    if let Some(v) = a.number("ortho_height", 1e-6, 1e9)? {
        c.ortho = Some(v / 2.0);
    }
    if let Some(v) = a.number("aperture_radius", 0.0, 1e3)? {
        c.aperture_radius = v;
    }
    if let Some(v) = a.number("focus_distance", 1e-6, 1e9)? {
        c.focus_distance = v;
    }
    Ok(())
}

impl World {
    pub fn load(&mut self, doc: Document, cycles: &Cycles) -> Result<()> {
        for material in doc.materials {
            self.add_material(material, cycles)?;
        }
        for prims in doc.meshes {
            self.add_mesh(prims);
        }
        self.source_warnings = doc.warnings;
        self.environment = doc.environment;
        for node in doc.nodes {
            let id = self.add_node(node, None);
            if self.camera.is_none() && self.items[id].node.camera.is_some() {
                self.camera = Some(id);
            }
            self.upload(id, cycles)?;
        }
        self.camera = doc.active_camera.or(self.camera);
        Ok(())
    }

    /// Textured surfaces that have no texture coordinates.
    pub fn missing_uv(&self) -> Option<Warning> {
        let mut names = std::collections::BTreeSet::new();
        let mut count = 0;
        // MeshKey includes overrides from create, set and copy. Instances
        // sharing both geometry and material only count once.
        for &(mesh, prim, material) in self.uploaded.keys() {
            let p = &self.meshes[mesh].prims[prim];
            let m = &self.materials[material].data;
            if m.textures().any(|t| p.uv.get(t.uv as usize).is_none_or(Option::is_none)) {
                count += 1;
                names.insert(m.name.as_str());
            }
        }
        let names: Vec<_> = names.into_iter().take(5).collect();
        (count > 0).then(|| {
            let message = format!(
                "{count} surfaces have a texture but no UV coordinates and show one flat colour; materials: {}",
                names.join(", ")
            );
            Warning::new("missing_uv", message)
        })
    }

    fn unique(taken: impl Fn(&str) -> bool, name: &str) -> String {
        if !taken(name) {
            return name.into();
        }
        (1..).map(|i| format!("{name}.{i:03}")).find(|n| !taken(n)).unwrap()
    }

    fn add_material(&mut self, mut data: Material, cycles: &Cycles) -> Result<usize> {
        data.name = Self::unique(|n| self.materials.iter().any(|m| m.data.name == n), &data.name);
        let mut id = -1;
        cycles.material(&data, &mut id)?;
        self.materials.push(MaterialSlot { data, id });
        Ok(self.materials.len() - 1)
    }

    fn add_mesh(&mut self, prims: Vec<Primitive>) -> usize {
        let bounds = prims
            .iter()
            .filter_map(Primitive::bounds)
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)));
        let slot = MeshSlot { prims, bounds };
        if let Some(index) = self.free_meshes.pop() {
            self.meshes[index] = slot;
            index
        } else {
            self.meshes.push(slot);
            self.meshes.len() - 1
        }
    }

    fn add_node(&mut self, mut node: Node, material: Option<usize>) -> usize {
        node.name = Self::unique(|n| self.names.contains_key(n), &node.name);
        let id = self.items.len();
        self.names.insert(node.name.clone(), id);
        self.items.push(Item { node, material, parts: Vec::new(), light_id: -1 });
        id
    }

    fn lineage(&self, id: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(id), |&i| self.items[i].node.parent)
    }

    fn world_matrix(&self, id: usize) -> Mat4 {
        self.lineage(id).fold(Mat4::IDENTITY, |m, i| self.items[i].node.local.matrix() * m)
    }

    fn is_visible(&self, id: usize) -> bool {
        self.lineage(id).all(|i| !self.items[i].node.hidden)
    }

    /// The material used when a primitive has none.
    fn default_material(&mut self, cycles: &Cycles) -> Result<usize> {
        // An imported or user-created material named "default" is unrelated.
        if let Some(index) = self.fallback_material {
            return Ok(index);
        }
        let index = self.add_material(
            Material { name: "default".into(), ..Default::default() },
            cycles,
        )?;
        self.fallback_material = Some(index);
        Ok(index)
    }

    /// Brings the engine in line with one node.
    fn upload(&mut self, id: usize, cycles: &Cycles) -> Result<()> {
        let (matrix, visible) = (self.world_matrix(id), self.is_visible(id));
        if let Some(light) = &self.items[id].node.light {
            let mut light_id = self.items[id].light_id;
            cycles.light(light, matrix, visible, &mut light_id)?;
            self.items[id].light_id = light_id;
        }
        let Some(mesh) = self.items[id].node.mesh else { return Ok(()) };
        let mut part = 0;
        for prim in 0..self.meshes[mesh].prims.len() {
            if self.meshes[mesh].prims[prim].indices.is_empty() {
                continue;
            }
            let chosen = self.items[id].material.or(self.meshes[mesh].prims[prim].material);
            let material = match chosen {
                Some(m) => m,
                None => {
                    let m = self.default_material(cycles)?;
                    self.meshes[mesh].prims[prim].material = Some(m);
                    m
                }
            };
            let key = (mesh, prim, material);
            let old = self.items[id].parts.get(part).copied();
            if old.map(|(k, _)| k) != Some(key) {
                let users = match self.uploaded.get(&key) {
                    Some((engine, users)) => (*engine, users + 1),
                    None => {
                        let data = &self.meshes[mesh].prims[prim];
                        (cycles.mesh(data, self.materials[material].id)?, 1)
                    }
                };
                self.uploaded.insert(key, users);
            }
            let mut object = old.map_or(-1, |(_, o)| o);
            cycles.object(self.uploaded[&key].0, matrix, visible, &mut object)?;
            match old {
                Some((old_key, _)) => {
                    self.items[id].parts[part] = (key, object);
                    if old_key != key {
                        self.release(old_key, cycles)?;
                    }
                }
                None => self.items[id].parts.push((key, object)),
            }
            part += 1;
        }
        // A boolean can produce fewer material groups than the old mesh.
        while self.items[id].parts.len() > part {
            let (key, object) = self.items[id].parts.pop().unwrap();
            cycles.object_remove(object)?;
            self.release(key, cycles)?;
        }
        Ok(())
    }

    fn release(&mut self, key: MeshKey, cycles: &Cycles) -> Result<()> {
        let Some((engine, users)) = self.uploaded.get_mut(&key) else { return Ok(()) };
        *users -= 1;
        if *users == 0 {
            cycles.mesh_remove(*engine)?;
            self.uploaded.remove(&key);
        }
        Ok(())
    }

    fn upload_tree(&mut self, root: usize, cycles: &Cycles) -> Result<()> {
        // Parents always come before their children.
        let mut inside = vec![false; self.items.len()];
        for id in root..self.items.len() {
            inside[id] = id == root || self.items[id].node.parent.is_some_and(|p| inside[p]);
            if inside[id] {
                self.upload(id, cycles)?;
            }
        }
        Ok(())
    }

    fn find(&self, name: &str) -> Result<usize> {
        self.names.get(name).copied().ok_or_else(|| {
            not_found("object", name, self.items.iter().map(|i| i.node.name.as_str()))
        })
    }

    fn find_material(&self, name: &str) -> Result<usize> {
        self.materials.iter().position(|m| m.data.name == name).ok_or_else(|| {
            not_found("material", name, self.materials.iter().map(|m| m.data.name.as_str()))
        })
    }

    /// Reads position, rotation, scale and look_at.
    fn edit_transform(&self, a: &mut Args, parent: Option<usize>, t: &mut Trs) -> Result<bool> {
        let (position, rotation) = (a.point("position")?, a.rotation("rotation")?);
        let (scale, look_at) = (a.scale("scale")?, a.point("look_at")?);
        if rotation.is_some() && look_at.is_some() {
            return Err(Error::new("bad_value", "use either rotation or look_at"));
        }
        t.translation = position.unwrap_or(t.translation);
        t.rotation = rotation.unwrap_or(t.rotation);
        t.scale = scale.unwrap_or(t.scale);
        if let Some(target) = look_at {
            let matrix = parent.map_or(Mat4::IDENTITY, |p| self.world_matrix(p));
            let (_, parent_rotation, _) = matrix.to_scale_rotation_translation();
            let world = look_rotation(matrix.transform_point3(t.translation), target)?;
            t.rotation = (parent_rotation.inverse() * world).normalize();
        }
        Ok(position.is_some() || rotation.is_some() || scale.is_some() || look_at.is_some())
    }

    pub fn create(&mut self, mut a: Args, cwd: &Path, cycles: &Cycles, warnings: &mut Vec<Warning>) -> Result<Value> {
        let kind = a.required("kind")?;
        let name = a.string("name")?.unwrap_or_else(|| kind.clone());
        let parent = a.string("parent")?.map(|p| self.find(&p)).transpose()?;
        if parent.is_some_and(|p| self.lineage(p).count() > 256) {
            return Err(Error::new("bad_value", "node hierarchy exceeds 256 parents"));
        }
        let mut node = Node { name, parent, ..Default::default() };
        self.edit_transform(&mut a, parent, &mut node.local)?;
        let size = |a: &mut Args, key, default| {
            a.number(key, 1e-6, 1e6).map(|v| v.unwrap_or(default))
        };

        let light = match kind.as_str() {
            "point_light" => Some(LightKind::Point),
            "spot_light" => Some(LightKind::Spot),
            "sun" => Some(LightKind::Sun),
            "area_light" => Some(LightKind::Area),
            _ => None,
        };
        if let Some(kind) = light {
            let power = if kind == LightKind::Sun { 3.0 } else { 100.0 };
            let mut l = Light { kind, power, ..Default::default() };
            edit_light(&mut a, &mut l)?;
            node.light = Some(l);
        }
        if kind == "camera" {
            let mut c = Camera::default();
            edit_camera(&mut a, &mut c)?;
            node.camera = Some(c);
        }
        if light.is_some() || kind == "camera" || kind == "group" {
            a.finish()?;
            let camera = node.camera.is_some();
            let id = self.add_node(node, None);
            if camera {
                self.camera = Some(id);
            }
            self.upload(id, cycles)?;
            return Ok(self.describe(id));
        }

        let bevel = |a: &mut Args| -> Result<(f32, u32)> {
            let radius = a.number("bevel", 0.0, 1e6)?.unwrap_or(0.0);
            let count = a.integer("bevel_segments", 1, 32)?;
            if radius == 0.0 && count.is_some() {
                return Err(Error::new("bad_value", "bevel_segments requires a positive bevel"));
            }
            Ok((radius, count.unwrap_or(4) as u32))
        };
        let prim = match kind.as_str() {
            "cube" => {
                let s = a.scale("size")?.unwrap_or(Vec3::ONE);
                if s.min_element() <= 0.0 {
                    return Err(Error::new("bad_value", "size must be positive"));
                }
                let (radius, count) = bevel(&mut a)?;
                shapes::beveled_cube(s.into(), radius, count)?
            }
            "plane" => {
                let s = a.floats::<2>("size")?.unwrap_or([2.0, 2.0]);
                if s[0] <= 0.0 || s[1] <= 0.0 {
                    return Err(Error::new("bad_value", "size must be positive"));
                }
                shapes::plane(s)
            }
            "sphere" => shapes::sphere(size(&mut a, "radius", 0.5)?),
            "cylinder" => {
                let r = size(&mut a, "radius", 0.5)?;
                let (radius, count) = bevel(&mut a)?;
                shapes::beveled_cylinder(r, size(&mut a, "height", 1.0)?, radius, count)?
            }
            "cone" => {
                let r = size(&mut a, "radius", 0.5)?;
                shapes::cylinder(r, 0.0, size(&mut a, "height", 1.0)?)
            }
            "torus" => shapes::torus(size(&mut a, "radius", 0.5)?, size(&mut a, "tube", 0.15)?),
            "mesh" => {
                let mut read = |key: &'static str| {
                    a.take(key).ok_or_else(|| Error::new("missing_field", format!("{key} is required")))
                };
                let (vertices, faces) = (read("vertices")?, read("faces")?);
                let bad = |key: &str, e: serde_json::Error| {
                    Error::new("bad_value", format!("{key}: {e}"))
                };
                let vertices: Vec<[f32; 3]> =
                    serde_json::from_value(vertices).map_err(|e| bad("vertices", e))?;
                let faces: Vec<Vec<u32>> =
                    serde_json::from_value(faces).map_err(|e| bad("faces", e))?;
                let smooth = a.boolean("smooth")?.unwrap_or(false);
                shapes::from_faces(&vertices, &faces, smooth)?
            }
            _ => {
                return Err(Error::new(
                    "bad_value",
                    format!(
                        "unknown kind {kind}; use cube, sphere, cylinder, cone, plane, torus, mesh, \
                         group, camera, point_light, spot_light, sun or area_light"
                    ),
                ));
            }
        };
        let existing = a.string("material")?.map(|m| self.find_material(&m)).transpose()?;
        let edit = MaterialEdit::parse(&mut a, cwd)?;
        a.finish()?;
        if existing.is_some() && !edit.is_empty() {
            return Err(Error::new(
                "bad_value",
                "use either material or material properties; change properties with set afterwards",
            ));
        }
        let material = match existing {
            Some(m) => m,
            None => {
                let mut m = Material { name: node.name.clone(), ..Default::default() };
                edit.apply(&mut m, warnings);
                self.add_material(m, cycles)?
            }
        };
        node.mesh = Some(self.add_mesh(vec![prim]));
        let id = self.add_node(node, Some(material));
        self.upload(id, cycles)?;
        if self.materials[material].data.textures().next().is_some() {
            warnings.extend(self.missing_uv());
        }
        Ok(self.describe(id))
    }

    pub fn set(&mut self, mut a: Args, cwd: &Path, cycles: &Cycles, warnings: &mut Vec<Warning>) -> Result<Value> {
        let Some(target) = a.string("target")? else {
            let name = a.string("material")?.ok_or_else(|| {
                Error::new("missing_field", "target or material is required")
            })?;
            let id = self.find_material(&name)?;
            let edit = MaterialEdit::parse(&mut a, cwd)?;
            a.finish()?;
            self.change_material(id, &edit, cycles, warnings)?;
            if edit.base_texture.is_some() {
                warnings.extend(self.missing_uv());
            }
            return Ok(json!({"material": name}));
        };
        if target == "environment" && !self.names.contains_key("environment") {
            let (color, strength) = (a.color("color")?, a.number("strength", 0.0, 1e6)?);
            a.finish()?;
            let old = self.environment.unwrap_or(DEFAULT_ENVIRONMENT);
            self.environment = Some((color.unwrap_or(old.0), strength.unwrap_or(old.1)));
            return Ok(json!({"target": "environment"}));
        }
        let id = match self.names.get(&target) {
            Some(id) => *id,
            // "camera" always means the active camera and is created on first use.
            None if target == "camera" => match self.camera {
                Some(id) => id,
                None => return self.create_camera(a, cycles),
            },
            None => self.find(&target)?,
        };

        let mut node = self.items[id].node.clone();
        let moved = self.edit_transform(&mut a, node.parent, &mut node.local)?;
        let visible = a.boolean("visible")?;
        if let Some(light) = &mut node.light {
            edit_light(&mut a, light)?;
        }
        let mut active = None;
        if let Some(camera) = &mut node.camera {
            edit_camera(&mut a, camera)?;
            active = a.boolean("active")?;
        }
        let (mut assign, mut edit) = (None, MaterialEdit::default());
        if node.mesh.is_some() {
            assign = a.string("material")?.map(|m| self.find_material(&m)).transpose()?;
            edit = MaterialEdit::parse(&mut a, cwd)?;
        }
        a.finish()?;

        // A rejected material edit (e.g. a multi-material mesh) must not
        // silently apply a transform before returning its error.
        let old_material = self.items[id].material;
        self.items[id].material = assign.or(old_material);
        if !edit.is_empty()
            && let Err(e) = self.change_object_material(id, &edit, cycles, warnings)
        {
            self.items[id].material = old_material;
            return Err(e);
        }
        self.items[id].node = node;
        if active == Some(true) {
            self.camera = Some(id);
        }
        if let Some(v) = visible {
            self.items[id].node.hidden = !v;
        }
        if moved || visible.is_some() {
            self.upload_tree(id, cycles)?;
        } else {
            self.upload(id, cycles)?;
        }
        if assign.is_some() || edit.base_texture.is_some() {
            warnings.extend(self.missing_uv());
        }
        Ok(self.describe(id))
    }

    fn create_camera(&mut self, mut a: Args, cycles: &Cycles) -> Result<Value> {
        let mut node = Node { name: "camera".into(), ..Default::default() };
        // Start from the automatic framing, so that `fov` alone already works.
        if let Some(bounds) = self.bounds() {
            node.local = frame(bounds, &Camera::default(), 16.0 / 9.0);
        }
        self.edit_transform(&mut a, None, &mut node.local)?;
        let mut camera = Camera::default();
        edit_camera(&mut a, &mut camera)?;
        a.finish()?;
        node.camera = Some(camera);
        let id = self.add_node(node, None);
        self.camera = Some(id);
        self.upload(id, cycles)?;
        Ok(self.describe(id))
    }

    fn change_material(&mut self, id: usize, edit: &MaterialEdit, cycles: &Cycles, warnings: &mut Vec<Warning>) -> Result<()> {
        let slot = &mut self.materials[id];
        edit.apply(&mut slot.data, warnings);
        cycles.material(&slot.data, &mut slot.id)
    }

    /// Changes the look of one object only: shared materials are copied first.
    fn change_object_material(&mut self, id: usize, edit: &MaterialEdit, cycles: &Cycles, warnings: &mut Vec<Warning>) -> Result<()> {
        let mesh = self.items[id].node.mesh.unwrap();
        let current = match self.items[id].material {
            Some(m) => m,
            None => {
                let mut used: Vec<_> =
                    self.meshes[mesh].prims.iter().map(|p| p.material).collect();
                used.dedup();
                if used.len() > 1 {
                    return Err(Error::new(
                        "several_materials",
                        format!(
                            "{} uses several materials; use set with material=<name> instead: {}",
                            self.items[id].node.name,
                            used.iter()
                                .flatten()
                                .map(|m| self.materials[*m].data.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    ));
                }
                match used.first().copied().flatten() {
                    Some(m) => m,
                    None => self.default_material(cycles)?,
                }
            }
        };
        let shared = self.items.iter().enumerate().any(|(i, item)| {
            i != id
                && item.node.mesh.is_some_and(|mesh| match item.material {
                    Some(m) => m == current,
                    None => self.meshes[mesh].prims.iter().any(|p| p.material == Some(current)),
                })
        });
        if !shared && Some(current) != self.fallback_material {
            return self.change_material(current, edit, cycles, warnings);
        }
        let mut copy = self.materials[current].data.clone();
        edit.apply(&mut copy, warnings);
        self.items[id].material = Some(self.add_material(copy, cycles)?);
        Ok(())
    }

    fn describe(&self, id: usize) -> Value {
        let item = &self.items[id];
        let t = &item.node.local;
        let mut out = json!({
            "target": item.node.name,
            "position": numbers(&t.translation.to_array()),
            "scale": numbers(&t.scale.to_array()),
        });
        if let Some(mesh) = item.node.mesh {
            let prims = &self.meshes[mesh].prims;
            let mut names: Vec<&str> = prims
                .iter()
                .filter_map(|p| item.material.or(p.material))
                .map(|m| self.materials[m].data.name.as_str())
                .collect();
            names.dedup();
            out["materials"] = json!(names);
        }
        if let Some(p) = item.node.parent {
            out["parent"] = json!(self.items[p].node.name);
        }
        out
    }

    pub fn summary(&self) -> Value {
        const LIMIT: usize = 60;
        let names = |f: &dyn Fn(&Item) -> bool| {
            self.items
                .iter()
                .filter(|i| f(i))
                .map(|i| i.node.name.as_str())
                .collect::<Vec<_>>()
        };
        let objects = names(&|i| i.node.mesh.is_some());
        let triangles: usize = self
            .items
            .iter()
            .filter_map(|i| i.node.mesh)
            .map(|m| self.meshes[m].prims.iter().map(|p| p.indices.len() / 3).sum::<usize>())
            .sum();
        let materials: Vec<_> = self.materials.iter().map(|m| m.data.name.as_str()).collect();
        json!({
            "object_count": objects.len(),
            "objects": &objects[..objects.len().min(LIMIT)],
            "material_count": materials.len(),
            "materials": &materials[..materials.len().min(LIMIT)],
            "lights": names(&|i| i.node.light.is_some()),
            "cameras": names(&|i| i.node.camera.is_some()),
            "active_camera": self.camera.map(|c| self.items[c].node.name.as_str()),
            "triangles": triangles,
            "bounds": self.bounds().map(box_json),
        })
    }

    fn item_bounds(&self, id: usize) -> Option<(Vec3, Vec3)> {
        let (lo, hi) = self.meshes[self.items[id].node.mesh?].bounds?;
        let matrix = self.world_matrix(id);
        corners(lo, hi).map(|c| matrix.transform_point3(c)).map(|p| (p, p)).into_iter().reduce(union)
    }

    /// World bounds of everything visible.
    fn bounds(&self) -> Option<(Vec3, Vec3)> {
        (0..self.items.len())
            .filter(|id| self.is_visible(*id))
            .filter_map(|id| self.item_bounds(id))
            .reduce(union)
    }

    fn is_below(&self, id: usize, root: usize) -> bool {
        self.lineage(id).any(|i| i == root)
    }

    fn bounds_below(&self, root: usize) -> Option<(Vec3, Vec3)> {
        (root..self.items.len())
            .filter(|id| self.is_below(*id, root))
            .filter_map(|id| self.item_bounds(id))
            .reduce(union)
    }

    /// The active camera, or one that shows the whole scene.
    pub fn view(&self, aspect: f32) -> Result<View> {
        if let Some(id) = self.camera {
            return Ok(View {
                name: self.items[id].node.name.clone(),
                camera: self.items[id].node.camera.clone().unwrap(),
                matrix: self.world_matrix(id),
            });
        }
        Ok(perspective(self.bounds().ok_or_else(empty_scene)?, aspect))
    }

    /// Orbit seed for Studio. A perspective camera keeps its actual forward vector.
    /// Projecting the pivot onto it prevents the first drag from recentering the shot.
    pub fn viewport(&self) -> Value {
        let Some(bounds) = self.bounds() else { return Value::Null };
        let active = self.camera.is_some_and(|id| {
            self.items[id].node.camera.as_ref().is_some_and(|c| c.ortho.is_none())
        });
        let view = if active {
            // World::view includes every parent transform, just like the renderer.
            let Ok(view) = self.view(1.5) else { return Value::Null };
            view
        } else {
            perspective(bounds, 1.5)
        };
        let (_, rotation, eye) = view.matrix.to_scale_rotation_translation();
        let Some(forward) = (rotation * Vec3::NEG_Z).try_normalize() else {
            return Value::Null;
        };
        // For an explicitly framed shot, omit flat backdrops when finding the subject.
        let (lo, hi) = if active {
            (0..self.items.len())
                .filter(|&i| self.is_visible(i))
                .filter_map(|i| self.item_bounds(i))
                .filter(|&(a, b)| {
                    let span = b - a;
                    span.min_element() > span.max_element() * 1e-5
                })
                .reduce(union)
                .unwrap_or(bounds)
        } else {
            bounds
        };
        let depth = ((lo * 0.5 + hi * 0.5) - eye).dot(forward);
        let distance = if depth > 0.0 { depth } else { (hi - lo).length().max(1e-3) };
        let aim = eye + forward * distance;
        if !aim.is_finite() || aim == eye {
            return Value::Null;
        }
        json!({"eye": numbers(&eye.to_array()), "aim": numbers(&aim.to_array()),
               "vfov": number(view.camera.yfov.to_degrees())})
    }

    /// Front, right side, top and perspective around the scene or one object.
    pub fn around(&self, target: Option<&str>, aspect: f32) -> Result<[View; 4]> {
        let bounds = match target {
            Some(name) => {
                let id = self.find(name)?;
                self.bounds_below(id).ok_or_else(|| {
                    Error::new("bad_value", format!("{name} has no geometry to show"))
                })?
            }
            None => self.bounds().ok_or_else(empty_scene)?,
        };
        let (centre, half) = ((bounds.0 + bounds.1) / 2.0, (bounds.1 - bounds.0) / 2.0);
        let distance = half.length().max(1e-4);
        let scene = self.bounds().map_or(distance, |(a, b)| (b - a).length()).max(distance);
        let ortho = |name: &str, rotation: Quat, w: f32, h: f32| View {
            name: name.into(),
            camera: Camera {
                ortho: Some(h.max(w / aspect).max(1e-4) * 1.08),
                znear: distance * 1e-3,
                zfar: distance * 4.0 + scene * 2.0,
                ..Default::default()
            },
            // Just outside the target, so that nothing in front of it hides it.
            matrix: Mat4::from_rotation_translation(
                rotation,
                centre + rotation * Vec3::Z * distance * 1.05,
            ),
        };
        let quarter = std::f32::consts::FRAC_PI_2;
        Ok([
            ortho("front", Quat::IDENTITY, half.x, half.y),
            ortho("right", Quat::from_rotation_y(quarter), half.z, half.y),
            ortho("top", Quat::from_rotation_x(-quarter), half.x, half.z),
            View { name: "perspective".into(), ..perspective(bounds, aspect) },
        ])
    }

    /// Sends the lights, with a studio if the scene has none. Returns whether it has.
    pub fn prepare_lighting(&mut self, cycles: &Cycles) -> Result<bool> {
        let bounds = self.bounds().unwrap_or((Vec3::NEG_ONE, Vec3::ONE));
        let lit = self.environment.is_some() || self.items.iter().enumerate()
            .any(|(id, item)| item.node.light.is_some() && self.is_visible(id));
        if lit {
            for id in std::mem::take(&mut self.studio) {
                cycles.light_remove(id)?;
            }
            self.studio_bounds = None;
        } else if self.studio_bounds != Some(bounds) {
            self.place_studio(bounds, cycles)?;
        }
        let environment = self.environment.unwrap_or(if lit {
            DEFAULT_ENVIRONMENT
        } else {
            STUDIO_ENVIRONMENT
        });
        if self.sent_environment != Some(environment) {
            cycles.background(environment.0, environment.1)?;
            self.sent_environment = Some(environment);
        }
        Ok(lit)
    }

    /// Problems the scene has regardless of the pixels.
    pub fn problems(&self, view: &View, aspect: f32, lit: bool, warnings: &mut Vec<Warning>) {
        if !lit {
            warnings.push(Warning::new("no_light", "the scene has no light; studio light was used"));
        }
        let mut outside = Vec::new();
        let mut meshes = 0;
        for id in (0..self.items.len()).filter(|id| self.is_visible(*id)) {
            if let Some((lo, hi)) = self.item_bounds(id) {
                meshes += 1;
                if !in_frame(view, aspect, lo, hi) {
                    outside.push(self.items[id].node.name.as_str());
                }
            }
        }
        if !outside.is_empty() {
            let more = if outside.len() > 5 { ", ..." } else { "" };
            let names = outside[..outside.len().min(5)].join(", ");
            let message = format!("{} of {meshes} objects are outside the picture: {names}{more}", outside.len());
            warnings.push(Warning::new("out_of_frame", message));
        }
        let mut lost: Vec<_> = self
            .materials
            .iter()
            .flat_map(|m| m.data.textures())
            .map(|t| &t.path)
            .filter(|p| !p.is_file())
            .collect();
        lost.sort();
        lost.dedup();
        let lost = lost.len() + self.source_warnings.iter().filter(|w| w.code == "missing_texture").count();
        if lost > 0 {
            warnings.push(Warning::new("missing_texture", format!("{lost} texture files are missing")));
        }
    }

    pub fn inspect(&self, mut a: Args) -> Result<Value> {
        let (target, material) = (a.string("target")?, a.string("material")?);
        let filter = a.string("filter")?.unwrap_or_default().to_lowercase();
        let offset = a.integer("offset", 0, i32::MAX as i64)?.unwrap_or(0) as usize;
        let limit = a.integer("limit", 1, 1000)?.unwrap_or(50) as usize;
        a.finish()?;
        if let Some(name) = material {
            return Ok(self.inspect_material(self.find_material(&name)?));
        }
        match target {
            Some(t) if t == "environment" && !self.names.contains_key("environment") => {
                let (color, strength) = self.environment.unwrap_or(DEFAULT_ENVIRONMENT);
                Ok(json!({"target": t, "color": numbers(&color), "strength": number(strength),
                    "default": self.environment.is_none()}))
            }
            Some(t) if t == "camera" && self.camera.is_some() && !self.names.contains_key("camera") => {
                Ok(self.inspect_item(self.camera.unwrap()))
            }
            Some(t) => Ok(self.inspect_item(self.find(&t)?)),
            None => {
                let ids: Vec<usize> = (0..self.items.len())
                    .filter(|id| self.items[*id].node.name.to_lowercase().contains(&filter))
                    .collect();
                let list: Vec<Value> = ids
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(|id| {
                        let mut v = json!({"name": self.items[*id].node.name, "type": self.kind(*id)});
                        if let Some(b) = self.item_bounds(*id) {
                            v["bounds"] = box_json(b);
                        }
                        if !self.is_visible(*id) {
                            v["visible"] = json!(false);
                        }
                        v
                    })
                    .collect();
                Ok(json!({"total": ids.len(), "offset": offset, "items": list}))
            }
        }
    }

    fn kind(&self, id: usize) -> &'static str {
        let node = &self.items[id].node;
        match &node.light {
            _ if node.mesh.is_some() => "mesh",
            Some(Light { kind: LightKind::Point, .. }) => "point_light",
            Some(Light { kind: LightKind::Spot, .. }) => "spot_light",
            Some(Light { kind: LightKind::Sun, .. }) => "sun",
            Some(Light { kind: LightKind::Area, .. }) => "area_light",
            None if node.camera.is_some() => "camera",
            None => "group",
        }
    }

    fn inspect_item(&self, id: usize) -> Value {
        let mut out = self.describe(id);
        let node = &self.items[id].node;
        let (z, y, x) = node.local.rotation.to_euler(EulerRot::ZYX);
        let degrees = |v: f32| (v.to_degrees() as f64 * 1e3).round() / 1e3 + 0.0;
        out["type"] = json!(self.kind(id));
        out["rotation"] = json!([x, y, z].map(degrees));
        out["world_position"] = measured(self.world_matrix(id).w_axis.truncate());
        out["visible"] = json!(self.is_visible(id));
        let children: Vec<_> = self
            .items
            .iter()
            .filter(|i| i.node.parent == Some(id))
            .map(|i| i.node.name.as_str())
            .collect();
        if !children.is_empty() {
            out["child_count"] = json!(children.len());
            out["children"] = json!(&children[..children.len().min(50)]);
        }
        if let Some(b) = self.bounds_below(id) {
            out["bounds"] = box_json(b);
            out["size"] = measured(b.1 - b.0);
        }
        if let Some(mesh) = node.mesh {
            let prims = &self.meshes[mesh].prims;
            out["vertices"] = json!(prims.iter().map(|p| p.positions.len()).sum::<usize>());
            out["triangles"] = json!(prims.iter().map(|p| p.indices.len() / 3).sum::<usize>());
        }
        if let Some(l) = &node.light {
            out["color"] = numbers(&l.color);
            out["power"] = number(l.power);
            match l.kind {
                LightKind::Sun => out["angle"] = json!(degrees(l.sun_angle)),
                LightKind::Area => out["size"] = numbers(&l.size),
                _ => out["radius"] = number(l.radius),
            }
            if l.kind == LightKind::Spot {
                out["angle"] = json!(degrees(l.spot_angle));
                out["blend"] = number(l.spot_blend);
            }
        }
        if let Some(c) = &node.camera {
            match c.ortho {
                Some(half) => out["ortho_height"] = number(half * 2.0),
                None => out["fov"] = json!(degrees(c.yfov)),
            }
            out["aperture_radius"] = number(c.aperture_radius);
            out["focus_distance"] = number(c.focus_distance);
            out["active"] = json!(self.camera == Some(id));
        }
        out
    }

    fn inspect_material(&self, id: usize) -> Value {
        let m = &self.materials[id].data;
        let users: Vec<_> = self
            .items
            .iter()
            .filter(|i| {
                i.node.mesh.is_some_and(|mesh| match i.material {
                    Some(m) => m == id,
                    None => self.meshes[mesh].prims.iter().any(|p| p.material == Some(id)),
                })
            })
            .map(|i| i.node.name.as_str())
            .collect();
        let textures: serde_json::Map<String, Value> = m
            .named_textures()
            .into_iter()
            .filter_map(|(name, t)| Some((name.into(), json!(t.as_ref()?.path))))
            .collect();
        json!({
            "material": m.name,
            "color": numbers(&m.base[..3]),
            "alpha": number(m.base[3]),
            "alpha_mode": format!("{:?}", m.alpha).to_lowercase(),
            "metallic": number(m.metallic),
            "roughness": number(m.roughness),
            "ior": number(m.ior),
            "specular": number(m.specular),
            "transmission": number(m.transmission),
            "coat": number(m.coat),
            "coat_roughness": number(m.coat_roughness),
            "emission": numbers(&m.emission),
            "emission_strength": number(m.emission_strength),
            "textures": textures,
            "used_by_count": users.len(),
            "used_by": &users[..users.len().min(50)],
        })
    }

    /// Snapshot for undo. A mesh may be instanced with distinct material
    /// overrides, whereas Document stores material indices per primitive.
    pub fn document(&self) -> Document {
        let mut doc = Document {
            materials: self.materials.iter().map(|m| m.data.clone()).collect(),
            active_camera: self.camera,
            environment: self.environment,
            warnings: self.source_warnings.clone(),
            ..Default::default()
        };
        let mut variants = HashMap::new();
        for item in &self.items {
            let mut node = item.node.clone();
            node.mesh = node.mesh.map(|mesh| {
                *variants.entry((mesh, item.material)).or_insert_with(|| {
                    let mut prims = self.meshes[mesh].prims.clone();
                    if item.material.is_some() {
                        for p in &mut prims {
                            p.material = item.material;
                        }
                    }
                    doc.meshes.push(prims);
                    doc.meshes.len() - 1
                })
            });
            doc.nodes.push(node);
        }
        doc
    }

    pub fn export(&self, path: &Path) -> Result<Vec<Warning>> {
        if self.items.is_empty() {
            return Err(empty_scene());
        }
        export::write(path, &export::Scene {
            nodes: self.items.iter().map(|i| (&i.node, i.material)).collect(),
            meshes: self.meshes.iter().map(|m| m.prims.as_slice()).collect(),
            materials: self.materials.iter().map(|m| &m.data).collect(),
            active_camera: self.camera,
            environment: self.environment,
        })
    }

    /// Key, fill and rim area lights around the scene.
    fn place_studio(&mut self, bounds: (Vec3, Vec3), cycles: &Cycles) -> Result<()> {
        let centre = (bounds.0 + bounds.1) / 2.0;
        let radius = ((bounds.1 - bounds.0).length() / 2.0).max(1e-3);
        self.studio.resize(3, -1);
        for (id, (direction, size, irradiance)) in self.studio.iter_mut().zip([
            (Vec3::new(-0.7, 0.9, 0.8), 1.6, 2.4),
            (Vec3::new(1.0, 0.3, 0.7), 2.4, 0.7),
            (Vec3::new(0.3, 0.9, -1.0), 1.6, 1.8),
        ]) {
            let distance = radius * 3.0;
            let position = centre + direction.normalize() * distance;
            let light = Light {
                kind: LightKind::Area,
                power: irradiance * std::f32::consts::PI * distance * distance,
                size: [radius * size; 2],
                ..Default::default()
            };
            let matrix =
                Mat4::from_rotation_translation(look_rotation(position, centre)?, position);
            cycles.light(&light, matrix, true, id)?;
        }
        self.studio_bounds = Some(bounds);
        Ok(())
    }
}

fn empty_scene() -> Error {
    Error::new("empty_scene", "the scene is empty; use open or create first")
}

fn union(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> (Vec3, Vec3) {
    (a.0.min(b.0), a.1.max(b.1))
}

/// Computed values to 0.01 mm, which hides float rounding.
fn measured(v: Vec3) -> Value {
    v.to_array().iter().map(|v| json!(format!("{v:.5}").parse::<f64>().unwrap_or(0.0) + 0.0)).collect()
}

fn box_json((lo, hi): (Vec3, Vec3)) -> Value {
    json!({"min": measured(lo), "max": measured(hi)})
}

fn perspective(bounds: (Vec3, Vec3), aspect: f32) -> View {
    let size = (bounds.1 - bounds.0).length().max(1e-4);
    let camera = Camera { znear: size * 1e-4, zfar: size * 1e3, ..Default::default() };
    View { name: "auto".into(), matrix: frame(bounds, &camera, aspect).matrix(), camera }
}

/// False when the whole box lies beyond one side of the picture.
fn in_frame(view: &View, aspect: f32, lo: Vec3, hi: Vec3) -> bool {
    let (_, rotation, translation) = view.matrix.to_scale_rotation_translation();
    let to_camera = Mat4::from_rotation_translation(rotation, translation).inverse();
    let points = corners(lo, hi).map(|c| to_camera.transform_point3(c));
    let tan = (view.camera.yfov / 2.0).tan();
    let half = |p: &Vec3| view.camera.ortho.unwrap_or(-p.z * tan);
    let beyond = |test: &dyn Fn(&Vec3) -> bool| points.iter().all(test);
    !(beyond(&|p| -p.z < view.camera.znear)
        || beyond(&|p| p.x > half(p) * aspect)
        || beyond(&|p| -p.x > half(p) * aspect)
        || beyond(&|p| p.y > half(p))
        || beyond(&|p| -p.y > half(p)))
}

fn corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        )
    })
}

/// Three-quarter view from the front that fits the bounds with a small margin.
fn frame((lo, hi): (Vec3, Vec3), camera: &Camera, aspect: f32) -> Trs {
    let centre = (lo + hi) / 2.0;
    let back = Vec3::new(0.55, 0.42, 1.0).normalize();
    let rotation = look_rotation(back, Vec3::ZERO).unwrap();
    let tan = (camera.yfov / 2.0).tan();
    let distance = corners(lo, hi)
        .iter()
        .map(|c| {
            let p = rotation.inverse() * (*c - centre);
            p.z + (p.y.abs() / tan).max(p.x.abs() / (tan * aspect))
        })
        .fold(1e-4, f32::max);
    Trs { translation: centre + back * distance * 1.1, rotation, scale: Vec3::ONE }
}

fn not_found<'a>(what: &str, name: &str, all: impl Iterator<Item = &'a str>) -> Error {
    let lower = name.to_lowercase();
    let mut near: Vec<(usize, &str)> = all
        .map(|n| (distance(&lower, &n.to_lowercase()), n))
        .filter(|(d, n)| *d <= name.len() / 2 || n.to_lowercase().contains(&lower))
        .collect();
    near.sort();
    let names: Vec<_> = near.iter().take(5).map(|(_, n)| *n).collect();
    let hint = if names.is_empty() {
        "; status lists the names".into()
    } else {
        format!("; similar: {}", names.join(", "))
    };
    Error::new("not_found", format!("no {what} named {name}{hint}"))
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, cb) in b.iter().enumerate() {
            let next = (diagonal + (ca != *cb) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            diagonal = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_uses_parent_rotation_and_ignores_flat_backdrops() {
        let mut world = World::default();
        assert!(world.viewport().is_null());
        let subject = world.add_mesh(vec![shapes::cube([1.0; 3])]);
        world.add_node(Node { mesh: Some(subject), ..Default::default() }, None);
        let floor = world.add_mesh(vec![shapes::plane([100.0; 2])]);
        let mut ground = Node { mesh: Some(floor), ..Default::default() };
        ground.local.translation = Vec3::new(30.0, -0.5, 0.0);
        world.add_node(ground, None);
        let mut rig = Node::default();
        rig.local.rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let parent = world.add_node(rig, None);
        let mut hero = Node {
            parent: Some(parent),
            camera: Some(Camera::default()),
            ..Default::default()
        };
        hero.local.translation = Vec3::Z * 4.0;
        world.camera = Some(world.add_node(hero, None));
        let view = world.viewport();
        let position = |field: &str| {
            let xyz: [f32; 3] = serde_json::from_value(view[field].clone()).unwrap();
            Vec3::from(xyz)
        };
        assert!(position("eye").abs_diff_eq(Vec3::X * 4.0, 1e-5));
        assert!(position("aim").abs_diff_eq(Vec3::ZERO, 1e-5));
    }

    #[test]
    fn temporary_view_requires_a_valid_pair_and_handles_poles() {
        let parse = |v| View::temporary(&mut Args::new(v).unwrap());
        assert!(parse(json!({})).unwrap().is_none());
        for invalid in [
            json!({"vfov":30}),
            json!({"eye":[1,2,3]}),
            json!({"aim":[1,2,3]}),
            json!({"eye":[0,0,0],"aim":[0,0,0]}),
            json!({"eye":[0,0,1],"aim":[0,0,0],"vfov":180}),
        ] {
            assert!(parse(invalid).is_err());
        }
        let view = parse(json!({"eye":[0,1,0],"aim":[0,0,0],"vfov":27})).unwrap().unwrap();
        assert!(view.matrix.transform_vector3(Vec3::NEG_Z).abs_diff_eq(Vec3::NEG_Y, 1e-5));
        assert!((view.camera.yfov.to_degrees() - 27.0).abs() < 1e-4);
    }

    #[test]
    fn automatic_framing_shows_every_corner() {
        let bounds = (Vec3::new(-3.0, 0.0, -1.0), Vec3::new(5.0, 2.0, 4.0));
        for aspect in [16.0 / 9.0, 9.0 / 16.0] {
            let camera = Camera::default();
            let view = frame(bounds, &camera, aspect).matrix().inverse();
            let tan = (camera.yfov / 2.0).tan();
            for c in corners(bounds.0, bounds.1) {
                let p = view.transform_point3(c);
                assert!(p.z < 0.0);
                assert!(p.y.abs() <= -p.z * tan && p.x.abs() <= -p.z * tan * aspect);
            }
        }
    }

    #[test]
    fn objects_outside_the_picture_are_found() {
        let view = View { name: String::new(), camera: Camera::default(), matrix: Mat4::IDENTITY };
        let at = |c: Vec3| in_frame(&view, 1.0, c - 0.5, c + 0.5);
        assert!(at(Vec3::new(0.0, 0.0, -5.0)) && at(Vec3::ZERO));
        assert!(!at(Vec3::new(0.0, 0.0, 5.0)) && !at(Vec3::new(9.0, 0.0, -5.0)));
        assert!(!at(Vec3::new(0.0, -9.0, -5.0)));
    }

    #[test]
    fn look_rotation_points_forward() {
        for to in [Vec3::new(1.0, 2.0, 3.0), Vec3::Y * 5.0, Vec3::NEG_Y] {
            let q = look_rotation(Vec3::ZERO, to).unwrap();
            assert!((q * Vec3::NEG_Z).abs_diff_eq(to.normalize(), 1e-5));
        }
    }

    #[test]
    fn missing_names_get_suggestions() {
        let e = not_found("object", "Cub", ["cube", "lamp"].into_iter());
        assert!(e.message.contains("similar: cube"), "{}", e.message);
    }
}
