//! A Proxy whose target may hold the Proxy itself (`f = new Proxy(f, h)`):
//! the forward of its [[Call]] reaches the Proxy again. That forward is the
//! same call's [[Call]] (`ProxyRec::fwd`), so it joins the class the first
//! call made instead of making a trap call and a forward of its own.
use super::*;

/// The solve of `src` reaches its fixpoint within the work bound: no
/// widening, no abort. A solve that keeps minting forwards widens past the
/// bound and stops at `WIDENED_WORK` times it, so the test fails instead of
/// hanging.
fn converges(src: &str) {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(500_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(
        !pf.stats.aborted && !pf.stats.widened,
        "the solve reaches its fixpoint: {:?}",
        pf.stats
    );
}

#[test]
fn a_proxy_of_itself_without_a_trap_joins_its_call() {
    converges(
        r#"
let callback: any = (v: number) => v + 1;
callback = new Proxy(callback, {});
console.log([1, 2, 3].map(callback).join());
"#,
    );
}

#[test]
fn an_apply_trap_forwarding_to_a_target_that_holds_the_proxy_joins_its_call() {
    converges(
        r#"
const it: any = [1, 2].values();
const originalNext = it.next;
it.next = new Proxy(originalNext, {
  apply(target, receiver, args) { return Reflect.apply(target, receiver, args); },
});
let text = "";
for (const x of it) text += x;
console.log(text);
"#,
    );
}
