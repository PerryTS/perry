//! A `for...of` over numbers whose counter is a variable of the module.
//!
//! In a module that waits at the top level, what lives across the wait is
//! kept outside the stack, the counter of a `for...of` too. The copy of the
//! loop for packed numbers wrote its counter back to a stack slot that was
//! not there, and the compiler crashed.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn a_loop_over_numbers_in_a_module_that_waits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let output = dir.path().join("main_bin");
    std::fs::write(
        &entry,
        r#"
const m = new Map([[1, 2]]);
for (const _ of m.entries()) break;
for (const x of [1.5, 2, NaN]) { }
let sum = 0;
const seen: string[] = [];
for (const x of [1.5, 2, 4]) sum += x;
for (const x of [1, 2.5, -0]) seen.push(Object.is(x, -0) ? "-0" : String(x));
await 0;
for (const x of [10, 20.5]) sum += x;
for (const x of [1, "2", null, 3]) seen.push(String(x));
for (const x of [7, 8, 9]) { if (x === 8) break; sum += x; }
console.log(sum, seen.join());
"#,
    )
    .expect("write");
    let compile = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_perry")))
        .current_dir(dir.path())
        .args(["compile", "--no-cache"])
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .output()
        .expect("run perry");
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&output).output().expect("run program");
    assert!(run.status.success());
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        "45 1,2.5,-0,1,2,null,3"
    );
}
