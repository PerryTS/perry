//! A host reaches `@tool` methods through `perry_intent_dispatch` and
//! `perry_intent_free`, so a program that declares a tool must export both
//! from its executable, and a program without one exports neither.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

const ENTRIES: [&str; 2] = ["perry_intent_dispatch", "perry_intent_free"];

fn compile(root: &Path, source: &str) -> PathBuf {
    let entry = root.join("main.ts");
    std::fs::write(&entry, source).unwrap();
    let output = root.join("main");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(root)
        .args(["compile", "main.ts", "-o"])
        .arg(&output)
        .arg("--no-cache")
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "perry compile failed\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    output
}

/// The names the loader can resolve: the Mach-O export trie, or ELF's
/// dynamic symbol table.
fn exported(binary: &Path) -> Vec<String> {
    let mut nm = Command::new("nm");
    if cfg!(target_os = "macos") {
        nm.arg("-gU");
    } else {
        nm.args(["-g", "--defined-only", "-D"]);
    }
    let out = nm.arg(binary).output().unwrap();
    assert!(
        out.status.success(),
        "nm failed\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().last())
        .map(|name| name.strip_prefix('_').unwrap_or(name).to_string())
        .collect()
}

#[test]
fn a_program_with_a_tool_exports_the_dispatch_entries() {
    let dir = tempfile::tempdir().unwrap();
    let binary = compile(
        dir.path(),
        r#"
import { tool, param } from "perry/tools";

class Calc {
  @tool({ title: "Add", description: "Adds two numbers" })
  static add(@param({ title: "A" }) a: number, @param({ title: "B" }) b: number): number {
    return a + b;
  }
}
console.log(Calc.add(2, 3));
"#,
    );
    let symbols = exported(&binary);
    for entry in ENTRIES {
        assert!(symbols.iter().any(|s| s == entry), "{entry} not exported");
    }
    let run = Command::new(&binary).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "5\n");
}

#[test]
fn a_program_without_a_tool_exports_neither_entry() {
    let dir = tempfile::tempdir().unwrap();
    let binary = compile(dir.path(), "console.log(1);\n");
    let symbols = exported(&binary);
    for entry in ENTRIES {
        assert!(!symbols.iter().any(|s| s == entry), "{entry} exported");
    }
}
