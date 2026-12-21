//! Production mode (owner 2026-12-17): past its work budget the facts phase
//! claims nothing, the build finishes (exit 0) with one warning, and the
//! binary is the one a build with the pass off makes.

use std::process::Command;

const MAIN_TS: &str = r#"
class P { constructor(public x: number, public y: number) {} }
function sum(ps: P[]): number { let s = 0; for (const p of ps) s += p.x * p.y; return s; }
const ps: P[] = [];
for (let i = 0; i < 100; i++) ps.push(new P(i, i + 1));
console.log(sum(ps));
"#;

fn clean(cmd: &mut Command) -> &mut Command {
    for (key, _) in std::env::vars() {
        if key.starts_with("PERRY_") || key == "NODE_OPTIONS" {
            cmd.env_remove(key);
        }
    }
    cmd
}

fn compile(
    dir: &std::path::Path,
    exe: &str,
    env: &[(&str, &str)],
    args: &[&str],
) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_perry"));
    clean(&mut cmd).current_dir(dir).env("PERRY_NO_CACHE", "1");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.arg("compile")
        .arg("main.ts")
        .arg("-o")
        .arg(dir.join(exe))
        .args(args)
        .output()
        .expect("compile")
}

fn run(dir: &std::path::Path, exe: &str) -> String {
    let mut cmd = Command::new(dir.join(exe));
    let out = clean(&mut cmd).output().expect("run");
    assert!(out.status.success(), "{exe} failed: {:?}", out.status);
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn past_the_budget_the_build_finishes_without_facts() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.ts"), MAIN_TS).unwrap();
    let want = "333300\n";

    let full = compile(dir.path(), "full", &[], &[]);
    assert!(
        full.status.success(),
        "{}",
        String::from_utf8_lossy(&full.stderr)
    );
    assert!(!String::from_utf8_lossy(&full.stderr).contains("stopped the whole-program analysis"));
    assert_eq!(run(dir.path(), "full"), want);

    // The variable and the option stop the analysis the same way.
    for (exe, env, args) in [
        ("cut_env", vec![("PERRY_FACTS_MAX_WORK", "1")], vec![]),
        ("cut_opt", vec![], vec!["--facts-budget", "1"]),
    ] {
        let out = compile(dir.path(), exe, &env, &args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{exe}: the build must finish\n{err}");
        assert_eq!(
            err.matches("stopped the whole-program analysis").count(),
            1,
            "{err}"
        );
        assert!(err.contains("runs correctly, but slower"), "{err}");
        assert!(err.contains("--facts-budget"), "{err}");
        assert_eq!(run(dir.path(), exe), want);
    }

    // The same binary as with the pass off.
    let off = compile(dir.path(), "off", &[("PERRY_PROGRAM_FACTS", "0")], &[]);
    assert!(
        off.status.success(),
        "{}",
        String::from_utf8_lossy(&off.stderr)
    );
    let off_opt = compile(dir.path(), "off_opt", &[], &["--facts", "off"]);
    assert!(
        off_opt.status.success(),
        "{}",
        String::from_utf8_lossy(&off_opt.stderr)
    );
    let bytes = |n: &str| std::fs::read(dir.path().join(n)).unwrap();
    assert!(
        bytes("cut_env") == bytes("off"),
        "a stopped analysis must build the facts-off binary"
    );
    assert!(
        bytes("off_opt") == bytes("off"),
        "--facts off is PERRY_PROGRAM_FACTS=0"
    );

    // `unlimited` is no budget: the facts are back.
    let unl = compile(dir.path(), "unl", &[], &["--facts-budget", "unlimited"]);
    assert!(unl.status.success());
    assert!(!String::from_utf8_lossy(&unl.stderr).contains("stopped the whole-program analysis"));
    assert!(
        bytes("unl") == bytes("full"),
        "unlimited = the default for a program under budget"
    );

    // An explicit limit also succeeds in an analysis-only run.
    let m = compile(
        dir.path(),
        "measure",
        &[("PERRY_FACTS_MAX_WORK", "1"), ("PERRY_FACTS_ONLY", "1")],
        &[],
    );
    let err = String::from_utf8_lossy(&m.stderr);
    assert_eq!(m.status.code(), Some(0), "{err}");
    assert!(err.contains("stopped the whole-program analysis"), "{err}");

    let bad = compile(dir.path(), "bad", &[], &["--facts-budget", "lots"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("--facts-budget lots"));
}

#[test]
fn activation_past_the_budget_keeps_dynamic_imports_and_finishes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("dep.ts"), "export const n = 41;").unwrap();
    std::fs::write(
        dir.path().join("main.ts"),
        "async function run() { const m = await import('./dep'); console.log(m.n + 1); } run();",
    )
    .unwrap();
    for (exe, cap) in [("profile", "0"), ("higher", "999999999")] {
        let out = compile(
            dir.path(),
            exe,
            &[
                ("PERRY_DYNAMIC_REACH_MAX_WORK", cap),
                ("PERRY_FACTS_PROFILE", "1"),
                ("PERRY_FACTS_REPORT", "1"),
            ],
            &["--facts-budget", "1"],
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(
            err.matches("stopped the whole-program analysis").count(),
            1,
            "{err}"
        );
        assert!(
            err.contains("activation pass stopped at its limit: no facts"),
            "{err}"
        );
        assert!(!err.contains("read/call sites proven"), "{err}");
        assert_eq!(run(dir.path(), exe), "42\n");
    }
}
