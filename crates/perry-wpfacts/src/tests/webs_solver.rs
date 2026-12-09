//! WEB1 P2: rule WEB wired into the walk (`gen/webs.rs`): what a read of a
//! split local sees, checked on solved facts. Each probe `const r = x;`
//! copies one read of `x` into a fresh binding whose facts are that read's.
//!
//! Precision tests fail with `PERRY_FACTS_WEBS=0`; each soundness test
//! (the read sees BOTH values) fails under its own
//! `PERRY_FACTS_WEBS_SABOTAGE=<kind>`.

use super::*;
use crate::model::prim;

fn facts_file(src: &str, file: &str) -> ProgramFacts {
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    let module = perry_parser::parse_typescript(src, file).expect("parses");
    let hir = foreign_code(perry_hir::lower_module(&module, "t", file).expect("lowers"));
    compute(&[(file.to_string(), &hir)], &cfg)
}

fn find_let(ss: &[perry_hir::Stmt], name: &str, out: &mut Vec<u32>) {
    for s in ss {
        if let perry_hir::Stmt::Let { id, name: n, .. } = s {
            if n == name {
                out.push(*id);
            }
        }
        crate::r#gen::webs::for_child_stmts(s, &mut |c| {
            find_let(std::slice::from_ref(c), name, out)
        });
    }
}

/// The facts of the one binding named `name` (in any function body).
fn probe(src: &str, file: &str, name: &str) -> crate::bindings::BindingFacts {
    let pf = facts_file(src, file);
    let module = perry_parser::parse_typescript(src, file).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", file).expect("lowers");
    let mut ids = Vec::new();
    for f in &hir.functions {
        find_let(&f.body, name, &mut ids);
    }
    assert_eq!(ids.len(), 1, "one binding {name}");
    let mb = pf.bindings_for(file).expect("module bindings");
    mb.locals
        .iter()
        .find(|(l, _)| *l == ids[0])
        .unwrap_or_else(|| panic!("binding {name}"))
        .1
        .clone()
}

fn prims(src: &str, name: &str) -> u16 {
    probe(src, "t.ts", name).prims
}

#[track_caller]
fn sees(src: &str, name: &str, want: u16) {
    let p = prims(src, name);
    assert_eq!(
        p & want,
        want,
        "{name} misses a value: prims {}",
        prim::name(p)
    );
}

#[track_caller]
fn sees_only(src: &str, name: &str, want: u16, not: u16) {
    let p = prims(src, name);
    assert_eq!(
        p & want,
        want,
        "{name} misses a value: prims {}",
        prim::name(p)
    );
    assert_eq!(
        p & not,
        0,
        "{name} sees another web's value: prims {}",
        prim::name(p)
    );
}

const TAIL: &str = "void (x = null); const z = x; sink(z);";
const HEAD: &str = "function sink(v: any) { console.log(v); }\ndeclare function g(): void;\n";

// ── precision (fail with PERRY_FACTS_WEBS=0) ──────────────────────────

/// The RDS shape: `var i` holds a row, then is a counter; the counter's
/// reads see Numbers only.
#[test]
fn web_reuse_row_then_counter() {
    let src = format!(
        "{HEAD}function f(rows: any[], n: number) {{
           var i: any = rows[0];
           if (n > 1) {{ const r = i; sink(r); }}
           for (i = 0; i < n; i++) {{ const c = i; sink(c); }}
         }}
         f(['a', 'b'], 2);"
    );
    sees_only(&src, "c", prim::NUM, prim::STR);
    sees_only(&src, "r", prim::STR, prim::NUM);
}

/// A loop back edge keeps one web; a later reuse after the loop is another.
#[test]
fn web_loop_then_reuse() {
    let src = format!(
        "{HEAD}function f(n: number) {{
           let x: any = 0;
           while (x < n) void (x = x + 1);
           void (x = 'done');
           const r = x; sink(r);
         }}
         f(3);"
    );
    sees_only(&src, "r", prim::STR, prim::NUM);
}

/// Parameter reuse (renderElement shape): after `t = t.type` a read sees
/// the new value, not the argument; the argument's own web (`t.n`, the
/// read after the `if`) is another one.
#[test]
fn web_param_reuse() {
    let src = format!(
        "{HEAD}function f(t: any, c: boolean) {{
           if (c) {{ void (t = t.n); const r = t; sink(r); return; }}
           sink(t);
         }}
         f({{ n: 1 }}, true); f('s', false);"
    );
    sees_only(&src, "r", prim::NUM, prim::STR);
}

// ── soundness, one per transfer kind (fail under the sabotage) ────────

#[test]
fn web_catch_sees_every_try_write() {
    let src = format!(
        "{HEAD}function f() {{
           let x: any; void (x = 1);
           try {{ void (x = 's'); g(); void (x = true); }} catch (e) {{ const r = x; sink(r); }}
           {TAIL}
         }}
         f();"
    );
    sees(&src, "r", prim::NUM | prim::STR);
}

#[test]
fn web_finally_sees_every_try_write() {
    let src = format!(
        "{HEAD}function f() {{
           let x: any; void (x = 1);
           try {{ void (x = 's'); g(); void (x = true); }} finally {{ const r = x; sink(r); }}
           {TAIL}
         }}
         f();"
    );
    sees(&src, "r", prim::NUM | prim::STR | prim::TRUE);
}

#[test]
fn web_labeled_continue() {
    let src = format!(
        "{HEAD}function f(n: number) {{
           let x: any; void (x = 1);
           outer: for (let i = 0; i < n; i++) {{
             for (let j = 0; j < n; j++) {{ void (x = 's'); continue outer; }}
           }}
           const r = x; sink(r);
           {TAIL}
         }}
         f(2);"
    );
    sees(&src, "r", prim::NUM | prim::STR);
}

#[test]
fn web_switch_fallthrough() {
    let src = format!(
        "{HEAD}function f(k: number) {{
           let x: any; void (x = 1);
           switch (k) {{ case 0: void (x = 's'); case 1: {{ const r = x; sink(r); break; }} }}
           {TAIL}
         }}
         f(0); f(1);"
    );
    sees(&src, "r", prim::NUM | prim::STR);
}

#[test]
fn web_conditional_def() {
    let src = format!(
        "{HEAD}function f(c: boolean) {{
           let x: any; void (x = 1);
           void (c && (x = 's'));
           const r = x; sink(r);
           {TAIL}
         }}
         f(true); f(false);"
    );
    sees(&src, "r", prim::NUM | prim::STR);
}

#[test]
fn web_loop_back_edge() {
    let src = format!(
        "{HEAD}function f(n: number) {{
           let x: any; void (x = 1);
           for (let k = 0; k < n; k++) {{ const r = x; sink(r); void (x = 's'); }}
           {TAIL}
         }}
         f(2);"
    );
    sees(&src, "r", prim::NUM | prim::STR);
}

#[test]
fn web_may_region() {
    let src = format!(
        "{HEAD}function f(o: any) {{
           let x: any; void (x = 1);
           void ((x = 's') in o);
           const r = x; sink(r);
           {TAIL}
         }}
         f(null); f({{ m(v: any) {{ return v; }} }});"
    );
    sees(&src, "r", prim::NUM | prim::STR);
}

/// E1: a closure that writes the local: it is not split.
#[test]
fn web_closure_writer_excluded() {
    let src = format!(
        "{HEAD}function f() {{
           let x: any; void (x = 1);
           const w = () => {{ x = 's'; }};
           w();
           const r = x; sink(r);
           {TAIL}
         }}
         f();"
    );
    sees(&src, "r", prim::NUM | prim::STR);
}

/// E4: a sloppy mapped `arguments` writes the parameter.
#[test]
fn web_mapped_arguments_excluded() {
    let src = "function sink(v) { console.log(v); }
       function f(a) { void (a = 1); arguments[0] = 's'; const r = a; sink(r); a = null; const z = a; sink(z); }
       f(true);";
    let p = probe(src, "t.js", "r").prims;
    assert_eq!(
        p & (prim::NUM | prim::STR),
        prim::NUM | prim::STR,
        "prims {}",
        prim::name(p)
    );
}

// ── the react-dom-server fixtures ─────────────────────────────────────

const PROBE_FN: &str = "\nfunction probe(v) { const pr = v; sink(pr); return v; }\nfunction sink(v) { console.log(v); }\n";

/// renderElement: the `type` read at `newProps.call(type)` (RDS legacy
/// production 4490) sees only `type = props.children`, not the `type`
/// argument.
#[test]
fn rds_render_element_type_read() {
    let src = include_str!("webs_fixtures/rds_render_element.js");
    let at = "newProps = newProps.call(type)";
    assert_eq!(src.matches(at).count(), 1);
    let src = src.replace(at, "newProps = newProps.call(probe(type))");
    let src = format!(
        "{src}{PROBE_FN}var REACT_SUSPENSE_LIST_TYPE = 1;\n\
         renderElement({{}}, {{ keyPath: null }}, null, 'div', {{ children: 7, revealOrder: 'forwards' }}, null);\n"
    );
    let p = probe(&src, "t.js", "pr");
    assert_eq!(
        p.prims & prim::STR,
        0,
        "the argument reaches: prims {}",
        prim::name(p.prims)
    );
}

/// getIteratorFn: after `maybeIterable = …` the read sees the method the
/// reads found, not the argument object (a class instance here, so that
/// its class id shows whether it reaches).
#[test]
fn rds_get_iterator_fn_read() {
    let src = include_str!("webs_fixtures/rds_get_iterator_fn.js");
    let at = "? maybeIterable : null";
    assert_eq!(src.matches(at).count(), 1);
    let src = src.replace(at, "? probe(maybeIterable) : null");
    let src = format!(
        "var MAYBE_ITERATOR_SYMBOL = Symbol.iterator;\n{src}{PROBE_FN}\
         class Box {{ constructor() {{ this.n = 1; }} }}\n\
         getIteratorFn(new Box());\n"
    );
    let p = probe(&src, "t.js", "pr");
    assert!(
        p.class_ids.is_empty(),
        "the argument object reaches: classes {:?}",
        p.class_ids
    );
}

/// renderSuspenseListRows: `i` is a row index, then (`i = rows[n]`) a
/// row; the `rows[i]` key reads see Numbers only.
#[test]
fn rds_suspense_list_rows_index_read() {
    let src = include_str!("webs_fixtures/rds_suspense_list_rows.js");
    // The counter loop `for (i = keyPath - 1; 0 <= i; i--) { node = rows[i]; … }`
    // (the second `node = rows[i];`; the first is a `var` declarator).
    let at = "node = rows[i];";
    assert_eq!(src.matches(at).count(), 2, "two `{at}`");
    let cut = src.rfind(at).unwrap();
    let src = format!(
        "{}node = rows[probe(i)];{}",
        &src[..cut],
        &src[cut + at.len()..]
    );
    let src = format!(
        "{src}{PROBE_FN}\
         renderSuspenseListRows({{}}, {{ replay: {{ slots: {{}} }}, keyPath: null }}, null, ['r0', 'r1'], 'forwards');\n\
         renderSuspenseListRows({{}}, {{ replay: null, blockedSegment: {{ children: [], chunks: [] }}, keyPath: null }}, null, ['r0', 'r1'], 'backwards');\n"
    );
    let p = probe(&src, "t.js", "pr");
    assert_eq!(
        p.prims & prim::STR,
        0,
        "a row reaches the index: prims {}",
        prim::name(p.prims)
    );
}
