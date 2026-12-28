//! R-GEN-NOT-CALLABLE: a generator object has no [[Call]] and no
//! [[Construct]] (ECMA-262 27.5 / 27.6: an ordinary object). Call (7.3.13
//! step 2) and Construct of it throw a TypeError; its body resumes only
//! through GeneratorResume / GeneratorResumeAbrupt (27.5.3.3, 27.5.3.4),
//! which `next` / `return` / `throw` reach with the generator as `this`.
//! The model's token of a generator object is its step closure: a call of
//! it bound that closure as an ordinary function, once per receiver.

use super::*;

fn hit_runs(src: &str, sabotage: Option<&str>) -> bool {
    let src = format!("function hit(...a: any[]): any {{ return 1; }}\n{src}");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    perry_transform::transform_generators(&mut hir);
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(pf.body_reach.complete, "activated");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "hit")
        .expect("hit")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

/// `body` is never stepped by the protocol: only a call of the generator
/// object `g` could run it.
const SYNC: &str = "function* body(this: any): any { hit(); yield 1; }\nconst g: any = body();\n";
const ASYNC: &str =
    "async function* body(this: any): any { hit(); yield 1; }\nconst g: any = body();\n";

/// Calls of the generator object: each throws a TypeError.
const CALLS: &[(&str, &str)] = &[
    ("plain call", "try { g(); } catch (e) { console.log(1); }"),
    (
        "plain call with an argument",
        "try { g(5); } catch (e) { console.log(1); }",
    ),
    (
        "Reflect.apply",
        "try { Reflect.apply(g, {}, []); } catch (e) { console.log(1); }",
    ),
    (
        "Function.prototype.call",
        "try { Function.prototype.call.call(g, {}); } catch (e) { console.log(1); }",
    ),
    (
        "Function.prototype.call on itself",
        "try { Function.prototype.call.call(g, g); } catch (e) { console.log(1); }",
    ),
    ("new", "try { new g(); } catch (e) { console.log(1); }"),
    (
        "a method call",
        "const box: any = { g }; try { box.g(); } catch (e) { console.log(1); }",
    ),
    (
        "a callback",
        "try { [1].map(g); } catch (e) { console.log(1); }",
    ),
];

#[test]
fn a_call_of_a_generator_object_runs_no_body() {
    for head in [SYNC, ASYNC] {
        for (name, tail) in CALLS {
            assert!(!hit_runs(&format!("{head}{tail}"), None), "{name}: {head}");
        }
    }
}

/// The negative control: the calls the model bound to the step closure.
#[test]
fn without_the_rule_the_step_closure_ran_as_a_function() {
    for (name, tail) in CALLS {
        if matches!(*name, "plain call" | "Reflect.apply" | "a method call") {
            assert!(
                hit_runs(&format!("{SYNC}{tail}"), Some("gencall")),
                "{name}"
            );
        }
    }
}

/// The protocol still runs the body, through `call` and `apply` too.
const PROTOCOL: &[(&str, &str)] = &[
    (
        "next",
        "function* b(): any { hit(); yield 1; } console.log(b().next().value);",
    ),
    (
        "next.call",
        "function* b(): any { hit(); yield 1; } const g: any = b(); console.log(g.next.call(g).value);",
    ),
    (
        "Reflect.apply of next",
        "function* b(): any { hit(); yield 1; } const g: any = b(); console.log(Reflect.apply(g.next, g, []).value);",
    ),
    (
        "return",
        "function* b(): any { try { yield 1; } finally { hit(); } } const g: any = b(); g.next(); g.return(2);",
    ),
    (
        "throw",
        "function* b(): any { try { yield 1; } catch (e) { hit(); } } const g: any = b(); g.next(); g.throw(2);",
    ),
    (
        "for-of",
        "function* b(): any { hit(); yield 1; } for (const x of b()) console.log(x);",
    ),
    (
        "spread",
        "function* b(): any { hit(); yield 1; } console.log([...b()].length);",
    ),
    (
        "destructuring",
        "function* b(): any { hit(); yield 1; } const [x] = b(); console.log(x);",
    ),
    (
        "yield*",
        "function* b(): any { hit(); yield 1; } function* o(): any { yield* b(); } for (const x of o()) console.log(x);",
    ),
    (
        "a computed key",
        "function* b(): any { hit(); yield 1; } const g: any = b(); const k: string = process.argv[2]; g[k]();",
    ),
    (
        "async next",
        "async function* b(): any { hit(); yield 1; } b().next();",
    ),
    (
        "for await",
        "async function* b(): any { hit(); yield 1; } async function run() { for await (const x of b()) console.log(x); } run();",
    ),
    (
        "a function stored on the generator object",
        "function* b(): any { yield 1; } const g: any = b(); g.f = hit; g.f();",
    ),
];

#[test]
fn the_protocol_still_runs_the_body() {
    for (name, src) in PROTOCOL {
        assert!(hit_runs(src, None), "{name}");
    }
}

/// `typeof` of a generator object is "object", and a Proxy of one gets no
/// [[Call]] (10.5.14 ProxyCreate step 7).
#[test]
fn a_generator_object_is_no_function_value() {
    for head in [SYNC, ASYNC] {
        let guard = format!(
            "{head}function pick(x: any): any {{ return typeof x === \"function\" ? x : null; }}\n\
             const r: any = pick(g);\nif (r) {{ r.next(); }}"
        );
        assert!(!hit_runs(&guard, None), "typeof guard: {head}");
        let proxy = format!(
            "{head}const p: any = new Proxy(g, {{}});\ntry {{ p(); }} catch (e) {{ console.log(1); }}"
        );
        assert!(!hit_runs(&proxy, None), "proxy: {head}");
        let other = format!(
            "{head}function pick(x: any): any {{ return typeof x === \"object\" ? x : null; }}\n\
             const r: any = pick(g);\nif (r) {{ r.next(); }}"
        );
        assert!(hit_runs(&other, None), "typeof object: {head}");
    }
}

/// The statement after a call that only throws does not run; the handler
/// does.
#[test]
fn the_handler_runs_after_the_call() {
    for head in [SYNC, ASYNC] {
        let src = format!("{head}try {{ g(); }} catch (e) {{ hit(); }}");
        assert!(hit_runs(&src, None), "{head}");
    }
}
