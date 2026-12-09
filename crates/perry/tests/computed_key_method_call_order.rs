//! A computed-key method call `recv[key](args)` (ECMA-262 13.3.2, 13.3.6.1,
//! 6.2.5.5 GetValue) evaluates the receiver and the key, throws for a nullish
//! receiver, performs ToPropertyKey once, reads the method, then evaluates the
//! arguments, and calls the method read with `this` = the receiver. A Proxy
//! local with a non-string key once lost `this` (a plain value call), and a
//! call whose arguments can observe the read once ran ToPropertyKey and the
//! [[Get]] after them for a key that is not a string.

use std::path::PathBuf;
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn compile_and_run(source: &str, facts: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let output = dir.path().join("main_bin");
    std::fs::write(&entry, source).expect("write entry");
    let compile = Command::new(perry_bin())
        .current_dir(dir.path())
        .env("PERRY_PROGRAM_FACTS", facts)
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

const SOURCE: &str = r#"
let log = "";
const t: any = {};
const key = { [Symbol.toPrimitive]() { log += "K"; return "m"; } };
const sym = Symbol("s");
const nk: any = 1.5;
function a() { log += "A"; return 0; }
function show(label: string, v: any) { console.log(label, v, log); log = ""; }
// A Proxy local: `this` is the Proxy for every key kind.
const p: any = new Proxy(t, { get(_t, _name, _r) { log += "G"; return function(this: any) { log += "C"; return this === p; }; } });
show("proxy-objkey", p[key as any]());
show("proxy-symkey", p[sym]());
show("proxy-numkey", p[nk]());
show("proxy-objkey-arg", p[key as any](a()));
show("proxy-symkey-arg", p[sym](a()));
show("proxy-numkey-arg", p[nk](a()));
// A Proxy reached through a field: same order.
const holder: any = { r: p };
const r = holder.r;
show("field-objkey-arg", r[key as any](a()));
show("field-symkey-arg", r[sym](a()));
show("field-numkey-arg", r[nk](a()));
// The method is read before an argument that replaces it.
const o: any = { [sym]() { log += "S0"; return this === o; } };
show("sym-reassign", o[sym]((o[sym] = function() { log += "S1"; return false; }, a())));
const fns: any[] = [function(this: any) { log += "F0"; return this === fns; }];
let i: any = 0;
show("idx-reassign", fns[i]((fns[0] = function() { log += "F1"; return false; }, a())));
const k2 = { toString() { log += "T"; return "m"; } };
const q: any = { m() { log += "M0"; return this === q; } };
show("objkey-reassign", q[k2 as any]((q.m = function() { log += "M1"; return false; }, a())));
// Abrupt completions stop the later steps.
let mode = 0;
const stop = { v: "stop" };
const k3 = { [Symbol.toPrimitive]() { log += "K"; if (mode === 1) throw stop; return "m"; } };
const rx: any = new Proxy({}, { get() { log += "G"; if (mode === 2) throw stop; if (mode === 3) return 7; return function(this: any) { log += "C"; return this === rx; }; } });
for (const m of [0, 1, 2, 3]) {
  mode = m;
  try { show("abrupt" + m, rx[k3 as any](a())); } catch (e) { show("abrupt" + m + " threw", e === stop ? "stop" : e instanceof TypeError); }
}
const nul: any = null;
try { nul[k3 as any](a()); } catch (e) { show("nullish", e instanceof TypeError); }
"#;

/// Node's output for `SOURCE`.
const EXPECTED: &str = "\
proxy-objkey true KGC\n\
proxy-symkey true GC\n\
proxy-numkey true GC\n\
proxy-objkey-arg true KGAC\n\
proxy-symkey-arg true GAC\n\
proxy-numkey-arg true GAC\n\
field-objkey-arg true KGAC\n\
field-symkey-arg true GAC\n\
field-numkey-arg true GAC\n\
sym-reassign true AS0\n\
idx-reassign true AF0\n\
objkey-reassign true TAM0\n\
abrupt0 true KGAC\n\
abrupt1 threw stop K\n\
abrupt2 threw stop KG\n\
abrupt3 threw true KGA\n\
nullish true \n\
";

#[test]
fn computed_key_calls_read_before_arguments_with_facts() {
    assert_eq!(compile_and_run(SOURCE, "1"), EXPECTED);
}

#[test]
fn computed_key_calls_read_before_arguments_without_facts() {
    assert_eq!(compile_and_run(SOURCE, "0"), EXPECTED);
}
