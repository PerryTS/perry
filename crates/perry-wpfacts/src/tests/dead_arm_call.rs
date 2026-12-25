//! DEADARM-CALL (ECMA-262 14.6.2, 7.3.14 Call, 7.3.15 Construct, 14.14):
//! an `if` arm that cannot run constructs nothing, calls no member and
//! throws nothing, also when the callee is a name the source fixes
//! (`Gen::callee_gate`). A direct call `f()` there still counts. RED on
//! 833303a200: only a callee read from a local or from `this` was gated, so
//! three.js `if ( Node.captureStackTrace === true ) { .. new StackTrace() }`
//! built a StackTrace per node although the static only ever holds `false`.
use super::*;

/// The function `name` may run.
fn runs(pf: &ProgramFacts, src: &str, name: &str) -> bool {
    assert!(pf.body_reach.complete, "solve completes");
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == name)
        .expect(name)
        .id;
    !pf.body_reach
        .inactive(&("t.ts".to_string(), id, String::new()))
}

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("deadarmcall".into()),
        ..Default::default()
    }
}

/// `dead` never runs and `live` does; every one of them runs when the calls
/// of an arm are not gated.
fn check(src: &str, dead: &[&str], live: &[&str]) {
    let pf = facts(src);
    for f in dead {
        assert!(!runs(&pf, src, f), "{f} runs\n{}", pf.dump_text());
    }
    for f in live {
        assert!(runs(&pf, src, f), "{f} does not run\n{}", pf.dump_text());
    }
    let pf = facts_with(src, sabotage());
    for f in dead {
        assert!(runs(&pf, src, f), "sabotage: {f} must run");
    }
}

/// `mark` runs once an `ST` is constructed.
fn node(set: &str) -> String {
    format!(
        r#"
function mark() {{ return [1]; }}
class ST {{ stack: any; constructor() {{ this.stack = mark(); }} }}
class N {{ st: any; constructor() {{ this.st = null; if ((N as any).capture === true) {{ this.st = new ST(); }} }} }}
(N as any).capture = false;
{set}
const a = new N();
console.log(a.st === null);
"#
    )
}

#[test]
fn new_of_a_class_in_a_dead_arm_does_not_construct() {
    check(&node(""), &["mark"], &[]);
}

#[test]
fn a_second_store_opens_the_arm() {
    check(&node("(N as any).capture = true;"), &[], &["mark"]);
}

/// The store that opens the arm is found only after the arm's body is walked.
#[test]
fn a_store_late_in_the_fixpoint_opens_the_arm() {
    check(
        &node(
            "const fs: any[] = []; fs.push(() => { (N as any).capture = true; }); for (const f of fs) f();",
        ),
        &[],
        &["mark"],
    );
}

#[test]
fn a_store_under_an_unknown_key_opens_the_arm() {
    check(&node("(N as any)[process.argv[2]] = true;"), &[], &["mark"]);
}

#[test]
fn a_store_under_another_exact_key_leaves_the_arm_dead() {
    check(
        &node(r#"const k = "oth" + "er"; (N as any)[k] = true;"#),
        &["mark"],
        &[],
    );
}

#[test]
fn a_getter_in_the_test_decides_by_its_values() {
    check(
        r#"
let flag = false;
function m1() { return 1; }
function m2() { return 2; }
class G1 { static get on() { return flag; } }
class G2 { static get on() { return process.argv.length > 5; } }
class M1 { constructor() { m1(); } }
class M2 { constructor() { m2(); } }
function f() { if (G1.on === true) { new M1(); } if (G2.on === true) { new M2(); } }
f();
"#,
        &["m1"],
        &["m2"],
    );
}

/// Every callee kind, in a body and at module level.
const EFFECTS: &str = r#"
function plain() { return 1; }
function born() { return 1; }
function stat() { return 1; }
function sup() { return 1; }
function inlit() { return 1; }
function viaBuiltin() { return 1; }
function spreadArg() { return 1; }
function method() { return 1; }
class Base { hi() { return sup(); } }
class C { constructor() { born(); } static s() { return stat(); } }
const G: any = { lit: null, m() { return method(); } };
"#;
const ARM: &str = r#"plain(); new C(); C.s(); G.lit = { a: inlit() }; new Promise((r: any) => { viaBuiltin(); r(1); }); spreadArg(...[1, 2]); G.m();"#;
const ALL: [&str; 7] = [
    "born",
    "stat",
    "viaBuiltin",
    "method",
    "plain",
    "inlit",
    "spreadArg",
];
/// The callees of `ARM` that a dead arm does not run. The rest of `ALL` are
/// direct calls: their effects are in the caller's summary, not gated.
const GATED: [&str; 4] = ["born", "stat", "viaBuiltin", "method"];

fn effects(on: &str) -> String {
    format!(
        r#"{EFFECTS}
const cfg: any = {{ on: {on} }};
class D extends Base {{ hi() {{ if (cfg.on === true) {{ {ARM} return super.hi(); }} return 0; }} }}
new D().hi();
"#
    )
}

/// `f` runs without the gate too when its receiver is read from a local.
fn all_dead(src: &str, names: &[&str]) {
    let pf = facts(src);
    for f in names {
        assert!(!runs(&pf, src, f), "{f} runs\n{}", pf.dump_text());
    }
    let pf = facts_with(src, sabotage());
    for f in names.iter().filter(|f| !["method", "sup"].contains(f)) {
        assert!(runs(&pf, src, f), "sabotage: {f} must run");
    }
}

#[test]
fn a_dead_arm_of_a_body_constructs_and_calls_no_member() {
    let mut names = GATED.to_vec();
    names.push("sup");
    all_dead(&effects("false"), &names);
}

/// The limit of the rule: a direct call in a dead arm counts as run.
#[test]
fn a_direct_call_in_a_dead_arm_counts_as_run() {
    let src = effects("false");
    let pf = facts(&src);
    for f in ["plain", "inlit", "spreadArg"] {
        assert!(runs(&pf, &src, f), "{f} does not run\n{}", pf.dump_text());
    }
}

#[test]
fn every_callee_kind_in_a_live_arm_of_a_body_is_called() {
    let mut names = ALL.to_vec();
    names.push("sup");
    check(&effects("process.argv.length > 5"), &[], &names);
}

#[test]
fn a_dead_arm_at_module_level_constructs_and_calls_no_member() {
    let src = |on: &str| {
        format!("{EFFECTS}\nconst cfg: any = {{ on: {on} }};\nif (cfg.on === true) {{ {ARM} }}\n")
    };
    all_dead(&src("false"), &GATED);
    check(&src("process.argv.length > 5"), &[], &ALL);
}

#[test]
fn the_else_arm_of_a_test_that_never_holds_runs() {
    check(
        r#"
function t() { return 1; }
function e() { return 2; }
const cfg = { on: false };
class T { constructor() { t(); } }
class E { constructor() { e(); } }
function f() { if (cfg.on === true) { new T(); } else { new E(); } }
f();
"#,
        &["t"],
        &["e"],
    );
}

/// DEADARM covers `if` arms; the arms of `&&` and `?:` stay as they were.
#[test]
fn short_circuit_and_conditional_arms_that_may_run_run() {
    check(
        r#"
function a1() { return 1; }
function a2() { return 2; }
function a3() { return 3; }
const cfg: any = { on: process.argv.length > 5 };
function f() { cfg.on && a1(); return cfg.on ? a2() : a3(); }
f();
"#,
        &[],
        &["a1", "a2", "a3"],
    );
}

/// One receiver's arm is dead, the other's runs: the callee runs.
#[test]
fn an_arm_dead_for_one_receiver_runs_for_the_other() {
    let src = |second: &str| {
        format!(
            r#"
function hit() {{ return 1; }}
class H {{ constructor() {{ hit(); }} }}
class P {{ on: boolean; constructor(v: boolean) {{ this.on = v; }} go() {{ if (this.on === true) {{ new H(); }} return 0; }} }}
class Q extends P {{ constructor() {{ super({second}); }} }}
new P(false).go();
new Q().go();
"#
        )
    };
    check(&src("true"), &[], &["hit"]);
    check(&src("false"), &["hit"], &[]);
}

/// The only call of `inner` is in `outer`, itself called only by a
/// constructor the arm runs.
#[test]
fn a_callee_reached_only_through_the_dead_arm_is_dead_too() {
    let src = |on: &str| {
        format!(
            r#"
function inner() {{ return 1; }}
function outer() {{ return inner(); }}
class O {{ constructor() {{ outer(); }} }}
const cfg: any = {{ on: {on} }};
function f() {{ if (cfg.on === true) {{ new O(); }} }}
f();
"#
        )
    };
    check(&src("false"), &["outer", "inner"], &[]);
    check(&src("process.argv.length > 5"), &[], &["outer", "inner"]);
}

/// The arm opens itself: the constructor in it is what stores `true`, and nothing
/// else does, so it never runs; a store outside opens it.
#[test]
fn an_arm_only_its_own_call_could_open_stays_dead() {
    let src = |more: &str| {
        format!(
            r#"
const cfg: any = {{ on: false }};
function open() {{ cfg.on = true; }}
class Op {{ constructor() {{ open(); }} }}
function f() {{ if (cfg.on === true) {{ new Op(); }} }}
{more}
f();
"#
        )
    };
    check(&src(""), &["open"], &[]);
    check(
        &src("if (process.argv.length > 5) cfg.on = true;"),
        &[],
        &["open"],
    );
}

/// 14.14: a `throw` in a dead arm reaches no catch.
#[test]
fn a_throw_in_a_dead_arm_reaches_no_catch() {
    let src = |on: &str| {
        format!(
            r#"
class E {{ isE = true; }}
const ERR = new E();
const G: any = {{ err: null }};
const cfg: any = {{ on: {on} }};
function f() {{ try {{ if (cfg.on === true) {{ throw new E(); }} }} catch (e) {{ G.err = e; }} }}
f();
console.log(G.err, ERR);
"#
        )
    };
    let err = |cfg: FactsConfig, on: &str| {
        let pf = facts_with(&src(on), cfg);
        let k = pf
            .templates
            .iter()
            .flat_map(|t| &t.fields)
            .find(|f| f.key == "err")
            .expect("field err")
            .kind
            .clone();
        k.top || !k.objs.is_empty()
    };
    assert!(!err(FactsConfig::default(), "false"));
    assert!(err(FactsConfig::default(), "process.argv.length > 5"));
    assert!(err(sabotage(), "false"), "sabotage: the throw applies");
}
