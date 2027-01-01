//! A module or LLVM unit that fails says so in the progress lines when it
//! fails, not only in the summary after the last module.

use std::process::Command;

fn compile_failing_units(units: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("entry.ts");
    std::fs::write(
        dir.path().join("dep.ts"),
        "export function pad(x: any) { return [x, String(x)]; }\n",
    )
    .unwrap();
    std::fs::write(
        &entry,
        "import { pad } from './dep';\n\
         function twice(x: any) { return [pad(x), pad(x)]; }\n\
         console.log(twice('a').length);\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .arg("compile")
        .arg(&entry)
        .args(["--no-cache", "--no-link", "-o"])
        .arg(dir.path().join("out"))
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .env("PERRY_MODULE_JOBS", "1")
        .env("PERRY_CODEGEN_PROGRESS", "all")
        .env("PERRY_CODEGEN_UNIT_TIMINGS", "1")
        .env("PERRY_CODEGEN_UNITS", units)
        // Every LLVM unit fails.
        .env("PERRY_CODEGEN_UNIT_SABOTAGE", "fail")
        // The first failure keeps its LLVM files.
        .envs(["TMPDIR", "TEMP", "TMP"].map(|name| (name, dir.path())))
        .output()
        .unwrap();
    assert!(!output.status.success(), "no unit compiles");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_failed_module_is_named_before_the_last_module_finishes() {
    let stderr = compile_failing_units("1");
    let line = |found: &dyn Fn(&str) -> bool, what: &str| {
        stderr
            .lines()
            .position(found)
            .unwrap_or_else(|| panic!("no {what}:\n{stderr}"))
    };
    let failed = line(
        &|l| l.starts_with("[perry] codegen: module ") && l.contains(" FAILED: "),
        "failed module",
    );
    let last = line(&|l| l.contains("modules finished 2/2"), "last module");
    assert!(failed < last, "{stderr}");
    assert!(
        !stderr
            .lines()
            .any(|l| l.contains("module job ") && l.contains(" finished in ")),
        "both modules fail:\n{stderr}"
    );
}

/// What reads a log finds the steps as plain lines, and no line that moves.
#[test]
fn a_compile_without_a_terminal_prints_its_steps_as_lines() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("entry.ts");
    std::fs::write(dir.path().join("dep.ts"), "export const a = [1];\n").unwrap();
    std::fs::write(&entry, "import { a } from './dep';\nconsole.log(a);\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .arg("compile")
        .arg(&entry)
        .args(["--no-cache", "--no-link", "-o"])
        .arg(dir.path().join("out"))
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .env_remove("PERRY_CODEGEN_PROGRESS")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}{stderr}");
    for step in [
        "Collecting modules...\n",
        "Found 2 module(s)",
        "Generating code...\n",
    ] {
        assert!(stdout.contains(step), "no {step:?}:\n{stdout}");
    }
    assert!(
        stderr.contains("[perry] codegen: modules finished 2/2"),
        "{stderr}"
    );
    let text = format!("{stdout}{stderr}");
    assert!(!text.contains(['\x1b', '\r']), "{text:?}");
    assert!(!text.contains("Compiling  "), "{text}");
}

#[test]
fn a_failed_unit_is_not_reported_as_finished() {
    let stderr = compile_failing_units("2");
    let lines: Vec<&str> = stderr.lines().collect();
    let failed = lines
        .iter()
        .position(|l| l.contains(": LLVM unit ") && l.contains(" FAILED ("))
        .unwrap_or_else(|| panic!("no failed unit:\n{stderr}"));
    let unit = lines[failed].split(" FAILED (").next().unwrap();
    assert!(
        !lines[failed + 1].starts_with(&format!("{unit} finished")),
        "{stderr}"
    );
    assert!(stderr.contains("no object: codegen FAILED"), "{stderr}");
}

/// `phases` is what `-v` sets in a terminal.
#[test]
fn the_phases_of_a_verbose_compile_have_no_two_equal_lines() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("entry.js");
    let mut source = String::from("function f0(x) { return x > 1 ? window.a : window.b; }\n");
    for i in 1..1100 {
        source += &format!("function f{i}(x) {{ return [f{}(x)]; }}\n", i - 1);
    }
    source += "if (typeof f1 === 'number') console.log(window.c, f1099(1));\nconsole.log('end');\n";
    std::fs::write(&entry, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .args(["-v", "compile"])
        .arg(&entry)
        .args(["--no-cache", "--no-link", "-o"])
        .arg(dir.path().join("out"))
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .env("PERRY_CODEGEN_PROGRESS", "phases")
        .env("PERRY_CODEGEN_UNITS", "2")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let text = format!("{stdout}{stderr}");
    assert!(output.status.success(), "{text}");
    let mut seen = std::collections::HashSet::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        assert!(seen.insert(line), "twice: {line}\n{text}");
    }
    let warnings: Vec<_> = text
        .lines()
        .filter(|line| line.contains("unknown identifier 'window'"))
        .collect();
    assert_eq!(warnings.len(), 1, "{text}");
    assert!(warnings[0].ends_with(" (and 2 more places)"), "{text}");
    for phase in [
        "whole-program analysis done in ",
        "births pre-pass done in ",
        "entry.js: top-level function bodies and export stubs in ",
        "2 LLVM units in ",
    ] {
        assert_eq!(text.matches(phase).count(), 1, "{phase}\n{text}");
    }
    assert!(
        !text.contains("ETA"),
        "a line for a part of a phase:\n{text}"
    );
}
