//! The value parameter of a plain-async step holds what the run-time
//! parameter holds: the first call's `undefined`, each awaited value, and
//! each awaited promise's reason.

use super::*;
use crate::model::prim;

fn lower(src: &str) -> perry_hir::Module {
    let ast = perry_parser::parse_typescript(src, "t.ts").unwrap();
    let mut m = perry_hir::lower_module(&ast, "t", "t.ts").unwrap();
    perry_transform::lower_async_module_body(&mut m);
    perry_transform::transform_async_to_generator(&mut m);
    perry_transform::transform_generators(&mut m);
    m
}

/// The ids of every binding (a `let` or a parameter) named `name`.
fn ids(m: &perry_hir::Module, name: &str) -> Vec<u32> {
    let text = format!("{m:?}");
    let tail = format!(", name: \"{name}\"");
    let mut out = Vec::new();
    for (at, _) in text.match_indices(&tail) {
        let head = &text[..at];
        let start = head.rfind("id: ").expect("an id before the name") + 4;
        out.push(head[start..].parse().expect("a numeric id"));
    }
    out.sort_unstable();
    out.dedup();
    assert!(!out.is_empty(), "no binding named {name}");
    out
}

fn facts(src: &str, name: &str) -> Vec<crate::bindings::BindingFacts> {
    let m = lower(src);
    let pf = compute(&[("t.ts".into(), &m)], &FactsConfig::default());
    let mb = pf.bindings_for("t.ts").unwrap();
    ids(&m, name)
        .into_iter()
        .map(|id| {
            mb.locals
                .iter()
                .find(|(l, _)| *l == id)
                .unwrap_or_else(|| panic!("no facts for {name} ({id})"))
                .1
                .clone()
        })
        .collect()
}

const MODULE_BODY: &str = r#"
    await 0;
    let r: any = 1;
    try { await Promise.reject({ k: "text" }); } catch (e: any) { r = e; }
    console.log(typeof r, r.k);
    await 2;
"#;

const FUNCTION: &str = r#"
    async function f() {
        await 0;
        let r: any = 1;
        try { await Promise.reject({ k: "text" }); } catch (e: any) { r = e; }
        console.log(typeof r, r.k);
        await 2;
    }
    f();
"#;

fn holds_reason(b: &crate::bindings::BindingFacts) -> bool {
    b.other || !b.class_ids.is_empty() || b.top
}

fn check(src: &str) {
    for b in facts(src, "__step_value") {
        assert!(b.prims & prim::UNDEF != 0, "first call: {:#x}", b.prims);
        assert!(b.prims & prim::NUM != 0, "awaited values: {:#x}", b.prims);
        assert!(holds_reason(&b), "the reason: {:?}", b.class_ids);
    }
    for b in facts(src, "__throw_val") {
        assert!(holds_reason(&b), "the reason: {:?}", b.class_ids);
    }
    // What `await` delivers stays apart from the reasons.
    for name in ["__val", "__gen_sent"] {
        for b in facts(src, name) {
            assert!(
                !holds_reason(&b),
                "{name} holds a reason: {:?}",
                b.class_ids
            );
            assert!(b.prims & prim::NUM != 0, "{name}: {:#x}", b.prims);
            assert!(b.prims & prim::UNDEF != 0, "{name}: {:#x}", b.prims);
        }
    }
}

#[test]
fn a_rejected_top_level_await_reaches_the_step_parameter() {
    check(MODULE_BODY);
}

#[test]
fn a_rejected_await_reaches_the_step_parameter_of_a_function() {
    check(FUNCTION);
}

#[test]
fn a_step_without_a_rejection_still_takes_the_first_call() {
    for src in [
        "await 0; await 2; console.log(1);",
        "async function f() { await 0; await 2; } f();",
    ] {
        for b in facts(src, "__step_value") {
            assert!(b.prims & prim::UNDEF != 0, "{src}: {:#x}", b.prims);
        }
    }
}

/// The negative control: without the reason the parameter of the module body
/// holds primitives alone.
#[test]
fn stepreason_sabotage_loses_the_reason() {
    let m = lower(MODULE_BODY);
    let cfg = FactsConfig {
        sabotage: Some("stepreason".into()),
        ..Default::default()
    };
    let pf = compute(&[("t.ts".into(), &m)], &cfg);
    let mb = pf.bindings_for("t.ts").unwrap();
    for id in ids(&m, "__step_value") {
        let b = &mb.locals.iter().find(|(l, _)| *l == id).unwrap().1;
        assert!(!holds_reason(b), "{:?}", b.class_ids);
    }
}
