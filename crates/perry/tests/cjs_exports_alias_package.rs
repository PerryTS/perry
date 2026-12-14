//! A package `.js` file with no `"type"` and no module syntax is CommonJS
//! under Node even when its only CommonJS token is a value read of
//! `exports` (`var base64 = exports;`, @protobufjs/base64). It must be
//! wrapped; run as an ES module its `exports` is unbound and module init
//! throws `ReferenceError: exports is not defined`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    std::fs::write(path, text).expect("write fixture file");
}

#[test]
fn a_package_that_aliases_exports_runs_as_commonjs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(
        &root.join("package.json"),
        r#"{ "name": "fx", "type": "module",
  "perry": { "compilePackages": ["*"], "allow": { "compilePackages": ["*"] } } }"#,
    );
    write(
        &root.join("node_modules/b64/package.json"),
        r#"{ "name": "b64", "version": "1.0.0", "main": "index.js" }"#,
    );
    write(
        &root.join("node_modules/b64/index.js"),
        "\"use strict\";\nvar base64 = exports;\nbase64.length = function length(s) { return s.length * 3 / 4; };\n",
    );
    write(
        &root.join("node_modules/umd/package.json"),
        r#"{ "name": "umd", "version": "1.0.0", "main": "index.js" }"#,
    );
    write(
        &root.join("node_modules/umd/index.js"),
        "(function (f) { if (typeof exports === \"object\") f(exports); else f(this.Umd = {}); })\n(function (e) { e.kind = \"cjs\"; });\n",
    );
    write(
        &root.join("node_modules/wr/package.json"),
        r#"{ "name": "wr", "version": "1.0.0", "main": "index.js" }"#,
    );
    write(
        &root.join("node_modules/wr/index.js"),
        "\"use strict\";\nvar b = require(\"b64\");\nmodule.exports = { len: b.length(\"abcd\"), umd: require(\"umd\").kind };\n",
    );
    write(
        &root.join("main.ts"),
        "import w from \"wr\";\nconsole.log(\"len\", w.len, w.umd);\n",
    );
    let output = root.join("main_bin");
    let compile = Command::new(perry_bin())
        .current_dir(root)
        .arg("compile")
        .arg("main.ts")
        .arg("-o")
        .arg(&output)
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&output).output().expect("run compiled binary");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "len 3 cjs\n",
        "stderr:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success());
}
