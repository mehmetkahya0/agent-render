"""Temporary viewpoints, camera isolation and diff history on the packaged engine."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import time

exe = Path(sys.argv[1]).resolve(strict=True)


def call(cmd, error=None, **args):
    p = subprocess.run([exe, cmd, "-"], input=json.dumps(args), cwd=work, env=env,
                       text=True, encoding="utf8", capture_output=True, timeout=180)
    reply = json.loads(p.stdout)
    if error:
        assert p.returncode and reply["error"]["code"] == error, reply
        return
    assert not p.returncode and reply["ok"], reply
    return reply["result"]


with tempfile.TemporaryDirectory(prefix="viewport-") as work:
    env = {k: v for k, v in os.environ.items() if not k.startswith("AGENT_RENDER_")}
    env["AGENT_RENDER_DATA"] = work
    try:
        assert call("status")["view"] is None
        call("create", kind="cube", name="slab", size=[2, 1, 1], bevel=0.04)
        auto = call("status")["view"]
        assert max(abs(v) for v in auto["aim"]) < 1e-4
        call("create", kind="plane", name="floor", position=[35, -0.5, 70], size=[500, 500])
        call("create", kind="group", name="rig", position=[0, 0, 2])
        call("create", kind="camera", name="hero", parent="rig", position=[0, 0, 3], fov=33)
        saved = call("status")["view"]
        assert saved["eye"] == [0, 0, 5] and saved["aim"] == [0, 0, 0], saved
        assert abs(saved["vfov"] - 33) < 0.001
        call("export", path="before.glb")
        for args, code in [
            ({"eye": [1, 1, 1]}, "missing_field"),
            ({"aim": [1, 1, 1]}, "missing_field"),
            ({"vfov": 45}, "missing_field"),
            ({"eye": [0, 0, 0], "aim": [0, 0, 0]}, "bad_value"),
            (dict(saved, vfov=180), "bad_value"),
        ]:
            call("render", error=code, **args)

        options = dict(width=480, height=320, samples=4, denoise=False)
        original = call("render", **options)
        assert original["camera"] == "hero"
        pixels = Path(original["path"]).read_bytes()
        call("render", **options)
        for eye in [[3, 2, 0], [0, 5, 0], [0, -5, 0]]:
            start = time.perf_counter()
            frame = call("render", **options, eye=eye, aim=[0, 0, 0], vfov=42, preview=True)
            assert frame["camera"] == "viewport"
            assert Path(frame["path"]).read_bytes() != pixels
            assert Path(original["path"]).read_bytes() == pixels
            print("preview", eye, round(1000 * (time.perf_counter() - start)), "ms")
        assert not call("diff")["changed"]
        assert call("status")["view"] == saved
        call("export", path="after.glb")
        assert Path(work, "before.glb").read_bytes() == Path(work, "after.glb").read_bytes()
        assert call("render", **options)["camera"] == "hero"
        assert not call("diff")["changed"]
        call("render", **options, eye=[3, 1, 0], aim=[0, 0, 0])
        assert call("diff")["changed"]
        print("PASS temporary camera, diff history and GLB isolation")
    finally:
        call("stop")
