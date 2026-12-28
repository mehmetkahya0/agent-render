"""Device selection, transparent and opaque PNG, failed batch, reset and history."""
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

exe = Path(sys.argv[1]).resolve(strict=True)
device = sys.argv[2] if len(sys.argv) > 2 else "cpu"


def call(command, error=None, **args):
    p = subprocess.run([exe, command, "-"], env=env, cwd=root, input=json.dumps(args),
                       capture_output=True, text=True, encoding="utf-8", timeout=120)
    data = json.loads(p.stdout)
    if error:
        assert p.returncode and data["error"]["code"] == error, data
        return
    assert p.returncode == 0 and data["ok"], data
    return data["result"]


with tempfile.TemporaryDirectory(prefix="render-device-") as root:
    env = {k: v for k, v in os.environ.items() if not k.startswith("AGENT_RENDER_")}
    env.update(AGENT_RENDER_DATA=root, AGENT_RENDER_DEVICE="invalid")
    try:
        call("doctor", error="engine_error")
        call("stop")
        env["AGENT_RENDER_DEVICE"] = device
        d = call("doctor")
        print(d["device"])
        assert d["device"].lower().startswith(device)
        call("reset", error="confirmation_required")
        call("restore", error="no_checkpoint")
        call("create", kind="sphere", name="ball")
        call("checkpoint")
        call("batch", steps=[
            {"command": "remove", "args": {"target": "ball"}},
            {"command": "create", "args": {"kind": "cube", "bevel": -1}}
        ], error="batch_failed")
        assert call("status")["objects"] == ["ball"]
        for transparent in (True, False, True):
            r = call("render", transparent=transparent, width=321, height=201, samples=4)
            png = Path(r["path"]).read_bytes()
            assert struct.unpack(">II", png[16:24]) == (321, 201)
            assert png[25] == (6 if transparent else 2)
        assert call("diff")["changed"]
        v = call("views", width=321, height=201, samples=4)
        assert (v["width"], v["height"]) == (321, 201)
        call("reset", confirm=True)
        assert call("restore")["objects"] == ["ball"]
        call("diff", error="nothing_to_compare")
        print("Device, RGBA, rollback, restore, views and history OK")
    finally:
        call("stop")
