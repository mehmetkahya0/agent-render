# Agent Render from PowerShell

[Main guide](../README.md) · [Solid modeling](modeling.md) · [Blender transfer](transfer.md)

This walkthrough builds a hollow cup, renders two finishes, highlights the change and saves the first version as an editable GLB. It uses the same scene commands as Studio and MCP. Use the CLI when you want to reproduce a scene from a file, compare changes or automate a sequence.

## Prepare a workspace

Open PowerShell in the extracted folder that contains `agent-render.exe`. Run all the PowerShell blocks in this guide in order in the same window. Each run creates a unique working folder under your Windows temporary directory, so the example will leave your current Studio scene alone. Copy the files you want to keep to a permanent location afterwards.

```powershell
$exe = (Resolve-Path .\agent-render.exe).Path
$previousData = $env:AGENT_RENDER_DATA
$previousSession = $env:AGENT_RENDER_SESSION
$work = Join-Path $env:TEMP ("cup-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $work | Out-Null
$env:AGENT_RENDER_DATA = Join-Path $work 'data'
$env:AGENT_RENDER_SESSION = 'cup-01'
Push-Location $work
$work
& $exe --version
& $exe schema batch
& $exe doctor
```

`--version`, `help`, `schema` and `schema batch` work without starting the background process. Use `help` for a readable overview, `schema` for all JSON input schemas and `schema COMMAND` for a single tool. `doctor` initializes Cycles and reports the selected device, process ID, active data directory and optional color configuration. A CPU can take longer than a GPU.

## Build a hollow cup

Save this JSON as **cup.json** in the folder printed by `$work`. Use a UTF-8 editor. The cup is one meter tall to make the dimensions easy to follow. Its origin is halfway up the cylinder. The inner cylinder extends above the rim and starts 0.1 m above the base. Subtracting it leaves an open top, a solid base and a wall 0.08 m thick away from the rounded rim.

```json
{
  "steps": [
    {"command":"create","args":{"kind":"cylinder","name":"cup","radius":0.5,"height":1,"bevel":0.035,"color":"#376577"}},
    {"command":"create","args":{"kind":"cylinder","name":"inside","radius":0.42,"height":1,"position":[0,0.1,0]}},
    {"command":"boolean","args":{"target":"cup","tool":"inside","operation":"difference"}},
    {"command":"create","args":{"kind":"camera","name":"product","position":[1.6,1.65,2.2],"look_at":[0,0,0],"fov":30}},
    {"command":"render","args":{"out":"cup.png","width":640,"height":640}}
  ]
}
```

Run the plan once. Each step runs against the scene left by the previous step. The camera looks down into the opening. There are no lights in the plan, so the renderer uses its studio lights and may return a `no_light` warning.

```powershell
$reply = & $exe batch '@cup.json' | ConvertFrom-Json
if (-not $reply.ok) { throw $reply.error.message }
$reply.result.count
$reply.result.path
$reply.warnings
& $exe inspect target=cup
```

Expect five completed steps and the full path to `cup.png`. The cutter disappears after a successful subtraction. The camera and cup remain in memory for the next command.

## Compare two finishes and save the original

```powershell
& $exe checkpoint
& $exe set target=cup 'color=#bf7149'
& $exe render out=cup-copper.png width=640 height=640
& $exe diff out=change.png
& $exe restore
& $exe export path=cup.glb
& $exe diff a=cup.png b=cup-copper.png out=change-from-files.png
```

- `checkpoint` captures the blue cup. `restore` returns to that version before export. The copper PNG remains on disk.
- With no paths, `diff` compares the last two renders in memory. With `a` only, it compares that file to the latest render. Supplying `a` and `b` works even after `restore` clears render history. Use PNGs with equal dimensions.
- Look for `changed` and `regions` in the response. Each region gives `[x, y, width, height]` in pixels from the top left. The default `threshold=0.03` filters small changes over 8 × 8 pixel blocks. Try `threshold=0.01` for subtler changes. Keep the camera, render settings and seed constant.
- `psnr_rgb_db` measures RGB similarity separately from the change map. Higher values mean closer RGB samples. Matching RGB gives `null` even if alpha differs.

## Send arguments three ways

| Input | When to use it | Example |
|---|---|---|
| `key=value` | A short edit | `& $exe set target=cup 'position=[0,0.2,0]'` |
| `'@file.json'` | A saved request with many fields | `& $exe batch '@cup.json'` |
| `-` | A script that writes a single JSON object to standard input | See the block below |

Quote the **whole argument** for PowerShell paths containing spaces, arrays and hex colors. Use decimal points in JSON. A JSON file contains the arguments of the command you invoke. For example, a file for `render` can contain `{"width":640,"height":480}`. Paths in a request, including output paths in a batch file, resolve relative to the caller's working directory. In JSON, write a Windows path as `"C:\\Renders\\sample.png"` or `"C:/Renders/sample.png"`.

```powershell
'{"steps":[{"command":"status"},{"command":"inspect","args":{"limit":3}}]}' | & $exe batch -
& $exe inspect filter=cup offset=0 limit=20
& $exe stop
Pop-Location
$env:AGENT_RENDER_DATA = $previousData
$env:AGENT_RENDER_SESSION = $previousSession
Get-ChildItem $work
```

Use `inspect` to page through large scenes. The default page size is 50 and the maximum is 1,000. Increase `offset` by the number of returned items until you reach `total`. Use the exact names from the list in `target`.

## Batch behavior and error recovery

A `batch` accepts 1–512 steps. Each needs a `command` and can include an `args` object. The engine rejects nested batches, `checkpoint`, `restore` and `stop` as steps. Set `"compact":true` alongside `steps` to return only the final result in `results` and the total step count.

The first error stops the sequence. By default, a batch with scene edits takes a temporary snapshot and restores the scene on failure. This can use extra RAM for large scenes. A rollback clears render history. Files already written or overwritten stay that way. Use unique output names. With `"rollback":false`, completed edits remain in the scene. A batch snapshot is independent of your manual checkpoint.

For ordinary scene commands, exit code 0 indicates success and 1 indicates failure. Parse the single JSON reply. Check `ok` before reading `result`. Surface the `warnings` array on success and `error.code` and `error.message` on failure. Here are common recovery steps.

| Symptom | What to check |
|---|---|
| `engine_missing` | Extract the full archive. Keep the executable, DLLs and `lib` together. |
| `daemon_timeout` | The work may still be running. Call `status` before retrying. An automatic retry could apply a change twice. |
| `daemon_lost` | Read `daemon.log` in the active data directory. Check `status` and reopen your last exported GLB if necessary. |
| `batch_failed` | Check the step number and command in the message. Confirm whether rollback occurred and inspect any files already written. |
| `nothing_to_compare` | Render twice in the same session or supply two saved PNGs. |
| An unexpected blank or different scene | Compare the `data` and `pid` reported by `doctor` on each client. Check the active Windows account, session and idle timeout. |

## Control the background process

| Environment variable | Behavior |
|---|---|
| `AGENT_RENDER_DATA` | Defaults to `data` beside the executable. Set the same absolute path in all clients that should share a scene. |
| `AGENT_RENDER_SESSION` | Optional case-insensitive name of 1–64 ASCII letters, digits, hyphens or underscores. With `cup-01`, the active folder is `data\sessions\session-cup-01` under the default root. |
| `AGENT_RENDER_DEVICE` | `auto` tries OptiX, CUDA and CPU in that order. Use `optix`, `cuda` or `cpu` to request a particular backend. Export and stop the process before changing devices. |
| `AGENT_RENDER_IDLE_SECONDS` | Defaults to 600 seconds. Read when the process starts. Studio periodically contacts the process while the window is open. |
| `AGENT_RENDER_TIMEOUT_SECONDS` | Limits the client's wait for a busy process and its wait for a reply separately. Defaults are one hour for the queue and 24 hours for the reply. |

Both time settings take integer seconds from 1 to 86,400. A client timeout does not cancel a render. Each active data directory has its own scene, log, cache, `settings.json` and default outputs. Explicit output paths can still collide across sessions. Keep only the sessions you need running to reduce memory use.

`checkpoint` holds one in-memory scene. The next checkpoint replaces it. `reset confirm=true` clears the scene and render history but keeps that checkpoint. `restore` loads it and clears history. `stop` and idle shutdown discard the scene and checkpoint. Export a GLB for durable storage.

## Share a scene with an MCP client

See the [main setup guide](../README.md) for client registration. The executable is `agent-render.exe` and its only server argument is `mcp`. In Codex, for example, use a named session to keep design work separate from the default scene. Adjust the path for your installation.

```toml
[mcp_servers.agent-render]
command = 'C:\agent-render\agent-render.exe'
args = ["mcp"]
tool_timeout_sec = 300
env = { AGENT_RENDER_SESSION = "design" }
```

To share this session from PowerShell, use the same executable and set `$env:AGENT_RENDER_SESSION = 'design'`. If you override the data root, set `AGENT_RENDER_DATA` in both clients too. A different session keeps the clients independent.

Pass the cup JSON directly to the MCP `batch` tool. Use absolute paths because the server can start in a different working directory. The tools can write local files, so use trusted clients and review requested output paths. The first text block and `structuredContent` contain the same JSON response. `render`, `views`, `diff` and batches ending in one of these commands can include a PNG. Set `"show":false` at the top level to suppress it. If a PNG exceeds 4 MiB, the file remains on disk and the response includes `preview_omitted`. Only the CLI exposes `stop`.
