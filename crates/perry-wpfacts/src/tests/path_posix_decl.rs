//! CASCADE16 rule POSIXABS: `isAbsolute` read off `node:path` is the POSIX
//! module's member (`node:path/posix.isAbsolute`, path === path.posix), and
//! its body declares what it does (perry-runtime `path.rs`): a string
//! argument (else a TypeError, no program code runs), a boolean. pino
//! `lib/transport.js`'s `isAbsolute(origin)` (destructured from
//! `require('node:path')`) was the undeclared native's unknown result.

use super::*;

fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// The destructured member called as a value, its result branched on.
#[test]
fn destructured_is_absolute_result_is_a_boolean() {
    let stops = stop_blocks(
        "const { isAbsolute, sep } = require(\"node:path\");\n\
         function fix(origin: string): string { if (isAbsolute(origin) || origin.indexOf(\"file://\") === 0) { return origin; } return \".\" + sep + origin; }\n\
         console.log(fix(\"/a\"), fix(\"b\"));\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}

/// The win32 module's member: the same contract.
#[test]
fn win32_is_absolute_result_is_a_boolean() {
    let stops = stop_blocks(
        "import * as path from \"node:path\";\n\
         const f: any = path.win32.isAbsolute;\n\
         console.log(f(\"C:\\\\x\") === true, f(\"y\"));\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}

/// The POSIX module's member read directly.
#[test]
fn posix_is_absolute_result_is_a_boolean() {
    let stops = stop_blocks(
        "import * as path from \"node:path\";\n\
         const f: any = path.posix.isAbsolute;\n\
         console.log(f(\"/x\") === true, f(\"y\"));\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}

/// pino fixTarget's `join(__dirname, "..", "file.js")` with `join`
/// destructured from `node:path`: the subpath modules' `join` is declared
/// too (a string).
#[test]
fn destructured_join_result_is_a_string() {
    let stops = stop_blocks(
        "const { join } = require(\"node:path\");\n\
         import * as path from \"node:path\";\n\
         const pj: any = path.posix.join;\n\
         const wj: any = path.win32.join;\n\
         console.log(join(\"/a\", \"..\", \"file.js\").length, pj(\"a\", \"b\"), wj(\"a\", \"b\"));\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}
