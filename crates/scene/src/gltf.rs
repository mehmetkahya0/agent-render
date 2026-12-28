//! glTF 2.0 / GLB loader. Anything it cannot represent is reported as a warning.
use crate::*;
use base64::Engine;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// Lumens per watt used by the glTF "spec" light units, as in Blender.
pub(crate) const LUMENS_PER_WATT: f32 = 683.0;

const SUPPORTED: &[&str] = &[
    "KHR_lights_punctual",
    "KHR_texture_transform",
    "KHR_materials_transmission",
    "KHR_materials_ior",
    "KHR_materials_clearcoat",
    "KHR_materials_emissive_strength",
    "KHR_materials_specular",
    "KHR_mesh_quantization",
    "EXT_texture_webp",
];

fn bad(message: impl Into<String>) -> Error {
    Error::new("bad_gltf", message)
}

fn io(path: &Path, e: std::io::Error) -> Error {
    let code = if e.kind() == std::io::ErrorKind::NotFound { "file_not_found" } else { "io_error" };
    Error::new(code, format!("{}: {e}", path.display()))
}

fn num(v: &Value, default: f32) -> f32 {
    v.as_f64().map(|x| x as f32).filter(|x| x.is_finite()).unwrap_or(default)
}

fn nums<const N: usize>(v: &Value, default: [f32; N]) -> [f32; N] {
    match v.as_array() {
        Some(a) if a.len() >= N => std::array::from_fn(|i| num(&a[i], default[i])),
        _ => default,
    }
}

fn index(v: &Value) -> Option<usize> {
    v.as_u64().map(|i| i as usize)
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}

/// Name-based commands need stable handles. Reserve all original labels first
/// so repeated "Cube" nodes never steal a real node's "Cube.001" label.
fn unique_names<'a>(names: impl Iterator<Item = &'a mut String>, fallback: &str) -> usize {
    let names: Vec<_> = names.collect();
    let mut reserved: HashSet<_> = names.iter().map(|n| n.to_string()).collect();
    let mut next = HashMap::<String, usize>::new();
    let mut seen = HashSet::new();
    let mut changed = 0;
    for (i, name) in names.into_iter().enumerate() {
        if name.trim().is_empty() {
            *name = format!("{fallback}_{i}");
            changed += 1;
            if reserved.insert(name.clone()) {
                continue;
            }
        } else if seen.insert(name.clone()) {
            continue;
        } else {
            changed += 1;
        }
        let counter = next.entry(name.clone()).or_default();
        loop {
            *counter += 1;
            let candidate = format!("{name}.{:03}", *counter);
            if reserved.insert(candidate.clone()) {
                *name = candidate;
                break;
            }
        }
    }
    changed
}

struct Loader<'a> {
    json: &'a Value,
    dir: &'a Path,
    buffers: Vec<Vec<u8>>,
    texture_dir: &'a Path,
    images: HashMap<usize, Option<PathBuf>>,
    warnings: BTreeMap<(&'static str, String), usize>,
}

/// `texture_dir` receives embedded images, named by content hash.
pub fn load(path: &Path, texture_dir: &Path) -> Result<Document> {
    let data = std::fs::read(path).map_err(|e| io(path, e))?;
    let (json, bin) = split(&data)?;
    let json: Value = serde_json::from_slice(json).map_err(|e| bad(format!("invalid JSON: {e}")))?;
    if !json["asset"]["version"].as_str().is_some_and(|v| v.starts_with("2.")) {
        return Err(bad("only glTF 2.x is supported"));
    }
    for name in list(&json["extensionsRequired"]).iter().filter_map(|v| v.as_str()) {
        if ["KHR_draco_mesh_compression", "EXT_meshopt_compression", "KHR_meshopt_compression"]
            .contains(&name)
        {
            return Err(Error::new(
                "unsupported_extension",
                format!("{name} is required by the file; export without geometry compression"),
            ));
        }
        if !SUPPORTED.contains(&name) {
            return Err(Error::new("unsupported_extension", format!("{name} is required by the file")));
        }
    }
    let mut loader = Loader {
        json: &json,
        dir: path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")),
        buffers: Vec::new(),
        texture_dir,
        images: HashMap::new(),
        warnings: BTreeMap::new(),
    };
    loader.load_buffers(bin)?;
    loader.document()
}

fn split(data: &[u8]) -> Result<(&[u8], Option<&[u8]>)> {
    if !data.starts_with(b"glTF") {
        return Ok((data, None));
    }
    let word = |at: usize| -> Result<usize> {
        let b = data.get(at..at + 4).ok_or_else(|| bad("truncated GLB"))?;
        Ok(u32::from_le_bytes(b.try_into().unwrap()) as usize)
    };
    if word(4)? != 2 || word(8)? != data.len() || !data.len().is_multiple_of(4) {
        return Err(bad("invalid GLB version or length"));
    }
    let (mut at, mut json, mut bin) = (12, None, None);
    while at + 8 <= data.len() {
        let (len, kind) = (word(at)?, word(at + 4)?);
        if !len.is_multiple_of(4) || (at == 12 && kind != 0x4E4F534A) {
            return Err(bad("invalid GLB chunk alignment or order"));
        }
        let chunk = data.get(at + 8..at + 8 + len).ok_or_else(|| bad("truncated GLB chunk"))?;
        match kind {
            0x4E4F534A if json.is_none() => json = Some(chunk),
            0x004E4942 if bin.is_none() => bin = Some(chunk),
            0x4E4F534A | 0x004E4942 => return Err(bad("duplicate GLB chunk")),
            _ => {}
        }
        at += 8 + len;
    }
    if at != data.len() {
        return Err(bad("incomplete GLB chunk"));
    }
    Ok((json.ok_or_else(|| bad("GLB has no JSON chunk"))?, bin))
}

fn percent_decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| b.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn find_extensions(v: &Value, found: &mut BTreeMap<String, usize>) {
    match v {
        Value::Object(map) => {
            for (key, child) in map {
                if key == "extensions" {
                    for name in child.as_object().into_iter().flat_map(|m| m.keys()) {
                        *found.entry(name.clone()).or_default() += 1;
                    }
                }
                if key != "extras" {
                    find_extensions(child, found);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|c| find_extensions(c, found)),
        _ => {}
    }
}

impl Loader<'_> {
    fn warn(&mut self, code: &'static str, message: impl Into<String>) {
        *self.warnings.entry((code, message.into())).or_default() += 1;
    }

    /// Data URIs and files next to the document. Other schemes are refused.
    fn fetch(&self, uri: &str) -> Result<Vec<u8>> {
        if let Some(rest) = uri.strip_prefix("data:") {
            let (_, data) = rest.split_once(";base64,").ok_or_else(|| bad("bad data URI"))?;
            return base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|e| bad(format!("bad base64: {e}")));
        }
        // Validate after decoding so encoded drive letters, UNC paths and parent
        // components cannot turn a model into a request for an unrelated file.
        let decoded = percent_decode(uri).replace('\\', "/");
        if decoded.contains(':') || decoded.starts_with('/') || decoded.split('/').any(|c| c == "..") {
            return Err(bad("expected a relative URI within the glTF folder"));
        }
        let path = self.dir.join(decoded);
        let root = self.dir.canonicalize().map_err(|e| io(self.dir, e))?;
        let resolved = path.canonicalize().map_err(|e| io(&path, e))?;
        if !resolved.starts_with(root) || !resolved.is_file() {
            return Err(bad("glTF resource must be a file within the glTF folder"));
        }
        std::fs::read(&resolved).map_err(|e| io(&path, e))
    }

    fn load_buffers(&mut self, bin: Option<&[u8]>) -> Result<()> {
        for (i, buffer) in list(&self.json["buffers"]).iter().enumerate() {
            let mut data = match buffer["uri"].as_str() {
                Some(uri) => self.fetch(uri)?,
                None if i == 0 => bin.ok_or_else(|| bad("missing GLB binary chunk"))?.to_vec(),
                None => return Err(bad(format!("buffer {i} has no data"))),
            };
            let size = index(&buffer["byteLength"]).ok_or_else(|| bad("buffer without length"))?;
            if size == 0 || size > data.len() {
                return Err(bad(format!("invalid size for buffer {i}")));
            }
            // A GLB BIN chunk may contain up to three trailing padding bytes.
            data.truncate(size);
            self.buffers.push(data);
        }
        Ok(())
    }

    /// Bytes from a buffer view starting at `offset`, plus its stride (0 when packed).
    fn view(&self, id: usize, offset: usize) -> Result<(&[u8], usize)> {
        let v = &self.json["bufferViews"][id];
        let buffer = index(&v["buffer"])
            .and_then(|b| self.buffers.get(b))
            .ok_or_else(|| bad(format!("bufferView {id} is invalid")))?;
        let start = index(&v["byteOffset"]).unwrap_or(0);
        let len = index(&v["byteLength"]).unwrap_or(0);
        let bytes = start
            .checked_add(len)
            .and_then(|end| buffer.get(start..end))
            .and_then(|b| b.get(offset..))
            .ok_or_else(|| bad(format!("bufferView {id} is out of range")))?;
        Ok((bytes, index(&v["byteStride"]).unwrap_or(0)))
    }

    fn elements(
        &self,
        view: usize,
        offset: usize,
        count: usize,
        kind: u64,
        comps: usize,
        normalized: bool,
    ) -> Result<Vec<f64>> {
        let size = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err(bad(format!("unknown component type {kind}"))),
        };
        let (bytes, stride) = self.view(view, offset)?;
        if stride != 0 && (stride < size * comps || stride > 252 || !stride.is_multiple_of(4)) {
            return Err(bad("invalid accessor stride"));
        }
        let stride = if stride == 0 { size * comps } else { stride };
        let needed = count.checked_sub(1).map_or(Some(0), |n| {
            n.checked_mul(stride).and_then(|n| n.checked_add(size * comps))
        });
        if needed.is_none_or(|n| n > bytes.len()) {
            return Err(bad("accessor is out of range"));
        }
        let mut out = Vec::with_capacity(count * comps);
        for i in 0..count {
            for c in 0..comps {
                let b = &bytes[i * stride + c * size..];
                let int = |v: f64, max: f64| if normalized { (v / max).max(-1.0) } else { v };
                out.push(match kind {
                    5120 => int(b[0] as i8 as f64, 127.0),
                    5121 => int(b[0] as f64, 255.0),
                    5122 => int(i16::from_le_bytes([b[0], b[1]]) as f64, 32767.0),
                    5123 => int(u16::from_le_bytes([b[0], b[1]]) as f64, 65535.0),
                    5125 => int(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64, 4294967295.0),
                    _ => {
                        let x = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                        if !x.is_finite() {
                            return Err(bad("accessor has non-finite values"));
                        }
                        x as f64
                    }
                });
            }
        }
        Ok(out)
    }

    fn accessor(&self, id: usize, comps: usize) -> Result<Vec<f64>> {
        let a = &self.json["accessors"][id];
        let expected = ["", "SCALAR", "VEC2", "VEC3", "VEC4"][comps];
        if a["type"].as_str() != Some(expected) {
            return Err(bad(format!("accessor {id} is not {expected}")));
        }
        let count = index(&a["count"]).ok_or_else(|| bad("accessor without count"))?;
        let kind = a["componentType"].as_u64().unwrap_or(0);
        let normalized = a["normalized"].as_bool().unwrap_or(false);
        // A sparse accessor can claim arbitrary capacity even when backed by
        // only a few bytes. Bound the expanded representation before allocation.
        if count == 0 || count > 64 * 1024 * 1024 / comps {
            return Err(bad("invalid accessor count or expanded accessor larger than 512 MiB"));
        }
        if comps == 1 && (!matches!(kind, 5121 | 5123 | 5125) || normalized) {
            return Err(bad("indices must be unsigned integers"));
        }
        let offset = index(&a["byteOffset"]).unwrap_or(0);
        let mut out = match index(&a["bufferView"]) {
            Some(view) => self.elements(view, offset, count, kind, comps, normalized)?,
            None => vec![0.0; count * comps],
        };
        let sparse = &a["sparse"];
        if let Some(n) = index(&sparse["count"]) {
            let index_type = sparse["indices"]["componentType"].as_u64().unwrap_or(0);
            if n == 0 || n > count || !matches!(index_type, 5121 | 5123 | 5125) {
                return Err(bad("invalid sparse index type or count"));
            }
            let read = |part: &Value, kind: u64, comps: usize, normalized: bool| {
                let view = index(&part["bufferView"]).ok_or_else(|| bad("bad sparse accessor"))?;
                let offset = index(&part["byteOffset"]).unwrap_or(0);
                self.elements(view, offset, n, kind, comps, normalized)
            };
            let at = read(&sparse["indices"], index_type, 1, false)?;
            if at.windows(2).any(|w| w[0] >= w[1]) {
                return Err(bad("sparse indices must be strictly increasing"));
            }
            let values = read(&sparse["values"], kind, comps, normalized)?;
            for (i, at) in at.iter().enumerate() {
                let at = *at as usize * comps;
                out.get_mut(at..at + comps)
                    .ok_or_else(|| bad("sparse index out of range"))?
                    .copy_from_slice(&values[i * comps..(i + 1) * comps]);
            }
        }
        Ok(out)
    }

    fn vectors<const N: usize>(&self, id: &Value) -> Result<Option<Vec<[f32; N]>>> {
        let Some(id) = index(id) else { return Ok(None) };
        let flat = self.accessor(id, N)?;
        Ok(Some(flat.chunks(N).map(|c| std::array::from_fn(|i| c[i] as f32)).collect()))
    }

    fn image(&mut self, id: usize) -> Result<Option<PathBuf>> {
        if let Some(known) = self.images.get(&id) {
            return Ok(known.clone());
        }
        let image = &self.json["images"][id];
        let bytes = match (image["uri"].as_str(), index(&image["bufferView"])) {
            (Some(uri), _) => self.fetch(uri),
            (None, Some(view)) => self.view(view, 0).map(|(b, _)| b.to_vec()),
            _ => Err(bad(format!("image {id} has no data"))),
        };
        let path = match bytes {
            Err(e) => {
                self.warn("missing_texture", format!("image {id} was skipped: {}", e.message));
                None
            }
            Ok(bytes) => {
                let ext = match bytes.as_slice() {
                    [0x89, b'P', b'N', b'G', ..] => "png",
                    [0xFF, 0xD8, ..] => "jpg",
                    [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
                    _ => "",
                };
                if ext.is_empty() {
                    self.warn("unsupported_image", format!("image {id} is not PNG, JPEG or WebP"));
                    None
                } else {
                    let hash = Sha256::digest(&bytes);
                    let hex: String = hash[..12].iter().map(|b| format!("{b:02x}")).collect();
                    let path = self.texture_dir.join(format!("{hex}.{ext}"));
                    let size = std::fs::metadata(&path).map(|m| m.len()).ok();
                    if size != Some(bytes.len() as u64) {
                        export::write_atomic(&path, &bytes)?;
                    }
                    Some(path)
                }
            }
        };
        self.images.insert(id, path.clone());
        Ok(path)
    }

    fn texture(&mut self, info: &Value, srgb: bool) -> Result<Option<Texture>> {
        let Some(id) = index(&info["index"]) else { return Ok(None) };
        let json = self.json;
        let tex = &json["textures"][id];
        let source = index(&tex["extensions"]["EXT_texture_webp"]["source"])
            .or_else(|| index(&tex["source"]));
        let Some(source) = source else {
            self.warn("missing_texture", format!("texture {id} has no usable image"));
            return Ok(None);
        };
        let Some(path) = self.image(source)? else { return Ok(None) };
        let sampler = index(&tex["sampler"]).map_or(&Value::Null, |s| &json["samplers"][s]);
        let wrap = |v: &Value| match v.as_u64() {
            Some(33071) => Wrap::Clamp,
            Some(33648) => Wrap::Mirror,
            _ => Wrap::Repeat,
        };
        let nearest = |v: &Value| v.as_u64().map(|f| matches!(f, 9728 | 9984 | 9986));
        let filter = (nearest(&sampler["minFilter"]), nearest(&sampler["magFilter"]));
        let ext = &info["extensions"]["KHR_texture_transform"];
        let transform = ext.is_object().then(|| {
            // Same conversion as Blender: glTF has v pointing down.
            let offset = nums(&ext["offset"], [0.0, 0.0]);
            let scale = nums(&ext["scale"], [1.0, 1.0]);
            let rotation = num(&ext["rotation"], 0.0);
            UvTransform {
                offset: [
                    offset[0] + scale[1] * rotation.sin(),
                    1.0 - offset[1] - scale[1] * rotation.cos(),
                ],
                rotation,
                scale,
            }
        });
        let uv = index(&ext["texCoord"]).or(index(&info["texCoord"])).unwrap_or(0) as u32;
        if uv > 1 {
            self.warn("unsupported_uv", format!("TEXCOORD_{uv} is not supported, texture skipped"));
            return Ok(None);
        }
        Ok(Some(Texture {
            path,
            uv,
            srgb,
            nearest: matches!(
                filter,
                (Some(true), Some(true)) | (Some(true), None) | (None, Some(true))
            ),
            wrap: [wrap(&sampler["wrapS"]), wrap(&sampler["wrapT"])],
            transform,
        }))
    }

    fn material(&mut self, id: usize, m: &Value) -> Result<Material> {
        let pbr = &m["pbrMetallicRoughness"];
        let ext = &m["extensions"];
        let extra = &m["extras"]["agent_render"];
        let coat = &ext["KHR_materials_clearcoat"];
        let specular = &ext["KHR_materials_specular"];
        let transmission = &ext["KHR_materials_transmission"];
        let strength = &ext["KHR_materials_emissive_strength"]["emissiveStrength"];
        if m["occlusionTexture"].is_object() {
            self.warn("ignored_occlusion", "occlusion textures are not used by path tracing");
        }
        Ok(Material {
            name: m["name"].as_str().map_or_else(|| format!("material_{id}"), str::to_owned),
            base: nums(&extra["base"], nums(&pbr["baseColorFactor"], [1.0; 4])),
            metallic: num(&pbr["metallicFactor"], 1.0),
            roughness: num(&pbr["roughnessFactor"], 1.0),
            ior: num(&ext["KHR_materials_ior"]["ior"], 1.5),
            specular: num(&extra["specular"], num(&specular["specularFactor"], 1.0)),
            specular_tint: nums(&specular["specularColorFactor"], [1.0; 3]),
            transmission: num(&transmission["transmissionFactor"], 0.0),
            coat: num(&coat["clearcoatFactor"], 0.0),
            coat_roughness: num(&coat["clearcoatRoughnessFactor"], 0.0),
            emission: nums(&extra["emission"], nums(&m["emissiveFactor"], [0.0; 3])),
            emission_strength: num(&extra["emission_strength"], num(strength, 1.0)),
            alpha: match m["alphaMode"].as_str() {
                Some("MASK") => Alpha::Mask,
                Some("BLEND") => Alpha::Blend,
                _ => Alpha::Opaque,
            },
            alpha_cutoff: num(&m["alphaCutoff"], 0.5),
            normal_scale: num(&m["normalTexture"]["scale"], 1.0),
            coat_normal_scale: num(&coat["clearcoatNormalTexture"]["scale"], 1.0),
            base_tex: self.texture(&pbr["baseColorTexture"], true)?,
            mr_tex: self.texture(&pbr["metallicRoughnessTexture"], false)?,
            normal_tex: self.texture(&m["normalTexture"], false)?,
            emission_tex: self.texture(&m["emissiveTexture"], true)?,
            transmission_tex: self.texture(&transmission["transmissionTexture"], false)?,
            coat_tex: self.texture(&coat["clearcoatTexture"], false)?,
            coat_roughness_tex: self.texture(&coat["clearcoatRoughnessTexture"], false)?,
            coat_normal_tex: self.texture(&coat["clearcoatNormalTexture"], false)?,
            specular_tex: self.texture(&specular["specularTexture"], false)?,
            specular_tint_tex: self.texture(&specular["specularColorTexture"], true)?,
        })
    }

    fn primitive(&mut self, p: &Value) -> Result<Option<Primitive>> {
        let mode = p["mode"].as_u64().unwrap_or(4);
        if !(4..=6).contains(&mode) {
            self.warn("unsupported_primitive", "points and lines were skipped");
            return Ok(None);
        }
        let attrs = &p["attributes"];
        for name in attrs.as_object().into_iter().flat_map(|m| m.keys()) {
            if name.starts_with("COLOR_") {
                self.warn("ignored_vertex_colors", "vertex colours are not supported");
            }
        }
        if !list(&p["targets"]).is_empty() {
            self.warn("ignored_morph_targets", "morph targets are not supported, base shape used");
        }
        let Some(positions) = self.vectors::<3>(&attrs["POSITION"])? else {
            self.warn("unsupported_primitive", "a primitive without POSITION was skipped");
            return Ok(None);
        };
        let n = positions.len();
        let raw: Vec<u32> = match index(&p["indices"]) {
            Some(id) => self.accessor(id, 1)?.iter().map(|i| *i as u32).collect(),
            None => (0..n as u32).collect(),
        };
        if raw.iter().any(|i| *i as usize >= n) {
            return Err(bad("vertex index out of range"));
        }
        if raw.len() < 3 || (mode == 4 && !raw.len().is_multiple_of(3)) {
            return Err(bad("incomplete triangle data"));
        }
        let indices = match mode {
            4 => raw,
            5 => (2..raw.len())
                .flat_map(|i| {
                    let (a, b) = if i % 2 == 0 { (i - 2, i - 1) } else { (i - 1, i - 2) };
                    [raw[a], raw[b], raw[i]]
                })
                .collect(),
            _ => (2..raw.len()).flat_map(|i| [raw[0], raw[i - 1], raw[i]]).collect(),
        };
        let normals = self.vectors::<3>(&attrs["NORMAL"])?;
        let mut uv = [None, None];
        let fallback = index(&p["extras"]["agent_render"]["fallback_uv"]).unwrap_or(0);
        for (i, slot) in uv.iter_mut().enumerate() {
            *slot = self
                .vectors::<2>(&attrs[format!("TEXCOORD_{i}")])?
                .map(|uv| uv.into_iter().map(|[u, v]| [u, 1.0 - v]).collect::<Vec<_>>());
            // Preserve the original missing-UV warning on round-trip. Keep
            // genuine coordinates if a third-party tool edited the layer.
            if (fallback & (1 << i)) != 0 && slot.as_ref().is_some_and(|coords|
                coords.len() == n && coords.iter().all(|p| *p == [0.0, 0.0]))
            {
                *slot = None;
            }
        }
        if normals.as_ref().is_some_and(|v| v.len() != n)
            || uv.iter().flatten().any(|v| v.len() != n)
        {
            return Err(bad("vertex attributes have different lengths"));
        }
        Ok(Some(Primitive { positions, normals, uv, indices, material: index(&p["material"]) }))
    }

    fn light(&mut self, id: usize) -> Option<Light> {
        let l = &self.json["extensions"]["KHR_lights_punctual"]["lights"][id];
        let intensity = num(&l["intensity"], 1.0);
        let watts = intensity / LUMENS_PER_WATT;
        let (kind, power) = match l["type"].as_str() {
            Some("directional") => (LightKind::Sun, watts),
            Some("point") => (LightKind::Point, watts * 4.0 * std::f32::consts::PI),
            Some("spot") => (LightKind::Spot, watts * 4.0 * std::f32::consts::PI),
            _ => {
                self.warn("unsupported_light", format!("light {id} has an unknown type"));
                return None;
            }
        };
        if !l["range"].is_null() {
            self.warn("ignored_light_range", "light range is not physical and was ignored");
        }
        let outer = num(&l["spot"]["outerConeAngle"], std::f32::consts::FRAC_PI_4).max(1e-4);
        let inner = num(&l["spot"]["innerConeAngle"], 0.0);
        Some(Light {
            kind,
            color: nums(&l["color"], [1.0; 3]),
            power,
            spot_angle: outer * 2.0,
            spot_blend: (1.0 - inner / outer).clamp(0.0, 1.0),
            ..Default::default()
        })
    }

    fn camera(&mut self, id: usize) -> Camera {
        let c = &self.json["cameras"][id];
        let default = Camera::default();
        if c["type"].as_str() == Some("orthographic") {
            let o = &c["orthographic"];
            return Camera {
                ortho: Some(num(&o["ymag"], 1.0)),
                znear: num(&o["znear"], default.znear),
                zfar: num(&o["zfar"], default.zfar),
                ..default
            };
        }
        let p = &c["perspective"];
        Camera {
            yfov: num(&p["yfov"], default.yfov),
            znear: num(&p["znear"], default.znear),
            zfar: num(&p["zfar"], default.zfar),
            ..default
        }
    }

    fn node_transform(&mut self, n: &Value) -> Result<Trs> {
        if n["matrix"].is_array() {
            let m = Mat4::from_cols_array(&nums(&n["matrix"], Mat4::IDENTITY.to_cols_array()));
            if m.determinant() == 0.0 || !m.determinant().is_finite() {
                return Err(bad("singular or non-finite node matrix"));
            }
            let (scale, rotation, translation) = m.to_scale_rotation_translation();
            let trs = Trs { translation, rotation, scale };
            if !trs.matrix().abs_diff_eq(m, 1e-3 * scale.abs().max_element().max(1.0)) {
                self.warn("sheared_transform", "a sheared node matrix was approximated");
            }
            return Ok(trs);
        }
        let q = Quat::from_array(nums(&n["rotation"], [0.0, 0.0, 0.0, 1.0]));
        if q.length_squared() < 1e-12 || !q.length_squared().is_finite() {
            return Err(bad("invalid rotation quaternion"));
        }
        Ok(Trs {
            translation: nums(&n["translation"], [0.0; 3]).into(),
            rotation: q.normalize(),
            scale: nums(&n["scale"], [1.0; 3]).into(),
        })
    }

    fn document(mut self) -> Result<Document> {
        let json = self.json;
        let mut found = BTreeMap::new();
        for name in list(&json["extensionsUsed"]).iter().filter_map(|v| v.as_str()) {
            found.insert(name.to_owned(), 0);
        }
        find_extensions(json, &mut found);
        for (name, uses) in found.iter().filter(|(n, _)| !SUPPORTED.contains(&n.as_str())) {
            let message = format!("{name} is not supported and was ignored ({uses} uses)");
            self.warn("unsupported_extension", message);
        }
        for (key, message) in [
            ("animations", "animations were ignored, the rest pose is used"),
            ("skins", "skinning was ignored, the bind pose is used"),
        ] {
            if !list(&json[key]).is_empty() {
                self.warn("ignored_animation", message);
            }
        }

        let mut doc = Document::default();
        for (i, m) in list(&json["materials"]).iter().enumerate() {
            let material = self.material(i, m)?;
            doc.materials.push(material);
        }
        for mesh in list(&json["meshes"]) {
            let mut prims = Vec::new();
            for p in list(&mesh["primitives"]) {
                prims.extend(self.primitive(p)?);
            }
            if prims.iter().any(|p| p.material.is_some_and(|m| m >= doc.materials.len())) {
                return Err(bad("mesh uses a missing material"));
            }
            doc.meshes.push(prims);
        }

        // Only the active scene is loaded, depth first.
        let nodes = list(&json["nodes"]);
        let scene = &json["scenes"][index(&json["scene"]).unwrap_or(0)];
        if !json["scene"].is_null() && !scene.is_object() {
            return Err(bad("default scene does not exist"));
        }
        if list(&json["scenes"]).len() > 1 {
            self.warn("ignored_scenes", "only the default scene was loaded");
        }
        let extra = &scene["extras"]["agent_render"];
        let active_camera = index(&extra["active_camera"]);
        let environment = &extra["environment"];
        if environment.is_object() {
            let color = nums(&environment["color"], [0.0; 3]);
            doc.environment = Some((color, num(&environment["strength"], 1.0)));
        }
        let mut seen = vec![false; nodes.len()];
        let roots: Vec<usize> = if scene.is_object() {
            list(&scene["nodes"]).iter().filter_map(index).collect()
        } else {
            let mut child = vec![false; nodes.len()];
            for id in nodes.iter().flat_map(|n| list(&n["children"])).filter_map(index) {
                *child.get_mut(id).ok_or_else(|| bad("child node does not exist"))? = true;
            }
            (0..nodes.len()).filter(|i| !child[*i]).collect()
        };
        let mut stack: Vec<_> = roots.into_iter().rev().map(|i| (i, None, 0)).collect();
        while let Some((id, parent, depth)) = stack.pop() {
            if depth > 256 {
                return Err(bad("node hierarchy exceeds 256 parents"));
            }
            let n = nodes.get(id).ok_or_else(|| bad(format!("node {id} does not exist")))?;
            if std::mem::replace(&mut seen[id], true) {
                return Err(bad(format!("node {id} is used twice")));
            }
            let mesh = index(&n["mesh"]);
            if mesh.is_some_and(|m| m >= doc.meshes.len()) {
                return Err(bad(format!("node {id} uses a missing mesh")));
            }
            let light = index(&n["extensions"]["KHR_lights_punctual"]["light"]);
            // Written by export.rs for things glTF has no place for.
            let extra = &n["extras"]["agent_render"];
            let mut light = light.and_then(|l| self.light(l));
            if let Some(l) = &mut light {
                l.radius = num(&extra["light"]["radius"], l.radius);
                l.sun_angle = num(&extra["light"]["sun_angle"], l.sun_angle);
                l.color = nums(&extra["light"]["color"], l.color);
                l.power = num(&extra["light"]["power"], l.power);
                l.spot_blend = num(&extra["light"]["spot_blend"], l.spot_blend).clamp(0.0, 1.0);
            }
            let area = &extra["light"]["area"];
            if area.is_object() {
                light = Some(Light {
                    kind: LightKind::Area,
                    color: nums(&area["color"], [1.0; 3]),
                    power: num(&area["power"], 100.0),
                    size: nums(&area["size"], [1.0; 2]),
                    ..Default::default()
                });
            }
            let camera_id = index(&n["camera"]);
            if camera_id.is_some_and(|c| c >= list(&json["cameras"]).len()) {
                return Err(bad(format!("node {id} uses a missing camera")));
            }
            let mut camera = camera_id.map(|c| self.camera(c));
            if let Some(c) = &mut camera {
                c.aperture_radius = num(&extra["camera"]["aperture_radius"], c.aperture_radius);
                c.focus_distance = num(&extra["camera"]["focus_distance"], c.focus_distance);
                if c.znear < 0.0 || c.znear >= c.zfar || c.ortho.is_some_and(|y| y <= 0.0)
                    || c.yfov <= 0.0 || c.yfov >= std::f32::consts::PI
                {
                    return Err(bad(format!("invalid camera projection on node {id}")));
                }
            }
            let node = Node {
                name: n["name"].as_str().map_or_else(|| format!("node_{id}"), str::to_owned),
                parent,
                local: self.node_transform(n)?,
                mesh,
                light,
                camera,
                hidden: extra["hidden"] == true,
            };
            doc.nodes.push(node);
            let me = doc.nodes.len() - 1;
            if active_camera == Some(id) && doc.nodes[me].camera.is_some() {
                doc.active_camera = Some(me);
            }
            stack.extend(list(&n["children"]).iter().rev().filter_map(index).map(|c| (c, Some(me), depth + 1)));
        }
        if !scene.is_object() && seen.contains(&false) {
            return Err(bad("node hierarchy contains a cycle"));
        }
        let changed = unique_names(doc.nodes.iter_mut().map(|n| &mut n.name), "node")
            + unique_names(doc.materials.iter_mut().map(|m| &mut m.name), "material");
        if changed > 0 {
            self.warn("renamed_items", format!("{changed} empty or duplicate names changed. Use inspect to see assigned names."));
        }
        doc.warnings = self
            .warnings
            .into_iter()
            .map(|((code, message), n)| {
                Warning::new(code, if n > 1 { format!("{message} (x{n})") } else { message })
            })
            .collect();
        Ok(doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn load_json(name: &str, value: Value) -> Result<Document> {
        let dir = std::env::temp_dir().join(format!("agent-render-gltf-tests-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.gltf"));
        std::fs::write(&path, value.to_string()).unwrap();
        load(&path, &dir.join("textures"))
    }

    fn triangle() -> Value {
        let mut bytes = Vec::new();
        for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.25, 1.0, 0.0, 0.0, 1.0] {
            bytes.extend(v.to_le_bytes());
        }
        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
        json!({
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": 60, "uri": format!("data:application/octet-stream;base64,{data}")}],
            "bufferViews": [
                {"buffer": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 24}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"}],
            "materials": [{}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]}],
            "nodes": [{"name": "root", "translation": [1, 2, 3], "children": [1]}, {"mesh": 0}],
            "scenes": [{"nodes": [0]}], "scene": 0
        })
    }

    #[test]
    fn geometry_and_hierarchy() {
        let d = load_json("basic", triangle()).unwrap();
        assert_eq!(d.nodes[1].parent, Some(0));
        assert_eq!(d.nodes[0].local.translation, Vec3::new(1.0, 2.0, 3.0));
        let p = &d.meshes[0][0];
        assert_eq!(p.indices, [0, 1, 2]);
        assert!(p.normals.is_none());
        assert_eq!(p.uv[0].as_ref().unwrap()[0], [0.0, 0.75]); // v is flipped
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    }

    #[test]
    fn material_extensions() {
        let mut j = triangle();
        j["materials"][0] = json!({
            "pbrMetallicRoughness": {"baseColorFactor": [0.1, 0.2, 0.3, 0.4], "metallicFactor": 0.25},
            "emissiveFactor": [1, 0.5, 0], "alphaMode": "BLEND",
            "extensions": {
                "KHR_materials_transmission": {"transmissionFactor": 0.9},
                "KHR_materials_ior": {"ior": 1.33},
                "KHR_materials_clearcoat": {"clearcoatFactor": 0.7, "clearcoatRoughnessFactor": 0.1},
                "KHR_materials_emissive_strength": {"emissiveStrength": 12},
                "KHR_materials_specular": {"specularFactor": 0.3}}});
        let d = load_json("material", j).unwrap();
        let m = &d.materials[0];
        assert_eq!((m.transmission, m.ior, m.coat, m.coat_roughness), (0.9, 1.33, 0.7, 0.1));
        assert_eq!((m.emission_strength, m.specular, m.roughness), (12.0, 0.3, 1.0));
        assert_eq!((m.alpha, m.base[3], m.metallic), (Alpha::Blend, 0.4, 0.25));
        assert!(d.warnings.is_empty());
    }

    #[test]
    fn unsupported_things_are_reported() {
        let mut j = triangle();
        j["materials"][0]["extensions"] = json!({"KHR_materials_sheen": {}});
        j["extensionsUsed"] = json!(["KHR_materials_sheen", "KHR_materials_volume"]);
        j["animations"] = json!([{}]);
        let d = load_json("warnings", j).unwrap();
        let text = format!("{:?}", d.warnings);
        for part in ["KHR_materials_sheen", "KHR_materials_volume", "ignored_animation"] {
            assert!(text.contains(part), "{part} missing in {text}");
        }
    }

    #[test]
    fn lights_use_spec_units() {
        let mut j = triangle();
        j["extensions"] = json!({"KHR_lights_punctual": {"lights": [
            {"type": "directional", "intensity": 683.0},
            {"type": "spot", "intensity": 683.0,
             "spot": {"innerConeAngle": 0.2, "outerConeAngle": 0.4}}]}});
        j["nodes"][0]["extensions"] = json!({"KHR_lights_punctual": {"light": 0}});
        j["nodes"][1]["extensions"] = json!({"KHR_lights_punctual": {"light": 1}});
        let d = load_json("lights", j).unwrap();
        assert_eq!(d.nodes[0].light.as_ref().unwrap().power, 1.0);
        let spot = d.nodes[1].light.as_ref().unwrap();
        assert!((spot.power - 12.566).abs() < 0.01 && (spot.spot_blend - 0.5).abs() < 1e-5);
        assert_eq!(spot.spot_angle, 0.8);
    }

    #[test]
    fn broken_files_fail_cleanly() {
        let mut j = triangle();
        j["accessors"][0]["count"] = json!(1_000_000);
        assert_eq!(load_json("range", j).unwrap_err().code, "bad_gltf");
        let mut j = triangle();
        j["nodes"][1]["children"] = json!([0]);
        assert_eq!(load_json("cycle", j).unwrap_err().code, "bad_gltf");
        let mut j = triangle();
        j["extensionsRequired"] = json!(["KHR_draco_mesh_compression"]);
        assert_eq!(load_json("draco", j).unwrap_err().code, "unsupported_extension");
        let missing = load(Path::new("D:/no/such.glb"), Path::new("D:/no"));
        assert_eq!(missing.unwrap_err().code, "file_not_found");
    }

    #[test]
    fn duplicate_labels_do_not_hide_the_originals() {
        let mut j = triangle();
        j["nodes"] = json!([
            {"name":"Cube", "mesh":0}, {"name":"Cube", "mesh":0},
            {"name":"Cube.001"}, {"name":""}, {"name":"node_3"}
        ]);
        j["scenes"][0]["nodes"] = json!([0, 1, 2, 3, 4]);
        let d = load_json("names", j).unwrap();
        let names: Vec<_> = d.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["Cube", "Cube.002", "Cube.001", "node_3.001", "node_3"]);
        assert_eq!(d.warnings[0].code, "renamed_items");
    }

    #[test]
    fn bad_glb_headers_and_chunk_lengths_are_rejected() {
        let good = b"glTF\x02\0\0\0\x18\0\0\0\x04\0\0\0JSON{}  ";
        assert_eq!(split(good).unwrap().0, b"{}  ");
        for (i, x) in [(4, 1), (8, 0), (12, 3), (12, 8), (16, b'X')] {
            let mut data = *good;
            data[i] = x;
            assert_eq!(split(&data).unwrap_err().code, "bad_gltf");
        }
    }

    #[test]
    fn invalid_ranges_and_structures_fail_before_upload() {
        let mut j = triangle();
        j["extensionsRequired"] = json!(["VENDOR_missing"]);
        assert_eq!(load_json("unknown_required", j).unwrap_err().code, "unsupported_extension");
        let mut j = triangle();
        j["buffers"][0]["byteLength"] = json!(61);
        assert_eq!(load_json("buffer_size", j).unwrap_err().code, "bad_gltf");
        let mut j = triangle();
        j["bufferViews"][0]["byteStride"] = json!(4);
        assert_eq!(load_json("short_stride", j).unwrap_err().code, "bad_gltf");
        let mut j = triangle();
        j["accessors"][0]["sparse"] = json!({"count": 1, "indices":{"componentType":5126}});
        assert_eq!(load_json("float_index", j).unwrap_err().code, "bad_gltf");
        let mut j = triangle();
        j["nodes"][0]["camera"] = json!(0);
        assert_eq!(load_json("camera", j).unwrap_err().code, "bad_gltf");
        let mut j = triangle();
        j["nodes"][1]["children"] = json!([0]);
        j["scenes"] = Value::Null;
        j["scene"] = Value::Null;
        assert_eq!(load_json("rootless_cycle", j).unwrap_err().code, "bad_gltf");
        let mut j = triangle();
        j["nodes"] = (0..258).map(|i| json!({"children":[i+1]})).collect();
        assert!(load_json("depth", j).unwrap_err().message.contains("256"));
        let mut j = triangle();
        let bytes = [f32::NAN; 15].into_iter().flat_map(f32::to_le_bytes).collect::<Vec<_>>();
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        j["buffers"][0]["uri"] = json!(format!("data:application/octet-stream;base64,{data}"));
        assert_eq!(load_json("nan", j).unwrap_err().code, "bad_gltf");
    }

    #[test]
    fn external_files_must_stay_in_model_directory() {
        for path in ["%2e%2e/file.bin", "%2F%2Fserver/share", "file:///X", "C%3A/read.bin"] {
            let mut j = triangle();
            j["buffers"][0]["uri"] = json!(path);
            assert_eq!(load_json("path", j).unwrap_err().code, "bad_gltf");
        }
        let dir = std::env::temp_dir().join(format!("agent-render-gltf-tests-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("model")).unwrap();
        let mut j = triangle();
        let uri = j["buffers"][0]["uri"].as_str().unwrap();
        let bytes = base64::engine::general_purpose::STANDARD.decode(uri.split_once(',').unwrap().1).unwrap();
        std::fs::write(dir.join("model/ışık 1.bin"), bytes).unwrap();
        j["buffers"][0]["uri"] = json!("model/ışık%201.bin");
        assert_eq!(load_json("relative", j).unwrap().meshes.len(), 1);
    }
}
