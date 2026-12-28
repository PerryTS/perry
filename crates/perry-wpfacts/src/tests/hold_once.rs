//! The realm hold is one fact of the whole program, not a moment of the
//! solve: once any unknown code exists it holds the realm (ECMA-262 9.3)
//! for every statement, the ones the solve visited first included. A solve
//! that flips `realm_held` midway keeps what its rules made before the
//! flip, so its result depends on the visiting order. The whole-program
//! solve that meets its first hold starts again with the realm held from
//! its seed (`Model::restart_on_hold`): the least fixpoint of the held rules.
//! Test: the same program with the unknown call first or last gives the
//! same model and the same verdicts. The call reads `items` and `m` after
//! their initialization in both places: placed before the `var`s run, it
//! would hand the unknown code their hoisted `undefined` (ECMA-262
//! 14.3.2), a different program, whose `items` binding holds `undefined`
//! beside the array (the for-of driver's `length` read, a site of its own
//! at the loop, then names the TypeError arm).
use super::*;

fn program(first: &str, last: &str) -> String {
    format!(
        r#"
class Box {{ v: any; constructor(v: any) {{ this.v = v; }} get(): any {{ return this.v; }} }}
var k: any = process.argv[2];
function go(xs: any, mm: any) {{ const g: any = (globalThis as any)[k]; g(xs, mm); }}
var items: any[] = [];
var m = new Map<any, any>();
{first}
function wrap(x: any): any {{ return new Box(x); }}
function deep(n: number, x: any): any {{ return n > 0 ? deep(n - 1, wrap(x)) : x; }}
for (let i = 0; i < 4; i++) items.push(deep(3, {{ i }}));
items.forEach((it) => m.set(it, it.get()));
m.forEach((v, kk) => {{ const e = new Error(String(v)); items.push(e); }});
const p = Promise.resolve(items).then((xs) => xs);
const w = new WeakMap<any, any>();
for (const it of items) w.set(it, wrap(it));
console.log(w.get(items[0]));
{last}
"#
    )
}

fn shape(pf: &ProgramFacts) -> (usize, Vec<String>) {
    let mut v: Vec<String> = pf
        .sites
        .iter()
        .map(|s| format!("{} {:?}", s.key, s.verdict))
        .collect();
    v.sort();
    (pf.stats.nodes, v)
}

#[test]
fn hold_first_or_last_same_model() {
    let early = facts(&program("go(items, m);", ""));
    let late = facts(&program("", "go(items, m);"));
    assert_eq!(shape(&early), shape(&late));
}

/// Control: the hold still happens (the unknown callee stays refused).
#[test]
fn late_hold_still_holds() {
    let pf = facts(&program("", "go(items, m);"));
    assert!(matches!(site(&pf, "()").verdict, Verdict::No(_)));
}

#[test]
fn interpreter_as_first_holder_requests_restart() {
    let mut m = crate::r#gen::Gen::new(vec![], false, false).m;
    m.restart_on_hold = true;
    m.interp_linked = true;
    crate::builtins::interpreted_code_runs(&mut m);
    assert!(m.hold_restart && m.aborted);
    assert!(!m.realm_held);
}

#[test]
fn seeded_realm_still_runs_interpreter_sinks() {
    let mut m = crate::r#gen::Gen::new(vec![], false, false).m;
    let r = m.reason("held from the seed");
    m.hold_realm(r);
    m.interp_linked = true;
    crate::builtins::interpreted_code_runs(&mut m);
    assert!(m.realm_held && m.interp_runs && m.global_in_top);
    assert!(m.sunk_nodes.contains(&m.thrown));
    assert!(!m.hold_restart && !m.aborted);
}

#[test]
fn activation_pass_holds_interpreted_realm_in_place() {
    let mut m = crate::r#gen::Gen::new(vec![], false, false).m;
    m.interp_linked = true;
    crate::builtins::interpreted_code_runs(&mut m);
    assert!(m.realm_held && !m.hold_restart && !m.aborted);
}

/// The callee of the last call is the Function constructor or an unknown
/// value. Unheld, the solve reads the constructor there and holds; held
/// from the seed, the constructor is unknown code's and beside the unknown
/// value it may be gone before the call reads it.
const CTOR_OR_UNKNOWN: &str = r#"
class P { x: number; constructor(x: number) { this.x = x; } }
function thr(o: any) { return o.x; }
(globalThis as any).thr = thr;
console.log(thr(new P(1)));
const u: any = (globalThis as any)[process.argv[2]];
const c: any = process.argv.length > 3 ? Function : u;
console.log(c("return globalThis.thr({ y: 5, x: 7 })")());
"#;

fn held_interp(order: crate::model::WlOrder, sabotage: Option<&str>) -> Option<String> {
    let cfg = FactsConfig {
        dynamic_code: Some("E14 test".into()),
        wl_order: Some(order),
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    facts_with(CTOR_OR_UNKNOWN, cfg).interp
}

fn orders() -> [crate::model::WlOrder; 4] {
    use crate::model::WlOrder::*;
    [Fifo, Lifo, Shuffle(1), Shuffle(2)]
}

/// R-HOLD-CAUSE: the solve that stopped at the hold had read the Function
/// constructor's call; the seeded solve starts with that site in force, in
/// every order, whether or not it reads the constructor there again.
#[test]
fn the_seeded_solve_keeps_the_site_that_held() {
    for order in orders() {
        let interp = held_interp(order, None);
        assert!(
            interp
                .as_deref()
                .is_some_and(|s| s.contains("Function(...)")),
            "{order:?}: {interp:?}"
        );
    }
}

/// R-SITE-TOKEN: held from the seed, the Function constructor stays listed
/// beside the unknown callee, so the seeded solve reads its call again in
/// every order (`holdcause`: without the site carried over).
#[test]
fn the_seeded_solve_reads_the_constructor_beside_an_unknown_callee() {
    for order in orders() {
        let interp = held_interp(order, Some("holdcause"));
        assert!(
            interp
                .as_deref()
                .is_some_and(|s| s.contains("Function(...)")),
            "{order:?}: {interp:?}"
        );
    }
}

/// The value of `c` is the native `native` or an unknown value; `use_` is
/// what the program does with it.
/// The unknown value must not be a global read by an unknown key: that may be
/// `Function` itself, and unknown code then states a site of its own, which
/// would stand for every row (the first reason stated is the one named).
fn beside_unknown(native: &str, use_: &str) -> String {
    format!(
        r#"
import vm from "node:vm";
class P {{ x: number; constructor(x: number) {{ this.x = x; }} }}
function thr(o: any) {{ return o.x; }}
(globalThis as any).thr = thr;
console.log(thr(new P(1)));
const u: any = JSON.parse(process.argv[2]);
const src: any = process.argv[4];
const c: any = process.argv.length > 3 ? {native} : u;
{use_}
"#
    )
}

/// R-SITE-TOKEN: beside an unknown value each spelling that runs the native
/// states its site, in every order and with nothing carried over from an
/// earlier solve (`holdcause,holdfirst`).
#[test]
fn every_call_of_a_source_text_native_beside_an_unknown_value_is_a_site() {
    let rows = [
        ("Function", "console.log(c(src));", "Function(...)"),
        ("Function", "console.log(new c(src));", "Function(...)"),
        (
            "Function",
            "console.log(c.call(null, src));",
            "Function(...)",
        ),
        (
            "Function",
            "console.log(c.apply(null, [src]));",
            "Function(...)",
        ),
        (
            "Function",
            "console.log(c.bind(null, src)());",
            "Function(...)",
        ),
        (
            "Function",
            "console.log(Reflect.construct(c, [src]));",
            "Function(...)",
        ),
        (
            "Function",
            "console.log(Reflect.apply(c, null, [src]));",
            "Function(...)",
        ),
        ("(0, eval)", "console.log(c(src));", "indirect eval"),
        (
            "(0, eval)",
            "console.log(c.call(null, src));",
            "indirect eval",
        ),
        ("vm.runInNewContext", "console.log(c(src, {}));", "node:vm"),
        (
            "vm.runInNewContext",
            "console.log(c.call(null, src, {}));",
            "node:vm",
        ),
        ("vm.Script", "console.log(new c(src));", "node:vm"),
        (
            "vm.Script",
            "console.log(Reflect.construct(c, [src]));",
            "node:vm",
        ),
    ];
    let mut bad = Vec::new();
    for (native, use_, want) in rows {
        for order in orders() {
            let cfg = FactsConfig {
                dynamic_code: Some("E14 test".into()),
                wl_order: Some(order),
                sabotage: Some("holdcause,holdfirst".into()),
                ..FactsConfig::default()
            };
            let interp = facts_with(&beside_unknown(native, use_), cfg).interp;
            if !interp.as_deref().is_some_and(|s| s.contains(want)) {
                bad.push(format!("{native} | {use_} | {order:?}: {interp:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// R-SITE-TOKEN: the native beside an unknown value changes no verdict. A
/// rule that took it as a value of its own (a parent class, a tested value, a
/// receiver) would hand it on without the unknown value.
#[test]
fn a_source_text_native_beside_an_unknown_value_changes_no_verdict() {
    let uses = [
        "class K extends c { y = 1; } const k: any = new K(src); console.log(k.y);",
        "if (typeof c === \"function\") { const d = c; console.log(d.name, d.length, d.prototype); }",
        "const p = new P(2); const r: any = c && c.prototype; console.log(r, p.x);",
        "const p: any = c instanceof P ? c : new P(3); console.log(p.x, Object.keys(c), String(c));",
        "const box: any = { f: c }; for (const k in box) console.log(box[k](src)); console.log(new P(4).x);",
    ];
    for use_ in uses {
        for order in orders() {
            let verdicts = |sabotage: &str| {
                let cfg = FactsConfig {
                    dynamic_code: Some("E14 test".into()),
                    wl_order: Some(order),
                    sabotage: Some(sabotage.into()),
                    ..FactsConfig::default()
                };
                shape(&facts_with(&beside_unknown("Function", use_), cfg)).1
            };
            assert_eq!(
                verdicts("holdfirst"),
                verdicts("holdfirst,sitetoken"),
                "{order:?} {use_}"
            );
        }
    }
}

fn interp_of(src: &str, sabotage: Option<&str>) -> Option<String> {
    let cfg = FactsConfig {
        dynamic_code: Some("E14 test".into()),
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    facts_with(src, cfg).interp
}

/// R-HOLD-FIRST: with the interpreter linked the held analysis is solved
/// first; the site ran in it, so it is the result (the same one the unheld
/// solve reaches after it stops at the site and starts again held).
#[test]
fn held_first_is_the_result_where_a_site_runs() {
    let on = held_interp(crate::model::WlOrder::Fifo, None);
    let off = held_interp(crate::model::WlOrder::Fifo, Some("holdfirst"));
    assert!(
        on.as_deref().is_some_and(|s| s.contains("Function(...)")),
        "{on:?}"
    );
    assert_eq!(on, off);
}

/// No site runs, held or not: the unheld analysis is the result, as without
/// the rule.
#[test]
fn held_first_gives_way_where_no_site_runs() {
    let src = r#"
class P { x: number; constructor(x: number) { this.x = x; } }
function thr(o: any) { return o.x; }
console.log(thr(new P(1)));
"#;
    let cfg = |sabotage: Option<&str>| FactsConfig {
        dynamic_code: Some("E14 test".into()),
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    let on = facts_with(src, cfg(None));
    let off = facts_with(src, cfg(Some("holdfirst")));
    assert_eq!(on.interp, None);
    assert_eq!(shape(&on), shape(&off));
    assert!(matches!(
        site(&on, "x").verdict,
        Verdict::T0Mono | Verdict::T0Set
    ));
}

/// A site that only a held realm could make live (the function is stored on
/// `Math` and the program never calls it): the held analysis meets no site
/// that runs, so the result is the unheld one, as without the rule
/// (`holdfirst`).
#[test]
fn held_first_keeps_no_site_only_a_held_realm_reaches() {
    let src = r#"
(Math as any).zzRun = function () { return new Function("return 1")(); };
console.log([1, 2].length);
"#;
    let on = interp_of(src, None);
    let off = interp_of(src, Some("holdfirst"));
    assert!(
        !on.as_deref().is_some_and(|s| s.contains("new Function")),
        "{on:?}"
    );
    assert_eq!(on, off);
}
