//! `./app --mcp-server`: once the program's event loop drains, the binary
//! answers MCP JSON-RPC on stdin/stdout, one message per line, until stdin
//! closes. The program's own stdout writes go to stderr from the first tool
//! registration on, so they cannot corrupt the protocol stream.

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{json, Value};

/// Newest first; a client asking for another version gets the newest.
const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

static SERVING: AtomicBool = AtomicBool::new(false);
#[cfg(unix)]
static PROTOCOL_FD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Called by the first tool registration.
pub(super) fn arm_if_requested() {
    if !std::env::args().skip(1).any(|arg| arg == "--mcp-server") {
        return;
    }
    #[cfg(unix)]
    unsafe {
        let fd = libc::dup(libc::STDOUT_FILENO);
        if fd >= 0 && libc::dup2(libc::STDERR_FILENO, libc::STDOUT_FILENO) >= 0 {
            PROTOCOL_FD.store(fd, Ordering::Relaxed);
        }
    }
    crate::os_hook_slots::install_loop_drained(serve);
}

fn protocol_out() -> Box<dyn Write> {
    #[cfg(unix)]
    {
        use std::os::fd::FromRawFd;
        let fd = PROTOCOL_FD.load(Ordering::Relaxed);
        if fd >= 0 {
            // `serve` runs once, so this is the fd's only owner.
            return Box::new(unsafe { std::fs::File::from_raw_fd(fd) });
        }
    }
    Box::new(std::io::stdout())
}

/// Serves until stdin closes; a drain inside a tool call does not re-enter.
fn serve() {
    if SERVING.swap(true, Ordering::AcqRel) {
        return;
    }
    let mut out = protocol_out();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = reply(&line) {
            if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
                break;
            }
        }
    }
}

/// The response to one JSON-RPC message; `None` for a notification.
pub(super) fn reply(line: &str) -> Option<String> {
    let request: Value = match serde_json::from_str(line) {
        Ok(request) => request,
        Err(e) => {
            let error = json!({ "code": -32700, "message": e.to_string() });
            return Some(json!({ "jsonrpc": "2.0", "id": null, "error": error }).to_string());
        }
    };
    let id = request.get("id")?.clone();
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let outcome = match request.get("method").and_then(Value::as_str) {
        Some("initialize") => Ok(initialize(&params)),
        Some("ping") => Ok(json!({})),
        Some("tools/list") => Ok(json!({ "tools": super::mcp_entries() })),
        Some("tools/call") => call(&params),
        _ => Err((-32601, "method not found".to_string())),
    };
    let reply = match outcome {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
        }
    };
    Some(reply.to_string())
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = PROTOCOL_VERSIONS
        .into_iter()
        .find(|v| Some(*v) == asked)
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    let name = std::env::args()
        .next()
        .and_then(|path| {
            let path = std::path::Path::new(&path);
            Some(path.file_name()?.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "perry".to_string());
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": name, "version": env!("CARGO_PKG_VERSION") },
    })
}

/// A tool's result or error becomes text content; JSON-RPC errors are for
/// a request that names no tool.
fn call(params: &Value) -> Result<Value, (i32, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let Some(id) = super::id_for_mcp_name(name) else {
        return Err((-32602, format!("unknown tool `{name}`")));
    };
    let args = params
        .get("arguments")
        .map_or_else(|| "{}".to_string(), Value::to_string);
    let outcome: Value = serde_json::from_str(&super::dispatch_json(&id, &args))
        .unwrap_or_else(|e| json!({ "error": e.to_string() }));
    let (text, is_error) = match (outcome.get("result"), outcome.get("error")) {
        (Some(Value::String(s)), _) => (s.clone(), false),
        (Some(result), _) => (result.to_string(), false),
        (None, Some(Value::String(e))) => (e.clone(), true),
        (None, other) => (other.cloned().unwrap_or(Value::Null).to_string(), true),
    };
    Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }))
}
