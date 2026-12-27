//! R-EXT-RESULT / R-EXT-CALLEE (owner 2026-12-18): what a manifest extern
//! returns, settles its promise with or throws is a native-born value, the
//! primitives, or a value foreign code was handed; never the unknown value.
//! A call is foreign when it is declared or its callee is native-born.
use super::*;
use crate::{NativeParam as P, NativePayload as Y, NativeRejection as J, NativeResult as R};

const MANIFEST: &[(&str, &[P], R)] = &[
    ("nx_h", &[P::Checked], R::Promise(Y::Foreign, J::Foreign)),
    ("nx_hn", &[P::Checked], R::Promise(Y::Number, J::Foreign)),
    ("nx_hj", &[P::Checked], R::Promise(Y::Json, J::Foreign)),
    ("nx_v", &[P::Checked], R::Foreign),
    ("nx_take", &[P::Foreign], R::Undefined),
    ("nx_num", &[P::Checked], R::Number),
    ("nx_bytes", &[P::Bytes], R::Number),
    ("nx_ptr", &[P::Foreign], R::Undefined),
    ("nx_u8", &[P::Checked], R::Bytes),
    ("nx_he", &[P::Checked], R::Promise(Y::Undefined, J::Error)),
];

const DECLS: &str = r#"
declare function nx_h(x: number): Promise<any>;
declare function nx_hn(x: number): Promise<number>;
declare function nx_hj(x: number): Promise<any>;
declare function nx_v(x: number): any;
declare function nx_take(x: any): void;
declare function nx_num(x: number): number;
declare function nx_bytes(x: Uint8Array): number;
declare function nx_ptr(x: Uint8Array): void;
declare function nx_u8(x: number): any;
declare function nx_he(x: number): Promise<void>;
"#;

fn solve(body: &str, sabotage: Option<&str>) -> (ProgramFacts, String) {
    solve_as(body, sabotage, true)
}

/// `handed`: the library declares the premise (`NativeSignature::handed`).
fn solve_as(body: &str, sabotage: Option<&str>, handed: bool) -> (ProgramFacts, String) {
    let src = format!("{DECLS}{body}");
    let path = "main.ts".to_string();
    let module = perry_parser::parse_typescript(&src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "main", &path).expect("lowers");
    let list: Vec<(String, &perry_hir::Module)> = vec![(path, &hir)];
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    cfg.sabotage = sabotage.map(str::to_owned);
    cfg.native_externs = MANIFEST
        .iter()
        .map(|(n, p, r)| {
            let symbol = n.to_string();
            (
                (String::new(), symbol.clone()),
                crate::NativeSignature {
                    symbol,
                    params: p.to_vec(),
                    result: *r,
                    handed,
                },
            )
        })
        .collect();
    (crate::compute(&list, &cfg), src)
}

/// Whether the first site `.key` after `marker` is proven.
fn proven(pf: &ProgramFacts, src: &str, key: &str, marker: &str) -> bool {
    let at = src.find(marker).expect("marker") as u32;
    let s = pf
        .sites
        .iter()
        .filter(|s| s.key == key && s.byte_offset >= at)
        .min_by_key(|s| s.byte_offset)
        .unwrap_or_else(|| panic!("site .{key} after {marker:?} in\n{}", pf.dump_text()));
    !matches!(s.verdict, Verdict::No(_))
}

#[test]
fn f1_a_native_promise_reaches_no_program_object() {
    let (pf, src) = solve(
        r#"class Q { x = 1 }
const p = new Q();
async function main() {
  const h = await nx_h(1);
  const n = await nx_hn(2);
  const j = await nx_hj(3);
  console.log(typeof h, n, j);
  /*M*/ console.log(p.x);
}
main();
"#,
        None,
    );
    assert!(proven(&pf, &src, "x", "/*M*/"), "{}", pf.dump_text());
}

#[test]
fn f2_a_call_through_a_native_value_hands_its_arguments_over() {
    let (pf, src) = solve(
        r#"const o = { f(a: any) { /*M*/ return a.x; } };
const v = nx_v(1);
o.f({ x: 1 });
v.g(o);
"#,
        None,
    );
    assert!(!proven(&pf, &src, "x", "/*M*/"), "{}", pf.dump_text());
}

#[test]
fn f5_a_callback_handed_to_native_code_is_called_with_native_values() {
    let (pf, src) = solve(
        r#"let sink: any = { y: 1 };
nx_take((e: any) => { sink = e; });
/*M*/ console.log(sink.y);
"#,
        None,
    );
    assert!(!proven(&pf, &src, "y", "/*M*/"), "{}", pf.dump_text());
}

#[test]
fn f6_native_code_returns_what_it_was_handed() {
    let (pf, src) = solve(
        r#"const o = { y: 1 };
nx_take(o);
const r = nx_v(1);
r.y = 2;
/*M*/ console.log(o.y);
"#,
        None,
    );
    assert!(!proven(&pf, &src, "y", "/*M*/"), "{}", pf.dump_text());
}

#[test]
fn f7_a_native_value_is_no_program_object() {
    let (pf, src) = solve(
        r#"const r = nx_v(1);
r.y = 2;
const o = { y: 1 };
/*M*/ console.log(o.y);
"#,
        None,
    );
    assert!(proven(&pf, &src, "y", "/*M*/"), "{}", pf.dump_text());
}

#[test]
fn f8_a_native_throw_is_native_born() {
    let (pf, src) = solve(
        r#"try { nx_v(1); } catch (e) {
  const o = { z: 1 };
  (e as any).z = 3;
  /*M*/ console.log(o.z);
}
"#,
        None,
    );
    assert!(proven(&pf, &src, "z", "/*M*/"), "{}", pf.dump_text());
}

/// The unknown value in these fixtures is what interpreted code gives
/// (`new Function` of a string the program does not spell, which sees no binding of the module): it sets no foreign
/// flag by itself, unlike a body-less `declare function` without a
/// manifest signature.
///
/// The solved model of one module with the fixture manifest.
struct Run {
    /// `Model::foreign_fn_value`: a call of the unknown value is foreign.
    flag: bool,
    /// Per function: (holds the unknown value, holds a native-born value,
    /// primitives, holds any token, holds a token that is neither) of its
    /// first parameter.
    params: Vec<(String, bool, bool, u16, bool, bool)>,
    /// The solve stopped at its work limit instead of its fixpoint.
    aborted: bool,
}

impl Run {
    fn param(&self, f: &str) -> (bool, bool, u16) {
        let p = self
            .params
            .iter()
            .find(|p| p.0 == f)
            .unwrap_or_else(|| panic!("function {f}"));
        (p.1, p.2, p.3)
    }
    /// The call `f(..)` may run: its parameter holds something.
    fn runs(&self, f: &str) -> bool {
        let (_, _, prim) = self.param(f);
        prim != 0 || self.params.iter().any(|p| p.0 == f && p.4)
    }
}

fn run(body: &str, sabotage: Option<&str>) -> Run {
    run_as(body, sabotage, true)
}

fn run_as(body: &str, sabotage: Option<&str>, handed: bool) -> Run {
    let src = format!("{DECLS}{body}");
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(&src, "main.ts").unwrap(),
    ));
    let hir = perry_hir::lower_module(ast, "main", "main.ts").unwrap();
    let hirs = vec![("main.ts", &*Box::leak(Box::new(hir)))];
    let mut g = crate::r#gen::Gen::new(hirs, false, true);
    g.m.max_work = 50_000_000;
    g.ext_result_sabotage = sabotage == Some("extresult");
    g.m.ext_callee_sabotage = sabotage == Some("extcallee");
    g.m.nb_truthy_sabotage = sabotage == Some("nbtruthy");
    g.m.native_externs = MANIFEST
        .iter()
        .map(|(n, p, r)| {
            let symbol = n.to_string();
            (
                (String::new(), symbol.clone()),
                crate::NativeSignature {
                    symbol,
                    params: p.to_vec(),
                    result: *r,
                    handed,
                },
            )
        })
        .collect();
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    let m = &g.m;
    let params = m
        .funcs
        .iter()
        .filter(|f| !f.params.is_empty())
        .map(|f| {
            let n = &m.nodes[f.params[0] as usize];
            let toks = n.pts.to_sorted();
            let name = f.name.rsplit(':').next().unwrap().to_string();
            (
                name,
                toks.contains(&crate::model::TOP),
                toks.iter().any(|&t| m.is_native_value(t)),
                n.prim,
                !toks.is_empty(),
                toks.iter()
                    .any(|&t| t != crate::model::TOP && !m.is_native_value(t)),
            )
        })
        .collect();
    Run {
        flag: m.foreign_fn_value,
        params,
        aborted: m.aborted,
    }
}

#[test]
fn f3_a_native_value_handed_to_unknown_code_makes_unknown_calls_foreign() {
    // `any2` holds the unknown value; before `box.put(nx_v(1))` it could be
    // no native function. The native value handed to `box.put` reaches
    // unknown code, which may hand it back as `any2`.
    let body = r#"class K { x = 1 }
const k = new K();
const box: any = new Function(process.argv[2])();
box.put(nx_v(1));
const any2: any = box.get();
any2(k);
"#;
    assert!(run(body, None).flag);
    assert!(!run(body, Some("extcallee")).flag, "the negative control");
}

#[test]
fn f4_a_native_value_passed_through_unknown_code_is_called_as_foreign() {
    let r = run(
        r#"class K { x = 1 }
const id: any = new Function(process.argv[2])();
const v: any = nx_v(1);
const w: any = id.same(v);
w(new K());
"#,
        None,
    );
    assert!(r.flag);
}

#[test]
fn f9_an_unknown_callee_without_a_native_value_is_not_foreign() {
    // No native value reaches unknown code: `nx_num` returns a number, and
    // the native value of `nx_v` stays in the program.
    let r = run(
        r#"class K { x = 1 }
const k = new K();
nx_num(1);
const v: any = nx_v(2);
function keep(a: any) { return typeof a; }
keep(v);
const j: any = new Function(process.argv[2])();
j.f(k);
"#,
        None,
    );
    assert!(!r.flag);
    let (top, nv, _) = r.param("keep");
    assert!(nv && !top, "the native value is no unknown value");
}

#[test]
fn late_flag_a_native_value_escaping_after_an_unknown_call_was_solved() {
    // `j.f(k)` is solved as a plain call of the unknown value. Then a
    // native value reaches unknown code (`j.g(v)`): `j.f` may have been
    // that native function all along, so the earlier call is foreign too
    // and the flag is set, whichever call the solve met first.
    for body in [
        r#"class K { x = 1 }
const k = new K();
const j: any = new Function(process.argv[2])();
j.f(k);
j.g(nx_v(1));
"#,
        r#"class K { x = 1 }
const k = new K();
const j: any = new Function(process.argv[2])();
j.g(nx_v(1));
j.f(k);
"#,
    ] {
        assert!(run(body, None).flag, "{body}");
        assert!(!run(body, Some("extcallee")).flag, "{body}");
    }
}

/// A native-born value may be of any kind (native code makes plain
/// objects, Arrays, closures, Promises, Errors and buffers): each arm of a
/// kind test on it may run.
#[test]
fn a_native_value_is_of_no_known_kind() {
    let r = run(
        r#"function tf(a: any) { return a; }
function to(a: any) { return a; }
function ti(a: any) { return a; }
function tn(a: any) { return a; }
function ta(a: any) { return a; }
function tb(a: any) { return a; }
function tk(a: any) { return a; }
function tr(a: any) { return a; }
function te(a: any) { return a; }
function tq(a: any) { return a; }
class K { x = 1 }
const k = new K();
const v1: any = nx_v(1);
if (typeof v1 === "function") tf(1); else to(1);
const v2: any = nx_v(2);
if (v2 instanceof Error) ti(1); else tn(1);
const v3: any = nx_v(3);
if (Array.isArray(v3)) ta(1); else tb(1);
const v4: any = nx_v(4);
for (const key in v4) tk(key);
const v: any = nx_v(5);
tr(v.foo);
if (v === k) te(1);
if (v.foo === k) tq(1);
"#,
        None,
    );
    for f in ["tf", "to", "ti", "tn", "ta", "tb", "tk", "tr"] {
        assert!(r.runs(f), "{f} may run");
    }
    let (top, nv, prim) = r.param("tr");
    assert!(
        nv && prim != 0,
        "a key read gives the native value and the primitives"
    );
    assert!(!top, "and not the unknown value");
    assert!(!r.flag);
}

/// With a `jsvalue` parameter in the program a native value may be the
/// object native code was handed: identity with it is open.
#[test]
fn a_native_value_may_be_a_handed_object() {
    let r = run(
        r#"function te(a: any) { return a; }
function tn(a: any) { return a; }
class K { x = 1 }
const k = new K();
nx_take(k);
const v: any = nx_v(1);
if (v === k) te(1); else tn(1);
"#,
        None,
    );
    assert!(r.runs("te") && r.runs("tn"));
}

/// ECMA-262 10.1.9.2 OrdinarySet: a store into a native-born value runs
/// the setter the value inherits (the program put it on
/// `%Object.prototype%`), with the stored value as its argument.
#[test]
fn a_store_into_a_native_value_runs_an_inherited_setter() {
    let r = run(
        r#"function hit(a: any) { return a; }
class K { x = 1 }
Object.defineProperty(Object.prototype, "zz", { set(v: any) { hit(v); }, configurable: true });
const v: any = nx_v(1);
v.zz = new K();
"#,
        None,
    );
    assert!(
        r.runs("hit"),
        "the inherited setter runs with the stored value"
    );
    assert!(!r.flag);
}

/// 27.2.1.3.2 Promise Resolve Functions step 9: an await of a native-born
/// value looks `then` up through its prototype; a program `then` found on
/// `%Object.prototype%` runs with the runtime's resolve functions.
#[test]
fn an_await_of_a_native_value_runs_an_inherited_then() {
    let r = run(
        r#"function hit(a: any) { return a; }
function seen(a: any) { return a; }
(Object.prototype as any).then = function (res: any, rej: any) { hit(1); res(7); };
async function main() { const x = await nx_v(1); seen(x); }
main();
"#,
        None,
    );
    assert!(r.runs("hit"), "the inherited `then` runs");
    assert!(r.runs("seen"));
}

/// A native thenable settles the awaiting promise through the resolve
/// function it is handed: with a native-born value, a primitive or a
/// handed value, never the unknown value; the resolve functions do not
/// escape.
#[test]
fn an_await_of_a_native_value_settles_with_a_native_payload() {
    let r = run(
        r#"function seen(a: any) { return a; }
async function main() { const x = await nx_v(1); seen(x); }
main();
"#,
        None,
    );
    let (top, nv, prim) = r.param("seen");
    assert!(
        nv && prim != 0 && !top,
        "native-born and primitives, not the unknown value"
    );
    assert!(!r.flag);
}

/// A builtin protocol touch of a native-born value (ToPrimitive in a
/// template literal) runs what the value inherits and gives no unknown
/// value.
#[test]
fn a_protocol_touch_of_a_native_value_runs_inherited_methods() {
    let r = run(
        r#"function hit(a: any) { return a; }
function seen(a: any) { return a; }
Object.prototype.toString = function () { hit(1); return "x"; };
const v: any = nx_v(1);
seen(`${v}`);
"#,
        None,
    );
    assert!(r.runs("hit"), "the inherited toString runs");
    let (top, _, prim) = r.param("seen");
    assert!(prim != 0 && !top);
    assert!(!r.flag);
}

#[test]
fn a_library_that_declares_no_premise_is_unknown_code() {
    let body = r#"function seen(a: any) { return a; }
seen(nx_v(1));
"#;
    // Declared: the result is native-born.
    let (top, nv, _) = run_as(body, None, true).param("seen");
    assert!(nv && !top);
    // Not declared: the result is the unknown value, and a call of the
    // unknown value is a foreign call.
    let r = run_as(body, None, false);
    let (top, nv, _) = r.param("seen");
    assert!(top && !nv);
    assert!(r.flag);
}

/// A native-born value has the intrinsic prototype native code gave it:
/// one of those an allowed runtime entry makes a value with
/// (`perry_api_manifest::handed_prototypes`). A method, a getter, a setter
/// or a `then` the program put on any of them is found through the value
/// and runs with it as `this`. (A write through a builtin prototype is a
/// write of the collapsed `%Object.prototype%` token, which
/// `native_value_get` and `native_value_set` walk.)
#[test]
fn a_native_value_inherits_from_every_prototype_an_allowed_entry_gives() {
    let protos = perry_api_manifest::handed_prototypes();
    for expected in [
        "Object",
        "Array",
        "Error",
        "TypeError",
        "RangeError",
        "Promise",
    ] {
        assert!(protos.contains(&expected), "{expected}");
    }
    for proto in protos {
        let cases = [
            (
                format!("({proto}.prototype as any).zz = function () {{ seen(this); }};"),
                "v.zz();",
            ),
            (
                format!(
                    "Object.defineProperty({proto}.prototype, \"w\", {{ set(q: any) {{ seen(this); }}, configurable: true }});"
                ),
                "v.w = 1;",
            ),
            (
                format!(
                    "Object.defineProperty({proto}.prototype, \"g\", {{ get() {{ seen(this); return 1; }}, configurable: true }});"
                ),
                "v.g;",
            ),
            (
                format!(
                    "({proto}.prototype as any).then = function (res: any) {{ seen(this); res(2); }};"
                ),
                "(async () => { await v; })();",
            ),
        ];
        for (def, read) in cases {
            let this_of = |read: &str| {
                let body = format!(
                    "function seen(a: any) {{ return a; }}\n{def}\nconst v: any = nx_v(1);\n{read}\n"
                );
                let (top, nv, _) = run(&body, None).param("seen");
                (top, nv)
            };
            let (top, nv) = this_of(read);
            assert!(
                top || nv,
                "{proto}: `{read}` runs the member with the value as this"
            );
            let (_, nv) = this_of("");
            assert!(!nv, "{proto}: without `{read}` no native value is its this");
        }
    }
}

#[test]
fn an_interval_rule_on_a_native_value_gives_every_number() {
    let (pf, src) = solve(
        r#"class Q { x = 1 }
const p = new Q();
const params: any[] = [nx_v(1)];
params[0] += " at " + nx_num(1);
let n = nx_v(2);
n += 1;
for (let i = 0; i < n; i++) {}
/*M*/ console.log(p.x, params[0]);
"#,
        None,
    );
    assert!(proven(&pf, &src, "x", "/*M*/"), "{}", pf.dump_text());
    assert!(!pf.dump_text().contains("no model"), "{}", pf.dump_text());
}

/// `+` and an arithmetic operator on a native-born operand give a String or
/// a numeric value, as for any object (ToPrimitive), not the unknown value
/// (three.core.js: `params[ 0 ] += ' ' + stackTrace.getLocation()`).
#[test]
fn plus_and_arithmetic_on_a_native_value_give_primitives() {
    use crate::model::prim;
    let r = run(
        r#"function cat(a: any) { return a; }
function mul(a: any) { return a; }
const v: any = nx_v(1);
cat(v + " x");
mul(v * 2);
"#,
        None,
    );
    let (top, nv, p) = r.param("cat");
    assert!(!top && !nv && p == prim::STR, "{p:#x}");
    let (top, nv, p) = r.param("mul");
    assert!(
        !top && !nv && p & prim::NUM != 0 && p & prim::STR == 0,
        "{p:#x}"
    );
    assert!(!r.flag);
}

/// A test of a field of a native-born value (`x && x.key`) narrows by the
/// value's own read of the key: native code may have stored a truthy or a
/// falsy value there or left the key out, so the value passes the test and
/// its negation, and stays a native-born value, not the unknown value
/// (three.core.js: `stackTrace && stackTrace.isStackTrace`). A program
/// object beside it is still decided by its own field.
#[test]
fn a_field_test_on_a_native_value_keeps_it_native_born() {
    let body = r#"function yes(a: any) { return a; }
function no(a: any) { return a; }
function lit(a: any) { return a; }
const v: any = nx_v(1);
if (v && v.flag) { yes(v); } else { no(v); }
const o: any = nx_num(1) > 1 ? v : { flag: false, own: 1 };
if (o.flag) { lit(o); }
"#;
    let r = run(body, None);
    let (top, nv, _) = r.param("yes");
    assert!(!top && nv, "the value passes the test");
    let (top, nv, _) = r.param("no");
    assert!(!top && nv, "the value passes the negation");
    let (top, nv, _) = r.param("lit");
    assert!(
        !top && nv,
        "the native value passes beside a program object"
    );
    assert!(
        !r.params.iter().any(|p| p.0 == "lit" && p.5),
        "the object whose field is false does not pass"
    );
    assert!(!r.flag);
    // Negative control: the value is claimed to pass no test.
    let r = run(body, Some("nbtruthy"));
    let (_, nv, _) = r.param("yes");
    assert!(!nv);
}

/// ABI 0.6 `bytes` (PAYKIND1): a read-only span hands nothing, so the
/// view's facts survive the call; the same view passed as `ptr` is handed.
const BYTES: &str = r#"class B { data = new Uint8Array(4) }
const b = new B();
CALL(b.data);
/*M*/ console.log(b.data.length, b.data.byteLength);
"#;

#[test]
fn a_bytes_argument_keeps_its_facts() {
    let (pf, src) = solve(&BYTES.replace("CALL", "nx_bytes"), None);
    assert!(proven(&pf, &src, "data", "/*M*/"));
    assert!(proven(&pf, &src, "length", "/*M*/"));
    assert!(proven(&pf, &src, "byteLength", "/*M*/"));
}

#[test]
fn a_ptr_argument_is_handed() {
    let (pf, src) = solve(&BYTES.replace("CALL", "nx_ptr"), None);
    assert!(!proven(&pf, &src, "length", "/*M*/"));
    assert!(!proven(&pf, &src, "byteLength", "/*M*/"));
}

/// Native code that was handed a native-born value may call it, and what
/// that call is handed it may call again: each such call is the callback of
/// the program's foreign call it runs in, for the native callee
/// (`Model::foreign_callback`). The calls reach a fixpoint; a function
/// foreign code holds is still called with native-born values and
/// primitives.
#[test]
fn a_native_value_handed_back_to_native_code_reaches_a_fixpoint() {
    let r = run(
        r#"function cb(a: any) { return a; }
function held(a: any) { return a; }
const v = nx_v(1);
v.k = held;
nx_take(v);
nx_take(cb);
"#,
        None,
    );
    assert!(!r.aborted, "the solve reaches its fixpoint");
    let (_, nv, prim) = r.param("cb");
    assert!(nv && prim != 0, "a handed callback gets native-born values");
    let (_, nv, prim) = r.param("held");
    assert!(nv && prim != 0, "a held function is called by native code");
}

/// R-EXT-BYTES: a `bytes` result and its ArrayBuffer are program births: the
/// views made of them and their reads are proven, and nothing native-born
/// reaches a callee.
#[test]
fn a_bytes_result_is_a_born_typed_array() {
    let body = r#"function f(a: any) { return a; }
function g(a: any) { return a; }
const u = nx_u8(4);
const big = new BigUint64Array(u.buffer);
/*M*/ console.log(u.length, big.byteLength);
f(u); g(u.buffer);
"#;
    let (pf, src) = solve(body, None);
    for key in ["length", "byteLength"] {
        assert!(proven(&pf, &src, key, "/*M*/"), "{key} {}", pf.dump_text());
    }
    let r = run(body, None);
    for p in ["f", "g"] {
        let (top, nv, _) = r.param(p);
        assert!(!top && !nv && r.runs(p), "{p}");
    }
    assert!(!r.flag);
}

/// `rejects: "error"`: the rejection is a born Error, not a native-born
/// value, and only under the library's premise.
#[test]
fn a_declared_rejection_is_a_born_error() {
    let body = r#"function f(a: any) { return a; }
nx_he(1).catch(f);
"#;
    let (top, nv, _) = run(body, None).param("f");
    assert!(!top && !nv);
    let (top, _, _) = run_as(body, None, false).param("f");
    assert!(top, "without the premise the rejection is unknown");
}
