"""Timings and stability on a real scene: bench.py speed|soak <scene.glb> [iterations]"""
import ctypes, json, os, pathlib, random, statistics, subprocess, sys, time
from ctypes import wintypes

ROOT = pathlib.Path(__file__).resolve().parents[1]
EXE = os.environ.get("AGENT_RENDER_EXE", str(ROOT / "dist/agent-render.exe"))
os.environ.setdefault("AGENT_RENDER_DATA", str(ROOT.parent / "bench" / "speed-data"))
os.environ["AGENT_RENDER_SESSION"] = "benchmark"
OUT = str(pathlib.Path(os.environ["AGENT_RENDER_DATA"]) / "bench.png")


def run(command, **args):
    r = subprocess.run([EXE, command, "-"], input=json.dumps(args), capture_output=True, text=True, encoding="utf8")
    reply = json.loads(r.stdout)
    if not reply["ok"]:
        raise SystemExit(f"{command} {args}: {reply}")
    return reply["result"]


def render():
    return run("render", width=1280, height=720, samples=32, out=OUT)


def memory(pid):
    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
            (n, ctypes.c_size_t) for n in "peak_ws ws a b c d pagefile peak_pagefile private".split()]
    c = Counters(cb=ctypes.sizeof(Counters))
    k = ctypes.windll.kernel32
    k.OpenProcess.restype = wintypes.HANDLE
    h = k.OpenProcess(0x1000, False, pid)
    k.K32GetProcessMemoryInfo(wintypes.HANDLE(h), ctypes.byref(c), c.cb)
    k.CloseHandle(wintypes.HANDLE(h))
    gpu = subprocess.run(["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader,nounits"], capture_output=True, text=True)
    return round(c.private / 2**20), int(gpu.stdout)


def speed(scene):
    run("stop")
    time.sleep(1)
    t = time.perf_counter()
    run("open", path=scene)
    print(f"open              {time.perf_counter() - t:.2f} s (includes process start)")
    t = time.perf_counter()
    r = render()
    print(f"first render      {time.perf_counter() - t:.2f} s  {r['ms']}")
    x = iter(range(1, 1000))
    changes = {
        "no change": lambda: None,
        "camera": lambda: run("set", target="camera", position=[0.05 * next(x), 3, 12]),
        "object": lambda: run("set", target="garden_gnome_01", position=[0.05 * next(x), 0, 2]),
        "material value": lambda: run("set", material="plaster", roughness=0.3 + 0.01 * next(x)),
        "material kind": lambda: run("set", material="roof", transmission=next(x) % 2, base_texture=None),
        "light": lambda: run("set", target="sun", power=3 + 0.1 * next(x)),
        "add object": lambda: run("create", kind="sphere", position=[0.3 * next(x), 1, 3]),
    }
    names = run("status")
    if "garden_gnome_01" not in names["objects"]:
        chimney = next(n for n in names["objects"] if "chim" in n)
        changes["object"] = lambda: run("set", target=chimney, position=[0.05 * next(x), 5, 0])
    for name, change in changes.items():
        times = []
        for _ in range(6):
            t = time.perf_counter()
            change()
            r = render()
            times.append(time.perf_counter() - t)
        print(f"{name:17} first {times[0]:.2f}  median {statistics.median(times[1:]):.2f}  max {max(times):.2f} s")


def soak(scene, n):
    run("stop")
    time.sleep(1)
    base = memory(0)[1]
    run("open", path=scene)
    render()
    pid = run("status")["pid"]
    objects = run("status")["objects"]
    rng = random.Random(1)
    kinds = "cube sphere cylinder cone torus plane".split()
    for i in range(1, n + 1):
        p = [rng.uniform(-3, 3), rng.uniform(0, 3), rng.uniform(0, 4)]
        c = [rng.random() for _ in range(3)]
        match i % 5:
            case 0: run("create", kind=rng.choice(kinds), position=p, color=c, name="soak")
            case 1: run("set", target="camera", position=[p[0], 3, 12])
            case 2: run("set", target=rng.choice(objects), scale=rng.uniform(0.9, 1.1))
            case 3: run("set", target=objects[i % 20], color=c, roughness=rng.random())
            case 4: run("set", target="sun", power=rng.uniform(2, 6))
        r = render()
        if i in (1, 5) or i % 25 == 0:
            ram, gpu = memory(pid)
            print(f"{i:4}  RAM {ram} MB  GPU {gpu - base} MB  render {r['ms']['render']} ms", flush=True)
    s = run("status")
    print("same process:", s["pid"] == pid, "renders:", s["renders"])


try:
    if sys.argv[1] == "speed":
        speed(sys.argv[2])
    elif sys.argv[1] == "soak":
        soak(sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 200)
    else:
        raise SystemExit("expected speed or soak")
finally:
    run("stop")
