//! Mirror of bridge/bridge.h plus a safe wrapper around it.
use glam::Mat4;
use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library};
use scene::{Camera, Error, Light, Material, Primitive, Result, Texture};
use std::ffi::{CStr, CString, c_char};
use std::path::Path;
use std::ptr::null;

const ABI_VERSION: i32 = 2;

#[repr(C)]
struct Tex {
    path: *const c_char,
    uv: i32,
    srgb: i32,
    nearest: i32,
    wrap_s: i32,
    wrap_t: i32,
    has_xform: i32,
    loc: [f32; 2],
    rot: f32,
    scale: [f32; 2],
}

#[repr(C)]
struct Mat {
    base: [f32; 4],
    metallic: f32,
    roughness: f32,
    ior: f32,
    specular: f32,
    specular_tint: [f32; 3],
    transmission: f32,
    coat: f32,
    coat_roughness: f32,
    emission: [f32; 3],
    emission_strength: f32,
    alpha_mode: i32,
    alpha_cutoff: f32,
    normal_scale: f32,
    coat_normal_scale: f32,
    textures: [Tex; 10],
}

#[repr(C)]
struct Mesh {
    positions: *const f32,
    normals: *const f32,
    uv: [*const f32; 2],
    indices: *const u32,
    vertex_count: u32,
    triangle_count: u32,
}

#[repr(C)]
struct CLight {
    kind: i32,
    strength: [f32; 3],
    radius: f32,
    spot_angle: f32,
    spot_smooth: f32,
    sun_angle: f32,
    size: [f32; 2],
    camera_visible: i32,
}

#[repr(C)]
struct CCamera {
    tfm: [f32; 12],
    ortho: i32,
    yfov: f32,
    ymag: f32,
    znear: f32,
    zfar: f32,
    aperture_radius: f32,
    focus_distance: f32,
}

#[repr(C)]
#[derive(Debug, Clone)]
pub struct RenderParams {
    pub width: i32,
    pub height: i32,
    pub samples: i32,
    pub denoise: i32,
    pub adaptive: i32,
    pub seed: i32,
    pub threshold: f32,
    pub max_bounces: i32,
    pub diffuse_bounces: i32,
    pub glossy_bounces: i32,
    pub transmission_bounces: i32,
    pub transparent_bounces: i32,
    pub transparent: i32,
}

impl RenderParams {
    /// Blender's default bounce limits.
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            samples: 32,
            denoise: 0,
            adaptive: 0,
            seed: 0,
            threshold: 0.0,
            max_bounces: 12,
            diffuse_bounces: 4,
            glossy_bounces: 4,
            transmission_bounces: 12,
            transparent_bounces: 8,
            transparent: 0,
        }
    }
}

#[repr(C)]
struct Ctx {
    _private: [u8; 0],
}

macro_rules! api {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        struct Api {
            $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            _library: Library,
        }
        impl Api {
            fn load(path: &Path) -> std::result::Result<Self, libloading::Error> {
                // SAFETY: the signatures mirror bridge.h, checked through ar_abi_version.
                unsafe {
                    let lib = Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH)?;
                    Ok(Self {
                        $($name: *lib.get(concat!(stringify!($name), "\0").as_bytes())?,)*
                        _library: lib,
                    })
                }
            }
        }
    };
}

api! {
    ar_abi_version: fn() -> i32;
    ar_error: fn() -> *const c_char;
    ar_create: fn(*const c_char, *const c_char, *mut *mut Ctx) -> i32;
    ar_device: fn(*mut Ctx) -> *const c_char;
    ar_destroy: fn(*mut Ctx);
    ar_material: fn(*mut Ctx, *const Mat, *mut i32) -> i32;
    ar_mesh: fn(*mut Ctx, *const Mesh, i32, *mut i32) -> i32;
    ar_mesh_remove: fn(*mut Ctx, i32) -> i32;
    ar_object: fn(*mut Ctx, i32, *const f32, i32, *mut i32) -> i32;
    ar_object_remove: fn(*mut Ctx, i32) -> i32;
    ar_light: fn(*mut Ctx, *const CLight, *const f32, i32, *mut i32) -> i32;
    ar_light_remove: fn(*mut Ctx, i32) -> i32;
    ar_camera: fn(*mut Ctx, *const CCamera) -> i32;
    ar_background: fn(*mut Ctx, *const f32, f32) -> i32;
    ar_render: fn(*mut Ctx, *const RenderParams, *mut f32, *mut i32) -> i32;
    ar_ocio: fn(*const c_char, *const c_char, *const c_char, f32, *mut f32, i32, i32) -> i32;
}

/// The Cycles library. One render context exists at a time.
pub struct Cycles {
    api: Api,
    ctx: *mut Ctx,
}

fn cstr(s: &str) -> Result<CString> {
    CString::new(s).map_err(|_| Error::new("bad_value", "text contains a NUL character"))
}

fn path_str(p: &Path) -> Result<CString> {
    cstr(
        p.to_str()
            .ok_or_else(|| Error::new("bad_path", "path is not valid Unicode"))?,
    )
}

/// Our scenes are Y up like glTF, Cycles is fed Z up like Blender.
fn rows(m: Mat4) -> [f32; 12] {
    let r = m.transpose().to_cols_array_2d();
    let [x, y, z] = [r[0], r[1], r[2]];
    let out = [x, z.map(|v| -v), y];
    std::array::from_fn(|i| out[i / 4][i % 4])
}

fn without_scale(m: Mat4) -> Mat4 {
    let (_, r, t) = m.to_scale_rotation_translation();
    Mat4::from_rotation_translation(r, t)
}

impl Cycles {
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join("cycles_bridge.dll");
        let api = Api::load(&path).map_err(|e| {
            Error::new(
                "engine_missing",
                format!("cannot load {}: {e}", path.display()),
            )
        })?;
        // SAFETY: no arguments.
        if unsafe { (api.ar_abi_version)() } != ABI_VERSION {
            return Err(Error::new(
                "engine_mismatch",
                "cycles_bridge.dll has another version",
            ));
        }
        Ok(Self {
            api,
            ctx: std::ptr::null_mut(),
        })
    }

    fn check(&self, code: i32) -> Result<()> {
        if code == 0 {
            return Ok(());
        }
        // SAFETY: ar_error returns a NUL-terminated string valid until the next call.
        let text = unsafe { CStr::from_ptr((self.api.ar_error)()) }
            .to_string_lossy()
            .into_owned();
        Err(Error::new("engine_error", text))
    }

    /// Replaces the current context with an empty one.
    pub fn reset(&mut self, kernels: &Path, cache: &Path) -> Result<()> {
        self.close();
        let (kernels, cache) = (path_str(kernels)?, path_str(cache)?);
        // SAFETY: valid strings and out pointer.
        let code = unsafe { (self.api.ar_create)(kernels.as_ptr(), cache.as_ptr(), &mut self.ctx) };
        self.check(code)
    }

    pub fn close(&mut self) {
        if !self.ctx.is_null() {
            // SAFETY: ctx came from ar_create and is not used again.
            unsafe { (self.api.ar_destroy)(self.ctx) };
            self.ctx = std::ptr::null_mut();
        }
    }

    pub fn is_open(&self) -> bool {
        !self.ctx.is_null()
    }

    pub fn device(&self) -> String {
        if self.ctx.is_null() {
            return String::new();
        }
        // SAFETY: ctx is live.
        unsafe { CStr::from_ptr((self.api.ar_device)(self.ctx)) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn material(&self, m: &Material, id: &mut i32) -> Result<()> {
        let textures = m.named_textures().map(|(_, t)| t);
        let mut paths = Vec::new();
        for t in textures {
            paths.push(t.as_ref().map(|t| path_str(&t.path)).transpose()?);
        }
        let tex = |i: usize| {
            let t: Option<&Texture> = textures[i].as_ref();
            let x = t.and_then(|t| t.transform);
            Tex {
                path: paths[i].as_ref().map_or(null(), |p| p.as_ptr()),
                uv: t.map_or(0, |t| t.uv as i32),
                srgb: t.is_some_and(|t| t.srgb) as i32,
                nearest: t.is_some_and(|t| t.nearest) as i32,
                wrap_s: t.map_or(0, |t| t.wrap[0] as i32),
                wrap_t: t.map_or(0, |t| t.wrap[1] as i32),
                has_xform: x.is_some() as i32,
                loc: x.map_or([0.0; 2], |x| x.offset),
                rot: x.map_or(0.0, |x| x.rotation),
                scale: x.map_or([1.0; 2], |x| x.scale),
            }
        };
        let c = Mat {
            base: m.base,
            metallic: m.metallic,
            roughness: m.roughness,
            ior: m.ior,
            specular: m.specular,
            specular_tint: m.specular_tint,
            transmission: m.transmission,
            coat: m.coat,
            coat_roughness: m.coat_roughness,
            emission: m.emission,
            emission_strength: m.emission_strength,
            alpha_mode: m.alpha as i32,
            alpha_cutoff: m.alpha_cutoff,
            normal_scale: m.normal_scale,
            coat_normal_scale: m.coat_normal_scale,
            textures: std::array::from_fn(tex),
        };
        // SAFETY: `c` and `paths` outlive the call.
        self.check(unsafe { (self.api.ar_material)(self.ctx, &c, id) })
    }

    pub fn mesh(&self, p: &Primitive, material: i32) -> Result<i32> {
        let mut id = -1;
        let c = Mesh {
            positions: p.positions.as_ptr().cast(),
            normals: p.normals.as_ref().map_or(null(), |n| n.as_ptr().cast()),
            uv: [0, 1].map(|i| p.uv[i].as_ref().map_or(null(), |u| u.as_ptr().cast())),
            indices: p.indices.as_ptr(),
            vertex_count: p.positions.len() as u32,
            triangle_count: (p.indices.len() / 3) as u32,
        };
        // SAFETY: the loader guarantees attribute arrays match vertex_count; data is copied.
        self.check(unsafe { (self.api.ar_mesh)(self.ctx, &c, material, &mut id) })?;
        Ok(id)
    }

    pub fn mesh_remove(&self, id: i32) -> Result<()> {
        // SAFETY: unknown ids are rejected by the bridge.
        self.check(unsafe { (self.api.ar_mesh_remove)(self.ctx, id) })
    }

    pub fn object(&self, mesh: i32, world: Mat4, visible: bool, id: &mut i32) -> Result<()> {
        let t = rows(world);
        // SAFETY: `t` has 12 floats.
        self.check(unsafe { (self.api.ar_object)(self.ctx, mesh, t.as_ptr(), visible as i32, id) })
    }

    pub fn object_remove(&self, id: i32) -> Result<()> {
        // SAFETY: unknown ids are rejected by the bridge.
        self.check(unsafe { (self.api.ar_object_remove)(self.ctx, id) })
    }

    pub fn light(&self, l: &Light, world: Mat4, visible: bool, id: &mut i32) -> Result<()> {
        let c = CLight {
            kind: l.kind as i32,
            strength: l.color.map(|c| c * l.power),
            radius: l.radius,
            spot_angle: l.spot_angle,
            spot_smooth: l.spot_blend,
            sun_angle: l.sun_angle,
            size: l.size,
            camera_visible: 0,
        };
        let t = rows(without_scale(world));
        // SAFETY: `c` and `t` outlive the call.
        self.check(unsafe { (self.api.ar_light)(self.ctx, &c, t.as_ptr(), visible as i32, id) })
    }

    pub fn light_remove(&self, id: i32) -> Result<()> {
        // SAFETY: unknown ids are rejected by the bridge.
        self.check(unsafe { (self.api.ar_light_remove)(self.ctx, id) })
    }

    pub fn camera(&self, c: &Camera, world: Mat4) -> Result<()> {
        let c = CCamera {
            tfm: rows(without_scale(world)),
            ortho: c.ortho.is_some() as i32,
            yfov: c.yfov,
            ymag: c.ortho.unwrap_or(1.0),
            znear: c.znear,
            zfar: c.zfar,
            aperture_radius: c.aperture_radius,
            focus_distance: c.focus_distance,
        };
        // SAFETY: `c` outlives the call.
        self.check(unsafe { (self.api.ar_camera)(self.ctx, &c) })
    }

    pub fn background(&self, color: [f32; 3], strength: f32) -> Result<()> {
        // SAFETY: `color` has 3 floats.
        self.check(unsafe { (self.api.ar_background)(self.ctx, color.as_ptr(), strength) })
    }

    /// Linear Rec.709 RGBA, top row first, and the number of samples taken.
    pub fn render(&self, p: &RenderParams) -> Result<(Vec<f32>, i32)> {
        let mut pixels = vec![0f32; p.width as usize * p.height as usize * 4];
        let mut samples = 0;
        // SAFETY: `pixels` is width*height*4 floats.
        self.check(unsafe {
            (self.api.ar_render)(self.ctx, p, pixels.as_mut_ptr(), &mut samples)
        })?;
        Ok((pixels, samples))
    }

    pub fn ocio(
        &self,
        config: &Path,
        view: &str,
        look: &str,
        exposure: f32,
        pixels: &mut [f32],
        width: i32,
    ) -> Result<()> {
        let height = (pixels.len() / 4 / width as usize) as i32;
        let (config, view, look) = (path_str(config)?, cstr(view)?, cstr(look)?);
        // SAFETY: dimensions are derived from the slice.
        self.check(unsafe {
            (self.api.ar_ocio)(
                config.as_ptr(),
                view.as_ptr(),
                look.as_ptr(),
                exposure,
                pixels.as_mut_ptr(),
                width,
                height,
            )
        })
    }
}

impl Drop for Cycles {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn y_up_becomes_z_up() {
        let r = rows(Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)));
        assert_eq!([r[3], r[7], r[11]], [1.0, -3.0, 2.0]);
    }
}
