//! Rule R-TOP-ARM (owner 2026-12-08 R-TOP-CALLEE, applied at every call
//! path; SKD11 note; ECMA-262 7.3.14 Call, 10.2.1 [[Call]], 7.3.15
//! Construct): one call invokes one function value. At a call whose callee
//! holds ⊤ the call is the ⊤ arm: the arguments and the receiver escape as
//! writers, the result and the throws are ⊤. A builtin beside ⊤ (namespace
//! value, named native, family summary, builtin prototype) gets no native
//! model at that call, so its builtin-prototype writes go (P-N1: the ⊤ arm
//! writes none) and `%Function%` beside ⊤ starts no interpreted code. The
//! callee holds ⊤ when its node holds ⊤ (Call, CallThis, New, BuiltinCallee
//! apply, the `bind_via` replay for a new site) or when the method call's
//! receiver held ⊤ (`CallSite::top_recv`, set by `Cons::MCall`).
//! Program functions keep their binding; a model made before ⊤ arrived
//! stays. `PERRY_FACTS_TOPCALLEE=0` (`topcallee_off`, negative control
//! `PERRY_FACTS_SABOTAGE=topcallee`) dispatches the builtins again: the
//! tests marked "off:" go red.

use super::*;
use crate::model::Model;

/// `get()` is a declared function: its result is ⊤ (unknown code).
const HEAD: &str = "declare function get(): any;\nconst k = String(process.argv[2]).length > 1;\n";

/// The write a native `Object.defineProperty` makes onto
/// `Object.prototype.m`; a later read `q.m` of a program object reaches it
/// through the chain (absent without the write).
const DESC: &str = "{ value: (x: any) => 0, writable: true, configurable: true }";
const READ_M: &str = "const q: any = { x: 1 };\nconsole.log(/*A*/ q.m);\n";

fn off_env() -> bool {
    std::env::var("PERRY_FACTS_TOPCALLEE").is_ok_and(|v| v == "0")
}

fn run(body: &str, off: bool) -> (String, ProgramFacts) {
    let src = format!("{HEAD}{body}");
    let pf = facts_with(
        &src,
        FactsConfig {
            dynamic_code: Some("E14 test".into()),
            sabotage: off.then(|| "topcallee".to_string()),
            ..Default::default()
        },
    );
    (src, pf)
}

/// The verdict of the first `.key` site after `marker`.
fn verdict(src: &str, pf: &ProgramFacts, marker: &str, key: &str) -> String {
    let at = src.find(marker).expect("marker") as u32;
    let s = pf
        .sites
        .iter()
        .filter(|s| s.key == key && s.byte_offset >= at)
        .min_by_key(|s| s.byte_offset)
        .unwrap_or_else(|| panic!("no .{key} after {marker:?}\n{}", pf.dump_text()));
    format!("{:?}", s.verdict)
}

fn m_verdict(body: &str, off: bool) -> String {
    let (src, pf) = run(&format!("{body}{READ_M}"), off);
    verdict(&src, &pf, "/*A*/", "m")
}

fn dynamic(pf: &ProgramFacts) -> bool {
    pf.interp
        .as_deref()
        .is_some_and(|g| g.contains("Function(...)"))
}

/// The `q.m` read with nothing written onto `Object.prototype`.
fn base_m() -> String {
    m_verdict("", false)
}

/// The solved model, for node and work counts.
fn solved(body: &str, off: bool) -> Model {
    let src = format!("{HEAD}{body}");
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(&src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.m.topcallee_off = off || off_env();
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// Path Call (`Cons::Call`, solve/apply/calls/invoke.rs): `f` holds ⊤ and
/// `Object.defineProperty`; the call is the ⊤ arm, so no native model
/// writes `Object.prototype.m` and `q.m` keeps its verdict.
#[test]
fn call_builtin_beside_top_writes_no_builtin_prototype() {
    let body = format!(
        "const f: any = k ? get() : Object.defineProperty;\nf(Object.prototype, \"m\", {DESC});\n"
    );
    let base = base_m();
    assert_eq!(
        m_verdict(&body, false),
        base,
        "the ⊤ arm writes no builtin prototype"
    );
    assert_ne!(
        m_verdict(&body, true),
        base,
        "off: the native defineProperty writes Object.prototype.m"
    );
    // Without ⊤ beside it the native runs, rule on.
    let alone =
        format!("const f: any = Object.defineProperty;\nf(Object.prototype, \"m\", {DESC});\n");
    assert_ne!(
        m_verdict(&alone, false),
        base,
        "no ⊤: the native write stays"
    );
}

/// Path CallThis (`Cons::CallThis`, a Proxy's `p.m(...)`: [[Get]] then
/// Call(f, p, args), solve/proxy/nt_tail.rs): `f` holds ⊤ and the builtin.
#[test]
fn call_this_builtin_beside_top_writes_no_builtin_prototype() {
    let body = format!(
        "const p: any = new Proxy({{ def: k ? get() : Object.defineProperty }} as any, {{}});\np.def(Object.prototype, \"m\", {DESC});\n"
    );
    let base = base_m();
    assert_eq!(
        m_verdict(&body, false),
        base,
        "the ⊤ arm writes no builtin prototype"
    );
    assert_ne!(
        m_verdict(&body, true),
        base,
        "off: the native defineProperty writes Object.prototype.m"
    );
}

/// Path New (`Cons::New` -> `construct`): a builtin constructor beside ⊤
/// makes no native instance at that call. Evidence: node count (the native
/// `Map`/`Set`/`Promise` instances and their entry nodes are not made).
#[test]
fn new_builtin_beside_top_makes_no_native_instance() {
    let mut body = String::from("const out: any[] = [];\n");
    for (i, c) in [
        "Map", "Set", "WeakMap", "Promise", "Date", "RegExp", "Error", "URL",
    ]
    .iter()
    .enumerate()
    {
        body.push_str(&format!(
            "const C{i}: any = k ? get() : {c};\nout.push(new C{i}(out));\n"
        ));
    }
    body.push_str("console.log(out.length);\n");
    let on = solved(&body, false).nodes.len();
    let off = solved(&body, true).nodes.len();
    eprintln!("TOPARM new: nodes on {on} off {off}");
    // Measured: 234 nodes on, 642 off.
    assert!(
        2 * on < off,
        "off: native instances are made ({on} vs {off})"
    );
}

/// Path MCall (`Cons::MCall` marks the call when its receiver holds ⊤;
/// the member's `BuiltinCallee` apply then makes no model): `r` holds ⊤ and
/// the `Object` namespace, so `r.defineProperty(...)`'s implicit callee
/// is ⊤ and the member node (which holds only the builtin) runs nothing.
#[test]
fn mcall_receiver_top_runs_no_builtin_member() {
    let body = format!(
        "const r: any = k ? get() : Object;\nr.defineProperty(Object.prototype, \"m\", {DESC});\n"
    );
    let base = base_m();
    assert_eq!(
        m_verdict(&body, false),
        base,
        "the ⊤ arm writes no builtin prototype"
    );
    assert_ne!(
        m_verdict(&body, true),
        base,
        "off: the member's native model writes Object.prototype.m"
    );
}

/// MCall with a ⊤ receiver: a program function stored on the builtin is
/// still bound (`this_to`/`call_args`, not a native model): its parameter
/// gets the argument, on as off.
#[test]
fn mcall_receiver_top_keeps_a_program_member() {
    let body = "class P { v = 1; }\nlet got: any = 0;\n(Math as any).mine = function (x: any) { got = x; };\nconst r: any = k ? get() : Math;\nr.mine(new P());\nconsole.log(/*A*/ got.v);\n";
    let (src, on) = run(body, false);
    let (_, off) = run(body, true);
    assert_eq!(
        verdict(&src, &on, "/*A*/", "v"),
        verdict(&src, &off, "/*A*/", "v")
    );
}

/// Path BuiltinCallee apply + `bind_via` new-site replay
/// (solve/apply/calls/callees.rs, solve/this_bind.rs): the member node of
/// `o.m` holds ⊤ and `Object.defineProperty`; the first call site makes
/// the `BuiltinCallee` cons, the second is a new (call, receiver) site the
/// replay walks the callee's whole set for. Neither makes a native model.
#[test]
fn bind_via_new_site_at_a_top_callee_runs_no_native() {
    let body = format!(
        "const o: any = {{ def: k ? get() : Object.defineProperty }};\no.def(Map.prototype, \"m\", {DESC});\no.def(Object.prototype, \"m\", {DESC});\n"
    );
    let base = base_m();
    assert_eq!(
        m_verdict(&body, false),
        base,
        "the second site runs no native model"
    );
    assert_ne!(
        m_verdict(&body, true),
        base,
        "off: the replay runs defineProperty"
    );
}

/// Monotone: a builtin dispatched before ⊤ reached the callee keeps its
/// effect (no retraction). `f` holds `Object.defineProperty` from
/// generation; ⊤ arrives only when the solve runs `later`'s store.
#[test]
fn a_model_made_before_top_arrived_stays() {
    let body = format!(
        "let f: any = Object.defineProperty;\nfunction later() {{ f = get(); }}\nf(Object.prototype, \"m\", {DESC});\nlater();\n"
    );
    assert_ne!(
        m_verdict(&body, false),
        base_m(),
        "the earlier native write stays"
    );
}

/// A call whose callee holds ⊤ still makes its arguments escape as
/// writers: `o.m` is not proven after `f(o)`, rule on.
#[test]
fn a_top_callee_still_escapes_its_arguments() {
    let body = "const o = { m() { return 1; } };\nconst f: any = k ? get() : Object.freeze;\nf(o);\nconst r = /*A*/ o.m();\nconsole.log(r);\n";
    let (src, pf) = run(body, false);
    let v = verdict(&src, &pf, "/*A*/", "m");
    assert!(!(v == "T0Mono" || v.starts_with("T0Mono(")), "{v}");
}

/// `%Function%` beside ⊤ starts no interpreted code from that call; alone
/// it does, and a call that names `constructor` keeps it (owner
/// 2026-12-08: a named read of the Function constructor is dynamic code).
#[test]
fn function_beside_top_starts_no_interpreted_code() {
    let beside = "const F: any = k ? get() : Function;\nF(String(process.argv[3]))();\n";
    assert!(
        !dynamic(&run(beside, false).1),
        "the ⊤ arm starts no interpreted code"
    );
    assert!(
        dynamic(&run(beside, true).1),
        "off: the Function model runs"
    );
    let alone = "const F: any = Function;\nF(String(process.argv[3]))();\n";
    assert!(dynamic(&run(alone, false).1), "no ⊤ beside: E14 as before");
    let named = "function g() {}\nconst x: any = k ? get() : g;\nx.constructor(String(process.argv[3]))();\n";
    assert!(
        dynamic(&run(named, false).1),
        "x.constructor(..) names the constructor: E14 stays"
    );
}

/// Without ⊤ at any callee the rule changes nothing: the dump is the same
/// on and off (the facts lines; `#` diagnostics left out).
#[test]
fn without_top_at_a_callee_the_facts_are_identical() {
    let body = format!(
        "const o: any = {{ def: Object.defineProperty }};\no.def(Object.prototype, \"m\", {DESC});\nconst f: any = k ? Object.keys : Object.assign;\nconsole.log(f({{ a: 1 }}, {{ b: 2 }}), new Map([[1, 2]]).size, JSON.stringify(o));\n{READ_M}"
    );
    // The facts lines; the `#` lines are diagnostics (hash-ordered samples,
    // timings, the sabotage name), not facts.
    let strip = |pf: &ProgramFacts| -> Vec<String> {
        let mut v: Vec<String> = pf
            .dump_text()
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(str::to_string)
            .collect();
        v.sort();
        v
    };
    assert_eq!(strip(&run(&body, false).1), strip(&run(&body, true).1));
}

/// The Skelpo shop shape (SKD11): a receiver holding ⊤ beside many builtin
/// namespaces, method calls under many keys. Off, every (call, namespace)
/// runs its native model at every site; on, each call is the ⊤ arm once.
#[test]
fn skelpo_shape_top_receiver_beside_namespaces_is_one_arm() {
    let mut body = String::from(
        "const rs: any[] = [Math, JSON, Object, Reflect, Number, String, Array, Promise, Date, get()];\nconst xs: any[] = [];\nfor (const r of rs) {\n",
    );
    for key in [
        "keys",
        "from",
        "max",
        "parse",
        "assign",
        "resolve",
        "now",
        "isArray",
        "entries",
        "all",
        "stringify",
        "freeze",
        "apply",
        "of",
        "race",
    ] {
        body.push_str(&format!(
            "  xs.push(r.{key}(xs, r, (y: any) => xs.push(y)));\n"
        ));
    }
    body.push_str("}\nconsole.log(xs.length);\n");
    let on = solved(&body, false);
    let off = solved(&body, true);
    let (on_n, off_n) = (on.nodes.len(), off.nodes.len());
    let (on_w, off_w) = (on.work_total(), off.work_total());
    eprintln!("TOPARM skelpo: nodes on {on_n} off {off_n}; work on {on_w} off {off_w}");
    // Measured: nodes 1680 on, 5571 off; work 20k on, 134k off.
    assert!(
        2 * on_n < off_n && 4 * on_w < off_w,
        "off: native models per (call, namespace)"
    );
}
