//! A frame closure keeps its captures. The callback below is born in `run`'s
//! frame and handed to `Bag.each`, whose loop back-edge poll runs young
//! collections. The collector finds the capture word naming the young `sink`
//! by reading the stack.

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
    let compiled = compile.output().expect("run perry compile");
    assert!(
        compiled.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compiled.stdout),
        String::from_utf8_lossy(&compiled.stderr)
    );
    // Two regions of young cells: the loop in `each` reaches many collections.
    let mut run = Command::new(&output);
    run.env("PHEAP_YOUNG", "2");
    if let Some(value) = sabotage {
        run.env("PHEAP_SABOTAGE", value);
    }
    let run = run.output().expect("run binary");
    String::from_utf8_lossy(&run.stdout).into_owned()
}

#[test]
fn a_native_frame_closure_keeps_its_captures_across_loop_poll_minors() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(compile_and_run(dir.path(), "rooted", None), EXPECTED);
}

/// The negative control: collections that leave the stack out
/// (`PHEAP_SABOTAGE=nostack`) must break the program. The stack is what holds
/// the frame closure and its captures, and the loop does collect.
#[test]
fn an_unread_stack_loses_the_captures() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_ne!(
        compile_and_run(dir.path(), "unread", Some("nostack")),
        EXPECTED
    );
}
