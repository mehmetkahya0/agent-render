"""Exercise the installed CLI's mesh operations in an isolated data directory.

  py -3 tests/modeling.py [path/to/agent-render.exe]
"""

import base64
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
EXE = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "dist/agent-render.exe").resolve()


def exercise(folder):
    env = os.environ | {"AGENT_RENDER_DATA": str(folder / "data")}

    def run(command, *, error=None, **args):
        p = subprocess.run(
            [str(EXE), command, "-"], input=json.dumps(args), capture_output=True,
            text=True, encoding="utf8", cwd=folder, env=env, timeout=180,
        )
        assert p.stdout, (command, args, p.returncode, p.stderr)
        reply = json.loads(p.stdout)
        if error:
            assert not reply["ok"] and reply["error"]["code"] == error, (command, args, reply)
            return
        assert p.returncode == 0 and reply["ok"], (command, args, reply, p.stderr)
        return reply["result"]

    def render(stem):
        name = f"{stem}.png"
        run("render", out=name, samples=4, denoise=False, width=320, height=200)
        data = (folder / name).read_bytes()
        assert data.startswith(b"\x89PNG\r\n\x1a\n") and len(data) > 2000
        assert struct.unpack(">II", data[16:24]) == (320, 200)
        return data

    try:
        run("create", kind="group", name="frame", position=[1, 0, 0], rotation=[0, 20, 0])
        run("create", kind="cube", name="plate", parent="frame", size=[3, 0.3, 1], bevel=0.1,
            bevel_segments=5, metallic=0.3, color="#4068c4")
        run("create", kind="cube", name="invalid", size=0.25, bevel=0.125, error="bad_value")
        run("create", kind="sphere", bevel=0.1, error="unknown_field")
        run("create", kind="cylinder", bevel=0.1, bevel_segments=0, error="bad_value")
        run("create", kind="area_light", size=[0, 2], error="bad_value")
        run("copy", target="plate", name="copy", position=[0, 0, -1.25])
        run("set", target="copy", color="#e45b11")
        assert run("inspect", target="plate")["materials"] != run("inspect", target="copy")["materials"]
        assert run("status")["object_count"] == 2
        assert run("copy", target="frame", name="clone", recursive=True, position=[-1, 0, 0])["copied"] == 3
        assert run("inspect", target="clone")["children"] == ["plate.001", "copy.001"]
        assert run("inspect", target="plate.001")["parent"] == "clone"
        assert run("remove", target="clone", recursive=True)["removed"] == 3
        first = render("before")
        original_triangles = run("inspect", target="plate")["triangles"]
        run("checkpoint")
        run("create", kind="cylinder", name="bit", radius=0.3, height=2, bevel=0.01, parent="frame")
        for i, x in enumerate([-1, 0, 1]):
            run("set", target="bit", position=[x, 0, 0])
            r = run("boolean", target="plate", tool="bit", keep_tool=i < 2)
            assert r["tool_removed"] == (i == 2)
        run("inspect", target="bit", error="not_found")
        plate = run("inspect", target="plate")
        assert plate["triangles"] > original_triangles and plate["parent"] == "frame"
        assert run("inspect", target="copy")["triangles"] == original_triangles
        assert render("after") != first
        assert run("status")["object_count"] == 2
        run("export", path="plate.glb")
        run("restore")
        assert run("inspect", target="plate")["triangles"] == original_triangles
        assert run("inspect", target="plate")["materials"] != run("inspect", target="copy")["materials"]
        run("open", path="plate.glb")
        assert run("inspect", target="plate")["triangles"] == plate["triangles"]
        run("remove", target="frame", error="has_children")
        # Check reindexing with surviving camera, light and mesh outside the subtree.
        run("create", kind="camera", name="cam", position=[0, 1, 3], look_at=[0, 0, 0])
        run("create", kind="point_light", name="bulb", position=[1, 3, 1], power=500)
        run("create", kind="cube", name="left", position=[-0.25, 0, 0])
        run("copy", target="left", name="right", position=[0.25, 0, 0])
        assert run("remove", target="frame", recursive=True)["removed"] == 3
        assert run("status")["active_camera"] == "cam"
        assert run("boolean", target="right", tool="left", operation="union")["tool_removed"]
        assert run("inspect", target="right")["size"] == [1.5, 1, 1]
        run("copy", target="right", name="tool", position=[1.25, 0, 0])
        run("boolean", target="right", tool="tool", operation="intersection")
        assert run("inspect", target="right")["size"] == [0.5, 1, 1]
        run("boolean", target="right", tool="right", error="bad_value")
        run("copy", target="right", name="other", position=[-10, 0, 0])
        run("boolean", target="right", tool="other", operation="intersection", error="empty_result")
        run("remove", target="other")
        run("create", kind="plane", name="sheet")
        run("boolean", target="right", tool="sheet", error="not_solid")
        assert run("status")["object_count"] == 2
        run("remove", target="sheet")
        render("intersection")
        run("remove", target="cam")
        run("remove", target="bulb")
        s = run("status")
        assert s["lights"] == [] and s["active_camera"] is None
        render("automatic")
        run("remove", target="right")
        assert run("status")["object_count"] == 0

        # An unassigned primitive must not inherit a user material that
        # happens to be named "default". Editing both slots as a single
        # object must not apply only the transform part of a rejected edit.
        xyz = struct.pack("<9f", 0, 0, 0, 1, 0, 0, 0, 1, 0)
        mixed = {
            "asset": {"version": "2.0"},
            "materials": [{"name": "default", "pbrMetallicRoughness": {"baseColorFactor": [1, 0, 0, 1]}}],
            "buffers": [{"uri": "data:application/octet-stream;base64," + base64.b64encode(xyz).decode(),
                         "byteLength": len(xyz)}],
            "bufferViews": [{"buffer": 0, "byteLength": len(xyz)}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                           "min": [0, 0, 0], "max": [1, 1, 0]}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0},
                                      {"attributes": {"POSITION": 0}}]}],
            "nodes": [{"name": "mixed", "mesh": 0}], "scenes": [{"nodes": [0]}], "scene": 0,
        }
        (folder / "mixed.gltf").write_text(json.dumps(mixed), encoding="utf8")
        run("open", path="mixed.gltf")
        r = run("inspect", target="mixed")
        assert r["materials"] == ["default", "default.001"], r
        run("set", target="mixed", position=[1, 1, 1], color="#000000", error="several_materials")
        assert run("inspect", target="mixed")["position"] == [0, 0, 0]
        print("Modeling, instancing, checkpoint, GLB, camera and light removal, real renders: OK")
    finally:
        run("stop")
        # Windows may still hold daemon.log while stopping the render thread.
        time.sleep(1)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="modeling-") as folder:
        exercise(Path(folder))
