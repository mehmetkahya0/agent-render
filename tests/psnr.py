"""Same GLB in Blender and agent-render. Run with Blender:
blender -b --factory-startup -P psnr.py -- <scene.glb> <out folder> <samples> [look] [exposure]"""
import json, math, os, pathlib, struct, subprocess, sys, time
import bpy
import numpy as np
import OpenImageIO as oiio

scene_path, out, samples, *rest = sys.argv[sys.argv.index("--") + 1:]
look, exposure = (rest + ["", "0"])[:2] if len(rest) < 2 else rest[:2]
exposure, samples = float(exposure), int(samples)
W, H = 1280, 720
out = pathlib.Path(out)
out.mkdir(parents=True, exist_ok=True)
EXE = os.environ.get("AGENT_RENDER_EXE", str(pathlib.Path(__file__).resolve().parents[1] / "dist/agent-render.exe"))

with open(scene_path, "rb") as f:
    f.seek(12)
    n, _ = struct.unpack("<II", f.read(8))
    gltf = json.loads(f.read(n))

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=scene_path)
s = bpy.context.scene
if gltf.get("cameras"):
    s.camera = next(o for o in s.objects if o.type == "CAMERA")
    s.camera.data.sensor_fit = "VERTICAL"
    s.camera.data.angle_y = gltf["cameras"][0]["perspective"]["yfov"]
s.world = s.world or bpy.data.worlds.new("w")
s.world.use_nodes = True
bg = next(n for n in s.world.node_tree.nodes if n.type == "BACKGROUND")
bg.inputs[0].default_value, bg.inputs[1].default_value = (0.05, 0.05, 0.05, 1), 1
s.render.engine = "CYCLES"
c = s.cycles
prefs = bpy.context.preferences.addons["cycles"].preferences
prefs.compute_device_type = "OPTIX"
prefs.get_devices()
for d in prefs.devices:
    d.use = d.type == "OPTIX"
c.device = "GPU"
c.samples, c.use_adaptive_sampling, c.use_denoising, c.time_limit = samples, False, False, 0
c.max_bounces, c.diffuse_bounces, c.glossy_bounces = 12, 4, 4
c.transmission_bounces, c.transparent_max_bounces, c.volume_bounces = 12, 8, 0
print("CYCLES", {k: getattr(c, k) for k in ("sample_clamp_direct", "sample_clamp_indirect", "light_sampling_threshold",
      "blur_glossy", "pixel_filter_type", "filter_width", "use_light_tree", "caustics_reflective", "caustics_refractive", "min_light_bounces", "min_transparent_bounces")})
print("LIGHTS", [(o.name, o.data.type, o.data.energy, getattr(o.data, "angle", None), tuple(o.data.color)) for o in s.objects if o.type == "LIGHT"][:6])
r = s.render
r.resolution_x, r.resolution_y, r.resolution_percentage, r.dither_intensity = W, H, 100, 0
s.view_settings.view_transform = "AgX"
if look:
    s.view_settings.look = look
s.view_settings.exposure = exposure
r.image_settings.file_format = "OPEN_EXR"
r.image_settings.color_mode, r.image_settings.color_depth = "RGB", "32"
r.filepath = str(out / "blender.exr")
t = time.time()
bpy.ops.render.render(write_still=True)
print("BLENDER seconds", round(time.time() - t, 1))
r.image_settings.file_format = "PNG"
r.image_settings.color_mode, r.image_settings.color_depth = "RGB", "8"
bpy.data.images["Render Result"].save_render(str(out / "blender.png"))
s.view_settings.look = "None"
bpy.data.images["Render Result"].save_render(str(out / "blender_nolook.png"))

# Two data folders: Blender's own OCIO file, and nothing, which is what users get.
config = pathlib.Path(bpy.utils.system_resource("DATAFILES")) / "colormanagement/config.ocio"
for name in ("ocio", "builtin"):
    (out / name).mkdir(exist_ok=True)
(out / "ocio/settings.json").write_text(json.dumps({"ocio_config": str(config)}))


def run(data, command, **args):
    # Blender's own environment must not reach the program under test.
    env = {k: v for k, v in os.environ.items() if not k.startswith(("OCIO", "PYTHON"))}
    env["AGENT_RENDER_DATA"] = str(out / data)
    p = subprocess.run([EXE, command, "-"], input=json.dumps(args), capture_output=True, text=True, encoding="utf8", env=env)
    reply = json.loads(p.stdout)
    if not reply["ok"]:
        raise SystemExit(str(reply))
    return reply


def read(name):
    a = oiio.ImageInput.open(str(out / name))
    pixels = np.asarray(a.read_image("uint8" if name.endswith("png") else "float"), dtype=np.float64)
    a.close()
    return pixels[..., :3] / (255 if name.endswith("png") else 1)


def psnr(a, b):
    return 10 * math.log10(1 / max(np.mean((a - b) ** 2), 1e-20))


args = dict(width=W, height=H, samples=samples, noise_threshold=0, denoise=False, exposure=exposure)
run("ocio", "open", path=scene_path)
one = run("ocio", "render", out=str(out / "ours.png"), linear_out=str(out / "ours.pfm"), **args, **({"look": look} if look else {}))
print("OURS", one["result"]["ms"], one["result"]["color"], [w["code"] for w in one["warnings"]])
run("ocio", "render", out=str(out / "ours_seed.png"), seed=7, **args, **({"look": look} if look else {}))
run("ocio", "render", out=str(out / "ours_nolook.png"), **args)
run("ocio", "stop")
run("builtin", "open", path=scene_path)
two = run("builtin", "render", out=str(out / "ours_builtin.png"), **args)
assert two["result"]["color"]["source"] == "builtin"
run("builtin", "stop")

b, a = read("blender.png"), read("ours.png")
print(f"PSNR same OCIO file        {psnr(a, b):.2f} dB   (our own noise, other seed: {psnr(a, read('ours_seed.png')):.2f} dB)")
print(f"PSNR built-in AgX          {psnr(read('ours_builtin.png'), read('blender_nolook.png')):.2f} dB   (Blender AgX without look)")
c, d = read("ours_builtin.png"), read("ours_nolook.png")
print(f"PSNR colour transform only {psnr(c, d):.2f} dB   largest difference {np.abs(c - d).max() * 255:.0f}/255, mean {np.abs(c - d).mean() * 255:.2f}/255")
lb, la = read("blender.exr"), read("ours.pfm")
print("LINEAR mean  blender", lb.mean((0, 1)).round(5), " ours", la.mean((0, 1)).round(5))
d = np.abs(a - b).mean(2)
blocks = d[: H // 80 * 80, : W // 80 * 80].reshape(H // 80, 80, W // 80, 80).mean((1, 3))
print("BLOCKS mean abs difference per 80 px (x1000)")
print((blocks * 1000).round().astype(int))
o = oiio.ImageBuf(np.clip(d * 8, 0, 1).astype(np.float32)[..., None])
o.write(str(out / "difference_x8.png"), "uint8")
if samples >= 1024 and min(psnr(a, b), psnr(c, read("blender_nolook.png"))) < 40:
    raise RuntimeError("Expected at least 40 dB on the reference scenes")
