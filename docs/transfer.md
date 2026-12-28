# Transfer a Blender scene to Agent Render

[Back to the main guide](../README.md)

If your model is already a `.glb` or `.gltf`, skip to [Open and verify the scene](#open-and-verify-the-scene). To use a `.blend`, run the bundled [exporter](../blender/agent_render_export.py) in Blender. You can render the resulting GLB on another computer without installing Blender there.

## Prepare the source scene

1. Save your original Blender project. Export to a new filename so the source remains available for corrections.
2. Choose the scene and frame you want. The exporter captures the current frame of the active scene. For the command-line route, save the file at that frame.
3. Check render visibility, including the camera icons in the Outliner. Give lights and cameras distinct names. If you use linked collection instances, making the instances real can help the exporter match names.
4. Set the active camera. Write down the output width, height and exposure. The CLI will need those settings to reproduce your framing and brightness.
5. Prefer Principled BSDF materials with UV-mapped image textures. Bake important procedural effects into textures before export. Check the [transfer table](#transfer-table) for limitations.

## Export from the Blender menu

The exporter has been tested in Blender 5.1.2 and 5.3.0. It uses Blender's glTF exporter.

1. In Blender, open **Edit → Preferences → Add-ons**.
2. Open the menu in the upper right and select **Install from Disk**.
3. Choose `blender\agent_render_export.py` in the extracted Agent Render folder. Enable **Agent Render GLB** if necessary.
4. Return to your scene. Choose **File → Export → Agent Render (.glb)**.
5. Pick a destination, for example `D:\Models\desk lamp.glb`. Confirm the export and check the reported warnings.

If the menu entry is missing, check that the add-on is enabled in the current Blender profile. If Blender reports a missing glTF operator, enable its built-in glTF 2.0 importer/exporter.

## Export from PowerShell

This route runs the Python script directly without installing the add-on. Open PowerShell in the extracted Agent Render folder. Change the Blender executable, input and output paths to match your computer.

```powershell
$blender = 'C:\Program Files\Blender Foundation\Blender 5.3\blender.exe'
$source = 'D:\Models\desk lamp.blend'
$glb = 'D:\Models\desk lamp.glb'
& $blender -b --factory-startup --disable-autoexec $source --python-exit-code 1 -P '.\blender\agent_render_export.py' -- $glb
if ($LASTEXITCODE) { throw 'Blender export failed' }
```

Keep the argument order. Blender opens the project before running the exporter. The `--` separator passes the destination to the script. The destination must end in `.glb`. The script creates missing parent directories and uses temporary files in the destination folder. A successful export replaces any existing file at the same path.

Blender prints its own logs. Find the JSON line containing `path`, `frame` and `warnings`. Blender's standard glTF exporter may report `Unsupported light source AREA`. The second stage adds the area light to the GLB as Agent Render metadata. Verify it with `inspect`.

## Open and verify the scene

In Studio, select **Open Scene**, choose the GLB and compare the object list with Blender. Use the same output aspect ratio and exposure. Render the camera view before changing materials.

For CLI use, run the commands below in the folder containing `agent-render.exe`. The example uses a named session to keep the default Studio scene separate. Use a fresh name if you already have a session called `lamp-check`. Opening a file replaces the scene in that session.

```powershell
$env:AGENT_RENDER_SESSION = 'lamp-check'
.\agent-render.exe open 'path=D:\Models\desk lamp.glb'
.\agent-render.exe inspect limit=20
.\agent-render.exe inspect target=environment
.\agent-render.exe render width=1920 height=1080 exposure=0 'out=D:\Models\desk lamp.png'
```

Check `result.active_camera`, `result.lights` and the top-level `warnings` in the `open` response. Use the returned names, including any numeric suffixes assigned to duplicates. For example, if the active camera is named `Main` and the area light is named `Key Light`, run the following checks.

```powershell
.\agent-render.exe inspect target=Main
.\agent-render.exe inspect 'target=Key Light'
```

Look for the camera's field of view or orthographic height, focus distance and aperture radius. For an area light, check `type`, `size`, `color` and `power`. If necessary, adjust the environment and save the working scene to a second file.

```powershell
.\agent-render.exe set target=environment 'color=[0.08,0.08,0.08]' strength=1
.\agent-render.exe render width=1920 height=1080 'out=D:\Models\desk lamp adjusted.png'
.\agent-render.exe export 'path=D:\Models\desk lamp adjusted.glb'
```

Check the export response and confirm the GLB exists before ending the session. `stop` clears the in-memory scene and checkpoint.

```powershell
.\agent-render.exe stop
Remove-Item Env:AGENT_RENDER_SESSION
```

To use MCP, call the same tool names with JSON arguments. For example, pass `{"path":"D:/Models/desk lamp.glb"}` to `open`, then pass `{"width":1920,"height":1080,"out":"D:/Models/desk lamp.png","show":false}` to `render`. The server must be able to access those paths. Check the session before opening a file. The CLI-only `stop` command is unavailable over MCP.

## Transfer table

| Feature | What to expect |
|---|---|
| Geometry | Renderable objects in the active scene at the current frame. Blender applies modifiers supported by its glTF exporter. One Blender unit maps to one meter. The exported scene uses Y up. |
| Materials | Compatible Principled BSDF settings include base color, metallic, roughness, normal, emission, transmission, index of refraction, coat and specular properties. Up to two UV sets are supported. |
| Cameras | Perspective and orthographic cameras, plus the active camera choice. Perspective depth of field uses the focus distance and a circular aperture. Lens shift is omitted. A bone focus target falls back to the object origin. |
| Lights | Point, spot, sun and rectangular area lights. Area light dimensions include object scale. Disks and ellipses become rectangles. Area light spread is 180 degrees. Complex light shader nodes may be skipped. |
| World | A constant background color and strength. An HDRI or linked background input triggers a warning and falls back to the renderer's default environment. |
| Animation | A static snapshot. Prepare a fixed mesh for rigs, shape keys, particles and simulations when the exact pose matters. |

Agent Render stores the active camera, depth of field, area lights, simple environment and other custom information in `extras.agent_render` on the scene or individual nodes. Third-party glTF viewers may ignore these fields. Keep the original Blender project. When sending an exported GLB to another application, check light placement, hidden objects and material warnings there.

## Diagnose a mismatch

| Symptom | What to check |
|---|---|
| Framing changed | Compare the active camera, output aspect ratio and camera shift. If no camera was exported, the renderer frames the scene automatically. |
| Materials look flat or too dark | Check texture paths and UV maps. Bake Noise, Voronoi, Color Ramp, node groups and custom shader outputs into the required channels. The exporter flags likely losses but cannot evaluate every material graph. |
| `missing_uv` | Unwrap the source mesh. For compatibility, GLB export writes constant coordinates for a missing UV layer. Those coordinates cannot reconstruct a UV layout. Applications may also calculate different tangent bases for normal maps. |
| `missing_texture` | Keep external images beside the glTF file or in its subdirectories. Relative references must stay inside the model directory. Absolute paths, network addresses and `..` segments are rejected. Use PNG, JPEG or WebP, or export a GLB with embedded textures. |
| Colors differ | Match exposure and view transform. Compare the built-in AgX view with Blender's AgX and **Look = None**. For an exact external color configuration, consult the main guide's OCIO instructions. |
| Area light missing in another viewer | Verify the original exported GLB with Agent Render. A third-party re-export may discard custom metadata. |
| `unsupported_extension` | Disable Draco or Meshopt compression and re-export. Required extensions outside the supported set prevent loading. |
| Very large scenes fail | Keep GLB files below 4 GiB. The decoded intermediate representation of one accessor is limited to 512 MiB. A hierarchy may contain at most 256 ancestors per node. Split large scenes or flatten deep hierarchies. |

## Reproduce the area light test

This optional check requires the source repository, Blender 5.3, an OptiX-capable GPU and a working Agent Render executable. Run it from the repository root. Replace the executable paths as needed.

```powershell
$blender = 'C:\Program Files\Blender Foundation\Blender 5.3\blender.exe'
$renderer = 'C:\AgentRender\agent-render.exe'
& $blender -b --factory-startup --disable-autoexec --python-exit-code 1 -P '.\tests\transfer.py' -- $renderer "$env:TEMP\agent-render-transfer" 512
if ($LASTEXITCODE) { throw 'Transfer verification failed' }
```

The test creates a small scene, checks the active camera, area light size and power, focus settings and world values, then compares two renders with the original Blender reference. The first render uses the exported GLB. The second uses a GLB saved and reopened by Agent Render. At 512 samples the test requires both PSNR scores to exceed 40 dB. Find the output directory on the `TRANSFER_TEST_DIR` line.
