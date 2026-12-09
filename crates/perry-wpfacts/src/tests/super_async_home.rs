//! `super.key` in an async or generator method (ECMA-262 10.2.5
//! MakeMethod, 13.3.7.1): the generator transform hoists the method's home
//! binding into a box and writes `ClassMethodHome` into it in the method,
//! while the body runs in the step closure. The reference there starts at
//! the home's [[GetPrototypeOf]] with the method's `this`, as in a plain
//! method; it was an unmodeled construct whose result was ⊤.
use super::*;

fn hit_runs(src: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    perry_transform::transform_async_to_generator(&mut hir);
    perry_transform::transform_generators(&mut hir);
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

const A: &str = r#"
function hit() { return 1; }
class A { m() { return hit(); } get y() { return hit(); } set x(v: any) { hit(); } }
"#;

#[test]
fn super_in_an_async_or_generator_method_starts_at_the_home() {
    let missed = [
        ("async call", "class H extends A { async c() { await 0; return super.m(); } } new H().c();"),
        ("async read", "class H extends A { async r() { await 0; return super.y; } } new H().r();"),
        ("async store", "class H extends A { async w(v: any) { await 0; super.x = v; } } new H().w(1);"),
        ("async arrow", "class H extends A { async c() { await 0; const f = () => super.m(); return f(); } } new H().c();"),
        ("generator call", "class H extends A { *g() { yield super.m(); } } new H().g().next();"),
        ("async static", "class S { static m() { return hit(); } } class H extends S { static async c() { await 0; return super.m(); } } H.c();"),
    ]
    .into_iter()
    .filter(|(_, body)| !hit_runs(&format!("{A}{body}")))
    .map(|(what, _)| what)
    .collect::<Vec<_>>();
    assert!(missed.is_empty(), "{missed:?}");
}

/// Control: the lookup starts at the home's prototype, not at `this`: the
/// derived class's own override is not what `super.m()` calls.
#[test]
fn super_in_an_async_method_skips_the_own_override() {
    let src = "function hit() { return 1; }\nclass A { m() { return 0; } }\nclass H extends A { m() { return hit(); } async c() { await 0; return super.m(); } }\nnew H().c();";
    assert!(!hit_runs(src));
}
