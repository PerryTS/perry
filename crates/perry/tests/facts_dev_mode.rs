//! Dev mode (`--facts dev`, owner 2026-12-17): no budget, the analysis
//! stops at the first value it cannot know and names it (exit code 88), or
//! lists them all with `--facts-list-unknown`.

use std::process::Command;

const UNKNOWN_TS: &str =
    "const v: any = eval(process.argv[2] ?? \"({a: 1})\");\nconsole.log(v.a);\n";
const CLOSED_TS: &str = "const a = { x: 1 };\nconsole.log(a.x + 1);\n";

fn compile(dir: &std::path::Path, src: &str, args: &[&str]) -> std::process::Output {
    invoke(dir, src, args, &[])
}

fn invoke(
    dir: &std::path::Path,
    src: &str,
    args: &[&str],
    vars: &[(&str, &str)],
) -> std::process::Output {
    std::fs::write(dir.join("main.ts"), src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_perry"));
    for (key, _) in std::env::vars() {
        if key.starts_with("PERRY_") || key == "NODE_OPTIONS" {
            cmd.env_remove(key);
        }
    }
    cmd.current_dir(dir)
        .envs(vars.iter().copied())
        .arg("compile")
        .arg("main.ts")
        .arg("-o")
        .arg(dir.join("main_bin"))
        .args(args)
        .output()
        .expect("compile")
}

#[test]
fn dev_mode_stops_at_the_first_unknown_value() {
    let dir = tempfile::tempdir().unwrap();
    let out = compile(dir.path(), UNKNOWN_TS, &["--facts", "dev"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(88), "{err}");
    assert!(err.contains("dev mode"), "{err}");
    assert!(err.contains("UNKNOWN SEED #1"), "{err}");

    let list = compile(
        dir.path(),
        UNKNOWN_TS,
        &["--facts", "dev", "--facts-list-unknown"],
    );
    let err = String::from_utf8_lossy(&list.stderr);
    assert!(list.status.success(), "{err}");
    assert!(err.contains("SEED #1"), "{err}");

    let closed = compile(dir.path(), CLOSED_TS, &["--facts", "dev"]);
    assert!(
        closed.status.success(),
        "{}",
        String::from_utf8_lossy(&closed.stderr)
    );

    let misuse = compile(dir.path(), CLOSED_TS, &["--facts-stop-at", "2"]);
    assert!(!misuse.status.success());
    assert!(String::from_utf8_lossy(&misuse.stderr).contains("need --facts dev"));
}

#[test]
fn dev_ignores_inherited_limits_and_repeats_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let limits = [
        ("PERRY_FACTS_MAX_WORK", "1"),
        ("PERRY_DYNAMIC_REACH_MAX_WORK", "1"),
        ("PERRY_FACTS_MAX_PTS", "1"),
        ("PERRY_FACTS_BUDGET_SECS", "1"),
    ];
    let stop = invoke(
        dir.path(),
        UNKNOWN_TS,
        &["--facts", "dev", "--facts-stop-at", "1"],
        &limits,
    );
    let err = String::from_utf8_lossy(&stop.stderr);
    assert_eq!(stop.status.code(), Some(88), "{err}");
    assert!(err.contains("UNKNOWN SEED #1"), "{err}");
    assert!(!err.contains("work budget"), "{err}");
    for _ in 0..2 {
        let out = invoke(
            dir.path(),
            UNKNOWN_TS,
            &["--facts-list-unknown"],
            &[("PERRY_FACTS_MODE", "dev"), ("PERRY_FACTS_MAX_WORK", "1")],
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && err.contains("SEED #1"), "{err}");
    }
    for args in [
        &["--facts", "dev", "--facts-stop-at", "0"][..],
        &[
            "--facts",
            "dev",
            "--facts-stop-at",
            "2",
            "--facts-list-unknown",
        ],
        &["--facts", "dev", "--facts-budget", "1"],
    ] {
        assert!(!compile(dir.path(), CLOSED_TS, args).status.success());
    }
}
