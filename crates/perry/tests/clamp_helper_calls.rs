//! A call of `clampU8` or `clampIdx` with integer arguments is two integer
//! compares, not a call. A pass that changes the three statements of such a
//! helper hides it from codegen, and no output shows it: only the IR does.

use std::process::Command;

const SOURCE: &str = r#"
function clampU8(v: number): number {
  if (v < 0) return 0;
  if (v > 255) return 255;
  return v | 0;
}
function clampIdx(v: number, lo: number, hi: number): number {
  if (v < lo) return lo;
  if (v > hi) return hi;
  return v;
}
export function run(n: number): number {
  const out = new Uint8Array(64);
  let acc = 0;
  for (let i = 0; i < n; i++) {
    const k = clampIdx((i | 0) - 3, 0, 60);
    out[k] = clampU8((i * 7) | 0);
    acc = (acc + out[k]) | 0;
  }
  return acc;
}
console.log(run(100));
"#;

#[test]
fn clamp_helpers_are_integer_compares_at_the_call() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("clamps.ts");
    std::fs::write(&entry, SOURCE).expect("write entry");
    let ll = dir.path().join("ll");
    std::fs::create_dir_all(&ll).expect("ll dir");
    let out = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(dir.path().join("clamps"))
        .args(["--no-cache", "--no-link"])
        .env("PERRY_SAVE_LL", &ll)
        .output()
        .expect("run perry compile");
    assert!(
        out.status.success(),
        "compile failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ir: String = std::fs::read_dir(&ll)
        .expect("read ll dir")
        .map(|e| std::fs::read_to_string(e.expect("entry").path()).expect("read .ll"))
        .collect();
    // The module's own entry points call the helpers; only `run` must not.
    let run: Vec<&str> = ir
        .split("\ndefine ")
        .filter(|f| {
            f.lines()
                .next()
                .is_some_and(|l| l.contains("clamps_ts__run"))
        })
        .filter_map(|f| f.split("\n}").next())
        .collect();
    assert!(!run.is_empty(), "no run() in:\n{ir}");
    let calls: Vec<&str> = run
        .iter()
        .flat_map(|f| f.lines())
        .filter(|l| l.contains("call ") && l.contains("__clamp"))
        .collect();
    assert!(calls.is_empty(), "clamp helpers are called: {calls:#?}");
}
