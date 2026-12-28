//! Renderer-independent scene data: glTF loading, basic shapes and the AgX view transform.
pub mod agx;
pub mod export;
pub mod gltf;
pub mod modeling;
pub mod shapes;

use glam::{Mat4, Quat, Vec3};
use std::path::PathBuf;

/// An error an agent can act on. `code` is stable, `message` is for reading.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wrap {
    Repeat = 0,
    Clamp = 1,
    Mirror = 2,
}

/// Texture coordinates here have v pointing up, unlike glTF.
#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    pub path: PathBuf,
    pub uv: u32,
    pub srgb: bool,
    pub nearest: bool,
    pub wrap: [Wrap; 2],
    pub transform: Option<UvTransform>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvTransform {
    pub offset: [f32; 2],
    pub rotation: f32,
    pub scale: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Alpha {
    Opaque = 0,
    Mask = 1,
    Blend = 2,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub name: String,
    pub base: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub ior: f32,
    pub specular: f32,
    pub specular_tint: [f32; 3],
    pub transmission: f32,
    pub coat: f32,
    pub coat_roughness: f32,
    pub emission: [f32; 3],
    pub emission_strength: f32,
    pub alpha: Alpha,
    pub alpha_cutoff: f32,
    pub normal_scale: f32,
    pub coat_normal_scale: f32,
    pub base_tex: Option<Texture>,
    pub mr_tex: Option<Texture>,
    pub normal_tex: Option<Texture>,
    pub emission_tex: Option<Texture>,
    pub transmission_tex: Option<Texture>,
    pub coat_tex: Option<Texture>,
    pub coat_roughness_tex: Option<Texture>,
    pub coat_normal_tex: Option<Texture>,
    pub specular_tex: Option<Texture>,
    pub specular_tint_tex: Option<Texture>,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            base: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            ior: 1.5,
            specular: 1.0,
            specular_tint: [1.0; 3],
            transmission: 0.0,
            coat: 0.0,
            coat_roughness: 0.0,
            emission: [0.0; 3],
            emission_strength: 1.0,
            alpha: Alpha::Opaque,
            alpha_cutoff: 0.5,
            normal_scale: 1.0,
            coat_normal_scale: 1.0,
            base_tex: None,
            mr_tex: None,
            normal_tex: None,
            emission_tex: None,
            transmission_tex: None,
            coat_tex: None,
            coat_roughness_tex: None,
            coat_normal_tex: None,
            specular_tex: None,
            specular_tint_tex: None,
        }
    }
}

impl Material {
    /// Every texture slot, in the order the bridge expects.
    pub fn named_textures(&self) -> [(&'static str, &Option<Texture>); 10] {
        [
            ("base", &self.base_tex),
            ("metallic_roughness", &self.mr_tex),
            ("normal", &self.normal_tex),
            ("emission", &self.emission_tex),
            ("transmission", &self.transmission_tex),
            ("coat", &self.coat_tex),
            ("coat_roughness", &self.coat_roughness_tex),
            ("coat_normal", &self.coat_normal_tex),
            ("specular", &self.specular_tex),
            ("specular_tint", &self.specular_tint_tex),
        ]
    }

    pub fn textures(&self) -> impl Iterator<Item = &Texture> {
        self.named_textures().into_iter().filter_map(|(_, t)| t.as_ref())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Primitive {
    pub positions: Vec<[f32; 3]>,
    /// None means flat shading.
    pub normals: Option<Vec<[f32; 3]>>,
    pub uv: [Option<Vec<[f32; 2]>>; 2],
    pub indices: Vec<u32>,
    pub material: Option<usize>,
}

impl Primitive {
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut points = self.positions.iter().map(|p| Vec3::from(*p)).filter(|p| p.is_finite());
        let first = points.next()?;
        Some(points.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LightKind {
    Point,
    Spot,
    Sun,
    Area,
}

/// Power is in watts, or W/m2 for a sun. Lights shine along local -Z.
#[derive(Debug, Clone, PartialEq)]
pub struct Light {
    pub kind: LightKind,
    pub color: [f32; 3],
    pub power: f32,
    pub radius: f32,
    /// Full cone angle in radians.
    pub spot_angle: f32,
    pub spot_blend: f32,
    pub sun_angle: f32,
    pub size: [f32; 2],
}

impl Default for Light {
    fn default() -> Self {
        Self {
            kind: LightKind::Point,
            color: [1.0; 3],
            power: 100.0,
            radius: 0.0,
            spot_angle: std::f32::consts::FRAC_PI_2,
            spot_blend: 0.0,
            sun_angle: 0.526f32.to_radians(),
            size: [1.0; 2],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    /// Vertical field of view in radians.
    pub yfov: f32,
    /// Half height of an orthographic view.
    pub ortho: Option<f32>,
    pub znear: f32,
    pub zfar: f32,
    pub aperture_radius: f32,
    pub focus_distance: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yfov: 40f32.to_radians(),
            ortho: None,
            znear: 0.01,
            zfar: 1e5,
            aperture_radius: 0.0,
            focus_distance: 10.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trs {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Trs {
    fn default() -> Self {
        Self { translation: Vec3::ZERO, rotation: Quat::IDENTITY, scale: Vec3::ONE }
    }
}

impl Trs {
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub local: Trs,
    pub mesh: Option<usize>,
    pub light: Option<Light>,
    pub camera: Option<Camera>,
    /// Hides the node and everything below it.
    pub hidden: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Document {
    pub nodes: Vec<Node>,
    pub meshes: Vec<Vec<Primitive>>,
    pub materials: Vec<Material>,
    pub active_camera: Option<usize>,
    pub environment: Option<([f32; 3], f32)>,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Warning {
    pub code: &'static str,
    pub message: String,
}

impl Warning {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}
