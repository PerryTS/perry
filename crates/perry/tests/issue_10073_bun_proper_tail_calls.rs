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
// Callers whose stack slots a runtime helper borrows for one call: an
// object literal's value array, `push`'s out-parameter.
type Link = { v: number; next: Link | null };
function build(n: number, acc: Link | null, s: string): number {
  if (n === 0) return length(acc, 0) + s.length;
  return extend(n - 1, { v: n, next: acc }, s.length > 64 ? "x" : s + n);
}
function extend(n: number, acc: Link | null, s: string): number {
  return build(n, { v: -n, next: acc }, s);
}
function ping(n: number, acc: number[]): number {
  if (n === 0) return acc.length;
  acc.push(n);
  return pong(n - 1, acc, "s" + n);
}
function pong(n: number, acc: number[], tag: string): number {
  if (tag.length > 100) return -1;
  return ping(n, acc);
}
for (const run of [
  () => [isOdd(10_000_001), isEven(6)],
  () => new Counter().count(10_000_000, 0),
  () => grow(3_000_000, "", null),
  () => build(1_000_000, null, ""),
  () => ping(1_000_000, []),
]) {
  try {
    console.log(String(run()));
  } catch (e) {
    console.log(e instanceof RangeError ? "RangeError" : "other: " + e);
  }
}
"#;

fn compile_and_run(dir: &Path, platform: Option<&str>) -> String {
    let output = compile(dir, platform);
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

fn compile(dir: &Path, platform: Option<&str>) -> PathBuf {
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
    output
}

/// Frames are reused only where the in-process backend roots natively
/// (`helpers::set_native_roots_for_target`): not on ARM64 Windows.
const REUSES_FRAMES: bool = !cfg!(all(windows, target_arch = "aarch64"));

// One test, both platforms in order: the second compile of the same source
// must not be served the first one's cached objects.
#[test]
fn bun_platform_reuses_frames_and_node_overflows() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("main.ts"), PROGRAM).expect("write entry");
    assert_eq!(
        compile_and_run(dir.path(), None),
        "RangeError\nRangeError\nRangeError\nRangeError\nRangeError\n"
    );
    if REUSES_FRAMES {
        assert_eq!(
            compile_and_run(dir.path(), Some("bun")),
            "true,true\n20000000\n1000000037\n2000007\n1000000\n"
        );
    }
}

// An endless cycle of tail calls reaches neither a loop back-edge nor the
// stack limit: only the poll before each jump lets `terminate()` stop it.
#[test]
fn bun_platform_worker_in_endless_tail_recursion_terminates() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("worker.ts"),
        r#"
import { parentPort } from "node:worker_threads";
function ping(n: number): number {
  return n < 0 ? n : pong(n + 1);
}
function pong(n: number): number {
  return n < 0 ? n : ping(n + 1);
}
parentPort!.postMessage("ready");
ping(0);
"#,
    )
    .expect("write worker");
    std::fs::write(
        dir.path().join("main.ts"),
        r#"
import { Worker } from "node:worker_threads";
const worker = new Worker(new URL("./worker.ts", import.meta.url));
worker.on("message", () => {
  setTimeout(() => {
    worker.terminate().then((code: number) => console.log("terminated", code));
  }, 50);
});
"#,
    )
    .expect("write entry");
    let output = compile(dir.path(), Some("bun"));
    let mut child = Command::new(&output)
        .current_dir(dir.path())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("run compiled binary");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while child.try_wait().expect("wait").is_none() {
        if std::time::Instant::now() > deadline {
            child.kill().ok();
            panic!("the worker was not terminated within 60 s");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let out = child.wait_with_output().expect("collect output");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "terminated 1\n");
}
