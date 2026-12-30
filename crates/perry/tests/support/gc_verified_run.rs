//! Compiles and runs one program under the evacuation verifier (`gc_verify`).

use super::gc_verify::{COMPILE_ENV, RUN_ENV, assert_verified};
use std::path::Path;
use std::process::{Command, Output};

/// Writes `source` to `dir/main.ts`, compiles it with the verifier compiled in (plus
/// `compile_env`), runs it with `RUN_ENV` plus `run_env`, and panics unless the compile and run
/// succeed and the verifier ran and reported nothing. Returns the run's output: stdout is the
/// program's own, the verifier telemetry is on stderr.
pub fn compile_and_run_verified(
    dir: &Path,
    source: &str,
    compile_env: &[(&str, &str)],
    run_env: &[(&str, &str)],
) -> Output {
    let entry = dir.join("main.ts");
    let binary = dir.join("main_bin");
    std::fs::write(&entry, source).expect("write entry");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&binary)
        .arg("--no-cache")
        .envs(compile_env.iter().copied())
        .envs(COMPILE_ENV)
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&binary)
        .current_dir(dir)
        .envs(run_env.iter().copied())
        .envs(RUN_ENV)
        .output()
        .expect("run compiled binary");
    assert!(
        run.status.success(),
        "compiled binary failed ({:?})\nstderr (tail):\n{}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
            .lines()
            .rev()
            .take(40)
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert_verified(&String::from_utf8_lossy(&run.stderr), "verified run");
    run
}
