//! EEFACTS1 (rule EE-ADD): `EventEmitter.prototype.on.call(x, type, f)`
//! runs node's `_addListener` on `x._events` (lib/events.js; perry-runtime
//! node_stream_event_emitter.rs): `events[type]` that is a list grows by its
//! own `push` / `unshift`, a function becomes the pair, `undefined` takes
//! the listener. Main kept the listener in the summary's internal cell only
//! (`event_emitter_method`), so a program Array kept in `_events` grew
//! unseen and ARRAY_LENGTHS folded its `length` (Node prints 3, perry 2).
//! An emitter's runtime-born `_events` (⊤) gets no step: no new ⊤.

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

/// The interval of binding `n`.
fn n_of(src: &str) -> Option<(i64, i64)> {
    let r = ranges(src);
    *r.get("n").unwrap_or_else(|| panic!("no binding n in {r:?}"))
}

/// Does the interval admit `v`? (`None`: unbounded.)
fn admits(r: Option<(i64, i64)>, v: i64) -> bool {
    r.is_none_or(|(lo, hi)| lo <= v && v <= hi)
}

fn stop_blocks(src: &str) -> Vec<String> {
    crate::topstop::capture_on();
    let _ = program(src);
    crate::topstop::take_captured()
}

const H: &str = "const { EventEmitter } = require(\"node:events\");\n\
                 const a = () => {}; const b = () => {}; const c = () => {};\n";

/// The repro: a list kept directly in `_events` grows by its own `push`.
#[test]
fn list_in_events_grows_by_push() {
    let src = format!(
        "{H}const arr1 = [a, b]; const m1: any = {{ s: arr1 }};\n\
         EventEmitter.prototype.on.call({{ _events: m1, _maxListeners: 0 }}, \"s\", c);\n\
         const n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 3), "{n:?}");
}

/// `_events` behind an accessor: the getter's map is the one that grows.
#[test]
fn list_behind_an_events_accessor_grows() {
    let src = format!(
        "{H}const arr1 = [a, b]; const m1: any = {{ s: arr1 }};\n\
         const x: any = {{ get _events() {{ return m1; }}, _maxListeners: 0 }};\n\
         EventEmitter.prototype.addListener.call(x, \"s\", c);\n\
         const n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 3), "{n:?}");
}

/// `prependListener`: the list's own `unshift`.
#[test]
fn prepend_unshifts_the_list() {
    let src = format!(
        "{H}const arr1 = [a, b]; const m1: any = {{ s: arr1 }};\n\
         EventEmitter.prototype.prependListener.call({{ _events: m1 }}, \"s\", c);\n\
         const n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 3), "{n:?}");
}

/// An existing function becomes the pair `[existing, listener]`, stored
/// under the event: the program calls the listener read off `m1.s[1]`.
#[test]
fn existing_function_becomes_the_pair() {
    let src = format!(
        "{H}const arr1 = [a];\n\
         const m1: any = {{ s: a }};\n\
         EventEmitter.prototype.on.call({{ _events: m1 }}, \"s\", () => {{ arr1.push(b); }});\n\
         m1.s[1]();\nconst n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// `undefined` under the event: `events[type] = listener` (the program then
/// calls what it reads there).
#[test]
fn absent_event_takes_the_listener() {
    let src = format!(
        "{H}const arr1 = [a];\n\
         const m1: any = {{}};\n\
         EventEmitter.prototype.on.call({{ _events: m1 }}, \"s\", () => {{ arr1.push(b); }});\n\
         m1.s();\nconst n = arr1.length;\nconsole.log(n);\n"
    );
    let n = n_of(&src);
    assert!(admits(n, 2), "{n:?}");
}

/// Control: an EventEmitter subclass (its `_events` is the EE-INIT record,
/// rule EE-CELL) and a native emitter take no step: no ⊤ comes from them.
/// The first ⊤ is the result of `new EventEmitter()` through the
/// destructured `require` binding (an unknown constructor; before EE-INIT
/// the subclass's bookkeeping seed came first). The listener still gets
/// the emitted Number and a program Array beside them keeps its folded
/// length.
#[test]
fn runtime_born_events_take_no_step() {
    let src = format!(
        "{H}class R {{ v: any; constructor(v: any) {{ this.v = v; }} }}\n\
         class E extends EventEmitter {{}}\n\
         const e = new E(); const ee = new EventEmitter();\n\
         const arr1 = [a, b];\n\
         e.on(\"s\", (v: any) => {{ console.log(new R(v).v); }}); ee.on(\"s\", c);\n\
         e.prependListener(\"s\", a); ee.once(\"s\", b);\n\
         e.emit(\"s\", 1); ee.emit(\"s\", 2);\n\
         const n = arr1.length;\nconsole.log(n);\n"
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
