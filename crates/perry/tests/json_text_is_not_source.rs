//! The text of a JSON or text module is data. It used to be scanned, and, when
//! it held the words `import.meta` and `require`, parsed as a program before
//! anything looked at the module's kind: a JSON schema whose descriptions
//! mention both stopped the build with `failed to analyze
//! import.meta.require`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonicalize workspace root")
}

/// The runtime archive the compiled programs link, built once (as in
/// `issue_5223_text_asset_imports.rs`).
fn runtime_dir() -> PathBuf {
    static BUILD_RUNTIME: Once = Once::new();
    BUILD_RUNTIME.call_once(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let build = Command::new(cargo)
            .current_dir(workspace_root())
            .args(["build", "--profile=dev", "-p", "perry-runtime"])
            .output()
            .expect("run cargo build -p perry-runtime");
        assert!(
            build.status.success(),
            "cargo build -p perry-runtime failed\n{}",
            String::from_utf8_lossy(&build.stderr)
        );
    });
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root().join("target"))
        .join("debug")
}

/// Compile and run `source` as `entry` in `dir`; its standard output.
fn output_of(dir: &Path, entry: &str, source: &str) -> String {
    std::fs::write(dir.join(entry), source).expect("write the entry");
    let binary = dir.join(format!("{entry}.bin"));
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .env("PERRY_RUNTIME_DIR", runtime_dir())
        .arg("compile")
        .arg(dir.join(entry))
        .arg("-o")
        .arg(&binary)
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "{entry} does not compile\n{}\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&binary)
        .current_dir(dir)
        .output()
        .expect("run the program");
    assert!(
        run.status.success(),
        "{entry} failed\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8_lossy(&run.stdout).into_owned()
}

const BOTH_WORDS: &str = r#"{"a":"import.meta and require"}"#;

#[test]
fn json_naming_both_words_loads_in_every_import_form() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("both.json"), BOTH_WORDS).expect("write json");
    for (entry, source) in [
        (
            "require.cjs",
            "console.log(JSON.stringify(require('./both.json')));",
        ),
        (
            "default.mjs",
            "import s from './both.json'; console.log(JSON.stringify(s));",
        ),
        (
            "attribute.mjs",
            "import s from './both.json' with { type: 'json' }; console.log(JSON.stringify(s));",
        ),
        (
            "dynamic.mjs",
            "const s = await import('./both.json', { with: { type: 'json' } }); \
             console.log(JSON.stringify(s.default));",
        ),
        (
            "create_require.mjs",
            "import { createRequire } from 'node:module'; \
             const load = createRequire(import.meta.url); \
             console.log(JSON.stringify(load('./both.json')));",
        ),
    ] {
        assert_eq!(
            output_of(dir.path(), entry, source).trim_end(),
            BOTH_WORDS,
            "{entry}"
        );
    }
}

#[test]
fn a_json_array_and_a_text_file_naming_both_words_are_data() {
    let dir = tempfile::tempdir().expect("tempdir");
    let text = "import.meta and require('./x.node') } are ( words here\n";
    std::fs::write(
        dir.path().join("list.json"),
        r#"["import.meta and require"]"#,
    )
    .expect("write json");
    std::fs::write(dir.path().join("both.txt"), text).expect("write text");
    assert_eq!(
        output_of(
            dir.path(),
            "list.cjs",
            "const l = require('./list.json'); console.log(Array.isArray(l), l.length, l[0]);",
        ),
        "true 1 import.meta and require\n"
    );
    assert_eq!(
        output_of(
            dir.path(),
            "text.ts",
            "import s from './both.txt'; process.stdout.write(s);",
        ),
        text
    );
}

/// A JSON string that spells a load of an addon loads nothing: the file it
/// names is no addon, and the program never asks for it.
#[test]
fn a_require_spelled_in_a_json_string_loads_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("x.node"), "no addon").expect("write x.node");
    let json = r#"{"a":"require('./x.node')","b":"import.meta.require('./x.node')"}"#;
    std::fs::write(dir.path().join("load.json"), json).expect("write json");
    assert_eq!(
        output_of(
            dir.path(),
            "load.cjs",
            "console.log(JSON.stringify(require('./load.json')));",
        )
        .trim_end(),
        json
    );
}
