//! `agent-render <command> key=value ...` prints one JSON object. The first command starts a
//! background process that keeps the scene and the OptiX kernels in memory.
mod mcp;
mod pipe;

use engine::spec::{self, Kind, field_kind};
use pipe::Pipe;
use serde_json::{Map, Value, json};
use std::io::{self, ErrorKind, Read};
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

fn failure(code: &str, message: impl std::fmt::Display) -> Value {
    json!({"ok": false, "error": {"code": code, "message": message.to_string()}})
}

fn stopped() -> Value {
    json!({"ok": true, "result": {"running": false}, "warnings": []})
}

fn json_args(reader: impl Read) -> Result<Value, Value> {
    let mut text = String::new();
    reader
        .take(pipe::MAX_MESSAGE as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|e| failure("bad_input", e))?;
    if text.len() > pipe::MAX_MESSAGE {
        return Err(failure("bad_input", "JSON exceeds 256 MiB"));
    }
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| failure("bad_json", e))?;
    if !value.is_object() {
        return Err(failure("bad_input", "expected one JSON object"));
    }
    Ok(value)
}

fn parse_args(command: &str, args: &[String]) -> Result<Value, Value> {
    if args == ["-"] {
        return json_args(io::stdin().lock());
    }
    if let [arg] = args
        && let Some(path) = arg.strip_prefix('@')
    {
        let file =
            std::fs::File::open(path).map_err(|e| failure("bad_input", format!("{path}: {e}")))?;
        return json_args(file);
    }
    let mut map = Map::new();
    for arg in args {
        let Some((key, value)) = arg.split_once('=') else {
            return Err(failure("bad_argument", format!("{arg}: expected key=value")));
        };
        if key.is_empty() || map.contains_key(key) {
            return Err(failure("bad_argument", format!("empty or duplicate argument: {key}")));
        }
        let kind = field_kind(command, key);
        let parsed = match kind {
            // Names and paths stay text even when they look like numbers.
            Some(Kind::Text) => None,
            Some(Kind::TextOrNull) if value != "null" => Some(json!(value)),
            _ => serde_json::from_str(value).ok(),
        };
        if value.starts_with(['[', '{']) && parsed.is_none() && kind != Some(Kind::Text) {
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

fn session_dir(root: PathBuf, session: Option<String>) -> io::Result<PathBuf> {
    let Some(name) = session else { return Ok(root) };
    if !(1..=64).contains(&name.len())
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "AGENT_RENDER_SESSION must be 1-64 characters: A-Z, a-z, 0-9, _ or -",
        ));
    }
    Ok(root.join("sessions").join(format!("session-{}", name.to_ascii_lowercase())))
}

fn dirs() -> io::Result<Dirs> {
    let program = std::env::current_exe()?.parent().unwrap().to_path_buf();
    let root = std::env::var_os("AGENT_RENDER_DATA").map_or(program.join("data"), PathBuf::from);
    // Resolve relative paths once, before changing the daemon's working directory.
    let session =
        std::env::var_os("AGENT_RENDER_SESSION").map(|s| s.to_string_lossy().into_owned());
    let data = session_dir(std::path::absolute(root)?, session)?;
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
        .env("AGENT_RENDER_DATA", &dirs.data)
        .env_remove("AGENT_RENDER_SESSION")
        .env("OPTIX_CACHE_PATH", dirs.data.join("cache").join("optix"))
        .env("CUDA_CACHE_PATH", dirs.data.join("cache").join("cuda"))
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn()
}

fn seconds(key: &str) -> io::Result<Option<Duration>> {
    let Some(value) = std::env::var_os(key) else { return Ok(None) };
    let seconds = value
        .to_string_lossy()
        .parse::<u64>()
        .ok()
        .filter(|s| (1..=86400).contains(s))
        .ok_or_else(|| {
        let message = format!("{key} must be an integer from 1 to 86400");
        io::Error::new(ErrorKind::InvalidInput, message)
    })?;
    Ok(Some(Duration::from_secs(seconds)))
}

fn request(command: &str, args: Value, on_reply: impl FnOnce(&mut Value)) -> Result<Value, Value> {
    if command == "stop" {
        if args.as_object().is_none_or(|m| !m.is_empty()) {
            return Err(failure("unknown_field", "stop does not accept arguments"));
        }
    } else if !spec::COMMANDS.iter().any(|c| c.name == command) {
        return Err(failure("unknown_command", format!("{command}: see agent-render help")));
    }
    let io = |e: io::Error| match e.kind() {
        ErrorKind::InvalidInput => failure("bad_input", e),
        ErrorKind::TimedOut => failure("daemon_timeout", e),
        _ => failure("daemon_error", e),
    };
    let timeout = seconds("AGENT_RENDER_TIMEOUT_SECONDS").map_err(io)?;
    let busy = timeout.unwrap_or(HOUR);
    let dirs = dirs().map_err(io)?;
    let name = pipe::name(&dirs.data).map_err(io)?;
    let mut pipe = Pipe::connect(&name, busy).map_err(io)?;
    if pipe.is_none() {
        if command == "stop" {
            return Ok(stopped());
        }
        seconds("AGENT_RENDER_IDLE_SECONDS").map_err(io)?;
        let mut child = start_daemon(&dirs).map_err(io)?;
        let start = Instant::now();
        while pipe.is_none() {
            // If another client won the race its daemon answers, and ours exits.
            let exited = child.try_wait().map_err(io)?;
            pipe = Pipe::connect(&name, busy).map_err(io)?;
            if pipe.is_some() {
                break;
            }
            if exited.is_some() || start.elapsed() > busy.min(Duration::from_secs(60)) {
                let log = dirs.data.join("daemon.log");
                let reason = exited.map_or_else(|| "startup timed out".into(), |s| s.to_string());
                return Err(failure("daemon_failed", format!("{reason}; see {}", log.display())));
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    let (pipe, process) = pipe.unwrap();
    let cwd = std::env::current_dir().map_err(io)?;
    let message = json!({"command": command, "args": args, "cwd": cwd}).to_string();
    if command == "stop" {
        // A closing MCP host can terminate its child processes before the acknowledgement
        // arrives. The handle, unlike a PID or a disconnected pipe, identifies this exact daemon.
        let limit = busy.min(Duration::from_secs(60));
        if pipe.send(message.as_bytes()).is_ok() {
            let _ = pipe.receive(limit);
        }
        drop(pipe);
        process.wait(limit).map_err(io)?;
        return Ok(stopped());
    }
    pipe.send(message.as_bytes()).map_err(io)?;
    let reply = pipe.receive(timeout.unwrap_or(HOUR * 24)).map_err(|e| {
        if e.kind() == ErrorKind::TimedOut {
            failure("daemon_timeout", "command may still be running; check status before retrying")
        } else {
            failure(
                "daemon_lost",
                format!("{e}; check status and {}", dirs.data.join("daemon.log").display()),
            )
        }
    })?;
    let mut reply: Value =
        serde_json::from_slice(&reply).map_err(|e| failure("daemon_error", e))?;
    // Read MCP previews while the daemon is waiting for this client to disconnect.
    on_reply(&mut reply);
    drop(pipe);
    Ok(reply)
}

fn daemon() -> Result<(), String> {
    let dirs = dirs().map_err(|e| e.to_string())?;
    let name = pipe::name(&dirs.data).map_err(|e| e.to_string())?;
    let pipe = Pipe::listen(&name).map_err(|e| format!("pipe: {e}"))?;
    let idle = seconds("AGENT_RENDER_IDLE_SECONDS").map_err(|e| e.to_string())?.unwrap_or(IDLE);
    // Send initialization errors to the caller as structured JSON, even on a fresh machine.
    let mut engine = engine::Engine::new(&dirs.program, &dirs.data);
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
                        stopped()
                    } else {
                        match &mut engine {
                            Ok(engine) => engine.run(&command, r["args"].take(), &cwd),
                            Err(e) => {
                                stop = true;
                                failure(e.code, &e.message)
                            }
                        }
                    }
                }
            };
            let mut data = reply.to_string();
            if data.len() > pipe::MAX_MESSAGE {
                data = failure(
                    "reply_too_large",
                    "command completed but reply exceeds 256 MiB; check status before retrying",
                )
                .to_string();
            }
            if pipe.send(data.as_bytes()).is_ok() {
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

/// Machine-readable command discovery without creating a data directory or starting Cycles.
fn schema(args: &[String]) -> Value {
    if args.len() > 1 {
        return failure("bad_argument", "usage: agent-render schema [command]");
    }
    let mut commands = Map::new();
    for c in spec::COMMANDS {
        if args.first().is_none_or(|name| name == c.name) {
            commands.insert(
                c.name.to_owned(),
                json!({
                    "description": c.about,
                    "inputSchema": c.schema(),
                    "readOnly": c.reads_only,
                }),
            );
        }
    }
    if commands.is_empty() {
        return failure("unknown_command", format!("{}: see agent-render help", args[0]));
    }
    json!({"ok": true, "result": {
        "version": env!("CARGO_PKG_VERSION"),
        "commands": commands,
    }, "warnings": []})
}

fn output(reply: Value) -> ExitCode {
    println!("{reply}");
    if reply["ok"] == true { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map_or("help", |s| s.as_str());
    if ["--version", "-V", "version"].contains(&command) {
        return output(
            json!({"ok": true, "result": {"version": env!("CARGO_PKG_VERSION")}, "warnings": []}),
        );
    }
    if command == "schema" {
        return output(schema(&args[1..]));
    }
    if ["help", "--help", "-h"].contains(&command) {
        println!("{}", spec::help());
        println!("schema [command]  Show command input schemas as JSON.");
        println!(
            "version  Show the installed version. Pass @file.json instead of - to read a UTF-8 JSON object from disk."
        );
        println!(
            "Environment: AGENT_RENDER_DATA, AGENT_RENDER_SESSION, AGENT_RENDER_IDLE_SECONDS, AGENT_RENDER_TIMEOUT_SECONDS"
        );
        return ExitCode::SUCCESS;
    }
    if matches!(command, "mcp" | "daemon") && args.len() != 1 {
        eprintln!("{command} does not accept arguments");
        return ExitCode::FAILURE;
    }
    if command == "mcp" {
        return match mcp::serve() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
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
    let reply = parse_args(command, &args[1..])
        .and_then(|a| request(command, a, |_| {}))
        .unwrap_or_else(|e| e);
    output(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_value_arguments() {
        let args = ["position=[0,1,0]", "color=#ff0000", "name=12", "visible=false", "radius=2"];
        let v = parse_args("create", &args.map(String::from)).unwrap();
        assert_eq!(
            v,
            json!({"position": [0, 1, 0], "color": "#ff0000", "name": "12", "visible": false, "radius": 2})
        );
        assert_eq!(parse_args("set", &["x".into()]).unwrap_err()["error"]["code"], "bad_argument");
        assert_eq!(parse_args("set", &["p=[1,".into()]).unwrap_err()["error"]["code"], "bad_json");
        let duplicate = ["target=t", "target=x"].map(String::from);
        assert_eq!(parse_args("set", &duplicate).unwrap_err()["error"]["code"], "bad_argument");
        let steps = [r#"steps=[{"command":"status"}]"#].map(String::from);
        assert_eq!(parse_args("batch", &steps).unwrap()["steps"][0]["command"], "status");
        assert_eq!(
            parse_args("set", &["base_texture=null".into()]).unwrap()["base_texture"],
            Value::Null
        );
    }

    #[test]
    fn json_input_requires_one_object() {
        let input = "\u{feff}{\"name\":\"İzmir\"}\r\n";
        assert_eq!(json_args(input.as_bytes()).unwrap(), json!({"name":"İzmir"}));
        for bad in ["", "[]", "1", "null", "{}{}", "true"] {
            assert!(json_args(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn schema_lists_cli_fields_without_mcp_options() {
        let all = schema(&[]);
        assert_eq!(all["result"]["commands"].as_object().unwrap().len(), spec::COMMANDS.len());
        let render = schema(&["render".into()]);
        let fields = &render["result"]["commands"]["render"]["inputSchema"]["properties"];
        assert_eq!(fields["width"]["type"], "integer");
        assert!(fields.get("show").is_none());
        assert_eq!(schema(&["x".into()])["error"]["code"], "unknown_command");
    }

    #[test]
    fn session_names_cannot_escape_root() {
        let root = PathBuf::from("data");
        assert_eq!(session_dir(root.clone(), None).unwrap(), root);
        let dir = session_dir(root.clone(), Some("MCP-A_1".into())).unwrap();
        assert_eq!(dir, root.join("sessions/session-mcp-a_1"));
        for invalid in ["", ".", "..", "../a", r"a\b", "X:", "a ", &"x".repeat(65)] {
            assert!(session_dir(root.clone(), Some(invalid.into())).is_err(), "{invalid}");
        }
    }
}
