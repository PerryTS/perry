//! A method call performs its Get and Call at any recursion depth
//! (ECMA-262 13.3.6). The generic dispatcher once stopped at 512 nested
//! calls and returned one shared empty object without reading or calling the
//! method, so a deep fused call through a Proxy (or any receiver that reaches
//! `js_native_call_method`) produced an object the program never created,
//! while the same call in prepared form returned the method's result.
//! Runaway recursion through the dispatcher still ends in a catchable
//! `RangeError` from the compiled body prologue.

use std::path::PathBuf;
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn compile_and_run(source: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let output = dir.path().join("main_bin");
    std::fs::write(&entry, source).expect("write entry");
    let compile = Command::new(perry_bin())
        .current_dir(dir.path())
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&output).output().expect("run compiled binary");
    assert!(
        run.status.success(),
        "compiled binary failed\nstatus: {:?}\nstdout:\n{}\nstderr:\n{}",
        run.status,
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8_lossy(&run.stdout).into_owned()
}

#[test]
fn deep_fused_proxy_calls_return_the_method_result() {
    let stdout = compile_and_run(
        r#"
class Box { v: any = 0; }
const seen = new Box();
let gets = 0;
let calls = 0;
const endA = { numberOrMarker: 17 };
const endB = { numberOrMarker: 23 };
function make(end: any): any {
  let self: any;
  self = new Proxy({ step(n: number): any {
    calls++;
    if (this !== self) return null;
    if (n === 0) return end;
    return self.step(n - 1);
  } }, { get(t: any, k: any, r: any) { gets++; return Reflect.get(t, k, r); } });
  return self;
}
const a = make(endA);
const b = make(endB);
const deepA = a.step(2000);
const deepB = b.step(2000);
seen.v = deepA.numberOrMarker;
console.log("a", deepA === endA, seen.v);
console.log("b", deepB === endB, deepB.numberOrMarker, deepA !== deepB);
console.log("counts", gets, calls);
"#,
    );
    assert_eq!(stdout, "a true 17\nb true 23 true\ncounts 4002 4002\n");
}

#[test]
fn feedback_dependent_fused_call_returns_the_method_result() {
    let stdout = compile_and_run(
        r#"
class Box { v: any = 17; }
const seen = new Box();
const ended = { numberOrMarker: 17 };
const obj = new Proxy({ step(n: number, x: any): any {
    if (n === 0) return ended;
    return walk(n - 1);
} }, {});
function walk(n: number): any {
    let x = seen.v;
    if (x === -1) return ended;
    return obj.step(n, x - 0);
}
const first = walk(550);
seen.v = first.numberOrMarker;
const again = walk(550);
console.log("first", first === ended, seen.v);
console.log("again", again === ended, again.numberOrMarker);
"#,
    );
    assert_eq!(stdout, "first true 17\nagain true 17\n");
}

#[test]
fn runaway_recursion_through_dispatch_throws_range_error() {
    let stdout = compile_and_run(
        r#"
const p: any = new Proxy({ step(n: number): any { return p.step(n + 1); } }, {});
let result = "none";
try {
  p.step(0);
  result = "returned";
} catch (e) {
  result = e instanceof RangeError ? "RangeError" : "other";
}
console.log(result);
console.log("after", p.step === p.step);
"#,
    );
    assert_eq!(stdout, "RangeError\nafter true\n");
}
