# Agent Render Studio · Live View

**Model, light and render a 3D scene from a Windows desktop, a PowerShell script or an AI assistant.** All three interfaces control the same local Cycles renderer. You can build a scene in Studio, have Codex adjust the lights and save the final image from the command line.

![Live Cycles after orbiting the sample camera](docs/studio.png)

| I want to… | Start here |
|---|---|
| Make my first picture without a terminal | [Studio walkthrough](#studio-walkthrough) |
| Connect an assistant | [MCP setup](#mcp-setup) · [Codex](#codex) · [Claude Code](#claude-code) · [Claude Desktop](#claude-desktop) |
| Run a complete example from PowerShell | [First command-line render](#first-command-line-render) |
| Edit geometry, materials or lighting | [Scene recipes](#scene-recipes) · [Modeling guide](docs/modeling.md) |
| Bring a Blender scene across | [Blender and glTF](#blender-and-gltf) · [Transfer guide](docs/transfer.md) |
| Write a script or a custom MCP client | [Command reference](#command-reference) · [Automation](#automation) · [CLI guide](docs/cli.md) |
| Tune performance or recover from an error | [Render settings](#render-settings) · [Sessions and files](#sessions-and-files) · [Troubleshooting](#troubleshooting) |

## Install the Windows package

Use the **Windows x64 ZIP**. The source ZIP contains the implementation and build scripts and requires a separate development environment.

1. Extract the whole archive. Place the folder somewhere writable and stable. For example, use `D:\Tools\Agent Render`. The executable should then be `D:\Tools\Agent Render\agent-render.exe`. Check for an extra nested folder before copying paths into an MCP client.
2. Keep the DLLs, `lib`, `examples` and both applications together. Launching from inside a ZIP or copying just one executable can prevent the renderer from starting.
3. Double-click **Agent Render Studio.exe** for the desktop interface. Use **agent-render.exe** for PowerShell and MCP. Both can run independently.
4. To check the engine, open PowerShell in the extracted folder and run the following commands.

```powershell
.\agent-render.exe --version
.\agent-render.exe doctor
.\agent-render.exe status
```

Look for `"ok":true` and the `device` field from `doctor`. On the reference laptop it starts with `OPTIX NVIDIA GeForce RTX 4050`. A CPU result is valid and may take longer. `status` alone can show an empty device before the first engine operation. The first render also prepares device kernels.

### Requirements

- Windows x64, with .NET Framework 4.8 for Studio. The CLI and MCP server use the packaged native engine.
- An NVIDIA RTX GPU with an up-to-date driver is recommended. CPU rendering is also available. The tested hardware is an RTX 4050 Laptop GPU and an Intel Core i7-12650H. Other GPU generations and machines without an NVIDIA card have not been independently validated.
- Keep space for the extracted package, texture cache, driver cache and renders. High-resolution renders require substantially more memory than previews.
- Blender, a CUDA development toolkit, Python, Rust and a separate MCP runtime are unnecessary for normal package use. Blender is required only to run the optional Blender exporter.
- The renderer works locally. Your AI client may send tool results and preview images to its model provider. Review client permissions before opening private assets.

### Package map

| File or directory | Purpose |
|---|---|
| `Agent Render Studio.exe` | English Windows interface |
| `agent-render.exe` | Command-line client, background process and MCP server |
| `cycles_bridge.dll`, supporting DLLs, `lib\` | Cycles and compiled device kernels |
| `examples\camera.json` | Editable 334-step product scene. It begins by clearing the current scene. |
| `examples\preview.png` | Reference image for the sample |
| `examples\show-mcp.ps1` | Prints client configuration using this installation's absolute path |
| `blender\agent_render_export.py` | Optional Blender exporter |
| `docs\` | Tutorials and Studio screenshot |
| `data\` | Created at runtime unless redirected |
| `SHA256SUMS.txt`, `NOTICE.md`, `license\` | Package checksums and third-party notices |

## Studio walkthrough

### Orbit and render in real time

Open a GLB or click **Sample Scene** to load actual geometry. The initial sample picture is a placeholder. Drag inside the center panel after a model has loaded. Navigation changes the viewpoint, leaving the objects and saved cameras untouched.

| Control | Action |
|---|---|
| Left or middle mouse drag | Orbit around the current pivot. |
| Shift + drag, or right mouse drag | Pan parallel to the image plane. |
| Scroll wheel | Dolly toward or away from the pivot. |
| Select a mesh or group, then **Frame** or **F** | Center the orbit on the selected object and fit it in view. For the sample, select `camera_body` to exclude the studio floor. |
| **Camera** or **Home** | Return to the active scene camera or automatic framing. |
| **Keep View** | Create and activate a new perspective camera named Orbit at the current viewpoint. Existing cameras are kept. Save a GLB to persist the new camera. |
| **3D View** | Return from a saved image, pixel zoom or four-view sheet to the interactive view. |
| **Render** | Produce a full-size image at the selected viewpoint using the render settings. Then click **Save PNG**. |

In **1:1** image mode, click **Fit** or **3D View** before navigating. Keyboard shortcuts are inactive while a text field has focus. Avoid placing the camera inside geometry. If a large floor fills the frame, select your model in the list and press **Frame**.

#### Choose the preview mode

- **Live Cycles** and **Trace during motion** are on by default. Studio draws the geometry immediately, then requests low-resolution Cycles images as you navigate. The motion pass uses two samples and a maximum long edge of 448 pixels. Each new request uses the most recent pose, so a long drag cannot build up a queue of obsolete frames.
- If navigation lags, clear **Trace during motion**. You get the interactive solid view during movement and automatic Cycles refinement after settling. This works well for CPU rendering and dense scenes.
- Clear **Live Cycles** for solid navigation alone. **Render** still uses Cycles. The solid view uses simplified lighting, approximate materials and lower-detail geometry on dense meshes. These approximations do not alter the scene or its saved GLB.
- After about 175 ms without navigation, the live renderer requests up to 512 pixels at two samples, then up to 1024 pixels at 16 samples. It respects smaller requested dimensions and sample counts. The footer identifies preview resolution. **Save PNG** saves the displayed image, so use **Render** first for full quality.
- An existing orthographic camera uses a perspective starting point for orbiting. **Camera** restores the original camera for Cycles. Interactive views use an upright perspective lens without the scene camera's depth of field. A custom angle stays local to Studio until you click **Keep View**.

The first render may take longer while the driver loads kernels. Speed depends on the scene, GPU and settings. Studio reloads a temporary geometry snapshot after scene edits. Use **Refresh** after changing the scene through MCP or the CLI.

### Render the sample camera

1. Start Studio. An empty scene shows a **sample image**. This is a reference image. Loading the model is a separate step.
2. Click **Sample Scene**. Save any work you want to keep before accepting the replacement prompt. Wait for the progress bar to finish. The scene list should contain 331 entries including groups, cameras and lights.
3. Search for `shell` and select it. Under **Properties**, choose **Choose Color**, select a new finish, then click **Apply Changes**. The viewport updates after the edit.
4. Set width to `1440`, height to `960` and samples to `32`. Leave **Denoise** enabled. Click **Render**. The center panel displays the new image and the footer reports timing. Use **1:1** to inspect the pixels and **Fit** to see the entire image again.
5. Click **Save PNG** and choose an image filename. Click **Save GLB** to keep the editable scene as well. You need both files if you want a finished picture and a model you can reopen later.

![Finished camera rendered from the bundled batch](examples/preview.png)

### Build a scene by hand

1. Choose **New** and confirm. This clears the active scene, including changes made by a connected assistant.
2. Click **Add** and choose a sphere. Select it in the list. Set its position to X `0`, Y `0.5`, Z `0`. Click **Apply Changes**.
3. Add a plane at the origin. The default sphere has a radius of 0.5 m, so the bottom now touches the plane.
4. Select the sphere again. Choose a color, set metallic to `0.15` and roughness to `0.3`, then apply. A single-material mesh exposes the color picker. For meshes with multiple materials, use `inspect` and `set material=...` from the CLI.
5. Click **Render**. A scene without an explicit camera uses automatic framing. Without lights or an explicit environment the engine adds studio lighting for the render.
6. Click **Four Views** for front, right, top and perspective panels. Save that sheet before rendering another view if you want to keep it. The latest picture replaces the previous preview.

### Editing and recovery

- **Search** filters the scene list by name. Clear the search to see all nodes. Properties are local to the selected node's parent. Apply edits before switching selection.
- **Create Checkpoint** keeps a single in-memory snapshot. The next checkpoint replaces it. **Restore Checkpoint** replaces the scene with the saved snapshot and clears image history. Checkpoints do not survive process exit.
- **Delete** removes the selected node after confirmation. A group with children requires the explicit CLI or MCP option `recursive=true`.
- **Refresh** (↻) reloads the scene list after a CLI or MCP edit. With Live Cycles enabled the view refines automatically. Use Four Views to check the model from other directions.
- **Open Scene** accepts GLB and glTF. **Save GLB** writes the scene. **Save PNG** writes the current picture. The temporary Studio preview is not a durable output file.
- Studio periodically checks the session while open. With the default idle timeout this keeps the scene alive. Save a GLB before closing, changing device or stopping the background process.

## MCP setup

The Model Context Protocol lets an assistant call the renderer directly. Agent Render uses **stdio**. The client starts a local process, sends requests over its standard input and receives JSON and optional PNG content over its standard output. There is no port, URL, access token or separate web service to configure.

### Find the executable first

Open PowerShell in the extracted program directory. Keep this shell open if you intend to use `$exe` in the instructions below.

```powershell
$exe = (Resolve-Path -LiteralPath '.\agent-render.exe').Path
$exe
& $exe doctor
.\examples\show-mcp.ps1
```

The helper prints ready-to-copy settings for this exact folder. It does not install a server or edit any client configuration. If PowerShell blocks local scripts, use the manual steps below. You do not need to change the machine's script policy.

| Client field | Value |
|---|---|
| Name | `agent-render` |
| Transport | `stdio` |
| Command | Absolute path to `agent-render.exe` |
| Arguments | One argument, `mcp` |
| Working directory | Optional writable project folder for relative paths |
| Timeout | Start with 300 seconds if supported. Increase it for expensive renders. |

Use the CLI executable even when Studio is open. Starting `agent-render.exe mcp` by hand leaves it waiting for protocol messages. Press Ctrl+C to exit that manual test. Let the client launch the server for actual use.

### Codex

**Option A — register with the CLI.** These commands use the `$exe` variable defined above.

```powershell
codex mcp add agent-render -- "$exe" mcp
codex mcp get agent-render
codex mcp list
```

Confirm that the command points at the extracted CLI and the argument is `mcp`. Reopen Codex or start a new session. In Codex CLI, use `/mcp` to inspect available servers. Try the [connection test](#test-your-connection).

**Option B — configure TOML manually.** Use this instead of registering the same name twice. Open `config.toml` in your Codex home directory, normally `%USERPROFILE%\.codex\config.toml`. If `CODEX_HOME` is set, use that directory. Preserve other settings. Add the following section once, or update the existing one.

```toml
[mcp_servers.agent-render]
command = 'D:\Tools\Agent Render\agent-render.exe'
args = ["mcp"]
tool_timeout_sec = 300
```

Replace the example path. Single-quoted TOML literal strings preserve Windows backslashes. To isolate a project, add this optional subsection. Omit it to share Studio's default session.

```toml
[mcp_servers.agent-render.env]
AGENT_RENDER_SESSION = "product-a"
```

To remove the registration, run `codex mcp remove agent-render`. This leaves your saved GLB and image files in place.

### Claude Code

Open PowerShell in the project where you want Claude to use the renderer. If you opened a new terminal, define `$exe` again with your actual absolute path.

```powershell
$exe = 'D:\Tools\Agent Render\agent-render.exe'
claude mcp add --transport stdio --scope local agent-render -- "$exe" mcp
claude mcp get agent-render
claude mcp list
```

- `local` registers the server for your use in this project. Start Claude Code from the same project and check `/mcp`.
- Use `--scope user` for all your projects. Use `--scope project` only when intentionally sharing configuration. Absolute paths are often different on other computers.
- Everything after `--` is the command and its arguments. Keep the quoted executable path and `mcp` separate.
- Remove the local registration with `claude mcp remove --scope local agent-render`. Match the scope you used when adding it.
See the [Claude Code MCP documentation](https://code.claude.com/docs/en/mcp) for client-specific permissions and scopes.

### Claude Desktop

1. Open the desktop application's settings and find **Developer → Edit Config**. On Windows the conventional configuration file is `%APPDATA%\Claude\claude_desktop_config.json`. Prefer the file opened by the application.
2. Back up the file. If you already have an `mcpServers` object, add only the `agent-render` member inside it. Keep all existing registrations.
3. Replace the path below with your actual executable path. JSON requires doubled backslashes. Do not add comments or trailing commas.
4. Save the JSON file. Fully quit Claude Desktop, including its tray process, and reopen it. Inspect local tools and run the connection test.

```json
{
  "mcpServers": {
    "agent-render": {
      "command": "D:\\Tools\\Agent Render\\agent-render.exe",
      "args": ["mcp"]
    }
  }
}
```

To use a named session, add `"env": {"AGENT_RENDER_SESSION": "product-a"}` alongside `"args"` inside the server entry. To disconnect, remove only the `agent-render` entry and restart the client. See the [local MCP server guide](https://modelcontextprotocol.io/docs/develop/connect-local-servers) for configuration and log locations.

### Test your connection

Start with this prompt. It should not change any geometry.

> Use the agent-render MCP server. Call doctor and status. Report the device, process ID, object count and active camera. Do not create, edit, delete or save anything.

Expect a device name, an integer PID and a scene summary. An empty scene can legitimately have zero objects. If you want Studio and the assistant to edit together, compare the PID with `.\agent-render.exe status` in the same package folder. Different PIDs indicate different sessions.

Next, use an empty session for a visual test.

> Use only the agent-render MCP tools. Check status first. If any objects, cameras or lights exist, stop and tell me. Otherwise create a teal cube named sample with a 0.08 m bevel. Render a 640 × 480 PNG with 16 samples. Show the image and tell me the returned file path.

The MCP reply should contain text and a PNG for this small image. Studio users can click ↻ and select `sample`. A follow-up prompt can use the same scene.

> Create a checkpoint. Change sample to burnt orange and render at the same resolution. Run diff and describe the changed region. Restore the checkpoint and render again.

### How MCP calls map to the CLI

MCP clients send native JSON numbers, booleans and arrays. For example, the tool `create` takes this arguments object.

```json
{"kind":"cube","name":"sample","size":[1,1,1],"bevel":0.08,"color":"#176760"}
```

The equivalent PowerShell command is shown below. Running both examples creates two objects.

```powershell
.\agent-render.exe create kind=cube name=sample 'size=[1,1,1]' bevel=0.08 'color=#176760'
```

- The server exposes **17 tools**. Clients may prefix tool names with the server name. `stop`, `schema`, `help` and `--version` are CLI operations.
- The first MCP content block contains the JSON reply. The structured result is also available as `structuredContent`. Inspect `isError` and `ok` before continuing.
- `render`, `views`, `diff` and a `batch` ending in one of them can return a PNG. Set `show` to `false` in the **top-level MCP arguments** to request only text and metadata. An image over 4 MiB stays on disk and produces `preview_omitted`.
- Prefer absolute output paths for MCP. The server's working directory can differ from your shell's folder. Give the assistant a specific project output directory and tell it which existing files it can replace.
- A server process runs with the client's local permissions. Only register trusted executables. Tool approvals and workspace restrictions belong to the host client. Export before authorizing a scene replacement.

## First command-line render

Open PowerShell in the directory containing `agent-render.exe`. The first line gives this exercise a fresh session so it cannot clear your Studio scene. Each command prints a JSON object. Check `ok` before proceeding.

```powershell
$env:AGENT_RENDER_SESSION = 'tutorial-' + [guid]::NewGuid().ToString('N')
.\agent-render.exe doctor
.\agent-render.exe create kind=plane name=floor 'size=[6,6]' 'color=#808890'
.\agent-render.exe create kind=sphere name=ball radius=0.5 'position=[0,0.5,0]' 'color=#c03020' roughness=0.2
.\agent-render.exe create kind=camera name=hero 'position=[2,1.5,3]' 'look_at=[0,0.4,0]' fov=35
.\agent-render.exe render width=960 height=540 out=first.png
.\agent-render.exe inspect target=ball
.\agent-render.exe export path=first.glb
```

Open `first.png` in the current directory. Expect a red sphere on a neutral floor. A `no_light` warning means the engine supplied studio lighting. `first.glb` is your saved scene. Rerunning these commands in the same folder replaces those files.

### Change one thing and compare

Continue in the same PowerShell session. Keep the resolution and camera fixed to make the comparison meaningful.

```powershell
.\agent-render.exe checkpoint
.\agent-render.exe set target=ball 'color=#2050c0' roughness=0.5
.\agent-render.exe render width=960 height=540 out=second.png
.\agent-render.exe diff a=first.png b=second.png out=changes.png
.\agent-render.exe restore
.\agent-render.exe views target=ball width=800 height=600 out=angles.png
.\agent-render.exe stop
Remove-Item Env:AGENT_RENDER_SESSION
```

`changes.png` highlights changed areas in red and outlines major regions. The result's `region` uses `[x,y,width,height]` in pixels from the upper left. `changed_share` measures the share of changed blocks. `psnr_rgb_db` compares RGB channels and is null for identical RGB values. An alpha change can still be visible. A restored scene loses the in-memory image history, so use explicit file paths for comparisons across restores.

### Reproduce the bundled camera

```powershell
$env:AGENT_RENDER_SESSION = 'camera-' + [guid]::NewGuid().ToString('N')
.\agent-render.exe batch '@examples\camera.json'
.\agent-render.exe export path=camera.glb
.\agent-render.exe stop
Remove-Item Env:AGENT_RENDER_SESSION
```

The plan creates `camera.png` in the current directory. Open [camera.json](examples/camera.json) to see the exact geometry, copies, materials, camera and lights. The initial `reset` makes the plan reproducible. Run it in a dedicated session. The `compact` option limits the reply to the last step and total count.

## Scene recipes

These independent recipes assume a fresh session in the package folder. To start one, set `$env:AGENT_RENDER_SESSION = [guid]::NewGuid().ToString('N')`. Export what you need and run `.\agent-render.exe stop` before switching to the next session. Remove the variable when you want Studio's default session again.

### Drill a hole in a rounded plate

```powershell
.\agent-render.exe create kind=cube name=plate 'size=[2,0.3,1]' bevel=0.07 bevel_segments=6 'color=#28777c'
.\agent-render.exe create kind=cylinder name=drill radius=0.22 height=0.7
.\agent-render.exe boolean target=plate tool=drill operation=difference
.\agent-render.exe inspect target=plate
.\agent-render.exe render width=800 height=600 out=plate.png
```

Both objects are centered at the origin. The cylinder extends beyond both faces of the plate. The operation replaces the target and removes the tool by default. Use `keep_tool=true` to retain it and then hide or move it before rendering. `union` combines solids and `intersection` keeps their shared volume. Open surfaces, including planes, are unsuitable for a solid boolean. Edge rounding is available when creating a cube or cylinder. There is no arbitrary edge selection after a cut.

### Change several objects together

```powershell
.\agent-render.exe create kind=group name=assembly
.\agent-render.exe create kind=cube name=left parent=assembly 'position=[-0.7,0,0]' bevel=0.06
.\agent-render.exe copy target=left name=right 'position=[0.7,0,0]'
.\agent-render.exe set target=right 'color=#da7438'
.\agent-render.exe set target=assembly 'rotation=[0,25,0]'
.\agent-render.exe views target=assembly out=assembly.png
```

A copy initially shares data with its source. Editing one object's material via `target` isolates the change. To edit a shared material for all its users, inspect the object, copy the exact material name, then run `set material=NAME roughness=0.4`. Use `copy target=assembly name=second recursive=true` to duplicate the entire hierarchy. Move the duplicate before rendering to avoid coincident faces.

### Light a product and frame it manually

```powershell
.\agent-render.exe create kind=cylinder name=body radius=0.55 height=1.3 bevel=0.04 metallic=0.65 roughness=0.26 'color=#b69058'
.\agent-render.exe create kind=area_light name=key 'position=[-2,3,3]' 'look_at=[0,0,0]' 'size=[3,2]' power=280
.\agent-render.exe create kind=area_light name=rim 'position=[2,1,-2]' 'look_at=[0,0,0]' 'size=[1,2]' power=160
.\agent-render.exe set target=environment 'color=#c0d8ff' strength=0.3
.\agent-render.exe create kind=camera name=front 'position=[2,1.5,4]' 'look_at=[0,0,0]' fov=28
.\agent-render.exe render width=900 height=900 samples=48 transparent=true out=product.png
```

The broad key creates a large reflection and the narrower rim separates the silhouette. The transparent background preserves illumination. Visible floor geometry would still appear in the PNG. For a softer shadow increase the area light size. To change brightness without moving lights use `exposure=1` for one stop brighter or `exposure=-1` for one stop darker.

### Coordinates and values

| Property | Interpretation |
|---|---|
| `position`, `size`, `radius`, `height` | Meters. Y is up. The default plane spans X and Z. Cylinder height follows local Y. |
| `rotation` | Three angles in degrees applied around X, then Y, then Z. |
| `scale` | One number or three nonzero factors. A parent transform also affects children. |
| `look_at` | A world-space point. Cameras and lights face local −Z. Supply either rotation or a look-at point per edit. |
| `color`, `emission` | A quoted `#RRGGBB` sRGB hex value or an array of three linear RGB numbers. |
| `roughness`, `metallic`, `coat`, `transmission`, `alpha` | Values from 0 to 1. `alpha` affects the object. `transparent` controls the rendered background. |
| `power` | Watts for point, spot and area lights. Watts per square meter for a sun. |
| `fov`, `ortho_height` | Vertical perspective field of view in degrees or full orthographic view height in meters. Activate an existing camera with `set target=front active=true`. |

For custom geometry, `kind=mesh` accepts an array of XYZ vertices and zero-based faces in counter-clockwise order. Triangulate concave polygons first. Use [the modeling guide](docs/modeling.md) for dimensions, groups and boolean edge cases.

### Render from a temporary viewpoint

Use `status` to read `view.eye`, `view.aim` and `view.vfov`. The field is null without visible geometry. A client can pass a temporary position and target to `render` without changing the active camera.

```powershell
.\agent-render.exe render 'eye=[3,2,4]' 'aim=[0,0.8,0]' vfov=35 preview=true width=640 height=400 samples=4 out=orbit.png
```

Supply both vectors in world coordinates. The vertical field of view defaults to 40 degrees. Use distinct points. With `preview=true`, normal image comparison history is preserved and the default file is `renders\preview.png`. Preview calls still count toward the render total. The same fields are available through MCP.

## Render settings

| Goal | Suggested settings | Trade-off |
|---|---|---|
| Check composition | `width=640 height=360 samples=8` | Fast feedback, less reliable fine detail |
| Iterate on materials | `quality=draft` | Default 1280 × 720, 32 samples, denoising enabled |
| Finish a still | `quality=final width=1920 height=1080` | Adaptive sampling at 0.01, up to 4096 samples by default |
| Compare pixel values | `samples=256 noise_threshold=0 denoise=false seed=0` | Fixed sampling, visible noise. Keep all other settings identical. |
| Overlay artwork | `transparent=true` | Straight-alpha RGBA PNG. Background geometry remains visible. |
| Analyze scene-linear light | `linear_out=frame.pfm out=frame.png` | Also writes a linear RGB PFM before display conversion |

- `render` accepts dimensions 1–8192 per axis, 1–65536 samples, exposure from −20 to 20 stops and noise threshold 0–1. Start small on limited VRAM. A legal dimension can exceed available memory.
- `views` uses the whole sheet width and height, each 64–8192. Its default is 1280 × 960 with 16 samples per view. It frames the named target or the scene. It does not isolate the target from surrounding objects.
- `diff` requires equal pixel dimensions. With no input paths it compares the last two ordinary renders. With only `a` it compares that file to the latest render. The default block threshold is 0.03. Raise it to ignore small changes.
- Use `seed` to control sampling. To estimate the noise floor for a reference comparison, render the same scene twice with different seeds before comparing two engines.

### Color management

The default `view=agx` uses a built-in approximation fitted to Blender reference images. Use `view=standard` for the standard display conversion. The original Blender OCIO configuration is not bundled.

To use a local OCIO configuration, run `doctor` and locate its `data` folder. Create or edit `settings.json` there. Use a real path, keeping the referenced color-management files together.

```json
{"ocio_config":"D:\\ColorManagement\\config.ocio"}
```

Export your scene, stop the session and reopen the GLB. Check `result.color.source` in the next render reply. It should be `ocio` when using the external configuration with AgX. A named `look` requires this configuration. Compare images with matching exposure, look, view, camera and sample settings. A mismatched look can dominate the measured difference.

## Blender and glTF

1. For a GLB, run `.\agent-render.exe open 'path=D:\Models\sample.glb'` or click **Open Scene**. For a `.gltf`, keep relative buffers and image directories with the file.
2. For a `.blend`, use [the Blender exporter](blender/agent_render_export.py) to generate a GLB. The [transfer guide](docs/transfer.md) covers installing the add-on, headless export and verification.
3. Inspect warnings, check the active camera and render a small preview. If materials rely on Blender-specific procedural nodes, bake them to image textures before export.
4. Export edits to a new filename. Some data, including area lights, environment and depth of field, is stored in Agent Render extras. Other glTF viewers can ignore it. Keep the original Blender project.

## Command reference

Run `.\agent-render.exe help` for parameter descriptions. Run `.\agent-render.exe schema create` for the machine-readable input schema for one command. The following commands are also MCP tools.

| Tool | Required input or common usage | Result or side effect |
|---|---|---|
| `doctor` | No arguments | Initializes Cycles and reports device, data path, process and configuration |
| `status` | No arguments | Scene counts, bounds, active camera, names, PID and checkpoint flag |
| `inspect` | `target=ball`, `material=paint` or `filter=wheel offset=0 limit=50` | Object details, material users or a paginated list. Maximum page size 1000. |
| `open` | `path=scene.glb` | Replaces the active scene |
| `create` | `kind=cube name=box` | Adds a named node. Use the returned `target` if a name was already taken. |
| `set` | `target=box` or `material=paint` plus properties | Updates a node, material, active camera or environment |
| `copy` | `target=box name=other` | Copies a node, optionally including descendants |
| `remove` | `target=other` | Removes a node. Use `recursive=true` to include children. |
| `boolean` | `target=plate tool=drill` | Modifies a solid, using difference by default |
| `render` | Optional `out=frame.png` and quality settings | Writes a PNG and reports size, camera, lighting and timing |
| `views` | Optional `target=box out=views.png` | Writes a four-panel PNG |
| `diff` | Optional `a=old.png b=new.png out=diff.png` | Returns changes, bounding regions and an annotated PNG |
| `export` | `path=scene.glb` | Saves a portable GLB with supported textures |
| `checkpoint` | No arguments | Replaces the single in-memory snapshot |
| `restore` | No arguments | Restores that snapshot and clears render history |
| `reset` | `confirm=true` | Clears scene and render history. Keeps the checkpoint. |
| `batch` | `steps` array, optional `compact` and `rollback` | Executes an ordered plan in one request |

Supported `create` kinds are `cube`, `sphere`, `cylinder`, `cone`, `plane`, `torus`, `mesh`, `group`, `camera`, `point_light`, `spot_light`, `area_light` and `sun`.

## Automation

### Three input formats

Use one input style per command. The CLI expects decimal points in JSON and booleans written as `true` or `false`. In PowerShell quote each complete argument containing spaces or arrays.

```powershell
.\agent-render.exe inspect limit=5
'{"limit":5}' | .\agent-render.exe inspect -
'{"limit":5}' | Set-Content -Encoding utf8 query.json
.\agent-render.exe inspect '@query.json'
```

The `-` reads a single JSON object from standard input. The `@` form reads a UTF-8 file. Relative file paths resolve from the calling working directory, including paths inside a JSON plan. Use explicit absolute paths if you invoke the CLI from another program.

### Write a repeatable batch

Save this as `plan.json` in your working folder. Use a fresh session. The example deliberately omits a scene reset so it does not silently discard work.

```json
{
  "compact": true,
  "rollback": true,
  "steps": [
    {"command":"create","args":{"kind":"cube","name":"block","bevel":0.05,"color":"#446677"}},
    {"command":"create","args":{"kind":"cylinder","name":"cut","radius":0.25,"height":1.5}},
    {"command":"boolean","args":{"target":"block","tool":"cut","operation":"difference"}},
    {"command":"export","args":{"path":"block.glb"}},
    {"command":"render","args":{"width":640,"height":480,"out":"block.png"}}
  ]
}
```

```powershell
$env:AGENT_RENDER_SESSION = [guid]::NewGuid().ToString('N')
$result = .\agent-render.exe batch '@plan.json' | ConvertFrom-Json
if (-not $result.ok) { throw $result.error.message }
$result.result.path
$result.warnings
.\agent-render.exe stop
Remove-Item Env:AGENT_RENDER_SESSION
```

- A batch accepts 1–512 steps. Each step has a `command` and an optional `args` object. Use `checkpoint`, `restore`, `batch` and `stop` only outside the step list.
- Steps run in order. A failure stops the plan and identifies the failing step. The default rollback restores scene edits from a temporary snapshot. Files already written or overwritten remain on disk.
- A large snapshot uses additional RAM. With `rollback=false`, successful earlier changes remain in the scene after an error. Use that mode only when partial work is acceptable.
- With `compact=true`, `count` still reports the full step count and `results` contains just the final result. End with a picture-producing step for an MCP preview.
- The server may assign a suffix if a name is already present. Use an empty session for plans that refer to their own objects by name.

### Interpret a response

A successful command exits with code 0. The following is a representative response to `stop`.

```json
{"ok":true,"result":{"running":false},"warnings":[]}
```

A failed request exits with code 1. Inspect `error.code` in scripts and show `error.message` to the operator. For example, omitting confirmation from `reset` produces the following error.

```json
{"ok":false,"error":{"code":"confirmation_required","message":"reset requires confirm=true"}}
```

Do not assume an image is usable just because the request succeeded. A warning can indicate missing textures, subjects outside the frame, a black image or blown highlights. With MCP, inspect `warnings` even when the client displays a picture.

## Sessions and files

The first scene operation starts a background process. Commands using the same data directory and session name share that process. Keeping geometry and device state in memory reduces the delay between edits. The process exits after 600 seconds of inactivity by default.

| Variable | Default | How to use it |
|---|---|---|
| `AGENT_RENDER_DATA` | `data` beside the executable | Use an absolute writable directory for caches, settings, temporary renders and logs. |
| `AGENT_RENDER_SESSION` | Unnamed shared session | 1–64 ASCII letters, digits, hyphens or underscores. Names are normalized to lowercase. |
| `AGENT_RENDER_DEVICE` | `auto` | `auto` checks OptiX, CUDA and CPU in order. Select `optix`, `cuda` or `cpu` to request a specific backend. |
| `AGENT_RENDER_IDLE_SECONDS` | 600 | 1–86400 seconds. Set before starting the daemon. Avoid short timeouts while editing in Studio. |
| `AGENT_RENDER_TIMEOUT_SECONDS` | Separate connection and reply limits | 1–86400 seconds. A timed-out operation may still be running. Check `status` before retrying. |

### Share a named scene with Studio

```powershell
$env:AGENT_RENDER_SESSION = 'product-a'
$env:AGENT_RENDER_DATA = Join-Path $env:LOCALAPPDATA 'AgentRender'
.\agent-render.exe doctor
Start-Process -FilePath '.\Agent Render Studio.exe'
```

Launch Studio from this shell so it inherits the same environment. Give your MCP client both variables with the same values. Use the expanded directory path in a JSON or TOML configuration. A desktop shortcut may launch the default session instead. The effective named-session folder is `AGENT_RENDER_DATA\sessions\session-product-a`. Run `doctor` to confirm its actual location.

- `daemon.log` records engine diagnostics. `cache` and `textures` support the active scene. Leave them in place while it is running.
- Without an explicit `out`, the CLI uses `renders\latest.png`, `renders\views.png` or `renders\diff.png` under the effective data folder. These filenames are reused. Copy important outputs or supply unique filenames.
- A checkpoint is stored in memory. A GLB is your durable save. Closing one client does not guarantee the daemon will remain alive. If a session has expired, reopen the last exported file.
- To change the backend, export first, close Studio for that session, run `stop`, set the device and restart. Changing the variable in a new shell cannot change a running daemon.

### Try CPU rendering
This smoke test uses a separate session and leaves the default scene untouched. Use a fresh PowerShell window so any existing environment choices remain intact in your main shell.

```powershell
$env:AGENT_RENDER_SESSION = [guid]::NewGuid().ToString('N')
$env:AGENT_RENDER_DEVICE = 'cpu'
.\agent-render.exe doctor
.\agent-render.exe create kind=sphere name=test
.\agent-render.exe render width=320 height=200 samples=4 out=cpu-test.png
.\agent-render.exe stop
Remove-Item Env:AGENT_RENDER_DEVICE, Env:AGENT_RENDER_SESSION
```

## Troubleshooting

| Symptom | What to check |
|---|---|
| Double-clicking the program briefly opens a console | Launch **Agent Render Studio.exe**. Use the lowercase hyphenated executable in a terminal or an MCP configuration. |
| `engine_missing`, `engine_mismatch` or startup code `0xC0000142` | Extract the complete matching package into a new folder. Keep its Microsoft runtime DLLs. Mixing DLLs across releases can break startup. |
| The assistant cannot see tools | Verify the exact command path, the separate `mcp` argument and the client scope. Restart the client. Check its MCP list and local server logs. A browser-only client needs a supported local bridge. |
| A server starts but never replies | Remove shell wrappers that print banners to stdout. Use the native executable directly. Check `doctor` outside the client. |
| Claude Desktop rejects JSON | Check doubled Windows backslashes, comma placement, a single `mcpServers` key and the correct configuration file. Validate with `Get-Content -Raw .\claude_desktop_config.json \| ConvertFrom-Json` from its directory. |
| An MCP render times out | Start with 640 × 360 and 8 samples. Increase the client timeout. Query `status` before sending the same request again. |
| A tool replies with text but no image | Check `show`, `preview_omitted`, output size and whether the client supports image content. A batch must end with `render`, `views` or `diff`. |
| Studio and the AI show different objects | Compare the PID and data path, check session names, then click ↻. The UI does not automatically display an image saved by another client. |
| The image looks empty or black | Inspect bounds and camera direction. Try `views`. Check light power, environment strength, visibility and exposure. An explicitly dark environment can disable automatic lighting. |
| The floor is still visible in a transparent render | Hide the mesh with `set target=floor visible=false`. Transparency affects the world background. |
| Textures are missing or gray | Keep the external files with the glTF. Check UV coordinates. Use a GLB for transfer and bake unsupported Blender materials. |
| A boolean fails | Use two closed solids with outward-facing faces. Extend a cutter past the surface and avoid zero-thickness intersections. |
| `nothing_to_compare` or `size_mismatch` | Provide two equally sized PNGs or render twice at the same resolution in one session. |
| GPU unavailable or memory exhausted | Reduce resolution and scene size. Check the driver, close unused sessions after exporting, or try the isolated CPU recipe. |
| `daemon_lost` or unexpected empty scene | Read the session log and reopen the last GLB. A new process cannot recover an expired checkpoint. |

### Upgrade or remove

1. Save scenes as GLB and copy any outputs you need outside the installation folder.
2. Close Studio and disconnect the MCP client. Use `stop` for each session you started.
3. Extract a new release into a fresh folder. Run `doctor` there. Update any absolute MCP paths and restart the client.
4. Remove obsolete client registrations before deleting an old program folder. Retain externally configured data directories if they contain settings or renders you need.

## Developer notes

The Windows source tree contains a Rust workspace, a C++ bridge to Cycles 5.3.0 and a WPF application. The runtime ZIP is the simplest way to run the program. The source archive does not include the external Cycles source, prebuilt Blender libraries, SDKs or build cache.

| Source location | Responsibility |
|---|---|
| `crates/scene` | Geometry, booleans, glTF, GLB and color transforms |
| `crates/engine` | Scene state, command schemas, batch execution, images and the native bridge bindings |
| `crates/cli` | CLI parser, background process, Windows named pipe and MCP transport |
| `bridge` | C interface to the existing Cycles build |
| `studio` | English desktop interface and process integration |
| `scripts` | Build, packaging, runtime verification and sample generation |
| `tests` | CLI, MCP, geometry, device, Blender comparison and stability tests |

### Build and verify in a prepared checkout

The reference workspace uses `D:\agent-render\app` with sibling directories `cycles`, `build`, `tools`, `optix-dev-9.0.0` and `out`. The native build assumes an existing configured Cycles installation, Visual Studio 2022 Community with C++ tools, CMake, CUDA 13 and OptiX 9 headers. Studio builds with the .NET 8 SDK against the system .NET Framework assemblies. The scripts use the prepared workspace's Cargo and Rustup directories.

```powershell
. .\scripts\env.ps1
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
.\scripts\install.ps1
.\scripts\build-kernels.ps1
.\scripts\package.ps1
```

The package script builds Studio, checks the runtime files and generates an output folder, ZIP and checksums. It refuses to overwrite an existing release folder. The development `dist` directory contains the engine; the packaged folder additionally contains Studio, examples, guides and redistribution files.

To run integration tests from the source root, point `$exe` at the complete Windows package. Each example below uses a separate test workspace or session. The Codex test requires Codex CLI and its app-server protocol. It uses a temporary client configuration without sending a model prompt.

```powershell
$exe = (Resolve-Path '..\out\agent-render-1.0.0-live-windows-x64\agent-render.exe').Path
py -3 tests/daemon.py $exe
py -3 tests/modeling.py $exe
py -3 tests/device.py $exe cpu
py -3 tests/viewpoint.py $exe
py -3 tests/codex_mcp.py $exe ..\bench\codex-en
```

### Known limits and notices

The desktop interface covers common edits. Advanced operations such as solid booleans, custom meshes and long batches are available through the CLI or MCP. The renderer produces still images. It does not directly edit Blender project files. Support for a scene feature in Agent Render does not guarantee another glTF viewer will preserve it.

Review [NOTICE.md](NOTICE.md) and the packaged license files before redistribution or commercial use. The Live View package adds optional camera fields to the 1.0.0 protocol. Windows can display its own file dialogs, color picker and system error details in the operating system's language.
