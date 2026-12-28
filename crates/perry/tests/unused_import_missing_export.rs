//! ECMA-262 module linking: an import whose name the ES module does not export
//! (ResolveExport returns null, or ambiguous for conflicting `export *`) is a
//! SyntaxError before any code runs, whether or not the binding is used. tsc
//! rejects the same import (TS2305) even when it elides it. An unused
//! misspelled import used to compile silently (UNUSEDIMP1). Names TypeScript
//! exports only as types, CommonJS targets (no static export list) and
//! re-exports keep compiling.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn compile(files: &[(&str, &str)]) -> (Output, Option<String>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (name, text) in files {
        std::fs::write(root.join(name), text).unwrap();
    }
    let compiler = PathBuf::from(env!("CARGO_BIN_EXE_perry"));
    let runtime = std::env::var_os("PERRY_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| compiler.parent().unwrap().to_path_buf());
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let executable = root.join(if cfg!(windows) {
        "app.exe"
    } else {
        "app-native"
    });
    let output = Command::new(compiler)
        .current_dir(&root)
        .env("PERRY_RUNTIME_DIR", runtime)
        .env("PERRY_WORKSPACE_ROOT", workspace)
        .args(["compile", "--no-cache", "--no-auto-optimize"])
        .arg(root.join("main.ts"))
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("run perry compile");
    let stdout = output.status.success().then(|| {
        let run = Command::new(&executable).output().expect("run program");
        String::from_utf8_lossy(&run.stdout).into_owned()
    });
    (output, stdout)
}

fn assert_runs(files: &[(&str, &str)], expected: &str) {
    let (output, stdout) = compile(files);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(stdout.unwrap(), expected);
}

fn assert_rejected(files: &[(&str, &str)], expected: &[&str]) {
    let (output, _) = compile(files);
    assert!(!output.status.success(), "must not compile");
    let stderr = String::from_utf8_lossy(&output.stderr);
    for part in expected {
        assert!(stderr.contains(part), "missing {part:?} in: {stderr}");
    }
}

const M: (&str, &str) = (
    "m.ts",
    "export const x = 1;\nexport function f() { return 2; }\n",
);

#[test]
fn unused_missing_name_is_rejected() {
    assert_rejected(
        &[
            M,
            (
                "main.ts",
                "import { x } from \"./m\";\nimport { nosuch } from \"./m\";\nconsole.log(x);\n",
            ),
        ],
        &[
            "does not provide an export named 'nosuch'",
            "'./m'",
            "main.ts:2",
        ],
    );
}

#[test]
fn used_missing_name_is_rejected() {
    assert_rejected(
        &[
            M,
            (
                "main.ts",
                "import { nosuch } from \"./m\";\nconsole.log(nosuch);\n",
            ),
        ],
        &["does not provide an export named 'nosuch'", "main.ts:1"],
    );
}

#[test]
fn type_only_names_compile() {
    assert_runs(
        &[
            (
                "m.ts",
                "export interface I { a: number }\nexport type T = string;\nexport const x = 1;\n\
                 interface Hidden { b: number }\nexport type { Hidden };\n\
                 export declare const ambient: number;\n",
            ),
            ("types.ts", "export interface Far { c: number }\n"),
            (
                "barrel.ts",
                "export type { Far as Near } from \"./types\";\n",
            ),
            (
                "main.ts",
                "import { I, T, x, Hidden, ambient } from \"./m\";\n\
                 import type { I as J } from \"./m\";\n\
                 import { type T as U } from \"./m\";\n\
                 import { Near } from \"./barrel\";\n\
                 const v: I = { a: x };\n\
                 console.log(v.a);\n",
            ),
        ],
        "1\n",
    );
}

/// Module augmentation: `declare module "./m" { ... }` in another file (or
/// the importer itself) adds types to `./m` for tsc, so importing them is
/// valid even though `./m` never declares them.
#[test]
fn module_augmentation_names_compile() {
    assert_runs(
        &[
            M,
            (
                "aug.ts",
                "import { x } from \"./m\";\n\
                 declare module \"./m\" {\n  interface Extra { e: number }\n  function helper(): void;\n}\n\
                 export const y = x + 1;\n",
            ),
            (
                "main.ts",
                "import { y } from \"./aug\";\n\
                 import { Extra, helper } from \"./m\";\n\
                 import type { Local } from \"./m\";\n\
                 declare module \"./m\" {\n  type Local = number;\n}\n\
                 const v: Extra = { e: y };\n\
                 const w: Local = v.e;\n\
                 console.log(w);\n",
            ),
        ],
        "2\n",
    );
}

#[test]
fn commonjs_target_keeps_todays_behaviour() {
    assert_runs(
        &[
            ("m.js", "exports.x = 1;\n"),
            (
                "main.ts",
                "import { nosuch, x } from \"./m.js\";\nconsole.log(x);\n",
            ),
        ],
        "1\n",
    );
}

#[test]
fn star_alias_and_default_exports_resolve() {
    assert_runs(
        &[
            ("inner.ts", "export const deep = 5;\n"),
            (
                "m.ts",
                "export * from \"./inner\";\nconst x = 1;\nexport { x as y };\nexport default 7;\n",
            ),
            (
                "main.ts",
                "import { deep, y } from \"./m\";\nimport { deep as d2, default as d3 } from \"./m\";\nconsole.log(deep);\n",
            ),
        ],
        "5\n",
    );
}

const STARS: [(&str, &str); 3] = [
    ("s1.ts", "export const amb = 1;\nexport const p = 1;\n"),
    ("s2.ts", "export const amb = 2;\nexport const q = 2;\n"),
    ("m.ts", "export * from \"./s1\";\nexport * from \"./s2\";\n"),
];

#[test]
fn ambiguous_star_export_fails_only_when_imported() {
    let [a, b, c] = STARS;
    assert_runs(
        &[
            a,
            b,
            c,
            (
                "main.ts",
                "import { p, q } from \"./m\";\nconsole.log(p, q);\n",
            ),
        ],
        "1 2\n",
    );
    for main in [
        "import { amb } from \"./m\";\nconsole.log(1);\n",
        "import { amb } from \"./m\";\nconsole.log(amb);\n",
    ] {
        assert_rejected(
            &[a, b, c, ("main.ts", main)],
            &["conflicting star exports for name 'amb'", "main.ts:1"],
        );
    }
}
