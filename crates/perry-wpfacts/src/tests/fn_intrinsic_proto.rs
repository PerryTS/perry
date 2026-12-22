//! The prototype of a program function is the model's `Function.prototype`
//! only when the function is born with it (`born_with_function_proto`): an
//! async-generator function's is `%AsyncGeneratorFunction.prototype%`,
//! whose `prototype` is `%AsyncGeneratorPrototype%`, and its `next` called
//! on `undefined` returns a rejected promise (SOUND10 G, node-suite
//! generator-intrinsics: the read went through `Function.prototype`, found
//! no `prototype`, and the reject handler was claimed inactive while Node
//! ran it).
use super::*;

fn hit_runs(src: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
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

const HEAD: &str = "function hit() { return 1; }\nasync function* ag() { yield 1; }\n";

#[test]
fn an_async_generator_function_prototype_is_not_function_prototype() {
    let missed = [
        (
            "getPrototypeOf",
            "const AGP: any = Object.getPrototypeOf(ag).prototype; AGP.next.call(undefined).then(() => 0, () => hit());",
        ),
        (
            "__proto__",
            "const AGP: any = (ag as any).__proto__.prototype; AGP.next.call(undefined).then(() => 0, () => hit());",
        ),
    ]
    .into_iter()
    .filter(|(_, body)| !hit_runs(&format!("{HEAD}{body}")))
    .map(|(what, _)| what)
    .collect::<Vec<_>>();
    assert!(missed.is_empty(), "{missed:?}");
}

/// Control: a plain function's prototype stays `Function.prototype`, whose
/// `call` invokes its receiver (the prototype itself), never its argument.
#[test]
fn a_plain_function_prototype_stays_described() {
    assert!(!hit_runs(&format!(
        "{HEAD}function pf() {{ return 0; }}\nconsole.log(Object.getPrototypeOf(pf).call(hit));"
    )));
}

/// Rule FN-KIND-PROTO: the prototype of an async, generator or
/// async-generator function is the intrinsic one of its kind, no unknown
/// value (three.webgpu.js `isPlainObject`: `getPrototypeOf(o) ===
/// Object.prototype`).
#[test]
fn a_function_of_each_kind_has_a_known_prototype() {
    let src = "async function a() {} function* g() {} async function* ag() {} \
        const arrow = async () => 1; const b = a.bind(null); \
        class P { static s = 1; async m() {} } class C extends P {} \
        let eq = 0; \
        for (const o of [a, g, ag, arrow, b, P, C, new P().m, {}, Object.keys]) { \
          if (Object.getPrototypeOf(o) === Object.prototype) eq++; \
          if ((o as any).__proto__ === Function.prototype) eq++; } \
        console.log(eq);";
    let tops = super::generator_proto_of::first_tops(src);
    assert!(tops.is_empty(), "{tops:?}");
}

/// What a program stores on that prototype is read through the function.
#[test]
fn a_store_on_the_kind_prototype_is_read_through_the_function() {
    for f in [
        "async function t() {}",
        "function* t() {}",
        "async function* t() {}",
        "const t = async () => 1;",
    ] {
        let src = format!(
            "function hit() {{ return 1; }}\n{f}\nconst p: any = Object.getPrototypeOf(t); \
             p.run = hit; (t as any).run();"
        );
        assert!(hit_runs(&src), "{f}");
    }
}

/// A relinked function has the prototype it was given.
#[test]
fn a_relinked_async_function_has_its_given_prototype() {
    assert!(hit_runs(
        "function hit() { return 1; }\nasync function t() {}\n\
         Object.setPrototypeOf(t, { run: hit }); (Object.getPrototypeOf(t) as any).run();"
    ));
}

/// The generator protocol members read off the kind's intrinsic prototype
/// check their receiver (ECMA-262 27.5.3.2-4 GeneratorValidate throws a
/// TypeError; 27.6.1.2-4 AsyncGeneratorValidate rejects the returned
/// promise with it, IfAbruptRejectPromise): on any receiver that is no
/// generator of the member's kind the reject handler, or the `catch`, runs.
/// On a generator of the kind the member runs that generator's step.
#[test]
fn a_generator_member_on_a_foreign_receiver_rejects_or_throws() {
    let head = "function hit() { return 1; }\nasync function* ag() { yield 1; }\nfunction* sg() { yield 1; }\n\
        const AGP: any = Object.getPrototypeOf(ag).prototype;\n\
        const GP: any = Object.getPrototypeOf(sg).prototype;\n";
    let mut missed = Vec::new();
    for k in ["next", "return", "throw"] {
        for r in ["undefined", "null", "1", "{}", "sg()"] {
            let body = format!("AGP.{k}.call({r}, 7).then(() => 0, () => hit());");
            if !hit_runs(&format!("{head}{body}")) {
                missed.push(body);
            }
        }
        for r in ["undefined", "null", "1", "{}", "ag()"] {
            let body = format!("try {{ GP.{k}.call({r}, 7); }} catch (e) {{ hit(); }}");
            if !hit_runs(&format!("{head}{body}")) {
                missed.push(body);
            }
        }
    }
    for body in [
        "Reflect.apply(AGP.next, undefined, []).then(() => 0, () => hit());",
        "AGP.return.bind(null)(1).then(() => 0, () => hit());",
        "const n = AGP.throw; n(1).then(() => 0, () => hit());",
        "try { Reflect.apply(GP.next, undefined, []); } catch (e) { hit(); }",
        "try { const n = GP.return; n(1); } catch (e) { hit(); }",
        // A generator of the kind: its own step (a `throw` rethrows).
        "AGP.throw.call(ag(), 7).then(() => 0, () => hit());",
        "AGP.next.call(ag()).then(() => hit());",
        "try { GP.throw.call(sg(), 7); } catch (e) { hit(); }",
    ] {
        if !hit_runs(&format!("{head}{body}")) {
            missed.push(body.to_string());
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}
