//! `./app --mcp-server` answers MCP JSON-RPC over stdio once the program's
//! event loop drains: the program's own stdout goes to stderr, `tools/list`
//! comes from the compiled schema and `tools/call` runs the method.
#![cfg(unix)]

use std::io::Write;
use std::process::{Command, Stdio};

const PROGRAM: &str = r#"
import { tool, param } from "perry/tools";

class GitTools {
  prefix = "git";

  @tool({ title: "Run Git", description: "Runs a git command", mcp: { description: "Run any git command" } })
  async runGit(@param({ title: "Command" }) command: string): Promise<string> {
    await new Promise((resolve) => setTimeout(resolve, 5));
    return `${this.prefix} ${command}`;
  }

  @tool({ title: "Fail", description: "Always throws" })
  static fail(): number {
    throw new Error("boom");
  }
}
console.log("program output");
"#;

const REQUESTS: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"GitTools-runGit","arguments":{"command":"status"}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"GitTools-fail","arguments":{}}}
"#;

#[test]
fn the_binary_serves_its_tools_over_stdio() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.ts"), PROGRAM).unwrap();
    let binary = dir.path().join("main");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .args(["compile", "main.ts", "-o"])
        .arg(&binary)
        .arg("--no-cache")
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "perry compile failed\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );

    let mut server = Command::new(&binary)
        .arg("--mcp-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    server
        .stdin
        .take()
        .unwrap()
        .write_all(REQUESTS.as_bytes())
        .unwrap();
    let out = server.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let version = env!("CARGO_PKG_VERSION");
    let expected = [
        format!(
            r#"{{"id":1,"jsonrpc":"2.0","result":{{"capabilities":{{"tools":{{}}}},"protocolVersion":"2025-06-18","serverInfo":{{"name":"main","version":"{version}"}}}}}}"#
        ),
        r#"{"id":2,"jsonrpc":"2.0","result":{"tools":[{"description":"Run any git command","inputSchema":{"properties":{"command":{"title":"Command","type":"string"}},"required":["command"],"type":"object"},"name":"GitTools-runGit","title":"Run Git"},{"description":"Always throws","inputSchema":{"properties":{},"required":[],"type":"object"},"name":"GitTools-fail","title":"Fail"}]}}"#.to_string(),
        r#"{"id":3,"jsonrpc":"2.0","result":{"content":[{"text":"git status","type":"text"}],"isError":false}}"#.to_string(),
        r#"{"id":4,"jsonrpc":"2.0","result":{"content":[{"text":"Error: boom","type":"text"}],"isError":true}}"#.to_string(),
    ];
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.lines().collect::<Vec<_>>(), expected, "{stdout}");
    assert_eq!(String::from_utf8_lossy(&out.stderr), "program output\n");

    let plain = Command::new(&binary).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&plain.stdout), "program output\n");
}
