//! R-DEAD-REGION: code that provably never runs adds nothing to the solve.
//! Three parts, effective only together (auth-js `polyfillGlobalThis`:
//! `if (typeof globalThis === 'object') return; try {
//! Object.defineProperty(Object.prototype, '__magic__', …) … }`):
//! (A) `typeof x` compared with a String is decided by the values of `x`
//! (`gen/bool_value.rs` `typeof_decided`); (B) the statements after an `if`
//! whose one branch always leaves run only when the other branch would
//! (`Gen::stmts`, `live` only); (C) global names in a region pass the same
//! gate as local reads (`Gen::live_gate`). Each region that must stay live
//! (an undecided test, a Proxy, a global another module or unseen code may
//! write, a `finally`, a hoisted declaration, a step arm) has its test.
use super::*;

/// The objects the field `key` of the `t.ts` templates can hold.
fn objs(pf: &ProgramFacts, key: &str) -> (bool, usize) {
    let fs: Vec<_> = pf
        .templates
        .iter()
        .flat_map(|t| &t.fields)
        .filter(|f| f.key == key)
        .collect();
    assert!(!fs.is_empty(), "no field {key}\n{}", pf.dump_text());
    let k = &fs[0].kind;
    (k.top, k.objs.len())
}

fn src(head: &str) -> String {
    format!(
        r#"
const holder: any = {{ hit: null, keep: null }};
{head}
holder.keep = {{ k: 1 }};
console.log(holder.hit, holder.keep);
"#
    )
}

fn never_pf(pf: &ProgramFacts) {
    let (top, n) = objs(pf, "hit");
    assert!(
        !top && n == 0,
        "the region ran: top {top} objs {n}\n{}",
        pf.dump_text()
    );
    assert_eq!(objs(pf, "keep"), (false, 1));
}

fn runs_pf(pf: &ProgramFacts) {
    let (top, n) = objs(pf, "hit");
    assert!(top || n > 0, "the region did not run\n{}", pf.dump_text());
}

fn never(head: &str) {
    never_pf(&facts(&src(head)));
}

fn runs(head: &str) {
    runs_pf(&facts(&src(head)));
}

/// Whole-program facts of a multi-module program (`./x` resolves to `x.ts`).
fn whole(mods: &[(&str, &str)]) -> ProgramFacts {
    let h: Vec<(String, perry_hir::Module)> = mods
        .iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir =
                super::foreign_bare(perry_hir::lower_module(&module, name, &path).expect("lowers"));
            for imp in &mut hir.imports {
                if let Some(n) = imp.source.strip_prefix("./") {
                    imp.resolved_path = Some(format!("{n}.ts"));
                }
            }
            (path, hir)
        })
        .collect();
    let list: Vec<(String, &perry_hir::Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    crate::compute(&list, &FactsConfig::default())
}

// ------------------------------------------------------------ (A) typeof

#[test]
fn typeof_object_of_an_object_is_never_other() {
    never(
        r#"
function f() { if (typeof Math !== "object") { holder.hit = { h: 1 }; } }
f();
"#,
    );
}

#[test]
fn typeof_object_compare_in_either_order_and_loose() {
    never(
        r#"
function f() { if ("object" != typeof JSON) { holder.hit = { h: 1 }; } }
f();
"#,
    );
}

#[test]
fn typeof_function_of_an_object_is_false() {
    never(
        r#"
(globalThis as any).x = { a: 1 };
function f() { if (typeof (globalThis as any).x === "function") { holder.hit = { h: 1 }; } }
f();
"#,
    );
}

#[test]
fn typeof_function_of_a_function_is_true() {
    runs(
        r#"
function f(x: any) { if (typeof x === "function") { holder.hit = { h: 1 }; } }
f(function () { return 1; });
"#,
    );
}

#[test]
fn typeof_object_of_null_is_true() {
    runs(
        r#"
function f(x: any) { if (typeof x === "object") { holder.hit = { h: 1 }; } }
f(null);
"#,
    );
}

#[test]
fn typeof_function_of_a_class_is_true() {
    runs(
        r#"
class K {}
function f(x: any) { if (typeof x === "function") { holder.hit = { h: 1 }; } }
f(K);
"#,
    );
}

/// Fail case 1: an object or a function: both arms may run.
#[test]
fn typeof_of_mixed_values_is_undecided() {
    runs(
        r#"
function f(x: any) { if (typeof x === "object") { holder.hit = { h: 1 }; } }
f({}); f(() => 1);
"#,
    );
    runs(
        r#"
function f(x: any) { if (typeof x === "function") { holder.hit = { h: 1 }; } }
f({}); f(() => 1);
"#,
    );
}

/// Fail case 1b: an unknown value (a parameter of an exported function no
/// one in the program calls with a value).
#[test]
fn typeof_of_an_unknown_value_is_undecided() {
    runs(
        r#"
declare function external(): any;
const v = external();
if (typeof v === "function") { holder.hit = { h: 1 }; }
"#,
    );
}

/// Fail case 2: a closure called after the test stores a function into
/// the tested variable: the region turns live (monotone).
#[test]
fn typeof_of_a_value_set_that_grows_later_turns_live() {
    runs(
        r#"
let x: any = {};
function test() { if (typeof x === "function") { holder.hit = { h: 1 }; } }
function later() { x = function () { return 2; }; }
test();
later();
test();
"#,
    );
}

/// Fail case 3: `typeof NAME` of a name nothing declares or stores is
/// "undefined" (no ReferenceError): an "object" test is false.
#[test]
fn typeof_of_an_undeclared_global_is_not_object() {
    never(
        r#"
if (typeof someNameNothingDeclares === "object") { holder.hit = { h: 1 }; }
"#,
    );
}

/// ... but code outside the program (an unseen module) may store any global.
#[test]
fn typeof_of_a_global_unseen_code_may_store_is_undecided() {
    runs_pf(&facts(&unseen(&src(r#"
if (typeof (globalThis as any).someName === "function") { holder.hit = { h: 1 }; }
"#))));
}

/// Fail case 5: a Proxy leaves the compare undecided (its callability is
/// found during the solve), over a function and over an object.
#[test]
fn typeof_of_a_proxy_is_undecided() {
    runs(
        r#"
const p: any = new Proxy({}, {});
if (typeof p === "function") { holder.hit = { h: 1 }; }
"#,
    );
    runs(
        r#"
const p: any = new Proxy(function () { return 1; }, {});
if (typeof p === "object") { holder.hit = { h: 1 }; }
"#,
    );
}

/// Fail case 7: a program store of a function into `globalThis.globalThis`
/// makes `typeof globalThis` maybe "function".
#[test]
fn typeof_globalthis_after_a_function_store_is_undecided() {
    runs(
        r#"
(globalThis as any).globalThis = function () { return 1; };
if (typeof globalThis !== "object") { holder.hit = { h: 1 }; }
"#,
    );
}

#[test]
fn typeof_globalthis_is_object() {
    never(
        r#"
if (typeof globalThis !== "object") { holder.hit = { h: 1 }; }
"#,
    );
}

// --------------------------------------------- (B) the rest after an exit

/// The polyfill's shape: the rest after `if (typeof globalThis ===
/// "object") return;` never runs, so its global stores reach nothing.
#[test]
fn polyfill_rest_does_not_run() {
    never(
        r#"
function polyfill() {
  if (typeof globalThis === "object") return;
  try {
    Object.defineProperty(Object.prototype, "__magic__", {
      get: function () { return this; },
      configurable: true,
    });
    (globalThis as any).__magic__.globalThis = { h: 1 };
    holder.hit = (globalThis as any).__magic__;
    delete (Object.prototype as any).__magic__;
  } catch (e) {
    if (typeof self !== "undefined") (self as any).globalThis = self;
  }
}
polyfill();
"#,
    );
}

/// The polyfill's `__magic__` getter never reaches `Object.prototype`.
#[test]
fn polyfill_adds_no_accessor_to_object_prototype() {
    never(
        r#"
function polyfill() {
  if (typeof globalThis === "object") return;
  Object.defineProperty(Object.prototype, "__magic__", {
    get: function () { return this; },
    configurable: true,
  });
}
polyfill();
holder.hit = ({} as any).__magic__;
"#,
    );
}

#[test]
fn rest_after_an_else_exit_runs_as_the_then_arm() {
    never(
        r#"
(globalThis as any).x = { a: 1 };
function f() {
  if (typeof (globalThis as any).x === "function") { (globalThis as any).x(); } else { return; }
  holder.hit = { h: 1 };
}
f();
"#,
    );
}

#[test]
fn rest_after_an_exit_runs_when_the_test_is_undecided() {
    runs(
        r#"
function f(x: any) { if (typeof x === "object") return; holder.hit = { h: 1 }; }
f({}); f(() => 1);
"#,
    );
}

/// Nested exiting ifs chain: the second rest is dead because the first is.
#[test]
fn rest_of_a_rest_is_dead() {
    never(
        r#"
function f() {
  if (typeof Math !== "object") return;
  if (typeof JSON === "object") return;
  holder.hit = { h: 1 };
}
f();
"#,
    );
}

/// Neither branch exits: the rest runs after both.
#[test]
fn rest_after_an_if_that_does_not_exit_runs() {
    runs(
        r#"
function f(x: any) { if (typeof x === "object") { x.n = 1; } holder.hit = { h: 1 }; }
f({});
"#,
    );
}

/// Both branches exit: nothing changes (the rest stays as it was).
#[test]
fn rest_after_an_if_whose_branches_both_exit_is_unchanged() {
    runs(
        r#"
function f(x: any, k: any) {
  while (k) {
    if (typeof x === "object") { break; } else { continue; }
    holder.hit = { h: 1 };
  }
}
f({}, 1);
"#,
    );
}

/// Fail case 9: the `finally` after an exit inside `try` still runs.
#[test]
fn finally_after_an_exit_in_try_runs() {
    runs(
        r#"
function f(x: any) {
  try { if (typeof x === "object") return; holder.keep = 1; } finally { holder.hit = { h: 1 }; }
}
f({});
"#,
    );
}

/// Hoisting: a function declared in the dead rest is still declared and
/// callable from the live branch.
#[test]
fn function_declared_in_a_dead_rest_is_still_declared() {
    runs(
        r#"
function f(x: any) {
  if (typeof x === "object") { return h(); }
  function h() { holder.hit = { h: 1 }; return 1; }
  return 0;
}
f({});
"#,
    );
}

/// Hoisting: a `var` declared in the dead rest is a binding the live branch
/// writes and reads.
#[test]
fn var_declared_in_a_dead_rest_is_still_a_binding() {
    runs(
        r#"
function f(x: any) {
  if (typeof x === "object") { w = { h: 1 }; holder.hit = w; return; }
  var w: any = null;
}
f({});
"#,
    );
}

/// Fail case 10: a labelled break leaves only the rest of its own list;
/// what follows the labelled statement runs.
#[test]
fn labelled_break_kills_only_the_rest_of_its_list() {
    runs(
        r#"
(globalThis as any).x = {};
function f() {
  lab: { if (typeof (globalThis as any).x === "object") break lab; holder.keep = 2; }
  holder.hit = { h: 1 };
}
f();
"#,
    );
    never(
        r#"
function f(xs: any[]) {
  outer: for (const x of xs) {
    for (const y of xs) {
      if (typeof Math === "object") continue outer;
      holder.hit = { h: 1 };
    }
  }
}
f([{}, {}]);
"#,
    );
}

/// A switch case after an exiting `if` is its own list: reached by its label.
#[test]
fn switch_case_after_an_exit_runs() {
    runs(
        r#"
function f(x: any, k: number) {
  switch (k) {
    case 1:
      if (typeof x === "object") break;
      holder.keep = 2;
    case 2:
      holder.hit = { h: 1 };
  }
}
f({}, 1); f({}, 2);
"#,
    );
}

/// Async step arms keep the enclosing arm: the code after an `await` runs.
#[test]
fn code_after_await_runs() {
    runs(
        r#"
async function f(x: any) {
  if (typeof x === "function") return;
  await Promise.resolve(1);
  holder.hit = { h: 1 };
}
f({});
"#,
    );
    runs(
        r#"
async function g() { throw new Error("e"); }
async function f() {
  try { await g(); } catch (e) { holder.hit = { h: 1 }; }
}
f();
"#,
    );
}

/// Fail case 12 (pino transport.js): the rest after `if (a && b) throw`
/// runs, and its stores still land on the options object.
#[test]
fn pino_rest_after_a_throw_runs() {
    runs(
        r#"
function transport(options: any) {
  const { target, targets } = options;
  if (target && targets) { throw new Error("only one of target or targets"); }
  options.k = { h: 1 };
  holder.hit = options.k;
}
transport({ target: "x" });
"#,
    );
}

// ------------------------------------------------------- (C) global names

#[test]
fn global_store_in_a_dead_arm_stores_nothing() {
    never(
        r#"
(globalThis as any).x = {};
function f() { if (typeof (globalThis as any).x === "function") { (globalThis as any).g1 = { h: 1 }; } }
f();
holder.hit = (globalThis as any).g1;
"#,
    );
}

#[test]
fn module_global_write_in_a_dead_arm_writes_nothing() {
    never(
        r#"
let g: any = null;
(globalThis as any).x = {};
function f() { if (typeof (globalThis as any).x === "function") { g = { h: 1 }; } }
f();
holder.hit = g;
"#,
    );
}

/// The last fail case: a region dead only under a test on a global that
/// another module assigns later stays live.
#[test]
fn test_on_a_global_another_module_assigns_turns_live() {
    let a = r#"
const holder: any = { hit: null, keep: null };
export function probe() {
  if (typeof (globalThis as any).later === "function") { holder.hit = { h: 1 }; }
}
holder.keep = { k: 1 };
console.log(holder);
"#;
    let b = r#"
import { probe } from "./a";
probe();
(globalThis as any).later = function () { return 1; };
probe();
"#;
    runs_pf(&whole(&[("a", a), ("b", b)]));
}

/// Real code: interpreted or unmodeled writes are ⊤ and keep the region live.
#[test]
fn unseen_code_keeps_the_polyfill_rest_live() {
    runs_pf(&facts(&unseen(&src(r#"
function polyfill() {
  if (typeof globalThis === "object") return;
  holder.hit = { h: 1 };
}
polyfill();
"#))));
}

fn store_verdicts(pf: &ProgramFacts, key: &str) -> Vec<crate::Verdict> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && s.access.is_store())
        .map(|s| s.verdict.clone())
        .collect()
}

/// Fail case 12 (pino transport.js, Storage rung r07): the stores in the
/// rest after `if (target && targets) throw` onto the fresh `options`
/// literal stay known-object stores.
#[test]
fn pino_rest_stores_stay_known_object_stores() {
    let pf = facts(
        r#"
import { join } from "path";
function buildStream(t: any, o: any, w: any, s: any, n: any) { return [t, o, w, s, n]; }
function transport(fullOptions: any) {
  const { pipeline, targets, levels, dedupe, worker = {}, sync = false } = fullOptions;
  const options = { ...fullOptions.options };
  const bundlerOverrides = (typeof globalThis === "object" &&
    Object.prototype.hasOwnProperty.call(globalThis, "__bundlerPathsOverrides") &&
    (globalThis as any).__bundlerPathsOverrides &&
    typeof (globalThis as any).__bundlerPathsOverrides === "object")
    ? (globalThis as any).__bundlerPathsOverrides
    : Object.create(null);
  let target = fullOptions.target;
  if (target && targets) {
    throw new Error("only one of target or targets can be specified");
  }
  if (targets) {
    target = bundlerOverrides["pino-worker"] || join("/", "worker.js");
    options.targets = targets.filter((dest: any) => dest.target).map((dest: any) => {
      return { ...dest, target: fixTarget(dest.target) };
    });
  } else if (pipeline) {
    options.pipelines = [pipeline];
  }
  if (levels) {
    options.levels = levels;
  }
  if (dedupe) {
    options.dedupe = dedupe;
  }
  options.pinoWillSendConfig = true;
  const name = (targets || pipeline) ? "pino.transport" : target;
  return buildStream(fixTarget(target), options, worker, sync, name);
  function fixTarget(origin: any) {
    origin = bundlerOverrides[origin] || origin;
    return origin;
  }
}
console.log(transport({ target: "pino/file", options: { destination: 1 } }));
console.log(transport({ targets: [{ target: "a" }], levels: { x: 1 }, dedupe: true }));
"#,
    );
    for k in ["pinoWillSendConfig", "levels", "dedupe", "targets"] {
        assert_eq!(
            store_verdicts(&pf, k),
            vec![crate::Verdict::KnownObjectStore],
            "{k}\n{}",
            pf.dump_text()
        );
    }
}

/// Left out: (A) and (B) take no test of a parameter, a local or a closure
/// variable (`bool_value::context_free`): its values differ per run and
/// closure context, and a per-run gate on the rest merged keyed require runs
/// and per-context births (`require_literal_runs::keyed_run_*`,
/// `decls::decls_filter_result_is_one_object_per_closure_context`). Such an
/// arm is decided per run by the values of its operand (R-TYPEOF-STR with
/// R-PRIM-EQ, `tests/typeof_str.rs`): here one call passes a value that may
/// be anything, so the arm stays live; the rest after an exiting `if` on a
/// parameter stays live whatever the parameter holds.
#[test]
fn a_parameter_test_leaves_its_regions_live() {
    runs(
        r#"
function f(x: any) { if (typeof x === "function") { holder.hit = { h: 1 }; } }
f({ a: 1 }); f((globalThis as any)[process.argv[2]]());
"#,
    );
    runs(
        r#"
function f(x: any) {
  if (typeof x === "object") return;
  holder.hit = { h: 1 };
}
f({});
"#,
    );
}
