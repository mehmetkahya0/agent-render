"""Run with Blender -b --factory-startup --python-exit-code 1 -P tests/transfer.py -- <exe> <scratch> [samples].

The reference is the Blender scene *before* export. Importing the GLB back
into Blender first would silently drop the area lamp under test.
"""

import json
import math
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import bpy
from mathutils import Vector
import numpy as np
import OpenImageIO as oiio

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "blender"))
sys.dont_write_bytecode = True
import agent_render_export as exporter

args = sys.argv[sys.argv.index("--") + 1:]
exe = Path(args[0]).resolve(strict=True)
scratch = Path(args[1]).resolve()
scratch.mkdir(parents=True, exist_ok=True)
out = Path(tempfile.mkdtemp(prefix="area-", dir=scratch))
samples = int(args[2]) if len(args) > 2 else 512
print("TRANSFER_TEST_DIR", out)


def run(command, **params):
    env = {k: v for k, v in os.environ.items() if not k.startswith(("OCIO", "PYTHON"))}
    env["AGENT_RENDER_DATA"] = str(out / "data")
    p = subprocess.run([str(exe), command, "-"], input=json.dumps(params),
                       text=True, capture_output=True, encoding="utf8", env=env, timeout=240)
    assert p.returncode == 0, (p.stdout, p.stderr)
    reply = json.loads(p.stdout)
    assert reply["ok"], reply
    return reply["result"]


def read(path):
    image = oiio.ImageInput.open(str(path))
    try:
        return np.asarray(image.read_image("uint8"), dtype=np.float64)[..., :3]
    finally:
        image.close()


def point(obj, target):
    obj.rotation_euler = (Vector(target) - obj.location).to_track_quat("-Z", "Y").to_euler()


def material(name, rgb):
    m = bpy.data.materials.new(name)
    node = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    node.inputs["Base Color"].default_value = (*rgb, 1.0)
    node.inputs["Roughness"].default_value = 0.42
    bpy.context.object.data.materials.append(m)


bpy.ops.wm.read_factory_settings(use_empty=True)
s = bpy.context.scene
s.render.engine = "CYCLES"
s.render.resolution_x, s.render.resolution_y = 480, 320
s.render.resolution_percentage = 100
s.render.dither_intensity = 0
s.render.image_settings.file_format = "PNG"
s.render.image_settings.color_mode = "RGB"
s.view_settings.view_transform = "AgX"
s.view_settings.look = "None"
s.world = bpy.data.worlds.new("Studio")
bg = next(n for n in s.world.node_tree.nodes if n.type == "BACKGROUND")
bg.inputs[0].default_value = (0.04, 0.05, 0.06, 1)
bg.inputs[1].default_value = 0.8

bpy.ops.mesh.primitive_plane_add(size=20)
material("Ground", (0.6, 0.6, 0.6))
bpy.ops.mesh.primitive_cube_add(size=1.5, location=(-0.15, 0.0, 0.75))
material("Stone", (0.08, 0.32, 0.48))
bpy.ops.mesh.primitive_uv_sphere_add(segments=64, ring_count=32, radius=0.55, location=(1.2, -0.5, 0.55))
bpy.ops.object.shade_smooth()
material("Copper", (0.75, 0.2, 0.04))
bpy.ops.object.light_add(type="AREA", location=(1.6, -2.6, 4.5))
lamp = bpy.context.object
lamp.name = "Key Light ✓"
lamp.data.shape = "RECTANGLE"
lamp.data.size, lamp.data.size_y = 1.25, 0.75
lamp.scale = (2.0, 1.5, 1.0)
lamp.data.energy, lamp.data.exposure = 150.0, 1.0
lamp.data.color = (0.93, 0.82, 0.75)
point(lamp, (0, 0, 0))
bpy.ops.object.camera_add(location=(-4.0, -5.0, 2.8))
other = bpy.context.object
other.data.type = "ORTHO"
other.data.dof.use_dof = False
bpy.ops.object.camera_add(location=(3.8, -5.8, 2.3))
cam = bpy.context.object
cam.name = "Main"
s.camera = cam
point(cam, (0.25, 0, 0.7))
cam.data.lens = 52.0
cam.data.dof.use_dof = True
cam.data.dof.aperture_fstop = 4.0
cam.data.dof.focus_distance = 7.2
bpy.context.view_layer.update()

path = out / "lighting test ✓.glb"
exporter.register()
try:
    assert bpy.ops.export_scene.agent_render(filepath=str(path)) == {"FINISHED"}
finally:
    exporter.unregister()
assert path.is_file()
assert s.camera == cam and lamp.data.energy == 150.0

prefs = bpy.context.preferences.addons["cycles"].preferences
prefs.compute_device_type = "OPTIX"
prefs.get_devices()
for device in prefs.devices:
    device.use = device.type == "OPTIX"
s.cycles.device = "GPU"
s.cycles.samples = samples
s.cycles.use_adaptive_sampling = False
s.cycles.use_denoising = False
s.render.filepath = str(out / "reference.png")
bpy.ops.render.render(write_still=True)
ref = read(s.render.filepath)
assert np.std(ref) > 10, "flat Blender reference"

render = dict(width=480, height=320, samples=samples, denoise=False, noise_threshold=0)
try:
    for source, name in [(path, "first"), (out / "roundtrip.glb", "second")]:
        summary = run("open", path=str(source))
        assert summary["active_camera"] == "Main", summary
        area = run("inspect", target="Key Light ✓")
        assert area["type"] == "area_light" and abs(area["power"] - 300) < 1e-4, area
        np.testing.assert_allclose(area["size"], [2.5, 1.125], atol=1e-5)
        np.testing.assert_allclose(area["color"], [0.93, 0.82, 0.75], atol=1e-5)
        camera = run("inspect", target="Main")
        np.testing.assert_allclose([camera["focus_distance"], camera["aperture_radius"]], [7.2, 0.0065])
        env = run("inspect", target="environment")
        np.testing.assert_allclose([*env["color"], env["strength"]], [0.04, 0.05, 0.06, 0.8])
        image = out / f"{name}.png"
        run("render", out=str(image), **render)
        pixels = read(image)
        score = 10 * math.log10(255**2 / max(np.mean((pixels - ref)**2), 1e-20))
        print("AREA_LIGHT_PSNR", name, round(score, 3), "dB", "samples", samples)
        if name == "first":
            run("export", path=str(out / "roundtrip.glb"))
        else:
            assert np.mean(abs(pixels - read(out / "first.png"))) < 0.1
        if samples >= 512:
            assert score > 40.0, score
finally:
    run("stop")
