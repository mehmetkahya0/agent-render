"""Blender 5.x. File > Export > Agent Render or blender -b scene.blend -P this.py -- out.glb."""

bl_info = {
    "name": "Agent Render GLB",
    "author": "agent-render",
    "version": (1, 0, 0),
    "blender": (5, 1, 0),
    "location": "File > Export > Agent Render",
    "category": "Import-Export",
}

import argparse
import json
import math
from pathlib import Path
import shutil
import struct
import sys
from tempfile import TemporaryDirectory

import bpy
from bpy_extras.io_utils import ExportHelper


def _source(tree, output_type):
    """Return the source connected to the active output's Surface socket."""
    if tree:
        for n in tree.nodes:
            if n.type == output_type and n.is_active_output and n.inputs[0].is_linked:
                return n.inputs[0].links[0].from_node
    return None


def _world(world, warn):
    if world is None:
        return {"color": [0, 0, 0], "strength": 0}
    if not world.node_tree:
        return {"color": list(world.color), "strength": 1}
    bg = _source(world.node_tree, "OUTPUT_WORLD")
    if bg and bg.type == 'BACKGROUND' and not any(i.is_linked for i in bg.inputs[:2]):
        return {"color": list(bg.inputs[0].default_value[:3]), "strength": bg.inputs[1].default_value}
    warn("Cannot export this HDRI or node-based world. Agent Render will use its default environment.")
    return None


def _area(obj, warn):
    # The engine strips object scale from lights, so store the evaluated
    # world-space edge lengths, in Blender lamp-local X and Y order.
    l = obj.data
    sx, sy, _ = obj.matrix_world.to_scale()
    height = l.size_y if l.shape in {"RECTANGLE", "ELLIPSE"} else l.size
    size = [l.size * abs(sx), height * abs(sy)]
    if min(size) <= 0:
        raise ValueError(f"Area light '{obj.name}' must have positive width and height.")
    if l.shape in {"DISK", "ELLIPSE"}:
        warn(f"Converted disk or ellipse area light '{obj.name}' to a rectangle.")
    if l.spread < math.pi - 1e-5:
        warn(f"Set the spread of light '{obj.name}' to 180 degrees.")
    power = l.energy * 2.0 ** l.exposure
    if not l.normalize:
        power *= l.area(matrix_world=obj.matrix_world)
    color = list(l.color)
    if l.use_temperature:
        color = [a * b for a, b in zip(color, l.temperature_color)]
    src = _source(l.node_tree, "OUTPUT_LIGHT")
    if src and src.type == "EMISSION" and not any(i.is_linked for i in src.inputs[:2]):
        color = [a * b for a, b in zip(color, src.inputs[0].default_value)]
        power *= src.inputs[1].default_value
    elif l.node_tree:
        warn(f"Skipped complex shader nodes on light '{obj.name}'.")
    return {"color": color, "size": size, "power": power}


def _camera(obj, warn):
    c = obj.data
    if c.shift_x or c.shift_y:
        warn(f"Camera '{obj.name}' uses lens shift, which cannot be exported. Framing may change.")
    if not c.dof.use_dof:
        return {}
    if c.type != 'PERSP':
        warn(f"Skipped depth of field on '{obj.name}'. Only perspective cameras support it.")
        return {}
    distance = c.dof.focus_distance
    target = c.dof.focus_object
    if target:
        origin = obj.matrix_world.translation
        direction = obj.matrix_world.col[2].to_3d().normalized()
        distance = abs((target.matrix_world.translation - origin).dot(direction))
        if c.dof.focus_subtarget:
            warn(f"Camera '{obj.name}' will focus on the object origin instead of the target bone.")
    if c.dof.aperture_blades or c.dof.aperture_ratio != 1:
        warn(f"Camera '{obj.name}' will use a circular aperture.")
    return {
        "focus_distance": max(1e-6, distance),
        "aperture_radius": c.lens / (2000.0 * c.dof.aperture_fstop),
    }


def _material_warnings(objects, warn):
    safe = {"OUTPUT_MATERIAL", "BSDF_PRINCIPLED", "TEX_IMAGE", "UVMAP",
            "NORMAL_MAP", "MAPPING", "TEX_COORD", "SEPARATE_COLOR", "REROUTE"}
    materials = {s.material for o in objects for s in o.material_slots if s.material}
    for m in sorted(materials, key=lambda m: m.name):
        if m.node_tree:
            unusual = {n.type for n in m.node_tree.nodes if n.type not in safe}
            for n in m.node_tree.nodes:
                if n.type == "BSDF_PRINCIPLED":
                    for label in ("Sheen Weight", "Subsurface Weight", "Anisotropic IOR Level"):
                        socket = n.inputs.get(label)
                        if socket and (socket.is_linked or socket.default_value != 0):
                            unusual.add(label)
            if unusual:
                warn(f"Some features of material '{m.name}' may be lost in glTF. "
                     "Bake the affected channels into UV textures. Check " + ", ".join(sorted(unusual)))


def _annotate(gltf, scene, warn):
    data = {}
    bg = _world(scene.world, warn)
    if bg is not None:
        data["environment"] = bg
    scene_info = gltf["scenes"][gltf.get("scene", 0)]
    scene_info.setdefault("extras", {})["agent_render"] = data
    exported = []
    for i, node in enumerate(gltf.get("nodes", [])):
        obj = scene.objects.get(node.get("name", ""))
        if obj is None:
            continue
        exported.append(obj)
        extra = {}
        if obj.type == 'LIGHT':
            if obj.data.type == 'AREA':
                extra["light"] = {"area": _area(obj, warn)}
            elif obj.data.type == 'SUN':
                extra["light"] = {"sun_angle": obj.data.angle}
            else:
                extra["light"] = {"radius": obj.data.shadow_soft_size}
        if obj.type == 'CAMERA' and "camera" in node:
            if obj == scene.camera:
                data["active_camera"] = i
            if params := _camera(obj, warn):
                extra["camera"] = params
        if extra:
            node.setdefault("extras", {})["agent_render"] = extra
    if scene.camera and "active_camera" not in data:
        warn("Could not export the active camera. Check its type and render visibility.")
    if scene.unit_settings.scale_length != 1.0:
        warn("Ignoring the custom unit scale. One Blender unit equals one meter.")
    _material_warnings(exported, warn)


def _rewrite(source, destination, scene, warn):
    # Replace just the JSON chunk. Offsets in glTF refer to the BIN payload,
    # which can be copied unchanged without keeping all textures in memory.
    with source.open("rb") as src, destination.open("wb") as dst:
        magic, version, length, n, kind = struct.unpack("<4sIII4s", src.read(20))
        if (magic, version, length, kind) != (b"glTF", 2, source.stat().st_size, b"JSON"):
            raise ValueError("Blender did not produce a valid GLB file.")
        doc = json.loads(src.read(n))
        _annotate(doc, scene, warn)
        payload = json.dumps(doc, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode()
        payload += b" " * (-len(payload) % 4)
        dst.write(struct.pack("<4sIII4s", magic, version, length + len(payload) - n, len(payload), kind))
        dst.write(payload)
        shutil.copyfileobj(src, dst)


def export_scene(path):
    """Export the active scene. Keep an existing destination intact on failure."""
    path = Path(path).absolute()
    if path.suffix.lower() != ".glb":
        raise ValueError("The output filename must end in .glb.")
    path.parent.mkdir(parents=True, exist_ok=True)
    scene = bpy.context.scene
    warnings = []
    with TemporaryDirectory(prefix="agent-render-", dir=path.parent) as tmp:
        raw = Path(tmp) / "raw.glb"
        result = bpy.ops.export_scene.gltf(
            filepath=str(raw), export_format="GLB", export_yup=True,
            use_renderable=True, use_active_scene=True, export_apply=True,
            export_animations=False, export_current_frame=True,
            export_cameras=True, export_lights=True, export_import_convert_lighting_mode="SPEC",
            export_extras=False, export_draco_mesh_compression_enable=False,
        )
        if "FINISHED" not in result:
            raise RuntimeError("Blender could not complete the glTF export.")
        final = Path(tmp) / "scene.glb"
        _rewrite(raw, final, scene, warnings.append)
        final.replace(path)
    return {"path": str(path), "frame": scene.frame_current, "warnings": warnings}


class EXPORT_SCENE_OT_agent_render(bpy.types.Operator, ExportHelper):
    bl_idname = "export_scene.agent_render"
    bl_label = "Agent Render GLB"
    bl_description = "Export the current frame of the active scene with lights and cameras"
    filename_ext = ".glb"
    filter_glob: bpy.props.StringProperty(default="*.glb", options={'HIDDEN'})

    def execute(self, context):
        try:
            report = export_scene(bpy.path.abspath(self.filepath))
        except Exception as exc:
            self.report({'ERROR'}, str(exc))
            return {'CANCELLED'}
        for message in report["warnings"]:
            self.report({'WARNING'}, message)
        self.report({'INFO'}, f"Exported {report['path']}")
        return {'FINISHED'}


def _menu(self, context):
    self.layout.operator(EXPORT_SCENE_OT_agent_render.bl_idname, text="Agent Render (.glb)")


def register():
    bpy.utils.register_class(EXPORT_SCENE_OT_agent_render)
    bpy.types.TOPBAR_MT_file_export.append(_menu)


def unregister():
    bpy.types.TOPBAR_MT_file_export.remove(_menu)
    bpy.utils.unregister_class(EXPORT_SCENE_OT_agent_render)


if __name__ == "__main__":
    if "--" in sys.argv:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("output", type=Path, help="Output file (.glb)")
        args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
        print(json.dumps(export_scene(args.output)))
    else:
        register()
