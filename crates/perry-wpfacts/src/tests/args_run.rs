//! Rule R-ARGS-RUN: the rest array or `arguments` object of the run no
//! site, object or value keys (the no-context run: an escaped function's
//! unknown callers, a widened run) is born in that run, one token per
//! (template, the run's function value) (`Maker::Run`). Each call creates a
//! fresh object from its own argumentsList (ECMA-262 10.2.11 steps 22/26,
//! 10.4.4.6 step 6, 10.4.4.7 step 17, 8.6.3), so calls of different
//! function values never share it. It is never the template token, the
//! body's observation of every call's arguments: no run reads or escapes
//! through an observation token, so a run holding only the template lost
//! what unknown code passed in and what the run handed to unknown code
//! (main printed `str undefined` where node prints `str1 7`).
//! `PERRY_FACTS_ARGSRUN=0` (`argsrun_off`) restores the template: the
//! soundness tests go red.

use super::*;

/// An ES module (`export {}`): strict code, unmapped `arguments`.
fn strict(src: &str) -> ProgramFacts {
    let src = format!("export {{}};\n{src}");
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(&src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

/// Whether the template holding field `key` escapes.
fn escapes(pf: &ProgramFacts, key: &str) -> bool {
    pf.templates
        .iter()
        .filter(|t| t.display.starts_with("t."))
        .find(|t| t.fields.iter().any(|f| f.key == key))
        .unwrap_or_else(|| panic!("no t.* template with field {key}\n{}", pf.dump_text()))
        .escape
        .is_some()
}

const HEAD: &str = "const unknown: any = new Function(process.argv[2])();
     class C { cc = 1; } class D { dd = 1; } class W { ww = 1; } class V { vv = 1; }
";

/// A known static call hands its rest array to unknown code: unknown code
/// can write anything into the argument (`r[0].c = \"str\"`), so `C`
/// escapes (repro r1b: node `str1 7`).
#[test]
fn a_rest_array_handed_to_unknown_code_escapes_its_elements() {
    let pf = strict(&format!(
        "{HEAD}class G {{ static g(...r: any[]): any {{ unknown(r); return 0; }} }}
         G.g(new C()); console.log(new D().dd);"
    ));
    assert!(escapes(&pf, "cc"), "{}", pf.dump_text());
}

/// The `arguments` twin of the rest repro r1b.
#[test]
fn an_arguments_object_handed_to_unknown_code_escapes_its_elements() {
    let pf = strict(&format!(
        "{HEAD}class G {{ static g(): any {{ unknown(arguments); return 0; }} }}
         G.g(new C()); console.log(new D().dd);"
    ));
    assert!(escapes(&pf, "cc"), "{}", pf.dump_text());
}

/// An escaped function reads its rest array: unknown code calls it with
/// its own object, so `r[0]` is an unknown value, and what the run stores
/// on it (`W`) is seen by unknown code (repro r2b: node `str1 7`).
#[test]
fn an_escaped_rest_reader_stores_into_unknown_elements() {
    let pf = strict(&format!(
        "{HEAD}class E {{ static e(...r: any[]): any {{ r[0].w = new W(); return 0; }} }}
         unknown.f = E.e; E.e(new V());"
    ));
    assert!(escapes(&pf, "ww"), "{}", pf.dump_text());
}

/// The `arguments` twin of the rest repro r2b.
#[test]
fn an_escaped_arguments_reader_stores_into_unknown_elements() {
    let pf = strict(&format!(
        "{HEAD}class E {{ static e(): any {{ arguments[0].w = new W(); return 0; }} }}
         unknown.f = E.e; E.e(new V());"
    ));
    assert!(escapes(&pf, "ww"), "{}", pf.dump_text());
}

/// Two escaped wrapper values of one function (Effect's `dual`): one body
/// sinks its argument, the other reads a field. Each wrapper value's
/// no-context run has its own rest array, so the first sinks what unknown
/// code passes it, and the second's known argument never reaches the first.
#[test]
fn escaped_rest_wrappers_keep_their_own_arguments() {
    let pf = strict(&format!(
        "{HEAD}function dual(body: any): any {{ return function (...r: any[]): any {{ return body(r[0]); }}; }}
         const s = dual((x: any) => {{ x.w = new W(); unknown(x); return 0; }});
         const k = dual((x: any) => x.dd);
         unknown.s = s; unknown.k = k;
         s(new C()); console.log(k(new D()));"
    ));
    assert!(escapes(&pf, "ww"), "{}", pf.dump_text());
    assert!(escapes(&pf, "cc"), "{}", pf.dump_text());
    assert!(!escapes(&pf, "dd"), "{}", pf.dump_text());
}

/// The `arguments` twin: `body.apply(this, arguments)`.
#[test]
fn escaped_arguments_wrappers_keep_their_own_arguments() {
    let pf = strict(&format!(
        "{HEAD}function dual(body: any): any {{ return function (this: any): any {{ return body.apply(this, arguments); }}; }}
         const s = dual((x: any) => {{ x.w = new W(); unknown(x); return 0; }});
         const k = dual((x: any) => x.dd);
         unknown.s = s; unknown.k = k;
         s(new C()); console.log(k(new D()));"
    ));
    assert!(escapes(&pf, "ww"), "{}", pf.dump_text());
    assert!(escapes(&pf, "cc"), "{}", pf.dump_text());
    assert!(!escapes(&pf, "dd"), "{}", pf.dump_text());
}
