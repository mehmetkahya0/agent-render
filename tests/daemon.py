"""Isolated Windows CLI/daemon tests. Usage: py -3 tests/daemon.py [agent-render.exe]"""
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

ROOT = pathlib.Path(__file__).resolve().parents[1]
EXE = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "dist/agent-render.exe").resolve()


def check(base):
    # Relative paths must be resolved in the caller's working directory, including when
    # the daemon changes its own working directory. Never connect to an existing user scene.
    env = {k: v for k, v in os.environ.items() if not k.startswith("AGENT_RENDER_")}
    env.update(AGENT_RENDER_DATA="test data", AGENT_RENDER_IDLE_SECONDS="60")
    alternate = env | {"AGENT_RENDER_SESSION": "Test-2"}

    def invoke(*args, exe=EXE, config=env, body=None, error=None):
        proc = subprocess.run([exe, *args], input=body, capture_output=True,
                              text=True, encoding="utf-8", env=config, cwd=base, timeout=120)
        assert proc.returncode == (1 if error else 0), (args, proc.returncode, proc.stdout, proc.stderr)
        reply = json.loads(proc.stdout)
        assert reply["ok"] == (error is None), (args, reply)
        if error:
            assert reply["error"]["code"] == error, reply
            return reply["error"]
        return reply["result"]

    def run(command, config=env, **args):
        return invoke(command, "-", config=config, body=json.dumps(args))

    version = invoke("--version")["version"]
    assert version and invoke("schema")["version"] == version
    spec = invoke("schema", "batch")["commands"]["batch"]
    assert spec["inputSchema"]["required"] == ["steps"] and not spec["readOnly"]
    invoke("schema", "unknown", error="unknown_command")
    invoke("create", "kind=cube", "kind=cone", error="bad_argument")
    invoke("create", "-", body="[]", error="bad_input")
    invoke("bogus", error="unknown_command")
    invoke("status", config=env | {"AGENT_RENDER_SESSION": "../escape"}, error="bad_input")
    invoke("status", config=env | {"AGENT_RENDER_TIMEOUT_SECONDS": "0"}, error="bad_input")
    assert not (base / "test data/daemon.log").exists()
    print("CLI preflight and JSON errors: ok")

    # Without a bridge DLL the user receives the actual loader error in the reply.
    stripped = base / "missing"
    stripped.mkdir()
    shutil.copyfile(EXE, stripped / EXE.name)
    err = invoke("status", exe=stripped / EXE.name,
                 config=env | {"AGENT_RENDER_SESSION": "broken"}, error="engine_missing")
    assert "cycles_bridge.dll" in err["message"], err
    print("structured startup error: ok")

    try:
        with ThreadPoolExecutor(8) as pool:
            replies = list(pool.map(lambda i: run("create", kind="cube", name="c"), range(8)))
        names = {r["target"] for r in replies}
        s = run("status")
        assert len(names) == 8 and s["object_count"] == 8, (names, s)
        alias = env | {"AGENT_RENDER_DATA": str(base / "test data" / "x" / "..")}
        assert run("status", alias)["pid"] == s["pid"]
        invoke("stop", "wrong=true", error="unknown_field")
        assert run("status")["pid"] == s["pid"]
        print("8 simultaneous first commands, path aliases, safe stop: ok")

        plan = {"steps": [{"command": "create", "args": {"kind": "sphere", "name": "İzmir"}},
                          {"command": "inspect", "args": {"target": "İzmir"}}]}
        script = base / "örnek dosya.json"
        script.write_text(json.dumps(plan, ensure_ascii=False), encoding="utf-8-sig")
        invoke("batch", "@" + script.name, config=alternate)
        other = run("status", alternate)
        assert "İzmir" in other["objects"] and other["object_count"] == 1, other
        assert other["pid"] != s["pid"] and run("status")["object_count"] == 8
        assert (base / "test data/sessions/session-test-2/daemon.log").is_file()
        second_name = alternate | {"AGENT_RENDER_SESSION": "TEST-2"}
        assert run("status", second_name)["pid"] == other["pid"]
        run("stop", alternate)
        assert run("status")["pid"] == s["pid"]
        run("stop")
        assert run("status")["object_count"] == 0
        run("stop")
        print("sessions, UTF-8 JSON file, batch and immediate restart: ok")

        # Kill only our child by handle, never an unrelated process with a recycled PID.
        with subprocess.Popen([EXE, "daemon"], cwd=base, env=env,
                              stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL) as child:
            try:
                time.sleep(1)
                assert run("status")["pid"] == child.pid
            finally:
                child.kill()
        assert run("status")["object_count"] == 0
        run("stop")
        print("restart after a killed process: ok")

        idle = env | {"AGENT_RENDER_IDLE_SECONDS": "2"}
        with subprocess.Popen([EXE, "daemon"], cwd=base, env=idle) as child:
            try:
                assert child.wait(timeout=15) == 0
            finally:
                if child.poll() is None:
                    child.kill()
        assert run("status")["object_count"] == 0
        print("idle exit: ok")
    finally:
        for config in [env, alternate]:
            run("stop", config)
            run("stop", config)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="agent-daemon-ışık-") as temp:
        check(pathlib.Path(temp))
    print("ok")
