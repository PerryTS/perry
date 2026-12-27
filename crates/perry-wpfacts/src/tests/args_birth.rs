//! Rule R-ARGS-BIRTH: a function's `arguments` object is created per call
//! (ECMA-262 10.2.11 FunctionDeclarationInstantiation step 22) and filled
//! from that call's argumentsList (CreateUnmappedArgumentsObject 10.4.4.6
//! step 6, CreateMappedArgumentsObject 10.4.4.7 step 17), as a rest array is
//! (10.2.11 step 26, 8.6.3). So R-RUN-IMAGE never images it: each per-site
//! run of a function that reads `arguments` has its own object, and one
//! call never reads another call's arguments through it.
//! `PERRY_FACTS_ARGSBIRTH=0` (`argsbirth_off`) images it again: every
//! per-site run shares one object, and the precision tests go red.
//!
//! The soundness tests check that nothing written through a run's own
//! object is lost: mapped aliasing, a capture by an inner arrow, passing it
//! on, escape to unknown code, generators and async functions, and a
//! function with both `arguments` and a rest parameter.

use super::*;

/// An ES module (`export {}`): strict code, unmapped `arguments`.
fn strict(src: &str) -> ProgramFacts {
    whole(&format!("export {{}};\n{src}"), "t.ts")
}

/// `.cts`: a sloppy script (mapped `arguments` in a simple parameter list).
fn sloppy(src: &str) -> ProgramFacts {
    whole(src, "t.cts")
}

fn whole(src: &str, path: &str) -> ProgramFacts {
    let path = path.to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig::default();
    crate::compute(&[(path, &hir)], &cfg)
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
     class A { aa = 1; } class B { bb = 1; } class S { ss = 1; }
";

// Precision: each red with PERRY_FACTS_ARGSBIRTH=0 (one imaged object for
// every per-site run).

fn solved(src: &str) -> crate::model::Model {
    let src = &format!("export {{}};\n{src}");
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 5_000_000;
    // The switch the build reads (`PERRY_FACTS_ARGSBIRTH=0`) turns it off here too.
    g.m.argsbirth_off = std::env::var("PERRY_FACTS_ARGSBIRTH").is_ok_and(|v| v == "0");
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// The user classes (`A`, `B`) any element or index of token `t` holds.
fn held(m: &crate::model::Model, t: u32) -> std::collections::BTreeSet<String> {
    use crate::model::TokKind;
    let mut ns: Vec<u32> = m
        .fields
        .iter()
        .filter(|((o, _), _)| *o == t)
        .map(|(_, &f)| f)
        .collect();
    ns.extend(m.field_any.get(&t).copied());
    let mut out = std::collections::BTreeSet::new();
    for n in ns {
        for x in m.nodes[n as usize].pts.to_sorted() {
            if let TokKind::Obj(tm, _) = m.toks[x as usize] {
                let d = &m.tmpls[tm as usize].display;
                if d.starts_with("t.ts:") && !d.contains("#") {
                    out.insert(d.clone());
                }
            }
        }
    }
    out
}

/// `w` is called from two sites, `w(new A())` and `w(new B())`: each
/// per-site run's `arguments` object holds only its own call's argument.
fn per_run(w: &str) {
    use crate::model::{NO_CTX, TokKind};
    let src = format!(
        "class A {{ aa = 1; }} class B {{ bb = 1; }}
         {w}
         const p: any = w(new A()); const q: any = w(new B());
         console.log(p, q);"
    );
    let m = solved(&src);
    let args: Vec<u32> = (0..m.toks.len() as u32)
        .filter(|&t| match m.toks[t as usize] {
            TokKind::Obj(tm, c) => {
                c != NO_CTX
                    && matches!(
                        m.tmpls[tm as usize].kind,
                        crate::model::TmplKind::Args { .. }
                    )
            }
            _ => false,
        })
        .filter(|&t| !held(&m, t).is_empty())
        .collect();
    assert!(args.len() >= 2, "an arguments object per run: {args:?}");
    for t in args {
        let h = held(&m, t);
        assert!(
            h.len() <= 1,
            "arguments object {t} holds one call's argument: {h:?}"
        );
    }
}

#[test]
fn an_index_read_sees_only_its_own_call() {
    per_run("function w(): any { return arguments[0]; }");
}

/// `id(...arguments)` spreads the run's own arguments into the callee.
#[test]
fn a_spread_of_arguments_reaches_the_callee() {
    let pf = strict(&format!(
        "{HEAD}function id(x: any): any {{ return x; }} function w(): any {{ return id(...arguments); }}
         const p: any = w(new A()); const q: any = w(new B());
         unknown(q); console.log(p === q);"
    ));
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
}

#[test]
fn arguments_passed_to_a_user_function_see_only_their_own_call() {
    per_run(
        "function pick(a: any): any { return a[0]; } function w(): any { return pick(arguments); }",
    );
}

#[test]
fn arguments_captured_by_an_arrow_see_only_their_own_call() {
    per_run("function w(): any { const g = () => arguments[0]; return g(); }");
}

/// Effect's `dual` (Function.js): `body.apply(this, arguments)`.
#[test]
fn arguments_passed_on_by_apply_see_only_their_own_call() {
    per_run(
        "function body(x: any): any { return x; } function w(this: any): any { return body.apply(this, arguments); }",
    );
}

// Soundness: what one run writes or passes through its own object is seen.

/// A value stored through one run's arguments object, which escapes, is
/// seen by unknown code.
#[test]
fn a_value_stored_through_an_escaping_arguments_object_escapes() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ arguments[1] = new S(); return arguments; }}
         const p: any = w(new A()); const q: any = w(new B());
         unknown(q); console.log(p.length);"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
}

/// A named property stored on an alias of `arguments` escapes with it.
#[test]
fn a_property_stored_on_an_alias_escapes() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ const a: any = arguments; a.extra = new S(); return a; }}
         w(new A()); unknown(w(new B()));"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}

/// `arguments` handed to unknown code escapes every element of that run.
#[test]
fn arguments_handed_to_unknown_code_escape_each_run() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ unknown(arguments); return 0; }}
         w(new A()); w(new B());"
    ));
    assert!(escapes(&pf, "aa"), "{}", pf.dump_text());
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
}

/// `body.apply(this, arguments)` (Effect's `dual`): the callee sees the
/// run's arguments.
#[test]
fn arguments_passed_on_by_apply_reach_the_callee() {
    let pf = strict(&format!(
        "{HEAD}function body(x: any): any {{ unknown(x); return 0; }}
         function w(this: any): any {{ return body.apply(this, arguments); }}
         w(new A()); w(new B());"
    ));
    assert!(escapes(&pf, "aa"), "{}", pf.dump_text());
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
}

/// `const args = arguments; return (self) => body(self, ...args)`: the
/// returned closure reads its own run's arguments.
#[test]
fn arguments_kept_by_a_returned_closure_reach_the_body() {
    let pf = strict(&format!(
        "{HEAD}function body(s: any, x: any): any {{ unknown(x); return s; }}
         function w(): any {{ const args = arguments; return (self: any) => body(self, ...args); }}
         const f: any = w(new A()); const g: any = w(new B()); f(1); g(2);"
    ));
    assert!(escapes(&pf, "aa"), "{}", pf.dump_text());
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
}

/// Sloppy mapped `arguments` (10.4.4.7): a write through `arguments[0]`
/// reaches the parameter, in each run.
#[test]
fn a_mapped_write_reaches_the_parameter_in_each_run() {
    let pf = sloppy(&format!(
        "{HEAD}function m(p: any): any {{ arguments[0] = new S(); return p; }}
         m(new A()); unknown(m(new B()));"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}

/// Sloppy mapped `arguments`: a write to the parameter is read back
/// through `arguments[0]`.
#[test]
fn a_parameter_write_is_read_through_mapped_arguments() {
    let pf = sloppy(&format!(
        "{HEAD}function m(p: any): any {{ p = new S(); return arguments[0]; }}
         m(new A()); unknown(m(new B()));"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}

/// A generator's `arguments` is its call's (10.2.11 runs before the body
/// starts): the yielded value is the argument.
#[test]
fn a_generator_yields_its_calls_arguments() {
    let pf = strict(&format!(
        "{HEAD}function* g(): any {{ yield arguments[0]; }}
         for (const v of g(new A())) unknown(v);
         for (const v of g(new B())) console.log(v);"
    ));
    assert!(escapes(&pf, "aa"), "{}", pf.dump_text());
}

/// An async function's `arguments` is its call's: the awaited result is the
/// argument.
#[test]
fn an_async_function_returns_its_calls_arguments() {
    let pf = strict(&format!(
        "{HEAD}async function h(): Promise<any> {{ await 0; return arguments[0]; }}
         h(new A()).then((v: any) => unknown(v));
         h(new B()).then((v: any) => console.log(v));"
    ));
    assert!(escapes(&pf, "aa"), "{}", pf.dump_text());
}

/// `arguments` beside a rest parameter is every argument (unmapped,
/// 10.2.11 step 18): both the rest array and the object hold the call's own.
#[test]
fn arguments_beside_a_rest_parameter_hold_the_calls_arguments() {
    let pf = strict(&format!(
        "{HEAD}function f(...r: any[]): any {{ return arguments[0]; }}
         const p: any = f(new A(), 1); const q: any = f(new B(), 2);
         unknown(q); console.log(p === q);"
    ));
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
}

/// A function that unknown code calls reads unknown arguments.
#[test]
fn an_escaped_arguments_reader_writes_into_unknown_arguments() {
    let pf = strict(&format!(
        "{HEAD}function e(): any {{ arguments[0].x = new S(); return 0; }}
         unknown.f = e; e(new A()); e(new B());"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}
