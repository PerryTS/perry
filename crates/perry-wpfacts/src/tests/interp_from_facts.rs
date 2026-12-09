//! DECISIONS 235: "interpreted code may run" (E14) comes from the solved
//! facts. The link decision (the dyn-eval interpreter is kept because some
//! member is named `Function`, as in `SymbolFlags.Function`) runs no code by
//! itself. Interpreted code runs from a real eval-like source site once its
//! body runs (DECISIONS 225: a direct eval, a `node:vm` function, whether the
//! HIR calls it directly or through the module object), or from a solved
//! call or construct whose callee may be the Function constructor: the
//! constructor itself, reached through `.constructor` of a function value,
//! passed to a function that calls it, read under a computed key, or given
//! to unknown code (then a ⊤ callee may be it).
//! Once it may run, it reads the program's fields of built-in objects by
//! name (rule R1; DECISIONS 150: it is one summary node over the escaped
//! values): `Math.thr` escapes, so interpreted code may call `thr` and catch
//! the `Thr` it throws (node: `try { Math.thr(2) } catch (e) { leak(e) }`).
//! An escaped function's throw region feeds the escape sink (ESCRAISE,
//! DESIGN SEEDE section 8): `Thr` escapes, and `t.code` is unproven. With
//! that edge dropped, `t.code` stays proven: each test below that expects
//! it unproven turns red.

use super::*;

/// The interpreter is linked; `thr` throws a `Thr` and is a program field
/// of `Math`, which interpreted code reads once it may run; then `{body}`,
/// and with `sources` a real source site in a body that runs.
fn verdict(body: &str, sources: bool) -> Verdict {
    let body = match sources {
        true => {
            format!("{body}\nfunction run(s: string) {{ return eval(s); }} run(process.argv[2]);")
        }
        false => body.to_string(),
    };
    let src = format!(
        r#"
        const SymbolFlags = {{ Function: 16, Class: 32 }};
        class Thr {{ code = 4; }}
        function thr(n: number) {{ if (n > 1) throw new Thr(); return n; }}
        (Math as any).thr = thr;
        {body}
        const t = new Thr();
        console.log(SymbolFlags.Function, t.code);
        "#
    );
    let cfg = FactsConfig {
        dynamic_code: Some("E14 test: a member named Function".into()),
        ..Default::default()
    };
    site(&facts_with(&src, cfg), "code").verdict.clone()
}

fn proven(v: &Verdict) -> bool {
    !matches!(v, Verdict::No(_))
}

/// node: prints `16 4`; nothing builds a function from source.
#[test]
fn the_link_decision_alone_runs_no_interpreted_code() {
    let v = verdict("", false);
    assert!(proven(&v), "{v:?}");
}

/// node: `(function () {}).constructor` is `Function`; prints `16 4`.
#[test]
fn the_constructor_of_a_function_value_runs_interpreted_code() {
    let v = verdict(r#"(function () {}).constructor("return 1")();"#, false);
    assert!(!proven(&v), "{v:?}");
}

/// node: `mk(Function)` builds the function; prints `16 4`.
#[test]
fn the_constructor_called_through_a_parameter_runs_interpreted_code() {
    let v = verdict(
        r#"function mk(c: any) { return c("return 1"); } mk(Function)();"#,
        false,
    );
    assert!(!proven(&v), "{v:?}");
}

/// A real source site runs it once its body runs: node prints `16 4` and
/// the evaluated source may call `Math.thr` and catch the `Thr`.
#[test]
fn a_real_source_site_runs_interpreted_code() {
    let v = verdict("", true);
    assert!(!proven(&v), "{v:?}");
}

/// A source site in a body that never runs runs no code (DECISIONS 225):
/// node prints `16 4`; `never` is never called.
#[test]
fn a_source_site_in_a_body_that_never_runs_runs_no_interpreted_code() {
    let v = verdict("function never(s: string) { return eval(s); }", false);
    assert!(proven(&v), "{v:?}");
}

/// node: `(0, vm.runInNewContext)(src, ctx)` through the module object
/// runs the source; prints `16 4`.
#[test]
fn a_vm_call_through_the_module_object_runs_interpreted_code() {
    let v = verdict(
        r#"const _vm: any = require("vm"); function run(s: string, c: any) { return (0, _vm.runInNewContext)(s, c); } run(process.argv[2], {});"#,
        false,
    );
    assert!(!proven(&v), "{v:?}");
}

/// node: the HIR's direct `vm.runInThisContext(src)`; prints `16 4`.
#[test]
fn a_direct_vm_call_runs_interpreted_code() {
    let v = verdict(
        r#"import * as vm from "node:vm"; function run(s: string) { return vm.runInThisContext(s); } run(process.argv[2]);"#,
        false,
    );
    assert!(!proven(&v), "{v:?}");
}

/// node: `new vm.Script(src)` compiles the source its methods run.
#[test]
fn a_vm_script_runs_interpreted_code() {
    let v = verdict(
        r#"const _vm: any = require("vm"); function run(s: string) { return new _vm.Script(s).runInThisContext(); } run(process.argv[2]);"#,
        false,
    );
    assert!(!proven(&v), "{v:?}");
}

/// A computed `require` holds every builtin module object, `node:vm`'s
/// included; `os.platform()` through it names no member the realm declares
/// on `node:vm`, so it runs no code; node prints `16 4` and the platform.
#[test]
fn a_computed_require_calling_a_key_vm_lacks_runs_no_interpreted_code() {
    let v = verdict(
        r#"import { createRequire } from "node:module"; const req: any = createRequire(import.meta.url); function load(n: string): any { return req(n); } const os: any = load(["o", "s"].join("")); console.log(os.platform());"#,
        false,
    );
    assert!(proven(&v), "{v:?}");
}

/// The same computed `require` naming `vm`: `runInNewContext` is a member
/// the realm declares on `node:vm`, so the call runs the source; node
/// prints `16 4`.
#[test]
fn a_computed_require_calling_a_vm_member_runs_interpreted_code() {
    let v = verdict(
        r#"import { createRequire } from "node:module"; const req: any = createRequire(import.meta.url); function load(n: string): any { return req(n); } const vm: any = load(["v", "m"].join("")); vm.runInNewContext(process.argv[2], {});"#,
        false,
    );
    assert!(!proven(&v), "{v:?}");
}

/// A `node:vm` call in a body that never runs runs no code; prints `16 4`.
#[test]
fn a_vm_call_in_a_body_that_never_runs_runs_no_interpreted_code() {
    let v = verdict(
        r#"const _vm: any = require("vm"); function never(s: string, c: any) { return (0, _vm.runInNewContext)(s, c); }"#,
        false,
    );
    assert!(proven(&v), "{v:?}");
}

/// A value from unmodeled code that no one gave the Function constructor is
/// not it (closed world): `hostFn` is never assigned, so in node the call
/// throws a TypeError before any source is built.
#[test]
fn a_top_callee_without_the_constructor_runs_no_interpreted_code() {
    let v = verdict(
        r#"const u: any = (globalThis as any).hostFn; if (u) u("return 1")();"#,
        false,
    );
    assert!(proven(&v), "{v:?}");
}

/// node: `F` is `Function` for `k = "Function"`; prints `16 4`.
#[test]
fn a_computed_global_read_may_be_the_constructor() {
    let v = verdict(
        r#"const k = String(SymbolFlags.Class).length > 1 ? "Function" : "Object"; const F: any = (globalThis as any)[k]; F("return 1")();"#,
        false,
    );
    assert!(!proven(&v), "{v:?}");
}

/// node: `f[k]` is `Function` for `k = "constructor"`; prints `16 4`.
#[test]
fn a_computed_constructor_key_on_a_function_may_be_the_constructor() {
    let v = verdict(
        r#"function f() {} const k = String(SymbolFlags.Class).length > 1 ? "constructor" : "name"; (f as any)[k]("return 1")();"#,
        false,
    );
    assert!(!proven(&v), "{v:?}");
}

/// node: unknown code given `Function` may call it; prints `16 4`.
#[test]
fn the_constructor_given_to_unknown_code_runs_interpreted_code() {
    let v = verdict(
        r#"import "unseen-host";
const sink: any = (globalThis as any).hostSink; if (sink) sink(Function);"#,
        false,
    );
    assert!(!proven(&v), "{v:?}");
}

/// node: `F` is `Function`; prints `16 4`.
#[test]
fn a_direct_call_of_the_constructor_runs_interpreted_code() {
    let v = verdict(r#"const F = Function; F("return 1")();"#, false);
    assert!(!proven(&v), "{v:?}");
}

/// node: prints `16 4`.
#[test]
fn a_direct_construct_of_the_constructor_runs_interpreted_code() {
    let v = verdict(r#"const F: any = Function; new F("return 1")();"#, false);
    assert!(!proven(&v), "{v:?}");
}

/// node: the global holds `Function` once stored; prints `16 4`.
#[test]
fn the_constructor_stored_into_a_global_runs_interpreted_code() {
    let v = verdict(
        r#"(globalThis as any).hostFn = Function; const u: any = (globalThis as any).hostFn; u("return 1")();"#,
        false,
    );
    assert!(!proven(&v), "{v:?}");
}

/// Iterating a value from unmodeled code yields its elements, never a
/// function's `constructor`: calling one runs no interpreted code (node:
/// `hostList` is undefined; prints `16 4`).
#[test]
fn an_element_of_a_top_value_is_not_the_constructor() {
    let v = verdict(
        r#"const xs: any = (globalThis as any).hostList; if (xs) for (const f of xs) f("return 1");"#,
        false,
    );
    assert!(proven(&v), "{v:?}");
}

/// KEEP: a real source site still runs interpreted code beside the handed
/// constructor (node: prints `16 4`).
#[test]
fn the_constructor_given_to_unknown_code_with_a_source_site_runs_interpreted_code() {
    let v = verdict(
        r#"const unknown: any = (globalThis as any)[process.argv[2]];
if (unknown) unknown(Function);"#,
        true,
    );
    assert!(!proven(&v), "{v:?}");
}
