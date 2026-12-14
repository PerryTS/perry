//! `[native-library."<pkg>"] features` in the project's `perry.toml` reaches
//! cargo whether the package is a directory in `node_modules` or a link to a
//! tree elsewhere. With a link, the common folder of all compiled modules lies
//! above the project; the file used to be looked up there and the table was
//! skipped without a word.

#![cfg(target_os = "macos")]

use std::path::Path;
use std::process::Command;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A package over a one-function crate that returns 2 with its feature on and
/// 1 without it.
fn write_package(dir: &Path) {
    write(
        &dir.join("package.json"),
        r#"{ "name": "probe", "version": "1.0.0", "main": "src/index.ts",
  "perry": { "nativeLibrary": { "abiVersion": "0.5",
    "functions": [{ "name": "probe_value", "params": [], "returns": "f64" }],
    "targets": { "macos": { "crate": "native", "lib": "libfeature_probe.a" } } } } }
"#,
    );
    write(
        &dir.join("src/index.ts"),
        "declare function probe_value(): number;\n\
         export function value(): number { return probe_value(); }\n",
    );
    write(
        &dir.join("native/Cargo.toml"),
        "[package]\nname = \"feature_probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\
         [lib]\ncrate-type = [\"staticlib\"]\n[features]\nextra = []\n[workspace]\n",
    );
    write(
        &dir.join("native/src/lib.rs"),
        "#[no_mangle]\npub extern \"C\" fn probe_value() -> f64 {\n    \
         if cfg!(feature = \"extra\") { 2.0 } else { 1.0 }\n}\n",
    );
}

fn write_app(app: &Path) {
    write(
        &app.join("package.json"),
        r#"{ "name": "app", "version": "1.0.0",
  "perry": { "compilePackages": ["probe"],
    "allow": { "nativeLibrary": ["probe"], "compilePackages": ["probe"] } } }
"#,
    );
    write(
        &app.join("perry.toml"),
        "[native-library.\"probe\"]\nfeatures = [\"extra\"]\n",
    );
    write(
        &app.join("src/main.ts"),
        "import { value } from \"probe\";\nconsole.log(\"value\", value());\n",
    );
}

/// Compile and run the app; its output and the compiler's stderr.
fn build_and_run(app: &Path) -> (String, String) {
    let out = app.join("out");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(app)
        .env_remove("CARGO_TARGET_DIR")
        .args(["compile", "src/main.ts", "-o"])
        .arg(&out)
        .output()
        .expect("run perry compile");
    let stderr = String::from_utf8_lossy(&compile.stderr).into_owned();
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{stderr}",
        String::from_utf8_lossy(&compile.stdout)
    );
    let run = Command::new(&out).output().expect("run the program");
    assert!(run.status.success());
    (String::from_utf8_lossy(&run.stdout).into_owned(), stderr)
}

const NOTICE: &str = "note: native-library features for probe are read from";

#[test]
fn features_reach_a_package_directory_without_a_notice() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    write_app(&app);
    write_package(&app.join("node_modules/probe"));
    let (stdout, stderr) = build_and_run(&app);
    assert_eq!(stdout, "value 2\n");
    assert!(!stderr.contains(NOTICE), "{stderr}");
}

#[test]
fn features_reach_a_linked_package_and_the_change_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    write_app(&app);
    write_package(&dir.path().join("engine"));
    std::fs::create_dir_all(app.join("node_modules")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("engine"), app.join("node_modules/probe")).unwrap();
    let (stdout, stderr) = build_and_run(&app);
    assert_eq!(stdout, "value 2\n");
    assert!(stderr.contains(NOTICE), "{stderr}");
}
