# Solid modeling with Agent Render

[Main guide](../README.md) · [Command line and sessions](cli.md) · [Blender transfer](transfer.md)

Build a mounting plate with two holes, add a raised hub and trim the ends. Then duplicate the assembly, change its finish and check that the original stays intact. The same commands work as MCP tools. In MCP, use each command name as the tool name and pass its fields as a JSON object.

## Before you start

Open PowerShell in the extracted application folder. Run the blocks in order in the same window. The first block creates an isolated scene and an output directory under your temporary folder. Use `$work` to see its path. Copy the finished PNGs and GLBs somewhere permanent before cleaning temporary files.

Distances are in meters and angles are in degrees. Y points up. A box or cylinder starts centered on its local origin. A cylinder extends along its local Y axis. For a plate in the XZ plane, a default cylinder drills vertically. To drill along Z, rotate the cylinder 90° around X with `'rotation=[90,0,0]'`.

### 1. Create the blank and the cutter

```powershell
$exe = (Resolve-Path .\agent-render.exe).Path
$previousData = $env:AGENT_RENDER_DATA
$work = Join-Path $env:TEMP ("plate-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $work | Out-Null
$env:AGENT_RENDER_DATA = Join-Path $work 'data'
Push-Location $work
& $exe create kind=group name=assembly
& $exe create kind=cube name=plate parent=assembly 'size=[1.8,0.16,0.7]' bevel=0.045 bevel_segments=6 'color=#bd552b' metallic=0.55 roughness=0.27
& $exe create kind=cylinder name=drill parent=assembly radius=0.12 height=0.4 'position=[-0.6,0,0]'
& $exe checkpoint
```

The empty `assembly` group gives the part a common pivot. The plate is 1.8 m wide, 0.16 m thick and 0.7 m deep. Its faces sit at Y = ±0.08 m. The cutter reaches Y = ±0.2 m, so it extends beyond both faces. This avoids ending the cut exactly on a surface. The checkpoint stores the uncut plate and its cutter.

### 2. Drill both holes and save the result

```powershell
& $exe boolean target=plate tool=drill operation=difference keep_tool=true
& $exe set target=drill 'position=[0.6,0,0]'
& $exe boolean target=plate tool=drill
& $exe inspect target=plate
& $exe views target=plate out=plate-views.png
& $exe render out=plate.png
& $exe export path=plate.glb
```

The first command subtracts the cylinder and keeps it for reuse. A retained cutter can obscure its own hole. Move it before judging the cut, or hide it with `set target=drill visible=false`. The second subtraction uses the defaults `operation=difference` and `keep_tool=false`. The tool disappears after the cut.

Open `plate-views.png` to check the bottom-left panel (top view) for two openings. The hole centers are 1.2 m apart. The outer dimensions in `inspect` should remain approximately `[1.8,0.16,0.7]`. The perspective image uses automatic framing and studio lighting. A `no_light` warning is expected here.

If you need a different hole diameter, run `restore`, remove the original cutter and create a new one with the desired radius before repeating step 2. To keep following this guide, leave the drilled plate in memory.

### 3. Add a hub and trim the ends

```powershell
& $exe create kind=cylinder name=hub parent=assembly radius=0.2 height=0.3 bevel=0.018 'position=[0,0.12,0]'
& $exe boolean target=plate tool=hub operation=union
& $exe create kind=cube name=trim 'size=[1.5,1,1]'
& $exe boolean target=plate tool=trim operation=intersection
& $exe inspect target=plate
& $exe render out=trimmed.png
& $exe export path=trimmed.glb
```

The bottom of the hub sits at Y = −0.03 m, inside the plate. The union joins those overlapping volumes. The trim box spans X = ±0.75 m. Intersecting with it removes 0.15 m from each end while keeping both openings. Check for a width of 1.5 m and a total height of 0.35 m. The earlier `plate.glb` still holds the wider plate without the hub.

### 4. Make a second assembly

```powershell
& $exe copy target=assembly name=second recursive=true 'position=[0,0,-1]'
& $exe inspect target=second
& $exe set target=plate.001 'color=#326685'
& $exe inspect target=plate
& $exe inspect target=plate.001
& $exe render out=pair.png
& $exe export path=pair.glb
```

Look for `"copied":2` in the copy response. In this clean scene, the new group contains `plate.001`. Names that already exist receive suffixes such as `.001` and `.002`. If you extended the example, use the actual name from `inspect target=second`.

Copies initially share geometry and materials. A Boolean edit changes the target's geometry independently. `set target=plate.001` changes only that object's finish. In contrast, `set material=NAME` edits a material everywhere it is used. Compare the `materials` arrays on the two nodes before applying a shared edit.

### 5. Remove the copy and close the session

```powershell
& $exe remove target=second recursive=true
& $exe status
& $exe stop
Pop-Location
$env:AGENT_RENDER_DATA = $previousData
Get-ChildItem $work
```

The removal deletes the group and its children in memory. Materials remain available for reuse. The saved `pair.glb` still includes the second assembly. The final `stop` discards the in-memory scene and checkpoint. To continue later, open one of the GLBs in Studio or use `open` with its full path.

## Boolean operations

`boolean` replaces the mesh on `target` while preserving its name, parent and local transform. `tool` must name a different mesh. Only the selected meshes participate. Their descendants are excluded. Parent transforms and reflected scales are taken into account.

| `operation` | Result | Useful for |
|---|---|---|
| `difference` (default) | Removes the tool volume from the target | Holes, slots, sockets |
| `union` | Combines both volumes into a single object | Ribs, bosses, raised details |
| `intersection` | Keeps only the volume common to both objects | Trimming a part to fit an envelope |

A union of disconnected parts can contain several separate shells. Allow the solids to overlap if you want one continuous piece. Use `keep_tool=true` when the tool has children or you need it for another operation.

### Input rules and troubleshooting

- **Closed meshes.** Each edge must belong to two triangles with opposite winding along the edge. Face normals should point outwards. Avoid self-intersections. Imported glTF meshes must satisfy the same conditions as generated shapes.
- **Custom faces.** Supply counterclockwise vertex indices as viewed from outside. `create kind=mesh` triangulates polygons as a fan. Triangulate concave faces first.
- **Materials and textures.** Existing target surfaces retain their materials. Faces derived from the tool use the target's first material. The operation carries surface normals and up to two existing UV channels. It does not unwrap newly exposed surfaces automatically.
- **`not_solid`.** An open plane has no enclosed volume. Use a thin closed box instead, or repair holes and inconsistent winding in the source mesh.
- **`empty_result`.** An intersection with no shared volume or a subtraction that removes the entire target leaves both inputs in place. Compare their world bounds with `inspect` and check alignment with `views`.
- **`has_children`.** Inspect the hierarchy before deleting a group. Pass `recursive=true` only when you intend to remove all descendants. For a Boolean tool with children, keep the tool.
- **Unexpected placement.** `position`, `rotation` and `scale` are relative to the parent. A `look_at` point uses world coordinates. Compare `position` with `world_position` on child nodes.

## Rounded edges

Set `bevel` when creating a cube or cylinder. It is a local radius in meters. Zero leaves a sharp edge. For a box, keep the radius below half the shortest dimension. For a cylinder, keep it below both the cylinder radius and half its height.

`bevel_segments` accepts integers from 1 to 32 and defaults to 4. One segment creates a flat chamfer. Try 6–12 for close-ups. Higher counts add triangles. Apply the bevel when creating the shape. The current tool cannot round individual imported edges or the rim of a hole after a Boolean cut.

## Groups and copies

A group has no mesh. Create it first, then use `parent=NAME` on new members. A transform on the parent moves the assembly together. `copy` normally duplicates just the named node under its existing parent. Include `recursive=true` to clone its descendants. Copying an empty group or omitting recursion when copying a group can produce a node with no visible geometry.
