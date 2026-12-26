//! Scene state kept in memory between commands, and the commands themselves.
mod args;
mod ffi;
mod world;

use args::Args;
use ffi::{Cycles, RenderParams};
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
    renders: u32,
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
            renders: 0,
        })
    }

    /// Runs one command. Relative paths are resolved against `cwd`.
    pub fn run(&mut self, command: &str, args: Value, cwd: &Path) -> Value {
        let mut warnings = Vec::new();
        let result = Args::new(args).and_then(|args| match command {
            "open" => self.open(args, cwd, &mut warnings),
            "create" => self.create(args, &mut warnings),
            "set" => self.set(args, cwd, &mut warnings),
            "render" => self.render(args, cwd, &mut warnings),
            "status" => self.status(args),
            _ => Err(Error::new(
                "unknown_command",
                format!("{command}; use open, create, set, render, status or stop"),
            )),
        });
        match result {
            Ok(result) => json!({"ok": true, "result": result, "warnings": warnings}),
            Err(e) => json!({"ok": false, "error": {"code": e.code, "message": e.message}}),
        }
    }

    fn reset(&mut self) -> Result<()> {
        self.world = World::default();
        self.cycles.reset(&self.program_dir, &self.data_dir.join("cache"))
    }

    fn ensure_open(&mut self) -> Result<()> {
        if self.cycles.is_open() { Ok(()) } else { self.reset() }
    }

    fn open(&mut self, mut a: Args, cwd: &Path, warnings: &mut Vec<Warning>) -> Result<Value> {
        let path = absolute(cwd, &a.required("path")?);
        a.finish()?;
        let start = Instant::now();
        let mut doc = gltf::load(&path, &self.data_dir.join("textures"))?;
        warnings.append(&mut doc.warnings);
        let parsed = ms(start);
        self.reset()?;
        if let Err(e) = self.world.load(doc, &self.cycles) {
            self.reset()?;
            return Err(e);
        }
        let mut out = self.world.summary();
        out["load_ms"] = json!({"parse": parsed, "total": ms(start)});
        Ok(out)
    }

    fn create(&mut self, a: Args, warnings: &mut Vec<Warning>) -> Result<Value> {
        self.ensure_open()?;
        self.world.create(a, &self.cycles, warnings)
    }

    fn set(&mut self, a: Args, cwd: &Path, warnings: &mut Vec<Warning>) -> Result<Value> {
        self.ensure_open()?;
        self.world.set(a, cwd, &self.cycles, warnings)
    }

    fn status(&mut self, mut a: Args) -> Result<Value> {
        a.finish()?;
        let mut out = self.world.summary();
        out["device"] = json!(self.cycles.device());
        out["renders"] = json!(self.renders);
        out["pid"] = json!(std::process::id());
        Ok(out)
    }

    /// Optional OCIO configuration named in settings.json; never shipped with the program.
    fn ocio_config(&self, warnings: &mut Vec<Warning>) -> Option<PathBuf> {
        let text = std::fs::read_to_string(self.data_dir.join("settings.json")).ok()?;
        let settings: Value =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
        let path = PathBuf::from(settings["ocio_config"].as_str()?);
        if path.is_file() {
            return Some(path);
        }
        let message = format!("{} not found, built-in AgX used", path.display());
        warnings.push(Warning::new("ocio_missing", message));
        None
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
        let seed = a.integer("seed", 0, i32::MAX as i64)?.unwrap_or(0);
        let exposure = a.number("exposure", -20.0, 20.0)?.unwrap_or(0.0);
        let view = a.string("view")?.unwrap_or_else(|| "agx".into());
        let look = a.string("look")?;
        let out = a.string("out")?;
        let linear_out = a.string("linear_out")?;
        a.finish()?;
        if !["agx", "standard"].contains(&view.as_str()) {
            return Err(Error::new("bad_value", "view must be agx or standard"));
        }
        let out = match out {
            Some(p) if p.to_lowercase().ends_with(".png") => absolute(cwd, &p),
            Some(_) => return Err(Error::new("bad_value", "out must end with .png")),
            None => self.data_dir.join("renders").join("latest.png"),
        };
        // Zero threshold turns adaptive sampling off.
        let threshold = threshold.unwrap_or(if is_final { 0.01 } else { 0.0 });
        let params = RenderParams {
            width,
            height,
            samples: samples.unwrap_or(if is_final { 4096 } else { 32 }),
            denoise: denoise as i32,
            adaptive: (threshold > 0.0) as i32,
            seed,
            threshold,
            max_bounces: 12,
            diffuse_bounces: 4,
            glossy_bounces: 4,
            transmission_bounces: 12,
            transparent_bounces: 8,
        };

        let ocio = if view == "agx" { self.ocio_config(warnings) } else { None };
        if look.is_some() && ocio.is_none() {
            return Err(Error::new("look_unavailable", "look needs an OCIO config and view agx"));
        }

        self.ensure_open()?;
        let start = Instant::now();
        let lighting = self.world.prepare(width as f32 / height as f32, &self.cycles)?;
        let (mut pixels, samples_done) = self.cycles.render(&params)?;
        let render_ms = ms(start);

        if let Some(path) = &linear_out {
            write_pfm(&absolute(cwd, path), &pixels, width as usize)?;
        }
        let t = Instant::now();
        let source = match &ocio {
            Some(config) => {
                let look = look.as_deref().unwrap_or("");
                self.cycles.ocio(config, "AgX", look, exposure, &mut pixels, width)?;
                "ocio"
            }
            None => {
                let gain = exposure.exp2();
                let f = if view == "agx" { agx::agx } else { agx::standard };
                let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
                let chunk = pixels.len().div_ceil(threads * 4) * 4;
                std::thread::scope(|s| {
                    for part in pixels.chunks_mut(chunk) {
                        s.spawn(move || {
                            for p in part.chunks_exact_mut(4) {
                                let rgb = f([p[0] * gain, p[1] * gain, p[2] * gain]);
                                p[..3].copy_from_slice(&rgb);
                            }
                        });
                    }
                });
                "builtin"
            }
        };
        let color_ms = ms(t);
        let t = Instant::now();
        write_png(&out, &pixels, width as u32, height as u32)?;
        self.renders += 1;
        Ok(json!({
            "path": out,
            "width": width,
            "height": height,
            "samples": samples_done,
            "denoised": denoise,
            "lighting": lighting.lighting,
            "camera": lighting.camera,
            "color": {"view": view, "source": source},
            "ms": {"render": render_ms, "color": color_ms, "save": ms(t), "total": ms(start)},
        }))
    }
}

fn save(path: &Path, write: impl FnOnce(&mut Vec<u8>) -> std::result::Result<(), String>) -> Result<()> {
    let mut data = Vec::new();
    write(&mut data)
        .and_then(|_| {
            path.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(|e| e.to_string())
        })
        .and_then(|_| std::fs::write(path, data).map_err(|e| e.to_string()))
        .map_err(|e| Error::new("write_failed", format!("{}: {e}", path.display())))
}

fn write_png(path: &Path, rgba: &[f32], width: u32, height: u32) -> Result<()> {
    let bytes: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
        .collect();
    save(path, |data| {
        let mut e = png::Encoder::new(data, width, height);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Fast);
        e.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&bytes).map_err(|e| e.to_string())
    })
}

/// Scene-linear RGB for measurements.
fn write_pfm(path: &Path, rgba: &[f32], width: usize) -> Result<()> {
    let height = rgba.len() / 4 / width;
    save(path, |data| {
        data.extend(format!("PF\n{width} {height}\n-1.0\n").bytes());
        for row in rgba.chunks_exact(width * 4).rev() {
            for p in row.chunks_exact(4) {
                p[..3].iter().for_each(|v| data.extend(v.to_le_bytes()));
            }
        }
        Ok(())
    })
}
