//! On wasm32 a function's metadata record (`perry_codegen::fn_record`) lives
//! exactly as long as its body: the link drops the body, the `$info` and the
//! record of a function nothing reaches, and keeps all three of a live one
//! (a prototype method's `toString()` finds its source through the record).
//!
//! The program's own object is linked alone, with the runtime's symbols left
//! undefined, so the test needs `wasm-ld` but no runtime archive.
#![cfg(all(unix, feature = "target-wasi"))]

use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE: &str = r#"
class Live { kept(x: number): number { return x + 1 } }
const table: any = { run: new Live() };
console.log(table.run.kept(1), Live.prototype.kept.toString());
export function orphan(x: number): number { return x * 31 + 7 }
"#;

/// wasi-sdk's `wasm-ld`, else LLVM's on PATH, else the one built into perry.
fn wasm_ld() -> Command {
    let sdk = std::env::var_os("WASI_SDK_PATH").map(|sdk| PathBuf::from(sdk).join("bin/wasm-ld"));
    if let Some(sdk) = sdk.filter(|path| path.is_file()) {
        return Command::new(sdk);
    }
    if Command::new("wasm-ld").arg("--version").output().is_ok() {
        return Command::new("wasm-ld");
    }
    let mut perry = Command::new(env!("CARGO_BIN_EXE_perry"));
    perry.arg("__perry-wasm-ld");
    perry
}

fn compile(dir: &Path) -> Vec<PathBuf> {
    std::fs::write(dir.join("main.ts"), SOURCE).unwrap();
    let objects = dir.join("objects");
    std::fs::create_dir(&objects).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .args(["compile", "main.ts", "--target", "wasi", "--no-link"])
        .args(["--no-auto-optimize", "--no-cache", "-o"])
        .arg(objects.join("main.o"))
        .output()
        .expect("run compile-only WASI");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_dir(&objects)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "o"))
        .collect()
}

#[test]
fn a_record_stays_exactly_when_its_body_does() {
    let dir = tempfile::tempdir().unwrap();
    let objects = compile(dir.path());
    let map = dir.path().join("main.map");
    let output = wasm_ld()
        .args(["--gc-sections", "--allow-undefined", "--entry=__main_void"])
        .arg(format!("-Map={}", map.display()))
        .args(&objects)
        .arg("-o")
        .arg(dir.path().join("main.wasm"))
        .output()
        .expect("run wasm-ld");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // A map line ends with an input chunk, `<object>:(<chunk>)`, or with a
    // symbol in it.
    let map = std::fs::read_to_string(map).unwrap();
    let symbols: Vec<&str> = map
        .lines()
        .filter(|line| !line.ends_with(')'))
        .filter_map(|line| line.split_whitespace().last())
        .collect();
    let infos: Vec<&str> = symbols
        .iter()
        .filter_map(|symbol| symbol.strip_suffix("$info"))
        .collect();
    assert!(
        infos.iter().any(|body| body.contains("Live__kept")),
        "the live method lost its info: {infos:#?}"
    );
    for body in &infos {
        assert!(symbols.contains(body), "{body} is gone, its info stays");
    }
    let orphans: Vec<_> = symbols.iter().filter(|s| s.contains("orphan")).collect();
    assert!(orphans.is_empty(), "the link keeps {orphans:#?}");
    let records = map
        .lines()
        .filter(|line| line.ends_with(":(perry_fnrec)"))
        .count();
    assert_eq!(records, infos.len() + 1, "one per info and the sentinel");
}
