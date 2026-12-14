//! #11576: an import of a bare package that is not installed is a compile
//! error naming the package and the importing file and line, instead of a
//! linker error on the local binding name (`_nanoid`, `_uuidv4`, `_fastify`).
//! Every missing package is named in the one error, as Node refuses to start
//! such a program (ERR_MODULE_NOT_FOUND).
use std::path::Path;
use std::process::{Command, Output};

fn compile(main: &str) -> (Output, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let root: &Path = dir.path();
    std::fs::write(root.join("package.json"), r#"{"type":"module"}"#).unwrap();
    std::fs::write(root.join("main.ts"), main).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(root)
        .args([
            "compile",
            "main.ts",
            "--no-cache",
            "--no-link",
            "-o",
            "objects",
        ])
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .output()
        .unwrap();
    let message = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output, message, dir)
}

#[test]
fn value_used_imports_of_missing_packages_fail_with_the_package_name() {
    let (output, message, dir) = compile(
        "import { v4 as uuidv4 } from \"uuid-not-installed-11576\";\n\
         import nanoid from \"nanoid-not-installed-11576\";\n\
         console.log(uuidv4(), nanoid());\n",
    );
    assert!(!output.status.success(), "{message}");
    assert!(
        message.contains("Cannot find package 'nanoid-not-installed-11576'"),
        "{message}"
    );
    assert!(message.contains("main.ts:2"), "{message}");
    assert!(
        message.contains("Cannot find package 'uuid-not-installed-11576'"),
        "{message}"
    );
    assert!(message.contains("main.ts:1"), "{message}");
    assert!(
        !dir.path().join("objects").exists(),
        "a preflight failure must not produce objects"
    );
}

#[test]
fn type_only_uses_of_missing_packages_keep_compiling() {
    // TypeScript drops an import whose bindings are used only as types, so
    // nothing is loaded and nothing is missing at run time.
    let (output, message, _dir) = compile(
        "import type { A } from \"types-not-installed-11576\";\n\
         import { B } from \"also-types-not-installed-11576\";\n\
         let a: A | B | undefined;\n\
         console.log(typeof a);\n",
    );
    assert!(output.status.success(), "{message}");
    assert!(!message.contains("Cannot find package"), "{message}");
}

#[test]
fn property_reads_and_side_effect_imports_of_missing_packages_fail() {
    // A value read that is not a call used to link and run with a stand-in
    // binding; a side-effect import used to be dropped. Node fails both before
    // the program starts.
    let (output, message, dir) = compile(
        "import validator from \"validator-not-installed-11576\";\n\
         import \"polyfill-not-installed-11576\";\n\
         import { x } from \"./missing-11576.js\";\n\
         console.log(typeof validator, x);\n",
    );
    assert!(!output.status.success(), "{message}");
    assert!(message.contains("3 unresolved imports"), "{message}");
    assert!(
        message.contains("Cannot find package 'validator-not-installed-11576' imported from")
            && message.contains("main.ts:1"),
        "{message}"
    );
    assert!(
        message.contains("Cannot find package 'polyfill-not-installed-11576'")
            && message.contains("main.ts:2"),
        "{message}"
    );
    assert!(
        message.contains("missing-11576.js' imported from") && message.contains("main.ts:3"),
        "{message}"
    );
    assert!(!dir.path().join("objects").exists());
}

#[test]
fn require_and_dynamic_import_of_missing_packages_stay_run_time() {
    // Node throws at the `require` call and rejects the `import()` promise when
    // they run: both compile, with a warning.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("main.cjs"),
        "try { require(\"optional-not-installed-11576\"); } catch (e) { console.log(e.code); }\n\
         import(\"dynamic-not-installed-11576\").catch((e) => console.log(e.code));\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .args([
            "compile",
            "main.cjs",
            "--no-cache",
            "--no-link",
            "-o",
            "objects",
        ])
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .output()
        .unwrap();
    let message = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{message}");
    assert!(
        message.contains("Warning: Could not resolve import 'optional-not-installed-11576'"),
        "{message}"
    );
}
