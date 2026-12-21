use std::path::Path;
use std::process::{Command, Output};

const LIB_C: &str = include_str!("natfix.c");
const LIB_TS: &str = include_str!("index.ts");
const LIB_JSON: &str = include_str!("package.json");
const NATX_C: &str = include_str!("natx.c");
const NATX_TS: &str = include_str!("natx.ts");
const NATX_JSON: &str = include_str!("natx.json");
const ONE_TS: &str =
    "export declare function get(o: any): any;\nexport declare function same(v: any): any;\n";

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

/// The fixture packages in `root/node_modules`: `natfix`, which declares
/// nothing, and three that declare `programAccess: "handed"`: `natx`,
/// `natind` (two objects; the second runs a lookup) and `natdead` (a lookup
/// entry referred to from a unit nothing reaches). `None` without a C
/// toolchain.
pub fn package(root: &Path) -> Option<()> {
    for tool in [cc(), "ar".to_string()] {
        if Command::new(&tool).arg("--version").output().is_err() {
            eprintln!("SKIP: {tool} unavailable");
            return None;
        }
    }
    for (name, sources, ts, json) in [
        ("natfix", &[("natfix.c", LIB_C)][..], LIB_TS, LIB_JSON),
        ("natx", &[("natx.c", NATX_C)][..], NATX_TS, NATX_JSON),
        (
            "natind",
            &[
                ("entry.c", include_str!("natind_entry.c")),
                ("helper.c", include_str!("natind_helper.c")),
            ][..],
            ONE_TS,
            include_str!("natind.json"),
        ),
        (
            "natdead",
            &[("natdead.c", include_str!("natdead.c"))][..],
            ONE_TS,
            include_str!("natdead.json"),
        ),
    ] {
        let package = root.join("node_modules").join(name);
        std::fs::create_dir_all(package.join("src")).unwrap();
        std::fs::write(package.join("src/index.ts"), ts).unwrap();
        std::fs::write(package.join("package.json"), json).unwrap();
        let mut archive = Command::new("ar");
        archive
            .current_dir(&package)
            .args(["rcs", &format!("lib{name}.a")]);
        for (file, text) in sources {
            std::fs::write(package.join(file), text).unwrap();
            let object = format!("{file}.o");
            let mut cmd = Command::new(cc());
            cmd.current_dir(&package)
                .args(["-c", "-fPIC", file, "-o", &object]);
            run(cmd, "build the library");
            archive.arg(object);
        }
        run(archive, "archive the library");
    }
    std::fs::write(
        root.join("package.json"),
        r#"{ "name": "natfix-host", "private": true,
  "perry": { "allow": { "nativeLibrary": ["natfix", "natx", "natind", "natdead"] } } }"#,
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

/// The compiler's output for `main.ts` of `root` when it refuses it.
pub fn compile_fails(root: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(root)
        .env(
            "PERRY_WORKSPACE_ROOT",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        )
        .env("PERRY_ALLOW_PERRY_FEATURES", "1")
        .args(["compile", "main.ts", "--no-cache", "-o"])
        .arg(root.join("refused"))
        .output()
        .expect("compile");
    assert!(!output.status.success(), "the compile is refused");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}
