//! `--intents-format swift` produces App Intents that compile with `swiftc`
//! against the macOS SDK, and whose `perform()` calls the tools of a Perry
//! program linked into the same binary.
#![cfg(target_os = "macos")]

use std::path::Path;
use std::process::Command;

const PROGRAM: &str = r#"
import { tool, param } from "perry/tools";

class GitTools {
  prefix = "git";

  @tool({ title: "Run Git", description: "Runs a git command", phrases: ["Run git in \\(.applicationName)"] })
  async runGit(
    @param({ title: "Command" }) command: string,
    @param({ title: "Repository", required: false }) repoPath?: string,
  ): Promise<string> {
    await new Promise((resolve) => setTimeout(resolve, 5));
    return `${this.prefix} ${command} in ${repoPath ?? "."}`;
  }

  @tool({ title: "Add" })
  static add(@param({ title: "A" }) a: number, @param({ title: "B" }) b: number): number {
    return a + b;
  }

  @tool({ title: "Echo" })
  static echo(@param({ title: "Args" }) args: string): string | null {
    return args === "none" ? null : args;
  }

  @tool({ title: "Find", apple: { schema: "system.search" } })
  static find(@param({ title: "Query" }) query: string): string {
    return `found ${query}`;
  }

  @tool({ title: "Fail" })
  static fail(): void {
    throw new Error("boom");
  }
}
"#;

const HOST: &str = r#"
import AppIntents
@_silgen_name("perry_module_init") func perry_module_init()
perry_module_init()

var git = GitToolsRunGitIntent()
git.command = "status"
print(try await git.perform().value ?? "nil")
git.repoPath = "/repo"
print(try await git.perform().value ?? "nil")

var add = GitToolsAddIntent()
add.a = 2
add.b = 3.5
print(try await add.perform().value ?? 0)

var echo = GitToolsEchoIntent()
echo.args = "hi"
print((try await echo.perform().value ?? nil) ?? "null")
echo.args = "none"
print((try await echo.perform().value ?? nil) ?? "null")

if #available(macOS 15.0, *) {
    var find = GitToolsFindIntent()
    find.criteria = StringSearchCriteria(term: "bug")
    print(try await find.perform().value ?? "nil")
} else {
    print("no schemas before macOS 15")
}

do {
    _ = try await GitToolsFailIntent().perform()
} catch let error as PerryToolError {
    print("error: \(error.message)")
}
"#;

fn run(command: &mut Command) -> String {
    let out = command.output().unwrap();
    assert!(
        out.status.success(),
        "{command:?} failed\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The archives and objects `linkdeps.json` names, stdlib before runtime.
fn link_inputs(dir: &Path) -> Vec<String> {
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("libtools.linkdeps.json")).unwrap())
            .unwrap();
    let mut inputs = vec![manifest["archive"].as_str().unwrap().to_string()];
    for object in manifest["link_objects"].as_array().unwrap() {
        inputs.push(object.as_str().unwrap().to_string());
    }
    let mut archives = manifest["link_archives"].as_array().unwrap().clone();
    archives.sort_by_key(|a| a["role"] == "runtime");
    for archive in archives {
        inputs.push(archive["path"].as_str().unwrap().to_string());
    }
    inputs
}

#[test]
fn generated_intents_perform_the_tools_of_a_linked_program() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.ts"), PROGRAM).unwrap();
    std::fs::write(dir.path().join("main.swift"), HOST).unwrap();
    run(Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .args([
            "compile",
            "main.ts",
            "--output-type",
            "staticlib",
            "-o",
            "libtools.a",
        ])
        .args([
            "--emit-intents",
            "Intents.swift",
            "--intents-format",
            "swift",
        ])
        .arg("--no-cache"));
    let host = dir.path().join("host");
    run(Command::new("xcrun")
        .current_dir(dir.path())
        .args([
            "swiftc",
            "-swift-version",
            "6",
            "main.swift",
            "Intents.swift",
        ])
        .args(link_inputs(dir.path()))
        .args(["-Xlinker", "-dead_strip", "-o"])
        .arg(&host));
    assert_eq!(
        run(&mut Command::new(&host)).replace("no schemas before macOS 15", "found bug"),
        "git status in .\ngit status in /repo\n5.5\nhi\nnull\nfound bug\nerror: Error: boom\n"
    );
}
