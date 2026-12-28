//! Scene state kept in memory between commands, and the commands themselves.
mod args;
mod batch;
mod ffi;
mod image;
pub mod spec;
mod world;

use args::Args;
use ffi::{Cycles, RenderParams};
use image::Image;
use scene::{Error, Result, Warning, agx, gltf};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Instant;
use world::World;

pub use scene::Error as CommandError;

pub struct Engine {
    cycles: Cycles,
    /// Holds cycles_bridge.dll and the compiled kernels.
    program_dir: PathBuf,
    /// Holds caches, default output and settings.json.
    data_dir: PathBuf,
    world: World,
    checkpoint: Option<scene::Document>,
    renders: u32,
    latest: Option<Image>,
    previous: Option<Image>,
}

struct Colour {
    agx: bool,
    ocio: Option<PathBuf>,
    look: String,
    exposure: f32,
}

fn ms(t: Instant) -> u64 {
    t.elapsed().as_millis() as u64
}

fn absolute(cwd: &Path, path: &str) -> PathBuf {
    cwd.join(path)
}

impl Engine {
    pub fn new(program_dir: &Path, data_dir: &Path) -> Result<Self> {
        let cycles = Cycles::load(program_dir)?;
        Ok(Self {
            cycles,
            program_dir: program_dir.into(),
            data_dir: data_dir.into(),
            world: World::default(),
            checkpoint: None,
            renders: 0,
            latest: None,
            previous: None,
        })
    }

    /// Runs one command. Relative paths are resolved against `cwd`.
    pub fn run(&mut self, command: &str, args: Value, cwd: &Path) -> Value {
        let mut warnings = Vec::new();
        let result = Args::new(args).and_then(|args| match command {
            "open" => self.open(args, cwd, &mut warnings),
            "create" => self.create(args, cwd, &mut warnings),
            "copy" => self.world.copy(args, &self.cycles),
            "remove" => self.world.remove(args, &self.cycles),
            "boolean" => self.world.boolean(args, &self.cycles, &mut warnings),
            "reset" => self.clear(args),
            "checkpoint" => self.checkpoint(args),
            "restore" => self.restore(args),
            "batch" => self.batch(args, cwd, &mut warnings),
            "doctor" => self.doctor(args, &mut warnings),
            "set" => self.set(args, cwd, &mut warnings),
            "render" => self.render(args, cwd, &mut warnings),
            "views" => self.views(args, cwd, &mut warnings),
            "diff" => self.diff(args, cwd),
            "inspect" => self.world.inspect(args),
            "export" => self.export(args, cwd, &mut warnings),
            "status" => self.status(args),
            _ => Err(Error::new("unknown_command", {
                let names: Vec<_> = spec::COMMANDS.iter().map(|c| c.name).collect();
                format!("{command}; use {} or stop", names.join(", "))
            })),
        });
        match result {
            Ok(result) => json!({"ok": true, "result": result, "warnings": warnings}),
            Err(e) => json!({"ok": false, "error": {"code": e.code, "message": e.message}}),
        }
    }

    fn reset(&mut self) -> Result<()> {
        self.world = World::default();
        self.latest = None;
        self.previous = None;
        self.cycles
            .reset(&self.program_dir, &self.data_dir.join("cache"))
    }

    fn ensure_open(&mut self) -> Result<()> {
        if self.cycles.is_open() {
            Ok(())
        } else {
            self.reset()
        }
    }

    fn open(&mut self, mut a: Args, cwd: &Path, warnings: &mut Vec<Warning>) -> Result<Value> {
        let path = absolute(cwd, &a.required("path")?);
        a.finish()?;
        let start = Instant::now();
        let doc = gltf::load(&path, &self.data_dir.join("textures"))?;
        warnings.extend(doc.warnings.iter().cloned());
        let parsed = ms(start);
        self.replace_scene(doc)?;
        warnings.extend(self.world.missing_uv());
        let mut out = self.world.summary();
        out["load_ms"] = json!({"parse": parsed, "total": ms(start)});
        Ok(out)
    }

    fn create(&mut self, a: Args, cwd: &Path, warnings: &mut Vec<Warning>) -> Result<Value> {
        self.ensure_open()?;
        self.world.create(a, cwd, &self.cycles, warnings)
    }

    fn set(&mut self, a: Args, cwd: &Path, warnings: &mut Vec<Warning>) -> Result<Value> {
        self.ensure_open()?;
        self.world.set(a, cwd, &self.cycles, warnings)
    }

    fn status(&mut self, mut a: Args) -> Result<Value> {
        a.finish()?;
        let mut out = self.world.summary();
        out["device"] = json!(self.cycles.device());
        out["version"] = json!(env!("CARGO_PKG_VERSION"));
        out["view"] = self.world.viewport();
        out["has_checkpoint"] = json!(self.checkpoint.is_some());
        out["renders"] = json!(self.renders);
        out["pid"] = json!(std::process::id());
        Ok(out)
    }

    fn doctor(&mut self, mut a: Args, warnings: &mut Vec<Warning>) -> Result<Value> {
        a.finish()?;
        self.ensure_open()?;
        let device = self.cycles.device();
        if !device.to_ascii_lowercase().starts_with("optix") {
            warnings.push(Warning::new(
                "non_optix",
                format!("using {device}; render times may be longer"),
            ));
        }
        Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "device": device,
            "requested": std::env::var("AGENT_RENDER_DEVICE").unwrap_or_else(|_| "auto".into()),
            "ocio_config": self.ocio_config(warnings),
            "data": self.data_dir,
            "program": self.program_dir,
            "pid": std::process::id(),
        }))
    }

    /// Optional OCIO configuration named in settings.json; never shipped with the program.
    fn ocio_config(&self, warnings: &mut Vec<Warning>) -> Option<PathBuf> {
        let text = std::fs::read_to_string(self.data_dir.join("settings.json")).ok()?;
        let Ok(settings) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}'))
        else {
            warnings.push(Warning::new(
                "bad_settings",
                "invalid settings.json; using built-in AgX",
            ));
            return None;
        };
        let path = self.data_dir.join(settings["ocio_config"].as_str()?);
        if path.is_file() {
            return Some(path);
        }
        let message = format!("{} not found, built-in AgX used", path.display());
        warnings.push(Warning::new("ocio_missing", message));
        None
    }

    /// Turns linear pixels into display values. Returns where the transform came from.
    fn colour(&self, pixels: &mut [f32], width: i32, c: &Colour) -> Result<&'static str> {
        if let Some(config) = &c.ocio {
            self.cycles
                .ocio(config, "AgX", &c.look, c.exposure, pixels, width)?;
            return Ok("ocio");
        }
        let gain = c.exposure.exp2();
        let f = if c.agx { agx::agx } else { agx::standard };
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let chunk = (pixels.len().div_ceil(threads * 4) * 4).max(4);
        std::thread::scope(|s| {
            for part in pixels.chunks_mut(chunk) {
                s.spawn(move || {
                    for p in part.as_chunks_mut::<4>().0 {
                        let rgb = f([p[0] * gain, p[1] * gain, p[2] * gain]);
                        p[..3].copy_from_slice(&rgb);
                    }
                });
            }
        });
        Ok("builtin")
    }

    fn output(&self, cwd: &Path, out: Option<String>, default: &str) -> Result<PathBuf> {
        match out {
            Some(p) if p.to_lowercase().ends_with(".png") => Ok(absolute(cwd, &p)),
            Some(_) => Err(Error::new("bad_value", "out must end with .png")),
            None => Ok(self.data_dir.join("renders").join(default)),
        }
    }

    fn render(&mut self, mut a: Args, cwd: &Path, warnings: &mut Vec<Warning>) -> Result<Value> {
        let quality = a.string("quality")?.unwrap_or_else(|| "draft".into());
        let is_final = match quality.as_str() {
            "draft" => false,
            "final" => true,
            _ => return Err(Error::new("bad_value", "quality must be draft or final")),
        };
        let width = a.integer("width", 1, 8192)?.unwrap_or(1280);
        let height = a.integer("height", 1, 8192)?.unwrap_or(720);
        let samples = a.integer("samples", 1, 65536)?;
        let threshold = a.number("noise_threshold", 0.0, 1.0)?;
        let denoise = a.boolean("denoise")?.unwrap_or(true);
        let transparent = a.boolean("transparent")?.unwrap_or(false);
        let seed = a.integer("seed", 0, i32::MAX as i64)?.unwrap_or(0);
        let exposure = a.number("exposure", -20.0, 20.0)?.unwrap_or(0.0);
        let view_name = a.string("view")?.unwrap_or_else(|| "agx".into());
        let look = a.string("look")?;
        let out = a.string("out")?;
        let temporary = world::View::temporary(&mut a)?;
        let preview = a.boolean("preview")?.unwrap_or(false);
        let linear_out = a.string("linear_out")?;
        if linear_out
            .as_ref()
            .is_some_and(|p| !p.to_lowercase().ends_with(".pfm"))
        {
            return Err(Error::new("bad_value", "linear_out must end with .pfm"));
        }
        a.finish()?;
        if !["agx", "standard"].contains(&view_name.as_str()) {
            return Err(Error::new("bad_value", "view must be agx or standard"));
        }
        let default = if preview { "preview.png" } else { "latest.png" };
        let out = self.output(cwd, out, default)?;
        let agx = view_name == "agx";
        let ocio = if agx {
            self.ocio_config(warnings)
        } else {
            None
        };
        if look.is_some() && ocio.is_none() {
            return Err(Error::new(
                "look_unavailable",
                "look needs an OCIO config and view agx",
            ));
        }
        let colour = Colour {
            agx,
            ocio,
            look: look.unwrap_or_default(),
            exposure,
        };
        // Zero threshold turns adaptive sampling off.
        let threshold = threshold.unwrap_or(if is_final { 0.01 } else { 0.0 });
        let params = RenderParams {
            samples: samples.unwrap_or(if is_final { 4096 } else { 32 }),
            denoise: denoise as i32,
            transparent: transparent as i32,
            adaptive: (threshold > 0.0) as i32,
            seed,
            threshold,
            ..RenderParams::new(width, height)
        };

        self.ensure_open()?;
        let start = Instant::now();
        let aspect = width as f32 / height as f32;
        let view = match temporary {
            Some(view) => view,
            None => self.world.view(aspect)?,
        };
        let lit = self.world.prepare_lighting(&self.cycles)?;
        self.cycles.camera(&view.camera, view.matrix)?;
        let (mut pixels, samples_done) = self.cycles.render(&params)?;
        let render_ms = ms(start);

        if let Some(path) = &linear_out {
            image::write_pfm(&absolute(cwd, path), &pixels, width as usize)?;
        }
        let t = Instant::now();
        // Cycles supplies associated alpha. PNG needs straight RGB; unassociate in linear light.
        let alpha = transparent.then(|| straight_alpha(&mut pixels));
        let source = self.colour(&mut pixels, width, &colour)?;
        let mut picture = Image::from_display(&pixels, width as usize);
        picture.alpha = alpha;
        let color_ms = ms(t);
        let t = Instant::now();
        picture.write(&out)?;
        let save_ms = ms(t);
        self.world.problems(&view, aspect, lit, warnings);
        warnings.extend(picture.problems());
        if !preview {
            self.previous = self.latest.replace(picture);
        }
        self.renders += 1;
        Ok(json!({
            "path": out,
            "width": width,
            "height": height,
            "samples": samples_done,
            "denoised": denoise,
            "transparent": transparent,
            "device": self.cycles.device(),
            "lighting": if lit { "scene" } else { "studio" },
            "camera": view.name,
            "color": {"view": view_name, "source": source},
            "ms": {"render": render_ms, "color": color_ms, "save": save_ms, "total": ms(start)},
        }))
    }

    fn views(&mut self, mut a: Args, cwd: &Path, warnings: &mut Vec<Warning>) -> Result<Value> {
        let target = a.string("target")?;
        let width = a.integer("width", 64, 8192)?.unwrap_or(1280);
        let height = a.integer("height", 64, 8192)?.unwrap_or(960);
        let samples = a.integer("samples", 1, 65536)?.unwrap_or(16);
        let exposure = a.number("exposure", -20.0, 20.0)?.unwrap_or(0.0);
        let out = a.string("out")?;
        a.finish()?;
        let out = self.output(cwd, out, "views.png")?;
        let ocio = self.ocio_config(warnings);
        let colour = Colour {
            agx: true,
            ocio,
            look: String::new(),
            exposure,
        };
        self.ensure_open()?;
        let start = Instant::now();
        // Two pixels between the panels.
        let (w, h) = ((width - 2) / 2, (height - 2) / 2);
        let views = self.world.around(target.as_deref(), w as f32 / h as f32)?;
        let lit = self.world.prepare_lighting(&self.cycles)?;
        let mut picture = Image::new(width as usize, height as usize);
        let mut panels = serde_json::Map::new();
        for (i, view) in views.iter().enumerate() {
            self.cycles.camera(&view.camera, view.matrix)?;
            let params = RenderParams {
                samples,
                denoise: 1,
                ..RenderParams::new(w, h)
            };
            let (mut pixels, _) = self.cycles.render(&params)?;
            self.colour(&mut pixels, w, &colour)?;
            let (x, y) = ((i as i32 % 2) * (width - w), (i as i32 / 2) * (height - h));
            picture.paste(
                &Image::from_display(&pixels, w as usize),
                x as usize,
                y as usize,
            );
            panels.insert(view.name.clone(), json!([x, y, w, h]));
        }
        picture.write(&out)?;
        if !lit {
            warnings.push(Warning::new(
                "no_light",
                "the scene has no light; studio light was used",
            ));
        }
        warnings.extend(picture.problems());
        Ok(json!({
            "path": out,
            "width": picture.width,
            "height": picture.height,
            "panels": panels,
            "ms": ms(start),
        }))
    }

    fn diff(&mut self, mut a: Args, cwd: &Path) -> Result<Value> {
        let (first, second) = (a.string("a")?, a.string("b")?);
        let threshold = a.number("threshold", 0.0, 1.0)?.unwrap_or(0.03);
        let out = a.string("out")?;
        a.finish()?;
        let out = self.output(cwd, out, "diff.png")?;
        let read = |path: &str| Image::read(&absolute(cwd, path));
        let missing = || Error::new("nothing_to_compare", "render twice first, or give a and b");
        let (a, b) = match (first, second) {
            (Some(a), Some(b)) => (read(&a)?, read(&b)?),
            // One file is compared with the last render.
            (Some(a), None) => (read(&a)?, self.latest.clone().ok_or_else(missing)?),
            (None, Some(_)) => return Err(Error::new("missing_field", "b needs a")),
            (None, None) => (
                self.previous.clone().ok_or_else(missing)?,
                self.latest.clone().ok_or_else(missing)?,
            ),
        };
        let (picture, mut info) = image::diff(&a, &b, threshold)?;
        picture.write(&out)?;
        info["path"] = json!(out);
        Ok(info)
    }

    fn export(&mut self, mut a: Args, cwd: &Path, warnings: &mut Vec<Warning>) -> Result<Value> {
        let path = absolute(cwd, &a.required("path")?);
        a.finish()?;
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("glb"))
        {
            return Err(Error::new("bad_value", "path must end with .glb"));
        }
        warnings.extend(self.world.export(&path)?);
        let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
        Ok(json!({"path": path, "bytes": bytes}))
    }
}

fn straight_alpha(pixels: &mut [f32]) -> Vec<u8> {
    pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .map(|p| {
            let a = p[3].clamp(0.0, 1.0);
            let byte = (255.0 * a + 0.5) as u8;
            for v in &mut p[..3] {
                *v = if byte == 0 { 0.0 } else { *v / a };
            }
            byte
        })
        .collect()
}

#[test]
fn png_unassociates_in_linear_space() {
    let mut rgba = [0.25, 0.5, 0.0, 0.5, 1.0, 0.0, 0.0, 0.0];
    assert_eq!(straight_alpha(&mut rgba), [128, 0]);
    assert_eq!(rgba, [0.5, 1.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0]);
}
