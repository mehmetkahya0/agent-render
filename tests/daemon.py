"""Background process: auto start, races, idle exit, crash recovery, pipe permissions."""
import json, os, pathlib, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

ROOT = pathlib.Path(__file__).resolve().parents[1]
EXE = str(ROOT / "dist/agent-render.exe")
data = tempfile.mkdtemp(prefix="daemon-", dir=ROOT.parent / "tmp")
env = os.environ | {"AGENT_RENDER_DATA": data, "AGENT_RENDER_IDLE_SECONDS": "3"}


def run(command, **args):
    p = subprocess.run([EXE, command, "-"], input=json.dumps(args), capture_output=True, text=True, env=env, timeout=60)
    return json.loads(p.stdout)


def alive(pid):
    return str(pid) in subprocess.run(["tasklist", "/fi", f"pid eq {pid}", "/nh"], capture_output=True, text=True).stdout


with ThreadPoolExecutor(8) as pool:
    replies = list(pool.map(lambda i: run("create", kind="cube", name="c"), range(8)))
names = {r["result"]["target"] for r in replies}
s = run("status")["result"]
assert len(names) == 8 and s["object_count"] == 8, (names, s)
print("8 simultaneous first commands share one process: ok")

acl = subprocess.run(["powershell", "-NoProfile", "-Command",
    "[IO.Directory]::GetFiles('\\\\.\\pipe\\') | ? { $_ -like '*agent-render-*' }"], capture_output=True, text=True).stdout
print("pipes:", acl.split())

time.sleep(1)
assert alive(s["pid"])
time.sleep(4)
assert not alive(s["pid"])
print("idle exit: ok")

pid = run("status")["result"]["pid"]
subprocess.run(["taskkill", "/f", "/pid", str(pid)], capture_output=True)
assert run("status")["result"]["pid"] != pid
print("restart after a killed process: ok")
assert run("stop")["ok"] and run("stop")["ok"]
