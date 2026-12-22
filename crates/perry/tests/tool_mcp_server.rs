//! `./app --mcp-server` answers MCP JSON-RPC over stdio once the program's
//! event loop drains: the program's own stdout goes to stderr, `tools/list`
//! comes from the compiled schema and `tools/call` runs the method.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

const PROGRAM: &str = r#"
import { tool, param } from "perry/tools";

console.log("boot output");
let ready = false;

class GitTools {
  prefix = "git";

  @tool({ title: "Run Git", description: "Runs a git command", mcp: { description: "Run any git command" } })
  async runGit(@param({ title: "Command" }) command: string): Promise<string> {
    await new Promise((resolve) => setTimeout(resolve, 5));
    return `${this.prefix} ${command}`;
  }

  @tool({ title: "Arm", description: "Sets ready after a timer" })
  static arm(): string {
    setTimeout(() => { ready = true; }, 10);
    return "armed";
  }

  @tool({ title: "Ready", description: "Reports the timer" })
  static isReady(): boolean {
    return ready;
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
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"GitTools-arm"}}
"#;

const LATER: &str = r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"GitTools-isReady"}}
"#;

fn text_result(id: u32, text: &str, is_error: bool) -> String {
    format!(
        r#"{{"id":{id},"jsonrpc":"2.0","result":{{"content":[{{"text":"{text}","type":"text"}}],"isError":{is_error}}}}}"#
    )
}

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
    let mut stdin = server.stdin.take().unwrap();
    let mut stdout = BufReader::new(server.stdout.take().unwrap());
    let mut replies = |count: usize| -> Vec<String> {
        (0..count)
            .map(|_| {
                let mut line = String::new();
                stdout.read_line(&mut line).unwrap();
                line.trim_end().to_string()
            })
            .collect()
    };
    stdin.write_all(REQUESTS.as_bytes()).unwrap();
    let first = replies(5);
    // The timer `arm` started fires while the server waits for input.
    std::thread::sleep(std::time::Duration::from_millis(300));
    stdin.write_all(LATER.as_bytes()).unwrap();
    let later = replies(1);
    drop(stdin);
    let out = server.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");

    let version = env!("CARGO_PKG_VERSION");
    let list = [
        r#"{"description":"Run any git command","inputSchema":{"properties":{"command":{"title":"Command","type":"string"}},"required":["command"],"type":"object"},"name":"GitTools-runGit","title":"Run Git"}"#,
        r#"{"description":"Sets ready after a timer","inputSchema":{"properties":{},"required":[],"type":"object"},"name":"GitTools-arm","title":"Arm"}"#,
        r#"{"description":"Reports the timer","inputSchema":{"properties":{},"required":[],"type":"object"},"name":"GitTools-isReady","title":"Ready"}"#,
        r#"{"description":"Always throws","inputSchema":{"properties":{},"required":[],"type":"object"},"name":"GitTools-fail","title":"Fail"}"#,
    ]
    .join(",");
    assert_eq!(
        first,
        [
            format!(
                r#"{{"id":1,"jsonrpc":"2.0","result":{{"capabilities":{{"tools":{{}}}},"protocolVersion":"2025-06-18","serverInfo":{{"name":"main","version":"{version}"}}}}}}"#
            ),
            format!(r#"{{"id":2,"jsonrpc":"2.0","result":{{"tools":[{list}]}}}}"#),
            text_result(3, "git status", false),
            text_result(4, "Error: boom", true),
            text_result(5, "armed", false),
        ]
    );
    assert_eq!(later, [text_result(6, "true", false)]);
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "boot output\nprogram output\n"
    );

    let plain = Command::new(&binary).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&plain.stdout),
        "boot output\nprogram output\n"
    );
}
