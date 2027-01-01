//! Static layout rows of a small CommonJS program, by kind. A
//! wasm32 image holds at most `perry_abi::static_layout_rows_limit(true)`
//! static rows, so a new kind of row, or a rule that stops removing one,
//! must show here as a changed count:
//! - no descriptor of a literal that carries no word;
//! - a CommonJS `exports` object (a declared-keys record) has its family row
//!   only: no class birth, no empty-key birth, no prototype row;
//! - modules whose namespaces have equal (name, attributes) lists share one
//!   namespace descriptor row.

use std::path::PathBuf;
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

const MAIN: &str = r#"
const a = require("./a.js");
const b = require("./b.js");
const c = require("./c.js");
class Point { constructor(x) { this.x = x; this.y = 2; } }
const p = new Point(1);
const lit = { u: 1, v: "two" };
console.log(a.name, b.name, c.make().w, p.x + p.y, lit.u, Object.keys(a).join(","));
"#;
const A: &str = "exports.name = 'a';\nexports.size = 1;\n";
const B: &str = "exports.name = 'b';\nexports.size = 2;\n";
const C: &str = "exports.name = 'c';\nexports.make = function () { return { w: 3, z: 4 }; };\n";

#[test]
fn a_small_commonjs_program_has_the_expected_static_rows_by_kind() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, src) in [("main.js", MAIN), ("a.js", A), ("b.js", B), ("c.js", C)] {
        std::fs::write(dir.path().join(name), src).expect("write module");
    }
    let output = dir.path().join("main_bin");
    let compile = Command::new(perry_bin())
        .current_dir(dir.path())
        .env("PERRY_LAYOUT_REPORT", "1")
        .env("PERRY_NO_CACHE", "1")
        .arg("compile")
        .arg(dir.path().join("main.js"))
        .arg("-o")
        .arg(&output)
        .output()
        .expect("run perry compile");
    let stderr = String::from_utf8_lossy(&compile.stderr);
    assert!(compile.status.success(), "perry compile failed:\n{stderr}");
    let report = stderr
        .lines()
        .find_map(|l| l.strip_prefix("perry: layout static rows "))
        .unwrap_or_else(|| panic!("no static row report:\n{stderr}"));
    // The native rows are the runtime's own shapes, whatever the program is.
    let (_, kinds) = report.split_once(", ").expect("rows by kind");
    assert_eq!(kinds, EXPECTED, "static rows by kind changed");
    let run = Command::new(&output).output().expect("run compiled binary");
    assert!(run.status.success());
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "a b 3 3 1 name,size\n"
    );
}

/// Families: the four modules' `exports`
/// records and `Point`; one descriptor; the three literal births; `Point`'s
/// class birth, empty-key birth and prototype. No row of an `exports` record
/// but its family.
const EXPECTED: &str = "family 5, descriptor 1, literal birth 3, class birth 1, empty-key birth 1, completed 0, prototype 1, reserved 0";
