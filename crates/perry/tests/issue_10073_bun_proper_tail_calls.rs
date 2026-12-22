//! #10073 — `--platform bun` makes calls in tail position reuse the caller's
//! frame, as JavaScriptCore does; the default (Node) build keeps every frame.

use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = r#"
function isEven(n: number): boolean {
  if (n == 0) {
    return true;
  } else {
    return isOdd(n - 1);
  }
}
function isOdd(n: number): boolean {
  if (n == 0) {
    return false;
  } else {
    return isEven(n - 1);
  }
}
// Through a ternary, as a method.
class Counter {
  count(n: number, acc: number): number {
    return n === 0 ? acc : this.count(n - 1, acc + 2);
  }
}
// Arguments the collector moves while the callers' frames are gone.
function cons(v: number, next: any): any {
  return { v, next };
}
function length(l: any, k: number): number {
  return l === null ? k : length(l.next, k + 1);
}
function grow(n: number, s: string, l: any): number {
  if (n === 0) return length(l, 0) * 1000 + s.length;
  return shrink(n - 1, s.length > 50 ? "" : s + "ab", n % 3 === 0 ? cons(n, l) : l);
}
function shrink(n: number, s: string, l: any): number {
  return grow(n, s + "c", l);
}
for (const run of [
  () => [isOdd(10_000_001), isEven(6)],
  () => new Counter().count(10_000_000, 0),
  () => grow(3_000_000, "", null),
]) {
  try {
    console.log(String(run()));
  } catch (e) {
    console.log(e instanceof RangeError ? "RangeError" : "other: " + e);
  }
}
"#;

fn compile_and_run(dir: &Path, platform: Option<&str>) -> String {
    let output = dir.join(format!("main_{}", platform.unwrap_or("node")));
    let mut command = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_perry")));
    command
        .current_dir(dir)
        .arg("compile")
        .arg(dir.join("main.ts"))
        .arg("-o")
        .arg(&output);
    if let Some(platform) = platform {
        command.arg("--platform").arg(platform);
    }
    let compile = command.output().expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&output)
        .current_dir(dir)
        .output()
        .expect("run compiled binary");
    assert!(
        run.status.success(),
        "compiled binary failed: {:?}\nstderr:\n{}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8_lossy(&run.stdout).into_owned()
}

// One test, both platforms in order: the second compile of the same source
// must not be served the first one's cached objects.
#[test]
fn bun_platform_reuses_frames_and_node_overflows() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("main.ts"), PROGRAM).expect("write entry");
    assert_eq!(
        compile_and_run(dir.path(), None),
        "RangeError\nRangeError\nRangeError\n"
    );
    assert_eq!(
        compile_and_run(dir.path(), Some("bun")),
        "true,true\n20000000\n1000000037\n"
    );
}
