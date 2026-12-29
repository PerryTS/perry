//! A stack overflow at an array element store leaves the array unchanged.
//!
//! The stack check of a compiled body may stand in front of one of its calls
//! (`perry-codegen/src/expr/stack_guard.rs`), and the notes and the barrier of
//! an element store are calls. Which of them count is the runtime's effects
//! table's answer, and it differs per target. So the store makes every call
//! before its first write (kind note, barrier, layout note, slot, length), and
//! this test runs it with a table in which all of them may re-enter: the
//! runtime's own table with those rows changed.
//!
//! Each program recurses until the stack is full, with one store per level
//! into an array of its own, and catches the RangeError. A sweep over the
//! recursion's start depth moves the limit across every check of the storing
//! function. Afterwards no array may name an element it does not hold, hold
//! one past its length, or hold a pointer the collector does not know.
#![cfg(unix)]

#[path = "support/gc_stress.rs"]
mod gc_stress;

use std::path::{Path, PathBuf};
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

const PROGRAM: &str = r#"
declare const gc: () => void;
let pool: any[] = [];
let vals: any[] = [];
let depth = 0;
function run(): number {
  function put(a: ANY, i: number, v: any): void { STORE }
  function rec(st: { d: number }): any {
    depth = st.d;
    put(pool[st.d], INDEX, vals[st.d]);
    st.d++;
    return [rec(st)];
  }
  try { rec({ d: 0 }); } catch (e) { return e instanceof RangeError ? depth : -1; }
  return -2;
}
// Shifts the stack, so that the limit meets put()'s checks in some rounds.
function pad(k: number, o: any): any {
  if (k === 0) return run();
  const r: any = pad(k - 1, o);
  return r === o ? o : r;
}
function fresh(i: number): any { return { tag: "v" + i, n: i }; }
function full(): any { return [false, false, false, false]; }
function room(): any { const a: any[] = [false, false, false, false, false]; a.pop(); return a; }
const shared: any = [];
for (let i = 0; i < 400000; i++) { pool.push(shared); vals.push(true); }
const probe: any = {};
let bad = 0, stored = 0, junk: any = null;
for (let k = 0; k < 24; k++) {
  const from = pad(k, probe) - 6, to = from + 12;
  for (let i = from; i < to; i++) { pool[i] = MAKE; vals[i] = fresh(i); }
  pad(k, probe);
  for (let i = from; i < to; i++) vals[i] = true;
  gc();
  for (let i = 0; i < 100000; i++) junk = { tag: "j" + i, n: -1, prev: null };
  gc();
  for (let i = from; i < to; i++) {
    const a = pool[i];
    pool[i] = shared;
    const n = a.length;
    if (a[n] !== undefined) { bad++; console.log("past the end", k, n); }
    for (let j = 0; j < n; j++) {
      if (!(j in a)) { bad++; console.log("no element", k, j, "of", n); continue; }
      const v = a[j];
      if (v === false || v === true) continue;
      stored++;
      if (v === undefined || v.tag !== "v" + i || v.n !== i) { bad++; console.log("stale", k, j); }
    }
  }
}
console.log("bad", bad, "stored", stored > 0);
"#;

/// A runtime directory whose effects tables call every note and barrier of an
/// element store `Reenters`.
fn reentering_runtime(dir: &Path) -> PathBuf {
    let from = std::env::var_os("PERRY_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| perry_bin().parent().expect("target dir").to_path_buf());
    let to = dir.join("runtime");
    std::fs::create_dir_all(&to).expect("runtime dir");
    let mut changed = 0;
    for entry in std::fs::read_dir(&from).expect("read the runtime dir") {
        let path = entry.expect("entry").path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.starts_with("lib") {
            continue;
        }
        if !name.ends_with(".gc-effects") {
            if name.ends_with(".a") {
                std::os::unix::fs::symlink(&path, to.join(&name)).expect("link the archive");
            }
            continue;
        }
        let table: String = std::fs::read_to_string(&path)
            .expect("read the table")
            .lines()
            .map(|line| {
                let mut cols: Vec<&str> = line.split('\t').collect();
                let sym = cols[0];
                let bookkeeping = sym.starts_with("js_write_barrier")
                    || sym.starts_with("js_gc_note_slot_layout")
                    || sym.starts_with("js_array_note_numeric_write");
                if bookkeeping && cols.len() > 3 && cols[1] == "Leaf" {
                    cols[1] = "Reenters";
                    cols[2] = "yes";
                    cols[3] = "open";
                    changed += 1;
                }
                cols.join("\t") + "\n"
            })
            .collect();
        std::fs::write(to.join(&name), table).expect("write the table");
    }
    // A target whose own table already says `Reenters` has nothing to change.
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        assert!(changed > 0, "no note or barrier row in {}", from.display());
    }
    to
}

#[test]
fn an_overflow_at_an_element_store_leaves_the_array_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let runtime = reentering_runtime(dir.path());
    for (name, any, store, index, make) in [
        ("overwrite", "any", "a[i] = v;", "st.d & 3", "full()"),
        ("append_at_index", "any", "a[i] = v;", "4", "room()"),
        ("extend", "any[]", "a[4] = v;", "4", "room()"),
        ("append", "any[]", "a[a.length] = v;", "4", "room()"),
        ("push", "any[]", "a.push(v);", "4", "room()"),
    ] {
        let source = PROGRAM
            .replace("ANY", any)
            .replace("STORE", store)
            .replace("INDEX", index)
            .replace("MAKE", make);
        let ts = dir.path().join(format!("{name}.ts"));
        std::fs::write(&ts, source).expect("write the program");
        let exe = dir.path().join(name);
        let out = Command::new(perry_bin())
            .current_dir(dir.path())
            .arg("compile")
            .arg(&ts)
            .arg("-o")
            .arg(&exe)
            .arg("--no-cache")
            .env("PERRY_RUNTIME_DIR", &runtime)
            .output()
            .expect("run perry compile");
        assert!(
            out.status.success(),
            "{name}: compile failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        for stress in [false, true] {
            let out = Command::new(&exe)
                .current_dir(dir.path())
                .envs(gc_stress::ENV.into_iter().filter(|_| stress))
                .output()
                .expect("run the program");
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && stdout == "bad 0 stored true\n",
                "{name}, stress run {stress}: status {:?}\n{}\n{}",
                out.status,
                stdout.lines().take(20).collect::<Vec<_>>().join("\n"),
                String::from_utf8_lossy(&out.stderr),
            );
        }
    }
}
