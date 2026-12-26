//! `agent-render <command> key=value ...` prints one JSON object. The first command starts a
//! background process that keeps the scene and the OptiX kernels in memory.
mod pipe;

use pipe::Pipe;
use serde_json::{Map, Value, json};
use std::io::{ErrorKind, Read};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};

const IDLE: Duration = Duration::from_secs(600);
const HOUR: Duration = Duration::from_secs(3600);

const HELP: &str = r##"agent-render <command> [key=value ...]   (or "-" to read a JSON object from stdin)
Values are JSON, anything else is text: position=[0,1,0] color=#ff0000 name=box
Units: metres, degrees, Y up. Positions are relative to the parent. Lights and cameras face -Z.

open    path=scene.glb
create  kind=cube|sphere|cylinder|cone|plane|torus|mesh|camera|point_light|spot_light|sun|area_light
        name parent position rotation scale look_at
        size | radius height tube | vertices=[[x,y,z],..] faces=[[0,1,2],..] smooth
        material=<name> or material properties
set     target=<object>|camera|environment   or   material=<name>
        position rotation scale look_at visible
        color alpha metallic roughness ior specular transmission coat coat_roughness
        emission emission_strength base_texture=<path>|null
        lights: power color radius angle blend size     environment: color strength
        cameras: fov ortho_height aperture_radius focus_distance active
render  quality=draft|final width height out=<file.png> samples noise_threshold denoise
        exposure view=agx|standard look seed linear_out=<file.pfm>
status
stop"##;

fn failure(code: &str, message: impl std::fmt::Display) -> Value {
    json!({"ok": false, "error": {"code": code, "message": message.to_string()}})
}

fn parse_args(args: &[String]) -> Result<Value, Value> {
    if args == ["-"] {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text).map_err(|e| failure("bad_input", e))?;
        return serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| failure("bad_json", e));
    }
    let mut map = Map::new();
    for arg in args {
        let Some((key, value)) = arg.split_once('=') else {
            return Err(failure("bad_argument", format!("{arg}: expected key=value")));
        };
        let parsed = match key {
            // Names and paths stay text even when they look like numbers.
            "path" | "name" | "target" | "material" | "parent" | "out" | "linear_out" => None,
            _ => serde_json::from_str(value).ok(),
        };
        if value.starts_with(['[', '{']) && parsed.is_none() {
            return Err(failure("bad_json", format!("{key} is not valid JSON: {value}")));
        }
        map.insert(key.into(), parsed.unwrap_or_else(|| Value::String(value.into())));
    }
    Ok(Value::Object(map))
}

struct Dirs {
    program: PathBuf,
    data: PathBuf,
}

fn dirs() -> std::io::Result<Dirs> {
    let program = std::env::current_exe()?.parent().unwrap().to_path_buf();
    let data = std::env::var_os("AGENT_RENDER_DATA").map_or(program.join("data"), PathBuf::from);
    std::fs::create_dir_all(&data)?;
    Ok(Dirs { program, data })
}

fn start_daemon(dirs: &Dirs) -> std::io::Result<std::process::Child> {
    let path = dirs.data.join("daemon.log");
    let large = path.metadata().is_ok_and(|m| m.len() > 1 << 20);
    let mut options = std::fs::OpenOptions::new();
    let log = if large { options.write(true).truncate(true) } else { options.append(true) };
    let log = log.create(true).open(path)?;
    // Our own output handles must not leak, or callers would wait for the daemon to end.
    for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: clears a flag; invalid handles only make the call fail.
        unsafe { SetHandleInformation(GetStdHandle(id), HANDLE_FLAG_INHERIT, 0) };
    }
    Command::new(std::env::current_exe()?)
        .arg("daemon")
        .current_dir(&dirs.data)
        .env("OPTIX_CACHE_PATH", dirs.data.join("cache").join("optix"))
        .env("CUDA_CACHE_PATH", dirs.data.join("cache").join("cuda"))
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn()
}

fn request(command: &str, args: Value) -> Result<Value, Value> {
    let io = |e: std::io::Error| failure("daemon_error", e);
    let dirs = dirs().map_err(io)?;
    let name = pipe::name(&dirs.data).map_err(io)?;
    let mut pipe = Pipe::connect(&name, HOUR).map_err(io)?;
    if pipe.is_none() {
        if command == "stop" {
            return Ok(json!({"ok": true, "result": {"running": false}, "warnings": []}));
        }
        let mut child = start_daemon(&dirs).map_err(io)?;
        let start = Instant::now();
        while pipe.is_none() {
            // If another client won the race its daemon answers, and ours exits.
            let exited = child.try_wait().map_err(io)?.is_some();
            pipe = Pipe::connect(&name, HOUR).map_err(io)?;
            if pipe.is_none() && (exited || start.elapsed() > Duration::from_secs(60)) {
                let log = std::fs::read_to_string(dirs.data.join("daemon.log")).unwrap_or_default();
                let tail: Vec<_> = log.lines().rev().take(5).collect();
                let tail: Vec<_> = tail.into_iter().rev().collect();
                return Err(failure("daemon_failed", tail.join(" | ")));
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    let pipe = pipe.unwrap();
    let cwd = std::env::current_dir().map_err(io)?;
    let message = json!({"command": command, "args": args, "cwd": cwd}).to_string();
    pipe.send(message.as_bytes()).map_err(io)?;
    let reply = pipe.receive(HOUR * 24).map_err(|e| {
        failure("daemon_lost", format!("{e}; the scene in memory may be gone, open it again"))
    })?;
    serde_json::from_slice(&reply).map_err(|e| failure("daemon_error", e))
}

fn daemon() -> Result<(), String> {
    let dirs = dirs().map_err(|e| e.to_string())?;
    let name = pipe::name(&dirs.data).map_err(|e| e.to_string())?;
    let pipe = Pipe::listen(&name).map_err(|e| format!("pipe: {e}"))?;
    let mut engine = engine::Engine::new(&dirs.program, &dirs.data).map_err(|e| e.to_string())?;
    let idle = std::env::var("AGENT_RENDER_IDLE_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(IDLE, Duration::from_secs);
    loop {
        match pipe.accept(idle) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::TimedOut => return Ok(()),
            Err(_) => {
                pipe.disconnect();
                continue;
            }
        }
        let request = pipe.receive(Duration::from_secs(10));
        let mut stop = false;
        if let Ok(data) = request {
            let reply = match serde_json::from_slice::<Value>(&data) {
                Err(e) => failure("bad_json", e),
                Ok(mut r) => {
                    let command = r["command"].as_str().unwrap_or("").to_owned();
                    let cwd = PathBuf::from(r["cwd"].as_str().unwrap_or("."));
                    stop = command == "stop";
                    if stop {
                        json!({"ok": true, "result": {"running": false}, "warnings": []})
                    } else {
                        engine.run(&command, r["args"].take(), &cwd)
                    }
                }
            };
            if pipe.send(reply.to_string().as_bytes()).is_ok() {
                // The client closes its end once it has read the reply.
                let _ = pipe.receive(Duration::from_secs(5));
            }
        }
        pipe.disconnect();
        if stop {
            return Ok(());
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map_or("help", |s| s.as_str());
    if ["help", "--help", "-h"].contains(&command) {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if command == "daemon" {
        return match daemon() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    let reply = parse_args(&args[1..]).and_then(|a| request(command, a)).unwrap_or_else(|e| e);
    println!("{reply}");
    if reply["ok"] == true { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_value_arguments() {
        let args = ["position=[0,1,0]", "color=#ff0000", "name=12", "visible=false", "radius=2"];
        let v = parse_args(&args.map(String::from)).unwrap();
        assert_eq!(
            v,
            json!({"position": [0, 1, 0], "color": "#ff0000", "name": "12", "visible": false, "radius": 2})
        );
        assert_eq!(parse_args(&["x".into()]).unwrap_err()["error"]["code"], "bad_argument");
        assert_eq!(parse_args(&["p=[1,".into()]).unwrap_err()["error"]["code"], "bad_json");
    }
}
