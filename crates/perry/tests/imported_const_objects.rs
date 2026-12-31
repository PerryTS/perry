//! A `const` another module exports is that module's binding under another
//! name: reads of its object's fields and of its array's elements compile as
//! they do where it is declared, with no runtime helper. A binding whose value
//! the importer could see change, or see before it is initialized, keeps the
//! checked read, and every program prints what ECMA-262 requires.

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "support/gc_verify.rs"]
mod gc_verify;

fn clean(cmd: &mut Command) -> &mut Command {
    for (key, _) in std::env::vars() {
        if key.starts_with("PERRY_") || key == "NODE_OPTIONS" {
            cmd.env_remove(key);
        }
    }
    cmd
}

/// Compile `files` (the first is the entry) with `env`, run, and return the
/// saved IR directory and what it printed.
fn build(dir: &Path, files: &[(&str, &str)], env: &[(&str, &str)]) -> (PathBuf, String) {
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let (exe, ll) = (dir.join("main.out"), dir.join("ll"));
    std::fs::create_dir_all(&ll).unwrap();
    let mut compile = Command::new(env!("CARGO_BIN_EXE_perry"));
    let out = clean(&mut compile)
        .current_dir(dir)
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_SAVE_LL", &ll)
        .envs(env.iter().copied())
        .arg("compile")
        .arg(dir.join(files[0].0))
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("compile");
    assert!(
        out.status.success(),
        "compile failed\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut run = Command::new(&exe);
    let ran = clean(&mut run).envs(env.iter().copied()).output().unwrap();
    assert!(
        ran.status.success(),
        "run failed: {:?}\n{}",
        ran.status,
        String::from_utf8_lossy(&ran.stderr)
    );
    if env.contains(&gc_verify::COMPILE_ENV[0]) {
        gc_verify::assert_verified(&String::from_utf8_lossy(&ran.stderr), "moving GC");
    }
    let stdout = String::from_utf8_lossy(&ran.stdout).trim().to_string();
    (ll, stdout)
}

/// The program prints `expected` as built by default and with every consumed
/// fact checked at run time. Returns the entry module's IR.
fn check(files: &[(&str, &str)], expected: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let (_, out) = build(dir.path(), files, &[("PERRY_VERIFY_FACTS", "1")]);
    assert_eq!(out, expected, "with the facts checked");
    let dir = tempfile::tempdir().unwrap();
    let (ll, out) = build(dir.path(), files, &[]);
    assert_eq!(out, expected);
    std::fs::read_to_string(ll.join("main_ts.ll")).expect("saved IR")
}

/// The bodies of every version of the entry module's function `name`.
fn bodies<'a>(ir: &'a str, name: &str) -> Vec<&'a str> {
    let head = format!("@perry_fn_main_ts__{name}");
    let found: Vec<&str> = ir
        .match_indices("\ndefine ")
        .map(|(at, _)| &ir[at + 1..])
        .filter(|f| {
            let line = f.lines().next().unwrap_or_default();
            line.split_once(&head)
                .is_some_and(|(_, rest)| rest.starts_with(['(', '$']))
        })
        .map(|f| &f[..f.find("\n}\n").unwrap_or(f.len())])
        .collect();
    assert!(!found.is_empty(), "no function {name}");
    found
}

/// Runtime entries a generic property or element operation calls.
const GENERIC: [&str; 6] = [
    "@perry_probe_get",
    "@js_object_rest_",
    "@js_object_get_field",
    "@perry_probe_element",
    "@js_put_value_set",
    "@js_dynamic_",
];

fn assert_direct(ir: &str, name: &str) {
    for body in bodies(ir, name) {
        for entry in GENERIC {
            assert!(!body.contains(entry), "{name} calls {entry}:\n{body}");
        }
    }
}

/// The entry module reads a global of module `from`.
fn linked(ir: &str, from: &str) -> bool {
    ir.contains(&format!("@perry_global_{from}_ts__"))
}

#[test]
fn fields_and_elements_of_an_imported_const_are_direct_reads() {
    let files = [
        (
            "main.ts",
            r#"
import { GRID, TABLE } from "./map";
function cell(x: number, z: number): number {
  const i = Math.floor((x - GRID.x0) / GRID.cell);
  const j = Math.floor((z - GRID.z0) / GRID.cell);
  return TABLE[j * GRID.nx + i];
}
let sum = 0;
for (let k = 0; k < 600; k++) sum += cell((k % 6) * 0.5 - 1.5, (k % 4) * 0.5 - 2.5);
console.log(sum, GRID.nx, GRID.x0);
"#,
        ),
        (
            "map.ts",
            r#"
export const GRID = { x0: -1.5, z0: -2.5, cell: 0.5, nx: 6, nz: 4 };
export const TABLE: number[] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
  13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24];
"#,
        ),
    ];
    let ir = check(&files, "7500 6 -1.5");
    assert!(linked(&ir, "map"));
    assert_direct(&ir, "cell");
}

#[test]
fn every_way_to_name_the_const_reaches_it() {
    let files = [
        (
            "main.ts",
            r#"
import { P as Q, all, viaStar } from "./hub";
import d from "./origin";
import { P } from "./origin";
function read(): number { return Q.x + all.x + viaStar.x + d.x + P.y; }
console.log(read(), Q === P, all === P);
"#,
        ),
        (
            "hub.ts",
            r#"
import { P as mine } from "./origin";
export { P } from "./origin";
export { mine as all };
export * from "./star";
"#,
        ),
        ("star.ts", "export const viaStar = { x: 100, w: 1 };\n"),
        (
            "origin.ts",
            "export const P = { x: 1, y: 20 };\nconst D = { x: 1000, q: 'a' };\nexport default D;\n",
        ),
    ];
    let ir = check(&files, "1122 true true");
    assert!(linked(&ir, "origin") && linked(&ir, "star"));
    assert_direct(&ir, "read");
}

#[test]
fn stores_through_the_import_are_seen_by_the_exporter() {
    let files = [
        (
            "main.ts",
            r#"
import { state, show, Extra } from "./state";
function tick(dt: number): void { state.t = state.t + dt; state.n = state.n + 1; }
for (let i = 0; i < 4; i++) tick(0.25);
state.tag = "moved";
state.box = { v: 9 };
console.log(show());
(state as Extra).late = 5;
state.n = -0;
console.log(show(), Object.keys(state).join(), Object.is(state.n, -0));
delete (state as any).t;
console.log(state.t, "t" in state, state.n);
"#,
        ),
        (
            "state.ts",
            r#"
export interface Extra { late?: number }
export const state: { t: number, n: number, tag: string, box: { v: number } } =
  { t: 0, n: 0, tag: "start", box: { v: 1 } };
export function show(): string { return `${state.t} ${state.n} ${state.tag} ${state.box.v}`; }
"#,
        ),
    ];
    check(
        &files,
        "1 4 moved 9\n1 0 moved 9 t,n,tag,box,late true\nundefined false -0",
    );
}

#[test]
fn a_binding_that_changes_is_read_where_it_lives() {
    let files = [
        (
            "main.ts",
            r#"
import { live, swap, name, twice } from "./live";
function read(): number { return live.x; }
const before = read();
swap();
console.log(before, read(), name, twice(4));
"#,
        ),
        (
            "live.ts",
            r#"
export let live = { x: 1 };
export function swap(): void { live = { x: 2 }; }
export const name = "a name longer than a short string";
export const twice = (n: number): number => n * 2;
"#,
        ),
    ];
    let ir = check(&files, "1 2 a name longer than a short string 8");
    assert!(!linked(&ir, "live"), "a `let` is not one value");
}

/// `b` runs first and reads `A` before `a` has initialized it.
#[test]
fn a_const_in_an_import_cycle_keeps_its_dead_zone() {
    let files = [
        (
            "main.ts",
            r#"
import { A } from "./a";
import { early, late } from "./b";
console.log(early, late(), A.x);
"#,
        ),
        (
            "a.ts",
            "import { late } from \"./b\";\nexport const A = { x: 7 };\nexport const used = late;\n",
        ),
        (
            "b.ts",
            r#"
import { A } from "./a";
function peek(): string { try { return String(A.x); } catch (e) { return (e as Error).name; } }
export const early = peek();
export function late(): number { return A.x; }
"#,
        ),
    ];
    let ir = check(&files, "ReferenceError 7 7");
    assert!(!linked(&ir, "a"));
}

#[test]
fn a_module_loaded_at_its_own_time_is_not_linked() {
    let files = [
        (
            "main.ts",
            r#"
import { A, later } from "./a";
function read(): number { return A.x; }
const { B } = await later();
console.log(read(), B.y);
"#,
        ),
        (
            "a.ts",
            "export const A = { x: 3 };\nexport const later = () => import(\"./b\");\n",
        ),
        (
            "b.ts",
            "import { A } from \"./a\";\nexport const B = { y: A.x + 1 };\n",
        ),
    ];
    let ir = check(&files, "3 4");
    assert!(!linked(&ir, "a"));
}

/// The exporter roots and updates the global, so the importer's reads follow
/// an object the collector moves.
#[test]
fn a_collection_moves_the_object_under_both_names() {
    let files = [
        (
            "main.ts",
            r#"
import { node, list } from "./data";
function read(): number { return node.a + node.inner.b + list[2]; }
let sum = 0;
for (let i = 0; i < 400; i++) {
  const junk: { k: number, s: string }[] = [];
  for (let j = 0; j < 500; j++) junk.push({ k: j, s: `junk ${i} ${j}` });
  node.inner = { b: i };
  list[2] = junk[i].k;
  sum += read();
}
console.log(sum, node.inner.b, list.length);
"#,
        ),
        (
            "data.ts",
            r#"
export const node = { a: 1, inner: { b: 2 } };
export const list: number[] = [1, 2, 3];
"#,
        ),
    ];
    check(&files, "160000 399 3");
    let dir = tempfile::tempdir().unwrap();
    let moving = [
        ("PERRY_GC_INSTRUMENTS", "1"),
        ("PERRY_GC_FORCE_EVACUATE", "1"),
        ("PERRY_GC_VERIFY_EVACUATION", "1"),
        ("PERRY_GC_DIAG", "1"),
        ("PERRY_GC_PROTECT_FROMSPACE", "1"),
    ];
    assert_eq!(build(dir.path(), &files, &moving).1, "160000 399 3");
}

/// A large literal is built by a parse of its text.
#[test]
fn a_large_imported_table_is_read_directly() {
    let numbers: Vec<String> = (0..5000).map(|i| (i % 256).to_string()).collect();
    let table = format!("export const T: number[] = [{}];\n", numbers.join(", "));
    let files = [
        (
            "main.ts",
            r#"
import { T } from "./table";
function at(i: number): number { return T[i]; }
let sum = 0;
for (let i = 0; i < 5000; i++) sum += at(i);
console.log(sum, T.length);
"#,
        ),
        ("table.ts", table.as_str()),
    ];
    let sum: usize = (0..5000).map(|i| i % 256).sum();
    let ir = check(&files, &format!("{sum} 5000"));
    assert!(linked(&ir, "table"));
    assert_direct(&ir, "at");
}

/// Each worker evaluates the exporter for itself and has its own object.
#[test]
fn a_worker_reads_its_own_evaluation_of_the_exporter() {
    let files = [
        (
            "main.ts",
            r#"
import { Worker } from "worker_threads";
import { state } from "./state";
setTimeout(() => { console.log("TIMEOUT"); process.exit(2); }, 20000);
state.n = 5;
const w = new Worker(new URL("./child.ts", import.meta.url), { workerData: 1 });
w.on("message", (m: number) => {
  console.log(m, state.n);
  w.terminate().then(() => process.exit(0));
});
"#,
        ),
        (
            "child.ts",
            r#"
import { parentPort } from "worker_threads";
import { state } from "./state";
function bump(): number { state.n = state.n + 10; return state.n; }
parentPort!.postMessage(bump());
"#,
        ),
        ("state.ts", "export const state = { n: 1 };\n"),
    ];
    check(&files, "11 5");
}

/// The object belongs to the main thread's heap: a function a `perry/thread`
/// worker calls may not use it, and the worker closure may not name it.
#[test]
fn a_thread_does_not_use_the_exporters_object() {
    for (worker, refusal) in [
        (
            "cell(1)",
            "function `cell` uses imported file-level variable `TABLE`",
        ),
        (
            "GRID.nx + 1",
            "the closure passed to `spawn` uses imported file-level variable `GRID`",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let main = format!(
            r#"
import {{ spawn }} from "perry/thread";
import {{ GRID, TABLE }} from "./map";
function cell(i: number): number {{ let s = 0; for (let k = 0; k <= i; k++) s += TABLE[k]; return s; }}
console.log(await spawn((): number => {worker}), cell(1), GRID.nx);
"#
        );
        std::fs::write(dir.path().join("main.ts"), main).unwrap();
        std::fs::write(
            dir.path().join("map.ts"),
            "export const GRID = { nx: 10, nz: 2 };\nexport const TABLE: number[] = [1, 2, 3, 4];\n",
        )
        .unwrap();
        let out = clean(&mut Command::new(env!("CARGO_BIN_EXE_perry")))
            .current_dir(dir.path())
            .env("PERRY_NO_CACHE", "1")
            .args(["compile", "main.ts", "-o", "main.out"])
            .output()
            .expect("compile");
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{worker} compiled");
        assert!(text.contains(refusal), "{text}");
    }
}

/// A program with a worker still reads the import directly on the main thread.
#[test]
fn a_program_with_a_thread_reads_the_import_directly() {
    let files = [
        (
            "main.ts",
            r#"
import { spawn } from "perry/thread";
import { GRID } from "./map";
function twice(): number { return GRID.nx * 2; }
const r = await spawn((): number => 10 + 1);
console.log(r, twice());
"#,
        ),
        ("map.ts", "export const GRID = { nx: 10, nz: 2 };\n"),
    ];
    let dir = tempfile::tempdir().unwrap();
    let (ll, out) = build(dir.path(), &files, &[]);
    assert_eq!(out, "11 20");
    let ir = std::fs::read_to_string(ll.join("main_ts.ll")).expect("saved IR");
    assert!(linked(&ir, "map"));
    assert_direct(&ir, "twice");
}

/// An imported object whose methods are called and whose fields are read is
/// named by two parts of codegen: the importer declares its global once.
#[test]
fn an_imported_object_with_methods_is_declared_once() {
    let files = [
        (
            "main.ts",
            r#"
import { api, state } from "./api";
api.make = (n: number) => n + 1;
console.log(api.make(1), state.next(), state.n);
"#,
        ),
        (
            "api.ts",
            r#"
export const api: any = {};
api.make = (n: number) => n;
export const state = { n: 1, next() { return ++this.n; } };
"#,
        ),
    ];
    check(&files, "2 2 2");
}
