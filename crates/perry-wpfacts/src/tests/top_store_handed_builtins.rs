//! A store into ⊤ (a parameter of a function handed to unknown code,
//! written under a computed key) writes a built-in object only once that
//! object was handed to unknown code (`SharedWrite::Handed`), or the global
//! object was (`Model::global_in_top`: unknown code then reaches every
//! built-in by name). Interpreted code holds the global object
//! (`Function('return this')()`), but a built-in object it hands back that
//! the program then writes is the program's design flaw (owner rule
//! 2026-11-29): with dynamic code that may run, a program store into ⊤
//! still writes no built-in object.
//! node: with nothing handed, `unknown.take` cannot reach `console`,
//! `String.prototype` or `Object`; each program below prints what the
//! model predicts.

use super::*;

const PRE: &str = r#"
    declare const k: number;
    class A { zz = 1; }
    class M { m(o: any) { return o.zz; } }
    class N { inner: any = new M(); }
    declare function hostValue(): any; const unknown: any = hostValue;
    unknown.take(function (arr: any, kk: any) { arr[kk] = 1; });
"#;

/// A built-in member lookup past the store into ⊤, the site it decides
/// (`key`) and the expression that hands the built-in object itself.
struct Case {
    what: &'static str,
    body: String,
    key: &'static str,
    hand: &'static str,
}

fn cases() -> Vec<Case> {
    // A key no intrinsic defines, looked up past `v`'s built-in chain:
    // `i.m` is proven while that key is not written.
    let inner = |other: &str| {
        format!(
            "const v: any = k > 1 ? new N() : {other}; const i = v.inner; if (i) console.log(i.m(new A()));"
        )
    };
    vec![
        Case {
            what: "console.warn",
            body: "const o: A = new A(); console.warn(o); console.log(o.zz);".into(),
            key: "zz",
            hand: "console",
        },
        Case {
            what: "String.prototype",
            body: inner("\"text\""),
            key: "m",
            hand: "String.prototype",
        },
        Case {
            what: "Object",
            body: inner("Object"),
            key: "m",
            hand: "Object",
        },
    ]
}

fn proven(pf: &ProgramFacts, key: &str) -> bool {
    let s: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    !s.is_empty()
        && s.iter()
            .all(|s| !s.top && matches!(s.verdict, Verdict::T0Mono | Verdict::T0Set))
}

fn check(cfg: Option<fn() -> FactsConfig>, before: &str, after: &str, want: bool) {
    for c in cases() {
        let src = format!("{PRE}{before}\n{}\n{after}", c.body);
        let pf = match &cfg {
            Some(cfg) => facts_with(&src, cfg()),
            None => facts(&src),
        };
        assert_eq!(
            proven(&pf, c.key),
            want,
            "{}: {src}\n{}",
            c.what,
            pf.dump_text()
        );
    }
}

/// Nothing handed: the store into ⊤ writes none of them. (Was: every
/// built-in object but the global one written, `console.warn` an unknown
/// method that `o` escaped to.)
#[test]
fn a_top_store_writes_no_builtin_object_nothing_handed() {
    check(None, "", "", true);
}

/// The object handed to unknown code before the lookup: P-N1 (owner 2026-11-23): a value the analysis does not model is never a
/// built-in prototype, a built-in constructor or the global object, so the
/// store into ⊤ (`arr[kk] = 1`) writes no built-in object, handed or not
/// (dynamic code that may run as well).
#[test]
fn a_builtin_object_handed_first_is_not_written_by_a_top_store() {
    for c in cases() {
        let hand = format!("unknown.take2({});", c.hand);
        let src = format!("{PRE}{hand}\n{}", c.body);
        let pf = facts(&src);
        // `Object` handed on keeps its members too (owner premise
        // 2026-11-19, rule R1): `v.inner` is exact on every arm.
        assert!(proven(&pf, c.key), "{}: {src}\n{}", c.what, pf.dump_text());
    }
}

/// Handed after the lookup was solved: P-N1 (owner 2026-11-23): a value the analysis does not model is never a
/// built-in prototype, a built-in constructor or the global object, so the
/// store into ⊤ (`arr[kk] = 1`) writes no built-in object, handed or not
/// (dynamic code that may run as well).
#[test]
fn a_builtin_object_handed_after_the_lookup_is_not_written_by_a_top_store() {
    for c in cases() {
        let hand = format!("unknown.take2({});", c.hand);
        let src = format!("{PRE}{}\n{hand}", c.body);
        let pf = facts(&src);
        // `Object` handed on keeps its members too (owner premise
        // 2026-11-19, rule R1): `v.inner` is exact on every arm.
        assert!(proven(&pf, c.key), "{}: {src}\n{}", c.what, pf.dump_text());
    }
}

/// The global object handed: P-N1 (owner 2026-11-23): a value the analysis does not model is never a
/// built-in prototype, a built-in constructor or the global object, so the
/// store into ⊤ (`arr[kk] = 1`) writes no built-in object, handed or not
/// (dynamic code that may run as well).
#[test]
fn the_global_object_handed_puts_no_builtin_in_reach_of_a_top_store() {
    check(None, "unknown.take2(globalThis);", "", true);
    check(None, "", "unknown.take2(globalThis);", true);
}

/// Dynamic code that may run holds the global object
/// (`interpreted_code_runs` sets `global_in_top`), but interpreted code is
/// never a reason to weaken a fact (owner rule 2026-11-29): a built-in
/// object it hands the program is no target of the program's store into ⊤.
/// Each source alone.
/// A direct eval is the control: it runs in the module's scope (ECMA-262
/// 19.2.1.1 PerformEval, the caller's environment; `js_eval_in_scope`), so
/// it reaches `o` and `v` themselves and keeps their fields open, with or
/// without the store into ⊤. `console.warn(o)` gives `o` to the subscribers
/// of a channel interpreted code can name, which is no store into ⊤
/// (`interpreted_code_subscribes_to_a_console_channel`).
#[test]
fn dynamic_code_puts_no_builtin_in_reach_of_a_top_store() {
    for (d, scope) in [
        ("new Function(process.argv[4])();", false),
        ("eval(process.argv[4]);", true),
        ("(0, eval)(process.argv[4]);", false),
    ] {
        for (before, after) in [(d, ""), ("", d)] {
            for c in cases() {
                let src = format!("{PRE}{before}\n{}\n{after}", c.body);
                let pf = facts_with(&src, interp_cfg());
                assert_eq!(
                    proven(&pf, c.key),
                    !scope && c.what != "console.warn",
                    "{}: {src}\n{}",
                    c.what,
                    pf.dump_text()
                );
            }
        }
    }
}

/// Interpreted code replaces no member of a builtin namespace (owner rule
/// 2026-11-29): with no store into ⊤, `console.warn(o)` calls the host's
/// `warn`. The call lowers onto the global sentinel; its member is
/// `console`'s, not the global object's key `warn` that interpreted code may
/// write (`PROGRAM_GLOBAL_KEY`). The channel `warn` publishes on is left out
/// (`heldpool` off): `interpreted_code_subscribes_to_a_console_channel`.
#[test]
fn interpreted_code_replaces_no_console_member() {
    let pre = PRE.replace("arr[kk] = 1;", "");
    let c = cases()
        .into_iter()
        .find(|c| c.what == "console.warn")
        .unwrap();
    for d in [
        "new Function(process.argv[4])();",
        "(0, eval)(process.argv[4]);",
    ] {
        let src = format!("{pre}{d}\n{}\n", c.body);
        let cfg = FactsConfig {
            sabotage: Some("heldpool".into()),
            ..interp_cfg()
        };
        let pf = facts_with(&src, cfg);
        assert!(proven(&pf, c.key), "{src}\n{}", pf.dump_text());
    }
}

/// `console.warn(o)` is a message on the channel `console.warn` (node
/// lib/internal/console/constructor.js): interpreted code may subscribe to it
/// (`process.getBuiltinModule("diagnostics_channel")`) and change `o`. node
/// prints `u` with such a subscriber that sets `o.zz` to `"u"`. Without
/// interpreted code, and with the rule off, `o` stays exact.
#[test]
fn interpreted_code_subscribes_to_a_console_channel() {
    let pre = PRE.replace("arr[kk] = 1;", "");
    let body = "const o: A = new A(); console.warn(o); console.log(o.zz);";
    let d = "new Function(process.argv[4])();";
    let exact =
        |dynamic: &str, cfg| proven(&facts_with(&format!("{pre}{dynamic}\n{body}\n"), cfg), "zz");
    assert!(!exact(d, interp_cfg()));
    assert!(exact("", interp_cfg()));
    let off = FactsConfig {
        sabotage: Some("heldpool".into()),
        ..interp_cfg()
    };
    assert!(exact(d, off));
}

/// Control: the interpreter linked, no dynamic code reached: nothing
/// hands the global object.
#[test]
fn a_linked_interpreter_without_dynamic_code_hands_nothing() {
    check(Some(interp_cfg), "", "", true);
}

/// `Function('return this')()` folds to the global object (HIR
/// `bare_builtins`): compiled code holds it, which hands nothing. Handed to
/// unknown code it is still no reason to open a built-in object: P-N1
/// (owner 2026-11-23, a value the analysis does not model is never the global
/// object or a built-in) and the 2026-11-29 rule, so the store into ⊤ writes
/// none.
#[test]
fn the_folded_global_object_is_handed_only_when_given() {
    check(None, "Function('return this')();", "", true);
    check(None, "unknown.take2(Function('return this')());", "", true);
}

/// A sloppy function unknown code calls with a nullish `this` sees the
/// global object (`sloppy_this`); handing that on hands the global object.
#[test]
fn a_sloppy_this_handed_on_puts_no_builtin_in_reach() {
    // P-N1 (owner 2026-11-23): a value the analysis does not model is never a
    // built-in prototype, a built-in constructor or the global object, so the
    // store into ⊤ (`arr[kk] = 1`) writes no built-in object, handed or not
    // (dynamic code that may run as well).
    check(
        None,
        "unknown.take3(function (this: any) { unknown.take2(this); });",
        "",
        true,
    );
}

/// Replacing many global constructors hands each intrinsic to unknown code;
/// past `PRECISE_HANDED_INTRINSICS` they join the escaped top, so the solve
/// still finishes (it never did with every one kept precise).
#[test]
fn many_intrinsics_handed_to_unknown_code_still_solve() {
    let src = r#"
export {};
const g: any = globalThis;
const families: [string, (C: any) => any][] = [
  ["EventTarget", (C) => new C()],
  ["Event", (C) => new C("e")],
  ["CustomEvent", (C) => new C("c", { detail: 1 })],
  ["AbortController", (C) => new C()],
  ["AbortSignal", (_C) => new g.AbortController().signal],
  ["DOMException", (C) => new C("d")],
  ["ReadableStream", (C) => new C()],
  ["WritableStream", (C) => new C()],
  ["TransformStream", (C) => new C()],
  ["Buffer", (C) => C.from("a")],
  ["Map", (C) => new C()],
  ["Set", (C) => new C()],
  ["Date", (C) => new C(0)],
  ["RegExp", (C) => new C("a")],
  ["ArrayBuffer", (C) => new C(4)],
  ["Uint8Array", (C) => new C(1)],
  ["Error", (C) => new C("e")],
  ["TypeError", (C) => new C("t")],
];
const rows: string[] = [];
for (const [name, make] of families) {
  const C = g[name];
  const before = make(C);
  g[name] = class Replacement {};
  const later = make(C);
  const row = [
    name,
    before instanceof C,
    later instanceof C,
    before instanceof g[name],
    later instanceof g[name],
    new g[name]() instanceof C,
  ].join(" ");
  g[name] = C;
  rows.push(row);
}
// A subclass of the original keeps answering against the original.
{
  const E = g.EventTarget;
  class Sub extends E {}
  g.EventTarget = class Replacement {};
  const s = new Sub();
  rows.push("subclass " + (s instanceof E) + " " + (s instanceof Sub) + " " + (s instanceof g.EventTarget));
  g.EventTarget = E;
}
for (const row of rows) console.log(row);
"#;
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        budget_secs: Some(60),
        ..Default::default()
    };
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!pf.stats.aborted, "the solve ran past its time budget");
}

fn solves_within_budget(src: &str) {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        budget_secs: Some(60),
        ..Default::default()
    };
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!pf.stats.aborted, "the solve ran past its time budget");
}

/// Patching `Function.prototype.bind` and binding through it hands the
/// builtin function set to unknown code over and over; the solve finishes.
#[test]
fn function_receiver_bind_shape_still_solves() {
    solves_within_budget(include_str!(
        "../../../../tests/parity/language/function/function-receiver-bind-shape.ts"
    ));
}

/// A replaced `Array.prototype[Symbol.iterator]` read through descriptors
/// and spread forms still solves.
#[test]
fn array_proto_iterator_replaced_still_solves() {
    solves_within_budget(include_str!(
        "../../../../tests/parity/language/array/array-proto-iterator-replaced.ts"
    ));
}
