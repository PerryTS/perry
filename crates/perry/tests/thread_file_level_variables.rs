//! perry/thread workers and file-level variables, through calls.
//!
//! A function a worker calls may not write a file-level variable or use one
//! that holds a heap object: a compile error where the call is resolved
//! (`commands/compile/thread_reach.rs`), a TypeError on the worker otherwise
//! (`perry-codegen` `codegen/thread_guard.rs`).

#[path = "support/gc_stress.rs"]
mod gc_stress;

use std::path::PathBuf;
use std::process::{Command, Output};

const HEAD: &str = r#"
import { spawn, parallelMap, parallelFilter } from "perry/thread";
async function run(f: () => Promise<any>, main: () => any) {
  try { console.log("resolved " + String(await f())); }
  catch (e: any) { console.log("rejected " + (e instanceof TypeError) + " " + e.message); }
  console.log("main " + JSON.stringify(main()));
}
// A callee the compiler cannot resolve.
function any(f: any, i: number): any { return i > 5 ? parseInt : f; }
"#;

fn compile(source: &str, lib: Option<&str>) -> (tempfile::TempDir, PathBuf, Output) {
    compile_text(&format!("{HEAD}{source}"), lib)
}

fn compile_text(text: &str, lib: Option<&str>) -> (tempfile::TempDir, PathBuf, Output) {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    std::fs::write(&entry, text).unwrap();
    if let Some(lib) = lib {
        std::fs::write(dir.path().join("lib.ts"), lib).unwrap();
    }
    let exe = dir.path().join("main_bin");
    let out = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_perry")))
        .current_dir(dir.path())
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_KEEP_SYMBOLS", "1")
        .args(["compile", "--no-auto-optimize"])
        .arg(&entry)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run perry");
    (dir, exe, out)
}

fn refused(source: &str, lib: Option<&str>, parts: &[&str]) {
    let (_dir, _, out) = compile(source, lib);
    let text =
        String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "compiled, wanted {parts:?}\n{text}");
    for part in parts.iter().chain(&["SharedArrayBuffer", "Return values"]) {
        assert!(text.contains(part), "missing {part:?} in\n{text}");
    }
}

fn runs(source: &str, lib: Option<&str>, expected: &[&str]) {
    let (_dir, exe, out) = compile(source, lib);
    assert!(
        out.status.success(),
        "compile failed\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for evacuate in [false, true] {
        let mut cmd = Command::new(&exe);
        if evacuate {
            cmd.envs(gc_stress::ENV);
        }
        let run = cmd.output().expect("run program");
        let text = String::from_utf8_lossy(&run.stdout);
        assert!(
            run.status.success(),
            "{:?} evacuate={evacuate}\n{text}",
            run.status
        );
        for part in expected {
            assert!(
                text.contains(part),
                "missing {part:?} (evacuate={evacuate}) in\n{text}"
            );
        }
    }
}

// ── Resolved calls: compile errors ───────────────────────────────────────────

#[test]
fn named_function_writes() {
    refused(
        "let box: any = 1; function put() { let n = 0; for (let i = 0; i < 9; i++) n += i; box = { n }; return n; }
function outer() { let n = 0; for (let i = 0; i < 3; i++) { if (i > 5) continue; n += put(); } return n; }
run(() => spawn(() => outer()), () => box);",
        None,
        &[
            "function `put` writes file-level variable `box`",
            "spawn -> outer -> put",
            "The access is at main.ts:10; `box` is declared at main.ts:10",
        ],
    );
}

#[test]
fn named_function_updates_and_destructures() {
    refused(
        "let count = 1; function bump() { count++; return count; }
run(() => spawn(() => bump()), () => count);",
        None,
        &["writes file-level variable `count`"],
    );
    refused(
        "let a: any = 1, b: any = 2; function put() { [a, b] = [{ x: 3 }, { x: 4 }]; return 1; }
run(() => spawn(() => put()), () => [a, b]);",
        None,
        &["function `put` writes file-level variable `a`"],
    );
}

#[test]
fn named_function_reads_and_mutates_a_heap_object() {
    refused(
        "const cfg = { n: 7 }; function get() { return cfg.n; }
run(() => spawn(() => get()), () => cfg);",
        None,
        &["function `get` uses file-level variable `cfg`, which holds a heap object"],
    );
    refused(
        "const list: any[] = []; function add() { list.push({ w: 1 }); return list.length; }
console.log(parallelMap([1, 2, 3], (x: number) => add() + x).length);",
        None,
        &[
            "function `add` uses file-level variable `list`",
            "parallelMap -> add",
        ],
    );
}

#[test]
fn the_closure_itself() {
    refused(
        "const cfg = { n: 7 };
run(() => spawn(() =>
  cfg.n), () => cfg);",
        None,
        &[
            "the closure passed to `spawn` uses file-level variable `cfg`, which holds a heap object",
            "The access is at main.ts:12; `cfg` is declared at main.ts:10",
        ],
    );
    refused(
        "const cfg: any = any(1, 1); let n = 0;
run(() => spawn(() => cfg), () => cfg);",
        None,
        &["uses file-level variable `cfg`, which can hold a heap object"],
    );
    refused(
        "let n = 0;
console.log(parallelMap([1], (x: number) => { n += x; return x; }).length);",
        None,
        &[
            "the closure passed to `parallelMap` writes file-level variable `n`",
            "main.ts:11",
        ],
    );
}

#[test]
fn imported_function_writes() {
    refused(
        "import { setShared, shared } from './lib';
run(() => spawn(() => setShared()), () => shared);",
        Some(
            "export let shared: any = 0; export function setShared() { shared = { q: 1 }; return 1; }",
        ),
        &["function `setShared` writes file-level variable `shared`"],
    );
}

#[test]
fn imported_object_is_used() {
    refused(
        "import { cfg } from './lib'; function get() { return cfg.n; }
run(() => spawn(() => get()), () => cfg);",
        Some("export const cfg: any = { n: 1, list: [1, 2] }; cfg.n = 2;"),
        &["function `get` uses imported file-level variable `cfg`"],
    );
}

#[test]
fn methods_and_static_fields() {
    refused(
        "let n: any = 0; class C { go() { return this.deep(); } deep() { n = { q: 1 }; return 1; } }
run(() => spawn(() => new C().go()), () => n);",
        None,
        &["function `C.deep` writes file-level variable `n`", "spawn -> C.go -> C.deep"],
    );
    refused(
        "class C { static v: any = 1; static put() { C.v = { q: 1 }; return 1; } }
run(() => spawn(() => C.put()), () => C.v);",
        None,
        &["function `C.put` writes static field `C.v`"],
    );
}

#[test]
fn static_field_holding_an_object_is_used() {
    refused(
        "class C { static list: any = { n: 1 }; static get() { return C.list.n; } }
run(() => spawn(() => C.get()), () => C.list);",
        None,
        &["function `C.get` uses static field `C.list`, which holds a heap object"],
    );
}

#[test]
fn constructors_and_field_initializers() {
    refused(
        "let made: any = 0; class B { constructor() { made = { q: 1 }; } } class C extends B { v = 1; }
run(() => spawn(() => new C().v), () => made);",
        None,
        &["function `new B` writes file-level variable `made`"],
    );
    refused(
        "let n = 0; function next() { return ++n; } class C { id = next(); }
run(() => spawn(() => new C().id), () => n);",
        None,
        &[
            "function `next` writes file-level variable `n`",
            "spawn -> new C -> next",
        ],
    );
}

#[test]
fn a_local_instance_and_an_array_callback() {
    refused(
        "let sum = 0; class C { add(xs: number[]) { xs.forEach((x) => { sum += x; }); return 1; } }
run(() => spawn(() => { const c = new C(); return c.add([1, 2]); }), () => sum);",
        None,
        &["function `C.add` writes file-level variable `sum`"],
    );
}

/// A replaced method is not the declared one: no compile error, and no
/// refusal either when what runs touches nothing of the main thread.
#[test]
fn a_method_the_program_replaces_is_not_followed() {
    runs(
        "let n: any = 0; class C { m(): any { n = { q: 1 }; return 1; } }
run(() => spawn(() => { const c: any = new C(); c.m = () => 7; return c.m(); }), () => n);",
        None,
        &["resolved 7", "main 0"],
    );
}

#[test]
fn a_static_field_named_in_the_closure() {
    refused(
        "class C { static list: any = { n: 1 }; }
run(() => spawn(() => C.list.n), () => C.list);",
        None,
        &["the closure passed to `spawn` uses static field `C.list`"],
    );
}

/// The program may replace any method through a computed name.
#[test]
fn a_method_replaced_through_a_computed_name_is_not_followed() {
    runs(
        "let n: any = 0; class C { m(): any { n = { q: 1 }; return 1; } }
function patch(k: string) { (C.prototype as any)[k] = () => 7; }
run(() => spawn(() => { patch('m'); return new C().m(); }), () => n);",
        None,
        &["resolved 7", "main 0"],
    );
}

// ── Unresolved calls: a TypeError on the worker ──────────────────────────────

#[test]
fn unresolved_write_is_a_type_error() {
    runs(
        "let box: any = 5; function put() { box = { n: 2 }; return 1; }
run(() => spawn(() => any(put, 1)()), () => box);",
        None,
        &[
            "rejected true perry/thread: a worker cannot write file-level variable 'box'",
            "main 5",
        ],
    );
}

#[test]
fn unresolved_write_inside_try_is_caught_on_the_worker() {
    runs(
        "let box: any = 5; function put() { try { box = { n: 2 }; } catch (e: any) { return 'inner ' + e.name; } return 1; }
run(() => spawn(() => any(put, 1)()), () => box);",
        None,
        &["resolved inner TypeError", "main 5"],
    );
}

#[test]
fn unresolved_read_of_an_object_is_a_type_error() {
    runs(
        "const list: any[] = []; function add() { list.push({ w: 1 }); return list.length; }
run(() => spawn(() => any(add, 1)()), () => list);",
        None,
        &[
            "rejected true perry/thread: a worker cannot read the object or string held by file-level variable 'list'",
            "main []",
        ],
    );
}

/// The initializer may be a string, so the binding has a transfer plan; the
/// value it turns out to hold is an object.
#[test]
fn unresolved_read_of_a_computed_object_is_a_type_error() {
    runs(
        "function make(): any { return process.argv.length > 90 ? 'text' : { n: 1 }; }
const held: any = make(); function get() { return held.n; }
run(() => spawn(() => any(get, 1)()), () => held);",
        None,
        &["rejected true", "'held'", "main {\"n\":1}"],
    );
}

#[test]
fn unresolved_read_of_a_reassigned_string_is_a_type_error() {
    runs(
        "let s = 'first-string-on-the-heap'; function get() { return s; }
s = 'second-string-on-the-heap-' + process.argv.length;
run(() => spawn(() => any(get, 1)()), () => s);",
        None,
        &["rejected true", "'s'", "main \"second-string"],
    );
}

#[test]
fn unresolved_static_write_and_imported_reads() {
    runs(
        "class C { static v: any = 1; } function put() { C.v = { q: 1 }; return 1; }
run(() => spawn(() => any(put, 1)()), () => C.v);",
        None,
        &["rejected true", "write static field 'C.v'", "main 1"],
    );
    runs(
        "import * as L from './lib'; function get() { return L.grow(); }
run(() => spawn(() => any(get, 1)()), () => L.cfg);",
        Some(
            "export const cfg: any = { n: 1 }; const g: any = { f() { cfg.n = cfg.n + 1; return cfg.n; } }; export function grow() { return g.f(); }",
        ),
        &["rejected true", "main {\"n\":1}"],
    );
}

#[test]
fn a_worker_error_reaches_parallel_map_and_filter_callers() {
    runs(
        "let n: any = 0; function put() { n = { q: 1 }; return 1; }
const xs = Array.from({ length: 4000 }, (_, i) => i);
try { parallelMap(xs, (x: number) => any(put, 1)() + x); } catch (e: any) { console.log('map ' + (e instanceof TypeError)); }
try { parallelFilter(xs, (x: number) => any(put, 1)() > x); } catch (e: any) { console.log('filter ' + (e instanceof TypeError)); }
run(() => spawn(() => { throw new RangeError('own'); }), () => n);",
        None,
        &["map true", "filter true", "rejected false own", "main 0"],
    );
}

// ── Still allowed ────────────────────────────────────────────────────────────

#[test]
fn constants_functions_classes_and_shared_memory() {
    runs(
        "const N = 4, S = 'a string that is longer', B = 12345678901234567890n, T = true;
let later = 1; later = 5;
class K { v = 3; m() { return this.v + helper(); } static twice(x: number) { return x * 2; } }
function helper() { return later; }
const sab = new SharedArrayBuffer(8);
function bump() { Atomics.add(new Int32Array(sab), 0, 5); return 1; }
function all() { const own: any = { list: [1] }; own.list.push(2); return [N, S, B, T, own.list.length, new K().m(), K.twice(4), bump()].join('|'); }
run(async () => (await spawn(() => all())) + ' ' + (await spawn(() => any(all, 1)())), () => new Int32Array(sab)[0]);",
        None,
        &["resolved 4|a string that is longer|12345678901234567890|true|2|8|8|1 4|a string that is longer|12345678901234567890|true|2|8|8|1", "main 10"],
    );
}

/// The body of a file with a top-level await is a function that stores into
/// the file's variables; their one initialization counts as such.
#[test]
fn variables_of_a_file_with_a_top_level_await() {
    runs(
        "await null;
const N = 4, S = 'a ' + 'string', B = 12345678901234567890n;
let later = 1; later = 5;
const sab = new SharedArrayBuffer(4);
function all() { return [N, S, B, later].join('|'); }
await null;
const late = 'late ' + 'string';
await spawn(() => Atomics.add(new Int32Array(sab), 0, 3));
run(async () => (await spawn(() => all() + late)) + ' ' + (await spawn(() => any(all, 1)())), () => new Int32Array(sab)[0]);",
        None,
        &[
            "resolved 4|a string|12345678901234567890|5late string 4|a string|12345678901234567890|5",
            "main 3",
        ],
    );
    runs(
        "await null;
var unset: any; var sometimes: any;
if (process.argv.length > 90) sometimes = { n: 1 };
function get() { return String(unset) + (sometimes === undefined ? 10 : sometimes.n); }
run(() => spawn(() => get()), () => unset);",
        None,
        &["resolved undefined10"],
    );
    refused(
        "await null;
const list: any[] = [];
await spawn(() => list.push(1));",
        None,
        &["`list`"],
    );
    refused(
        "await null;
const list: any[] = [];
function add() { return list.push(1); }
await spawn(() => add());",
        None,
        &["function `add` uses file-level variable `list`"],
    );
    runs(
        "await null;
const list: any[] = []; function add() { list.push({ w: 1 }); return list.length; }
run(() => spawn(() => any(add, 1)()), () => list);",
        None,
        &["rejected true", "'list'", "main []"],
    );
}

// ── A program that also starts Workers ───────────────────────────────────────

/// There every agent has its own file-level variables, and a thread runs no
/// module code: it starts with copies.
#[test]
fn threads_beside_workers() {
    runs(
        "import { Worker } from 'node:worker_threads';
if (Date.now() < 0) new Worker('x');
const text = 'text ' + [1, 2].length; const seven = 7; let changed = 1; let flag = true;
changed = 5; const big = 12345678901234567890n; const memory = new SharedArrayBuffer(8);
const cfg = { n: 7 };
class Rates { static rate = 3; static table: any = { n: 1 }; }
function plain() { return [seven, changed, flag, text, String(big), Rates.rate, memory.byteLength].join(); }
function object() { return cfg.n; }
function table() { return Rates.table.n; }
function put() { changed = 9; return 1; }
function go() {
  run(() => spawn(() => any(plain, 1)()), () => changed);
  run(() => spawn(() => any(object, 1)()), () => cfg);
  run(() => spawn(() => any(table, 1)()), () => cfg);
  run(() => spawn(() => any(put, 1)()), () => changed);
}
go();",
        None,
        &[
            "resolved 7,5,true,text 2,12345678901234567890,3,8",
            "rejected true perry/thread: a worker cannot read the object or string held by \
             file-level variable 'cfg'",
            "held by static field 'Rates.table'",
            "a worker cannot write file-level variable 'changed'",
            "main 5",
        ],
    );
}

// ── Classes declared in a function ───────────────────────────────────────────

#[test]
fn a_class_takes_the_variables_it_captured() {
    runs(
        "function go() {
  const cfg = { n: 7, list: [1, 2, 3] }; let count = 1;
  class C { v: number; constructor() { this.v = cfg.list.length; }
    get() { return cfg.n + this.v; } add() { cfg.list.push(4); count++; return cfg.list.length + count; } }
  run(() => spawn(() => { const c = new C(); return c.get() + ' ' + c.add(); }),
    () => [cfg.list.length, count]);
  console.log(parallelMap([1, 2, 3, 4], (x: number) => new C().get() + x).join());
}
{ const o = { a: 5 }; class B { get() { return o.a; } } run(() => spawn(() => new B().get()), () => o); }
go();",
        None,
        &["resolved 10 6", "main [3,1]", "11,12,13,14", "resolved 5"],
    );
}

#[test]
fn a_class_evaluated_twice_refuses_them() {
    runs(
        "function make(n: number) { const cfg = { n }; return class { get() { return cfg.n; } }; }
function go() {
  const A = make(1), B = make(2);
  run(() => spawn(() => new A().get() + new B().get()), () => new A().get() + new B().get());
}
go();",
        None,
        &[
            "rejected true perry/thread: a worker cannot read a variable that a class captured",
            "The class was evaluated more than once",
            "main 3",
        ],
    );
}

#[test]
fn a_class_of_a_function_keeps_its_static_members() {
    runs(
        "async function main(n = 4) {
  class B { static b = n; static hi() { return 'hi' + n; } }
  class S extends B { static #p = n + 1; static o = { a: [1] }; static name = 'own';
    static get g() { return S.#p; } static #q() { return this.#p; } static q() { return this.#q(); }
    static s() { return super.hi(); } v = n; m() { return this.v + 1; } }
  await 0;
  run(() => spawn(() => { const i = new S();
    return [S.g, S.q(), S.o.a, S.b, S.hi(), S.s(), S.name, i.m(), i instanceof B, i.constructor === S].join(); }), () => S.g);
  const made = [1, 2].map((v) => { class K { static v = v; static k() { return this.v; } } return K; });
  run(() => spawn(() => made.map((K) => K.v + K.k()).join()), () => made.length);
  run(() => spawn(() => S), () => 0);
}
main();",
        None,
        &[
            "resolved 5,5,1,4,hi4,hi4,own,5,true,true",
            "resolved 2,4",
            "rejected true Cannot transfer a class that a function declares",
        ],
    );
}

#[test]
fn a_static_field_is_read_by_name() {
    runs(
        "class T { static z = 1; static s = 'text'; static o: any = { n: 1 }; static m() { return 2; } }
class U extends T {}
class V { static first = 1; static second = 2; static alpha = 3; }
function go() {
  const C: any = T, D: any = V;
  run(() => spawn(() => [C.z, C.s, C.m(), (U as any).z, Object.keys(D)].join()), () => T.z);
  run(() => spawn(() => { C.z = 5; return C.z; }), () => T.z);
  run(() => spawn(() => C), () => 0);
  run(() => spawn(() => C.o.n), () => T.o.n);
  console.log('ends');
}
go();",
        None,
        &[
            "resolved 1,text,2,1,first,second,alpha",
            "resolved 5",
            "held by static field 'T.o'",
            "ends",
        ],
    );
}

/// Every program makes classes, so the class code reaches the thread copy only
/// through a slot that a worker fills.
#[cfg(unix)]
#[test]
fn a_program_without_threads_does_not_carry_the_thread_copy() {
    let class = "class C { static s = { a: 1 }; }\nconst k: any = C;\nconsole.log(k['s'].a);\n";
    let threads = "run(() => spawn(() => 1), () => 1);\n";
    for (text, carries) in [
        (class.to_string(), false),
        (format!("{HEAD}{class}{threads}"), true),
    ] {
        let (_dir, exe, out) = compile_text(&text, None);
        assert!(
            out.status.success(),
            "compile failed\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let nm = Command::new("nm").arg(&exe).output().expect("run nm");
        assert!(nm.status.success());
        let symbols = String::from_utf8_lossy(&nm.stdout);
        assert_eq!(symbols.contains("clone_write"), carries, "{text}");
    }
}

#[test]
fn a_class_with_a_computed_member_of_a_function_is_refused() {
    runs(
        "function make(k: string) { return class { static z = 1; [k]() { return 1; } }; }
function go() { const A = make('a'), B = make('b');
  try { spawn(() => [A.z, B.z]); console.log('ran'); } catch (e: any) { console.log(e.message); } }
go();",
        None,
        &["Cannot transfer a class with a computed member name"],
    );
}

/// Never the member that the program replaced or deleted.
#[test]
fn a_class_of_a_function_that_was_changed_is_refused() {
    runs(
        "async function main(n = 4) {
  await 0;
  const make = () => { class K { static b = n; static a = 1; static m() { return 'old'; }
    static get g() { return 'old'; } p() { return 'old'; } get q() { return 'old'; } } return K as any; };
  const all = (K: any) => [K.m(), K.g, new K().p(), new K().q, Object.keys(K)].join();
  const first = make(); all(first);
  run(() => spawn(() => all(first) + ' first'), () => 0);
  const kept = make(); all(kept); kept.c = 2;
  run(() => spawn(() => all(kept)), () => 0);
  const changes: ((K: any) => void)[] = [
    (K) => { K.m = () => 'new'; }, (K) => { delete K.m; },
    (K) => { Object.defineProperty(K, 'g', { get: () => 'new' }); },
    (K) => { Object.defineProperty(K, 'hidden', { value: 1 }); },
    (K) => { K.prototype.p = () => 'new'; }, (K) => { K.prototype.more = 1; }, (K) => { delete K.prototype.p; },
    (K) => { Object.defineProperty(K.prototype, 'q', { get: () => 'new' }); },
    (K) => { K.prototype[Symbol.for('s')] = 1; }, (K) => { K[Symbol.iterator] = () => 'new'; },
    (K) => { K.prototype.p = make().prototype.q; },
  ];
  const key = 'k' + n, unique = Symbol('u');
  class Computed { [key]() { return 2; } plain() { return 3; } get [key + 'g']() { return 4; } [unique]() { return 5; } }
  run(() => spawn(() => { const c = new Computed() as any; return [c.plain(), c[key](), c[key + 'g']].join(); }), () => 0);
  class Changed { [key]() { return 2; } } (Changed.prototype as any)[key] = () => 9;
  class Added { [unique]() { return 2; } } (Added.prototype as any).more = () => 9;
  class Static { static [key]() { return 2; } }
  const it = Symbol.iterator, tag = Symbol.toStringTag;
  class Known { [Symbol.iterator]() { return ['it'][Symbol.iterator](); } get [Symbol.toStringTag]() { return 'tag'; } }
  run(() => spawn(() => [...new Known() as any, (new Known() as any)[Symbol.toStringTag]].join()), () => 0);
  class Method { [Symbol.iterator]() { return ['it'][it](); } } (Method.prototype as any)[it] = () => [99][it]();
  class Gone { [Symbol.iterator]() { return ['it'][it](); } } delete (Gone.prototype as any)[it];
  class Getter { get [Symbol.toStringTag]() { return 'tag'; } } Object.defineProperty(Getter.prototype, tag, { get: () => 'new' });
  let refused = 0;
  for (const change of [...changes, Changed, Added, Static, Method, Gone, Getter]) {
    const K = changes.includes(change as any) ? make() : change;
    if (K !== change) (change as any)(K);
    try { spawn(() => all(K)); console.log('ran ' + change); }
    catch (e: any) { if (e.message.includes('whose members were changed')) refused++; else console.log(e.message); }
  }
  console.log('refused ' + refused);
}
main();",
        None,
        &[
            "refused 17",
            "resolved 3,2,4",
            "resolved it,tag",
            "resolved old,old,old,old,b,a first",
            "resolved old,old,old,old,b,a,c",
        ],
    );
}

// ── The callback itself ──────────────────────────────────────────────────────

#[test]
fn callbacks_are_called_as_functions() {
    runs(
        "function add(this: any, a: number, b: number) { return a + b; }
function main(xs: number[]) {
for (const bad of [5, undefined, {}] as any[]) {
  try { parallelMap(xs, any(bad, 1)); console.log('ran'); }
  catch (e: any) { console.log('map ' + (e instanceof TypeError)); }
  try { spawn(any(bad, 1)); console.log('ran'); }
  catch (e: any) { console.log('spawn ' + (e instanceof TypeError)); }
}
}
const xs = Array.from({ length: 40 }, (_, i) => i);
const sum = (ys: number[]) => ys.reduce((a, b) => a + b, 0);
console.log('bound ' + sum(parallelMap(xs, any(add, 1).bind(null, 1))));
console.log('filter ' + parallelFilter(xs, ((x: number, y: number) => x > y).bind(null, 5) as any).join());
console.log('rest ' + parallelMap([1, 2], (...a: any[]) => a.length + ':' + a[0]).join());
console.log('missing ' + parallelMap([1, 2], ((x: number, y: any) => String(y)) as any).join());
console.log('builtin ' + parallelMap(['1', '2'] as any, any(Number, 1)).join());
main(xs);",
        None,
        &[
            "bound 820",
            "filter 0,1,2,3,4",
            "rest 1:1,1:2",
            "missing undefined,undefined",
            "builtin 1,2",
            "map true\nspawn true\nmap true\nspawn true\nmap true\nspawn true",
        ],
    );
}
