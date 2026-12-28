"""End to end through MCP with the official Python client: mcp_client.py <exe> <out folder>
Also writes materials.glb (glass, emission, coat, point and spot light) for psnr.py."""
import asyncio, base64, json, os, pathlib, struct, subprocess, sys
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

exe, out = str(pathlib.Path(sys.argv[1]).resolve()), pathlib.Path(sys.argv[2]).resolve()
out.mkdir(parents=True, exist_ok=True)
env = {k: v for k, v in os.environ.items() if not k.startswith("AGENT_RENDER_")}
env.update(AGENT_RENDER_DATA=str(out / "data"), AGENT_RENDER_SESSION="mcp-test")


async def main():
    server = StdioServerParameters(command=exe, args=["mcp"], env=env)
    async with stdio_client(server) as (r, w), ClientSession(r, w) as s:
        info = await s.initialize()
        tools = {t.name: t.model_dump(by_alias=True) for t in (await s.list_tools()).tools}
        assert set(tools) >= {"open", "create", "set", "render", "views", "diff", "inspect", "export",
                              "status", "doctor", "checkpoint", "restore", "reset", "batch", "boolean",
                              "copy", "remove"}, tools
        assert "stop" not in tools and "daemon" not in tools
        assert tools["reset"]["annotations"]["destructiveHint"] and tools["inspect"]["annotations"]["readOnlyHint"]
        assert tools["batch"]["inputSchema"]["required"] == ["steps"]
        assert tools["batch"]["inputSchema"]["properties"]["show"]["type"] == "boolean"
        print("tools:", sorted(tools))
        pictures = 0

        async def call(name, /, ok=True, **args):
            nonlocal pictures
            result = await s.call_tool(name, args)
            reply = json.loads(result.content[0].text)
            assert reply["ok"] == ok, (name, args, reply)
            wire = result.model_dump(by_alias=True)
            assert wire["isError"] == (not ok)
            assert wire["structuredContent"] == reply
            expect_image = ok and args.get("show", True) and name in {"batch", "render", "diff", "views"}
            expect_image = bool(expect_image and reply["result"].get("path"))
            assert len(result.content) == 1 + expect_image, (name, reply)
            for c in wire["content"][1:]:
                data = base64.b64decode(c["data"], validate=True)
                assert c["mimeType"] == "image/png" and data[:8] == b"\x89PNG\r\n\x1a\n"
                assert data == pathlib.Path(reply["result"]["path"]).read_bytes()
                pictures += 1
            return reply

        def codes(reply):
            return {w["code"] for w in reply["warnings"]}

        assert (await call("render", ok=False))["error"]["code"] == "empty_scene"
        assert (await call("render", show="false", ok=False))["error"]["code"] == "bad_value"
        assert (await call("reset", ok=False))["error"]["code"] == "confirmation_required"
        await call("doctor")
        await call("checkpoint")
        tiny = {"command": "render", "args": {"width": 128, "height": 96, "samples": 2}}
        batch = await call("batch", steps=[
            {"command": "create", "args": {"kind": "cube", "name": "test", "bevel": 0.05}},
            {"command": "copy", "args": {"target": "test", "name": "other"}},
            {"command": "remove", "args": {"target": "other"}}, tiny])
        assert batch["result"]["count"] == 4
        await call("batch", steps=[tiny], show=False)
        failed = await call("batch", steps=[
            {"command": "remove", "args": {"target": "test"}},
            {"command": "inspect", "args": {"target": "missing"}}], ok=False)
        assert failed["error"]["code"] == "batch_failed"
        await call("inspect", target="test")
        await call("restore")
        assert (await call("status"))["result"]["object_count"] == 0
        print("MCP schemas, errors, checkpoint, batch, previews and rollback: ok")
        await call("create", kind="plane", name="floor", size=[6, 6], color=[0.5, 0.5, 0.5])
        await call("create", kind="cube", name="wall", size=[6, 3, 0.1], position=[0, 1.5, -2], color="#8090c0")
        await call("create", kind="sphere", name="glass", radius=0.5, position=[-1.4, 0.5, 0.3], transmission=1, roughness=0, ior=1.45)
        await call("create", kind="cube", name="frosted", size=0.7, position=[-0.3, 0.35, 0.8], transmission=1, roughness=0.3, color="#a0e0c0")
        await call("create", kind="sphere", name="metal", radius=0.4, position=[0.7, 0.4, 0], metallic=1, roughness=0.2, color="#e0b060")
        await call("create", kind="torus", name="coated", position=[1.7, 0.15, 0.6], color="#a01010", coat=1, coat_roughness=0.05)
        await call("create", kind="sphere", name="lamp", radius=0.25, position=[0.2, 1.8, -1.2], emission="#ffb060", emission_strength=6)
        first = await call("render", out=str(out / "studio.png"))
        assert "no_light" not in codes(first) or first["result"]["lighting"] == "studio"
        await call("create", kind="point_light", name="point", position=[-2, 2.2, 1.5], power=60, color=[1, 0.8, 0.6])
        await call("create", kind="spot_light", name="spot", position=[2, 3, 2], look_at=[0.7, 0, 0], power=250, angle=40, blend=0.4)
        await call("set", target="camera", position=[0.3, 1.6, 4.6], look_at=[0, 0.7, 0], fov=45)
        a = await call("render", out=str(out / "a.png"))
        assert a["result"]["lighting"] == "scene" and not a["warnings"], a

        same = await call("render", out=str(out / "a2.png"))
        d = (await call("diff", out=str(out / "same.png")))["result"]
        assert not d["changed"], d
        await call("set", target="metal", color="#2040ff")
        await call("render", out=str(out / "b.png"))
        d = (await call("diff", out=str(out / "diff.png")))["result"]
        print("diff after recolouring the metal ball:", d["regions"], d["changed_share"])
        x, y, w_, h = d["regions"][0]
        assert d["changed"] and x < 790 < x + w_ and y < 500 < y + h, d
        await call("set", target="metal", color="#e0b060")

        i = (await call("inspect", target="wall"))["result"]
        assert i["size"] == [6, 3, 0.1] and i["triangles"] == 12, i
        assert (await call("inspect", material="glass"))["result"]["transmission"] == 1
        assert (await call("inspect", filter="met"))["result"]["total"] == 1
        assert (await call("inspect", target="glas", ok=False))["error"]["code"] == "not_found"

        v = await call("views", out=str(out / "views.png"))
        assert set(v["result"]["panels"]) == {"front", "right", "top", "perspective"}
        await call("views", target="coated", out=str(out / "views_target.png"), show=False)

        await call("export", path=str(out / "materials.glb"))
        await call("create", kind="cube", name="far", position=[50, 0, 0])
        assert "out_of_frame" in codes(await call("render", show=False))
        await call("set", target="far", visible=False)
        assert "black_image" in codes(await call("render", exposure=-15, show=False))
        assert "overexposed" in codes(await call("render", exposure=9, show=False))

        await call("open", path=str(out / "materials.glb"))
        await call("render", out=str(out / "reopened.png"))
        d = (await call("diff", a=str(out / "a.png"), b=str(out / "reopened.png"), out=str(out / "reopened_diff.png")))["result"]
        print("exported and reopened, mean difference:", d["mean_difference"])
        assert not d["changed"], d

        # A file whose texture is missing and that has no light.
        tri = struct.pack("<9f", 0, 0, 0, 1, 0, 0, 0, 1, 0)
        uri = "data:application/octet-stream;base64," + base64.b64encode(tri).decode()
        (out / "broken.gltf").write_text(json.dumps({
            "asset": {"version": "2.0"}, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
            "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
            "textures": [{"source": 0}], "images": [{"uri": "nowhere.png"}],
            "buffers": [{"byteLength": 36, "uri": uri}], "bufferViews": [{"buffer": 0, "byteLength": 36}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}]}))
        await call("open", path=str(out / "broken.gltf"))
        got = codes(await call("render", show=False))
        assert {"missing_texture", "no_light"} <= got, got
        print("warnings seen: no_light out_of_frame missing_texture black_image overexposed")
        print("pictures returned:", pictures, " server:", info.server_info.name if hasattr(info, "server_info") else info.serverInfo.name)


def stop():
    subprocess.run([exe, "stop"], env=env, capture_output=True, check=True, timeout=90)


stop()
try:
    asyncio.run(main())
finally:
    stop()
print("ok")
