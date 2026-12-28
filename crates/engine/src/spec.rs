//! The commands and their fields: one table for the help text, the command line and MCP.
use serde_json::{Map, Value, json};

pub struct Command {
    pub name: &'static str,
    pub about: &'static str,
    pub reads_only: bool,
    pub fields: &'static [Field],
}

pub struct Field {
    pub name: &'static str,
    pub kind: Kind,
    pub about: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    TextOrNull,
    Number,
    Integer,
    Bool,
    Vec2,
    Vec3,
    /// One number or three.
    Scale,
    /// "#rrggbb" or three linear numbers.
    Color,
    /// Number, two or three numbers, depending on the shape.
    Size,
    Points,
    Faces,
    Steps,
}

const fn f(name: &'static str, kind: Kind, about: &'static str) -> Field {
    Field { name, kind, about }
}

use Kind::*;

pub const COMMANDS: &[Command] = &[
    Command {
        name: "open",
        about: "Load a .glb or .gltf file, replacing the scene in memory.",
        reads_only: false,
        fields: &[f("path", Text, "file to open (required)")],
    },
    Command {
        name: "create",
        about: "Add an object, group, light or camera. Material properties apply to the new object.",
        reads_only: false,
        fields: &[
            f(
                "kind",
                Text,
                "cube, sphere, cylinder, cone, plane, torus, mesh, group, camera, point_light, spot_light, sun or area_light (required)",
            ),
            f("name", Text, "defaults to the kind"),
            f("parent", Text, "object the transform is relative to"),
            f("position", Vec3, "metres, Y up"),
            f("rotation", Vec3, "degrees around X, then Y, then Z"),
            f("scale", Scale, ""),
            f(
                "look_at",
                Vec3,
                "world point that -Z faces; for cameras and lights, instead of rotation",
            ),
            f(
                "size",
                Size,
                "cube: 1 or 3 numbers; plane, area_light: 2 numbers",
            ),
            f(
                "radius",
                Number,
                "sphere, cylinder, cone, torus, point_light, spot_light",
            ),
            f("height", Number, "cylinder, cone"),
            f("tube", Number, "torus tube radius"),
            f("bevel", Number, "cube or cylinder: edge radius in metres"),
            f(
                "bevel_segments",
                Integer,
                "steps per rounded corner, 1 to 32, default 4",
            ),
            f("vertices", Points, "mesh: [[x,y,z],...]"),
            f(
                "faces",
                Faces,
                "mesh: vertex indices per face, counter-clockwise",
            ),
            f("smooth", Bool, "mesh: smooth shading"),
            f(
                "material",
                Text,
                "use an existing material instead of properties",
            ),
            f("color", Color, ""),
            f("alpha", Number, "0 to 1"),
            f("metallic", Number, "0 to 1"),
            f("roughness", Number, "0 to 1"),
            f("ior", Number, ""),
            f("specular", Number, ""),
            f("transmission", Number, "0 to 1, 1 is glass"),
            f("coat", Number, "0 to 1"),
            f("coat_roughness", Number, "0 to 1"),
            f("emission", Color, ""),
            f("emission_strength", Number, ""),
            f("base_texture", TextOrNull, "image file"),
            f("power", Number, "light: watts, sun: W/m2"),
            f("angle", Number, "spot cone or sun size in degrees"),
            f("blend", Number, "spot edge softness 0 to 1"),
            f("fov", Number, "camera: vertical degrees"),
            f("ortho_height", Number, "camera: orthographic view height"),
            f("aperture_radius", Number, "camera: metres, above 0 blurs"),
            f("focus_distance", Number, "camera: metres"),
        ],
    },
    Command {
        name: "set",
        about: "Change an object, light, camera, the environment, or a material everywhere it is used.",
        reads_only: false,
        fields: &[
            f(
                "target",
                Text,
                "object name, or camera (the active one), or environment",
            ),
            f(
                "material",
                Text,
                "with target: assign this material; alone: edit this material",
            ),
            f("position", Vec3, "relative to the parent"),
            f("rotation", Vec3, "degrees around X, then Y, then Z"),
            f("scale", Scale, ""),
            f("look_at", Vec3, "world point that -Z faces"),
            f("visible", Bool, ""),
            f("color", Color, "material, light or environment"),
            f("alpha", Number, "0 to 1"),
            f("metallic", Number, "0 to 1"),
            f("roughness", Number, "0 to 1"),
            f("ior", Number, ""),
            f("specular", Number, ""),
            f("transmission", Number, "0 to 1, 1 is glass"),
            f("coat", Number, "0 to 1"),
            f("coat_roughness", Number, "0 to 1"),
            f("emission", Color, ""),
            f("emission_strength", Number, ""),
            f("base_texture", TextOrNull, "image file, null removes it"),
            f("power", Number, "light: watts, sun: W/m2"),
            f("radius", Number, "point and spot light"),
            f("size", Size, "area light: 2 numbers"),
            f("angle", Number, "spot cone or sun size in degrees"),
            f("blend", Number, "spot edge softness 0 to 1"),
            f("strength", Number, "environment"),
            f("fov", Number, "camera: vertical degrees"),
            f("ortho_height", Number, "camera: orthographic view height"),
            f("aperture_radius", Number, "camera: metres, above 0 blurs"),
            f("focus_distance", Number, "camera: metres"),
            f("active", Bool, "camera: true makes it the one that renders"),
        ],
    },
    Command {
        name: "copy",
        about: "Duplicate a node under its parent. Optionally copy children and change the local transform.",
        reads_only: false,
        fields: &[
            f("target", Text, "source node (required)"),
            f("recursive", Bool, "include descendants, default false"),
            f("name", Text, "new name"),
            f("position", Vec3, "metres, relative to parent"),
            f("rotation", Vec3, "degrees around X, then Y, then Z"),
            f("scale", Scale, "one number or [x,y,z]"),
            f("look_at", Vec3, "world point that -Z faces"),
        ],
    },
    Command {
        name: "remove",
        about: "Delete a node. Make a checkpoint first if you may need to restore it.",
        reads_only: false,
        fields: &[
            f("target", Text, "node name (required)"),
            f("recursive", Bool, "also remove descendants, default false"),
        ],
    },
    Command {
        name: "boolean",
        about: "Replace target with a solid boolean result. Use closed meshes. Removes tool by default.",
        reads_only: false,
        fields: &[
            f("target", Text, "solid to modify (required)"),
            f("tool", Text, "second solid (required)"),
            f(
                "operation",
                Text,
                "difference (default), union or intersection",
            ),
            f("keep_tool", Bool, "leave tool in the scene, default false"),
        ],
    },
    Command {
        name: "render",
        about: "Render to PNG. Without a camera the scene is framed, without lights a studio is used.",
        reads_only: false,
        fields: &[
            f(
                "quality",
                Text,
                "draft (32 samples, default) or final (until the noise threshold)",
            ),
            f("width", Integer, "default 1280"),
            f("height", Integer, "default 720"),
            f("out", Text, "PNG file, default data/renders/latest.png or preview.png"),
            f("eye", Vec3, "temporary camera world position, requires aim"),
            f("aim", Vec3, "temporary camera target in world space, requires eye"),
            f("vfov", Number, "temporary camera vertical field of view in degrees, default 40"),
            f("preview", Bool, "keep previous renders for diff, default false"),
            f("samples", Integer, ""),
            f("noise_threshold", Number, "0 turns adaptive sampling off"),
            f("denoise", Bool, "default true"),
            f(
                "transparent",
                Bool,
                "RGBA PNG with a transparent background, default false",
            ),
            f("exposure", Number, "stops"),
            f("view", Text, "agx (default) or standard"),
            f("look", Text, "only with an external OCIO config"),
            f("seed", Integer, ""),
            f(
                "linear_out",
                Text,
                "also write linear pixels to this .pfm file",
            ),
        ],
    },
    Command {
        name: "views",
        about: "Front, right side, top and perspective in one picture.",
        reads_only: false,
        fields: &[
            f(
                "target",
                Text,
                "frame this object instead of the whole scene",
            ),
            f("width", Integer, "whole picture, default 1280"),
            f("height", Integer, "whole picture, default 960"),
            f("out", Text, "PNG file, default data/renders/views.png"),
            f("samples", Integer, "default 16"),
            f("exposure", Number, "stops"),
        ],
    },
    Command {
        name: "diff",
        about: "Compare two pictures: what changed and where. Default: the last two renders.",
        reads_only: false,
        fields: &[
            f("a", Text, "older PNG"),
            f("b", Text, "newer PNG"),
            f("out", Text, "difference PNG, default data/renders/diff.png"),
            f(
                "threshold",
                Number,
                "smallest change that counts, 0 to 1, default 0.03",
            ),
        ],
    },
    Command {
        name: "inspect",
        about: "Details of one object or material, or a list of all objects.",
        reads_only: true,
        fields: &[
            f("target", Text, "object name, camera or environment"),
            f("material", Text, "material name"),
            f("filter", Text, "list: only names containing this"),
            f("offset", Integer, "list: skip this many"),
            f("limit", Integer, "list: default 50"),
        ],
    },
    Command {
        name: "export",
        about: "Save the scene as .glb with textures included.",
        reads_only: false,
        fields: &[f("path", Text, "file to write (required)")],
    },
    Command {
        name: "batch",
        about: "Run ordered steps in one request. Scene edits roll back on failure by default. Files already written remain. End with render for an image.",
        reads_only: false,
        fields: &[
            f(
                "steps",
                Steps,
                "1 to 512 objects with command and optional args. No batch, checkpoint, restore or stop (required)",
            ),
            f(
                "rollback",
                Bool,
                "snapshot and restore scene on error, default true",
            ),
            f(
                "compact",
                Bool,
                "return just the last result and step count for long plans, default false",
            ),
        ],
    },
    Command {
        name: "checkpoint",
        about: "Keep a single snapshot of the scene in memory, replacing any earlier checkpoint. Use export for permanent storage.",
        reads_only: false,
        fields: &[],
    },
    Command {
        name: "restore",
        about: "Replace the scene with the last in-memory checkpoint. Render history is cleared.",
        reads_only: false,
        fields: &[],
    },
    Command {
        name: "reset",
        about: "Clear the scene and render history. Keep the checkpoint until the process exits.",
        reads_only: false,
        fields: &[f("confirm", Bool, "must be true (required)")],
    },
    Command {
        name: "doctor",
        about: "Initialize Cycles and report the device, version, data directory and colour configuration.",
        reads_only: true,
        fields: &[],
    },
    Command {
        name: "status",
        about: "Short summary of the scene and the process.",
        reads_only: true,
        fields: &[],
    },
];

pub fn field_kind(command: &str, field: &str) -> Option<Kind> {
    let c = COMMANDS.iter().find(|c| c.name == command)?;
    c.fields.iter().find(|f| f.name == field).map(|f| f.kind)
}

pub fn help() -> String {
    let mut out = String::from(
        "agent-render <command> [key=value ...]    \"-\" reads the fields as one JSON object from stdin\n\
         Values are JSON or text: position=[0,1,0] color=#ff0000 name=box\n\
         Metres, degrees, Y up. Cameras and lights face -Z. Every reply is one JSON object.\n",
    );
    for c in COMMANDS {
        out += &format!("\n{}  {}\n", c.name, c.about);
        for f in c.fields {
            out += &format!("    {:18}{}\n", f.name, f.about);
        }
    }
    out + "\nstop  End the background process.\nmcp   Offer the same commands as an MCP server on stdio.\n"
}

impl Command {
    /// JSON schema of the fields.
    pub fn schema(&self) -> Map<String, Value> {
        let numbers = |n: usize| json!({"type": "array", "items": {"type": "number"}, "minItems": n, "maxItems": n});
        let mut properties = Map::new();
        let mut required = Vec::new();
        for f in self.fields {
            let mut s = match f.kind {
                Text => json!({"type": "string"}),
                TextOrNull => json!({"type": ["string", "null"]}),
                Number => json!({"type": "number"}),
                Integer => json!({"type": "integer"}),
                Bool => json!({"type": "boolean"}),
                Vec2 => numbers(2),
                Vec3 => numbers(3),
                Scale => json!({"anyOf": [{"type": "number"}, numbers(3)]}),
                Color => {
                    json!({"anyOf": [{"type": "string", "pattern": "^#[0-9a-fA-F]{6}$"}, numbers(3)],
                                "description": "#rrggbb, or 3 linear numbers"})
                }
                Size => json!({"anyOf": [{"type": "number"}, numbers(2), numbers(3)]}),
                Points => json!({"type": "array", "items": numbers(3)}),
                Faces => {
                    json!({"type": "array", "items": {"type": "array", "items": {"type": "integer"}, "minItems": 3}})
                }
                Steps => json!({
                    "type": "array", "minItems": 1, "maxItems": 512,
                    "items": {"type": "object", "required": ["command"], "additionalProperties": false,
                        "properties": {
                            "command": {"type": "string", "enum": COMMANDS.iter().map(|c| c.name).filter(|n| batch_allowed(n)).collect::<Vec<_>>()},
                            "args": {"type": "object", "additionalProperties": true}
                        }
                    }
                }),
            };
            if !f.about.is_empty() {
                s["description"] = json!(f.about);
            }
            if f.about.ends_with("(required)") {
                required.push(f.name);
            }
            properties.insert(f.name.into(), s);
        }
        let mut schema = Map::new();
        schema.insert("type".into(), json!("object"));
        schema.insert("properties".into(), properties.into());
        schema.insert("required".into(), json!(required));
        schema.insert("additionalProperties".into(), json!(false));
        schema
    }
}

pub(crate) fn batch_allowed(name: &str) -> bool {
    !matches!(name, "batch" | "checkpoint" | "restore") && COMMANDS.iter().any(|c| c.name == name)
}
