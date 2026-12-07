//! EEFACTS2: node's EventEmitter steps on a program `_events` beyond the
//! registration (rule EE-ADD, `tests/eefacts1.rs`), as perry-runtime runs
//! them (node_stream_event_emitter.rs; Node v26.12.1 lib/events.js):
//! EE-EMIT (`emit` calls what `events[type]` holds), EE-LIST (`listeners`,
//! `rawListeners`), EE-COUNT (`listenerCount` reads), EE-REMOVE
//! (`removeListener` deletes or splices), EE-ONCE (the once wrapper with
//! its own `listener`, whose call removes it and calls the listener) and
//! EE-NEW (a primitive `_events` is replaced by a fresh map). Each step
//! test is red without its step; the control keeps an EventEmitter
//! subclass's runtime-born `_events` free of steps and of new ⊤.

use super::*;
use std::collections::HashMap;

fn program(src: &str) -> ProgramFacts {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// `name -> int_range` of every top-level `const` of `t.ts`.
fn ranges(src: &str) -> HashMap<String, Option<(i64, i64)>> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    let text = format!("{hir:?}");
    let mut names: HashMap<u32, String> = HashMap::new();
    let mut rest = text.as_str();
    while let Some(i) = rest.find("Let { id: ") {
        rest = &rest[i + "Let { id: ".len()..];
        let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let (Ok(id), Some(j)) = (num.parse::<u32>(), rest.find("name: \"")) {
            let name: String = rest[j + 7..].chars().take_while(|c| *c != '"').collect();
            names.entry(id).or_insert(name);
        }
    }
    let mut out = HashMap::new();
    for (id, b) in &mb.locals {
        if let Some(name) = names.get(id) {
            out.entry(name.clone()).or_insert(b.int_range);
        }
    }
    out
}

fn n_of(src: &str) -> Option<(i64, i64)> {
    let r = ranges(src);
    *r.get("n").unwrap_or_else(|| panic!("no binding n in {r:?}"))
}

fn admits(r: Option<(i64, i64)>, v: i64) -> bool {
    r.is_none_or(|(lo, hi)| lo <= v && v <= hi)
}

fn stop_blocks(src: &str) -> Vec<String> {
    crate::topstop::capture_on();
    let _ = program(src);
    crate::topstop::take_captured()
}

/// `hit()` grows `arr1` to 2: the listener ran exactly when `n` admits 2.
const H: &str = "const { EventEmitter } = require(\"node:events\");\n\
                 const a = () => {}; const b = () => {};\n\
                 const arr1 = [a]; const hit = () => { arr1.push(b); };\n";

/// EE-EMIT: `emit` calls the function `events[type]` holds.
#[test]
fn emit_calls_the_program_function() {
    let src = format!(
        "{H}EventEmitter.prototype.emit.call({{ _events: {{ s: hit }} }}, \"s\");\n\
         const n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// EE-EMIT: `emit` calls each entry of the list `events[type]` holds.
#[test]
fn emit_calls_each_listed_listener() {
    let src = format!(
        "{H}EventEmitter.prototype.emit.call({{ _events: {{ s: [a, hit] }} }}, \"s\");\n\
         const n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// EE-EMIT: the listener's `this` is the emitter.
#[test]
fn emit_listener_runs_on_the_emitter() {
    let src = format!(
        "{H}const x: any = {{ _events: {{ s: function (this: any) {{ this.go(); }} }}, go: hit }};\n\
         EventEmitter.prototype.emit.call(x, \"s\");\n\
         const n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// EE-LIST: `listeners` returns the program's entries.
#[test]
fn listeners_hold_the_program_entries() {
    let src = format!(
        "{H}const l = EventEmitter.prototype.listeners.call({{ _events: {{ s: [a, hit] }} }}, \"s\");\n\
         l[1]();\nconst n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// EE-ONCE + EE-LIST: `rawListeners` holds the once wrapper, whose own
/// `listener` is the original.
#[test]
fn raw_listeners_hold_the_once_wrapper() {
    let src = format!(
        "{H}const x: any = {{ _events: {{}} }};\n\
         EventEmitter.prototype.once.call(x, \"s\", hit);\n\
         const w = EventEmitter.prototype.rawListeners.call(x, \"s\")[0];\n\
         w.listener();\nconst n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// EE-ONCE: calling the wrapper runs `target.removeListener(type, wrapper)`
/// (the emitter's own method).
#[test]
fn once_wrapper_call_removes_through_the_emitter() {
    let src = format!(
        "{H}const x: any = {{ _events: {{}}, removeListener: hit }};\n\
         EventEmitter.prototype.once.call(x, \"s\", a);\n\
         EventEmitter.prototype.emit.call(x, \"s\");\n\
         const n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// EE-COUNT: `listenerCount` reads `_events` (an accessor runs).
#[test]
fn listener_count_reads_events() {
    let src = format!(
        "{H}const x: any = {{ get _events() {{ hit(); return {{}}; }} }};\n\
         EventEmitter.prototype.listenerCount.call(x, \"s\");\n\
         const n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// EE-REMOVE: a listed listener is spliced out of the program's list.
#[test]
fn remove_splices_the_list() {
    let src = format!(
        "{H}const l2 = [a, b, hit];\n\
         EventEmitter.prototype.removeListener.call({{ _events: {{ s: l2 }}, _eventsCount: 1 }}, \"s\", b);\n\
         const n = l2.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// EE-NEW: registration on an object without `_events` makes the map
/// there; the program reads its listener back.
#[test]
fn registration_makes_the_events_map() {
    let src = format!(
        "{H}const x: any = {{}};\n\
         EventEmitter.prototype.on.call(x, \"s\", hit);\n\
         x._events.s();\nconst n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// Control: an EventEmitter subclass (its `_events` is the EE-INIT record,
/// rule EE-CELL) and a native emitter take no step of this file: no ⊤
/// comes from them. The first ⊤ is the result of `new EventEmitter()`
/// through the destructured `require` binding (an unknown constructor;
/// before EE-INIT the subclass's bookkeeping seed came first); once,
/// listeners, rawListeners, listenerCount, removeListener and emit all run.
#[test]
fn runtime_born_events_take_no_step() {
    let src = format!(
        "{H}class R {{ v: any; constructor(v: any) {{ this.v = v; }} }}\n\
         class E extends EventEmitter {{}}\n\
         const e = new E(); const ee = new EventEmitter();\n\
         const arr2 = [a, b];\n\
         e.on(\"s\", (v: any) => {{ console.log(new R(v).v); }}); ee.once(\"s\", a);\n\
         e.once(\"s\", b); e.listeners(\"s\"); ee.rawListeners(\"s\"); e.listenerCount(\"s\");\n\
         e.removeListener(\"s\", b); ee.off(\"s\", a);\n\
         e.emit(\"s\", 1); ee.emit(\"s\", 2); e.emit(\"error\", 3);\n\
         const n = arr2.length;\nconsole.log(n);\n"
    );
    assert_eq!(n_of(&src), Some((2, 2)));
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(!v.top && v.prims == crate::model::prim::NUM, "{}", v.desc());
    let stops = stop_blocks(&src);
    assert!(
        stops.len() == 1
            && stops[0].contains("rule:    result: argument of unknown constructor EventEmitter"),
        "{stops:#?}"
    );
}
