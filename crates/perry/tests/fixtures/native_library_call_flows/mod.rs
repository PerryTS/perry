use std::path::Path;
use std::process::{Command, Output};

const LIB_C: &str = include_str!("natfix.c");
const LIB_TS: &str = include_str!("index.ts");
const LIB_JSON: &str = include_str!("package.json");

fn cc() -> String {
    std::env::var("CC").unwrap_or_else(|_| "cc".to_string())
}

fn run(mut command: Command, what: &str) -> Output {
    let output = command.output().unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(
        output.status.success(),
        "{what}: {:?}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// The fixture package in `root/node_modules/natfix`, or `None` without a C
/// toolchain.
pub fn package(root: &Path) -> Option<()> {
    for tool in [cc(), "ar".to_string()] {
        if Command::new(&tool).arg("--version").output().is_err() {
            eprintln!("SKIP: {tool} unavailable");
            return None;
        }
    }
    let package = root.join("node_modules/natfix");
    std::fs::create_dir_all(package.join("src")).unwrap();
    std::fs::write(package.join("natfix.c"), LIB_C).unwrap();
    std::fs::write(package.join("src/index.ts"), LIB_TS).unwrap();
    std::fs::write(package.join("package.json"), LIB_JSON).unwrap();
    run(
        {
            let mut c = Command::new(cc());
            c.current_dir(&package)
                .args(["-c", "-fPIC", "natfix.c", "-o", "natfix.o"]);
            c
        },
        "build natfix",
    );
    run(
        {
            let mut c = Command::new("ar");
            c.current_dir(&package)
                .args(["rcs", "libnatfix.a", "natfix.o"]);
            c
        },
        "archive natfix",
    );
    std::fs::write(
        root.join("package.json"),
        r#"{ "name": "natfix-host", "private": true,
  "perry": { "allow": { "nativeLibrary": ["natfix"] } } }"#,
    )
    .unwrap();
    Some(())
}

/// Compile `main.ts` of `root` with `env` set and run it: (exit code, stdout).
pub fn compile_run(root: &Path, env: &[(&str, &str)], out: &str) -> (Option<i32>, String) {
    let app = root.join(out);
    let mut compile = Command::new(env!("CARGO_BIN_EXE_perry"));
    compile
        .current_dir(root)
        .env(
            "PERRY_WORKSPACE_ROOT",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        )
        .env("PERRY_ALLOW_PERRY_FEATURES", "1")
        .args(["compile", "main.ts", "--no-cache", "-o"])
        .arg(&app);
    for (k, v) in env {
        compile.env(k, v);
    }
    run(compile, "compile");
    let _ = std::fs::remove_file(root.join("perry.lock"));
    let mut exe = Command::new(&app);
    for (k, v) in env {
        exe.env(k, v);
    }
    let output = exe.output().expect("run");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}
