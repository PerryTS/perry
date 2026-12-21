use super::*;
use crate::model::prim;
use perry_hir::{walker::module_for_each_expr, Expr};
use std::collections::BTreeMap;

fn lower(src: &str) -> perry_hir::Module {
    let ast = perry_parser::parse_typescript(src, "t.ts").unwrap();
    let mut m = perry_hir::lower_module(&ast, "t", "t.ts").unwrap();
    perry_transform::lower_async_module_body(&mut m);
    perry_transform::transform_async_to_generator(&mut m);
    perry_transform::transform_generators(&mut m);
    m
}

fn pairs(m: &perry_hir::Module) -> usize {
    let mut counts = BTreeMap::<u32, [usize; 2]>::new();
    module_for_each_expr(m, &mut |e| {
        if let Expr::AwaitSite { site, resume, .. } = e {
            counts.entry(*site).or_default()[usize::from(*resume)] += 1;
        }
    });
    for pair in counts.values() {
        assert_eq!(*pair, [1, 1]);
    }
    counts.len()
}

#[test]
fn two_fulfillments_and_a_non_promise_do_not_share_results() {
    let m = lower(
        r#"
        class A { a = 1 }
        class B { b = 2 }
        async function first() { return new A(); }
        async function second() { return new B(); }
        async function run() {
            const x = await first();
            const y = await second();
            console.log(x.a, y.b, await 3);
        }
        run();
    "#,
    );
    assert_eq!(pairs(&m), 3);
    let cfg = FactsConfig {
        verify_facts: true,
        ..Default::default()
    };
    let pf = compute(&[("t.ts".into(), &m)], &cfg);
    let mb = pf.bindings_for("t.ts").unwrap();
    let results: Vec<_> = mb
        .locals
        .iter()
        .filter(|(_, b)| b.await_site)
        .map(|(_, b)| (b.prims, b.class_ids.clone(), b.other))
        .collect();
    assert_eq!(results.len(), 3);
    for c in &m.classes {
        assert!(results.contains(&(0, vec![c.id], false)), "{results:?}");
    }
    assert!(results.contains(&(prim::NUM, vec![], false)), "{results:?}");
}

#[test]
fn pairs_survive_control_flow_and_distinct_step_bodies() {
    let m = lower(
        r#"
        const f = async () => { return await 1; };
        class C { async m() {
            try {
                for (let i=0; i<3; i++) { const x = await f(); console.log(x); }
                await Promise.reject(2);
            } catch (e) { console.log(await e); }
        } }
        await new C().m();
    "#,
    );
    assert_eq!(pairs(&m), 5);
}

#[test]
fn every_suspension_has_a_distinct_pair() {
    let body = "await 0;".repeat(257);
    let m = lower(&format!("async function run() {{ {body} }} run();"));
    assert_eq!(pairs(&m), 257);
}

#[test]
fn generator_inputs_are_not_await_results() {
    let m = lower("function* g() { const n = yield 1; return n; } g().next();");
    assert_eq!(pairs(&m), 0);
}

#[test]
fn a_non_callable_reaction_forwards_the_fulfillment() {
    let m = lower(
        r#"
        async function run() {
            const pass = Promise.resolve("pass").then(7 as any);
            const changed = Promise.resolve("input").then(() => 3);
            console.log(await pass, await changed);
        }
        run();
    "#,
    );
    let cfg = FactsConfig {
        verify_facts: true,
        ..Default::default()
    };
    let pf = compute(&[("t.ts".into(), &m)], &cfg);
    let mb = pf.bindings_for("t.ts").unwrap();
    let mut prims: Vec<_> = mb
        .locals
        .iter()
        .filter(|(_, b)| b.await_site)
        .map(|(_, b)| b.prims)
        .collect();
    prims.sort_unstable();
    assert_eq!(prims, [prim::NUM, prim::STR]);
}

#[test]
fn terminate_fulfills_with_an_exit_code_or_undefined() {
    let m = lower(
        r#"
        const wt = require("node:worker_threads");
        const W: any = wt.Worker;
        const w: any = new W(String(process.argv[2]));
        async function run() {
            console.log(await w.terminate());
        }
        run();
    "#,
    );
    let cfg = FactsConfig {
        verify_facts: true,
        ..Default::default()
    };
    let pf = compute(&[("t.ts".into(), &m)], &cfg);
    let mb = pf.bindings_for("t.ts").unwrap();
    let mut results = mb.locals.iter().filter(|(_, b)| b.await_site);
    let (_, b) = results.next().unwrap();
    assert_eq!(b.prims, prim::NUM | prim::UNDEF);
    assert!(!b.top && !b.other && b.class_ids.is_empty());
    assert!(results.next().is_none());
}
