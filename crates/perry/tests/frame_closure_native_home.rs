//! A frame closure (FRAMECL S2) keeps its capture words rooted on the native
//! construction path. The callback below is born in `run`'s frame and handed
//! to `Bag.each`, whose loop back-edge poll runs moving minors. The capture
//! word naming the young `sink` is rewritten in place only if the closure's
//! root record is a native statepoint home. When a transport dropped the
//! record's `!perry.native.home` attachment (the dialect reader before
//! #16556), every write after the first minor went to the from-space copy of
//! `sink` (AWFY CD 20 250: `som.Vector is not a constructor`, the exports
//! object read through a stale frame closure).

use std::path::{Path, PathBuf};
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn runtime_dir() -> PathBuf {
    std::env::var_os("PERRY_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            perry_bin()
                .parent()
                .expect("compiler directory")
                .to_path_buf()
        })
}

const SOURCE: &str = r#"class Bag {
  items: number[];
  constructor() {
    this.items = [];
  }
  each(fn: (x: number) => void): void {
    for (let i = 0; i < this.items.length; i++) {
      fn(this.items[i]);
    }
  }
}

function run(count: number): string {
  const sink: any = { tag: "kept", n: 0 };
  const bag = new Bag();
  for (let i = 0; i < count; i++) bag.items.push(i);
  bag.each((x: number) => {
    const junk = { a: x, b: [x, x, x] };
    sink.n += junk.b.length - 2;
  });
  return sink.tag + " " + sink.n + " " + Object.keys(sink).length;
}

console.log(run(200000));
console.log(run(300000));
"#;

/// `node --experimental-strip-types` output of `SOURCE`.
const EXPECTED: &str = "kept 200000 2\nkept 300000 2\n";

fn compile_and_run(dir: &Path, name: &str, sabotage: Option<&str>) -> String {
    let entry = dir.join(format!("{name}.ts"));
    std::fs::write(&entry, SOURCE).expect("write fixture");
    let output = dir.join(format!("{name}_bin"));
    let mut compile = Command::new(perry_bin());
    compile
        .current_dir(dir)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .arg("--no-cache")
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_LLVM_INPROCESS", "native")
        .env("PERRY_RUNTIME_DIR", runtime_dir())
        .env_remove("PERRY_FACTS_SABOTAGE");
    if let Some(value) = sabotage {
        compile.env("PERRY_FACTS_SABOTAGE", value);
    }
    let compiled = compile.output().expect("run perry compile");
    assert!(
        compiled.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compiled.stdout),
        String::from_utf8_lossy(&compiled.stderr)
    );
    // A one-megabyte nursery: the loop in `each` reaches many moving minors.
    let run = Command::new(&output)
        .env("PERRY_GC_SCAVENGE_NURSERY_MB", "1")
        .output()
        .expect("run binary");
    String::from_utf8_lossy(&run.stdout).into_owned()
}

#[test]
fn a_native_frame_closure_keeps_its_captures_across_loop_poll_minors() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(compile_and_run(dir.path(), "rooted", None), EXPECTED);
}

/// The negative control: the same program with the frame closure's words in
/// a plain slot (`PERRY_FACTS_SABOTAGE=frame-unrooted`) must go wrong, which
/// proves the fixture's minors move `sink` while the closure holds it.
#[test]
fn an_unrooted_frame_closure_loses_its_captures() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_ne!(
        compile_and_run(dir.path(), "unrooted", Some("frame-unrooted")),
        EXPECTED
    );
}
