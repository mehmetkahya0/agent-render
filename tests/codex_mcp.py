"""Codex app-server integration, no model call. Args: agent-render.exe and scratch directory."""
import base64, json, os, queue, shutil, subprocess, sys, threading
from pathlib import Path

exe = Path(sys.argv[1]).resolve(strict=True)
workspace = Path(sys.argv[2]).resolve()
home = workspace / "codex-home"
home.mkdir(parents=True, exist_ok=True)
env = dict(os.environ, CODEX_HOME=str(home), AGENT_RENDER_DATA=str(workspace / "data"))
for key in ["AGENT_RENDER_SESSION", "OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_THREAD_ID"]:
    env.pop(key, None)
quote = lambda s: json.dumps(str(s), ensure_ascii=False)
(home / "config.toml").write_text(f"""
[analytics]
enabled = false
[mcp_servers.agent-render]
command = {quote(exe)}
args = ["mcp"]
cwd = {quote(workspace)}
tool_timeout_sec = 180
[mcp_servers.agent-render.env]
AGENT_RENDER_DATA = {quote(workspace / 'data')}
""", encoding="utf-8")
codex = shutil.which("codex.exe") or shutil.which("codex.cmd") or shutil.which("codex")
if not codex:
    raise SystemExit("Codex CLI not found")
server = subprocess.Popen([codex, "app-server", "--stdio"], cwd=workspace, env=env,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=(workspace / "codex.log").open("wb"))
responses = queue.Queue()


def read():
    for line in server.stdout:
        responses.put(json.loads(line))
    responses.put(None)


threading.Thread(target=read, daemon=True).start()
seq = 0


def send(obj):
    server.stdin.write((json.dumps(obj) + "\n").encode())
    server.stdin.flush()


def rpc(method, **params):
    global seq
    seq += 1
    send(dict(id=seq, method=method, params=params))
    while True:
        event = responses.get(timeout=200)
        if event is None:
            raise RuntimeError("Codex exited, see codex.log")
        if "method" in event:
            if "id" in event:
                raise RuntimeError("Unexpected server request: " + event["method"])
            continue
        if event.get("id") == seq:
            if "error" in event:
                raise RuntimeError((method, event["error"]))
            return event["result"]


def tool(name, **args):
    result = rpc("mcpServer/tool/call", threadId=thread, server="agent-render", tool=name, arguments=args)
    text = result["content"][0]["text"]
    assert not result.get("isError"), text
    r = json.loads(text)
    assert r["ok"], text
    print(name, text[:150], flush=True)
    if name in ("render", "diff", "batch"):
        item = result["content"][1]
        assert item["type"] == "image" and item["mimeType"] == "image/png"
        assert base64.b64decode(item["data"]) == Path(r["result"]["path"]).read_bytes()
    return r["result"]


try:
    print(rpc("initialize", clientInfo={"name": "render_test", "version": "1.0"},
              capabilities={"experimentalApi": True})["userAgent"], flush=True)
    send({"method": "initialized"})
    thread = rpc("thread/start", ephemeral=True, cwd=str(workspace))["thread"]["id"]
    inventory = rpc("mcpServerStatus/list", threadId=thread, serverName="agent-render")
    print("Tools:", list(inventory["data"][0]["tools"]), flush=True)
    tool("reset", confirm=True)
    tool("batch", steps=[
        {"command": "create", "args": {"kind": "cube", "name": "case", "size": [2, .4, 1], "bevel": .09, "color": "#296675"}},
        {"command": "create", "args": {"kind": "cylinder", "name": "bore", "radius": .25, "height": .8}},
        {"command": "boolean", "args": {"target": "case", "tool": "bore"}},
        {"command": "render", "args": {"out": "cut.png", "width": 480, "height": 320, "samples": 12}},
    ])
    assert tool("inspect", target="case")["target"] == "case"
    tool("set", target="case", color="#c85515")
    tool("render", out="color.png", width=480, height=320, samples=12)
    assert tool("diff", out="difference.png")["changed"]
    tool("export", path="case.glb")
    assert tool("open", path="case.glb")["object_count"] == 1
    print("PASS Codex MCP")
finally:
    server.stdin.close()
    try:
        server.wait(timeout=8)
    except subprocess.TimeoutExpired:
        server.terminate()
        server.wait(timeout=8)
    subprocess.run([exe, "stop"], cwd=workspace, env=env, timeout=20)
