//! A Proxy whose target may hold the Proxy itself, or a Proxy of a chain of
//! Proxies (`f = new Proxy(f, h)`): the forward of its [[Call]] or
//! [[Construct]] reaches a Proxy of the chain again. Every forward names its
//! root call (`CallSite::fwd_of`), so it joins the class that call made on
//! that Proxy instead of making a trap call and a forward of its own.
use super::*;

/// The solve of `src` reaches its fixpoint within the work bound: no
/// widening, no abort. This proves convergence only: a solve that keeps
/// minting forwards stays inside the nested replays of one constraint, which
/// charge no work, so a regression hangs rather than failing here.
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

#[test]
fn a_proxy_of_a_proxy_of_itself_joins_its_call() {
    converges(
        r#"
let f: any = (v: number) => v + 1;
f = new Proxy(f, {});
f = new Proxy(f, {});
console.log([1, 2].map(f).join());
"#,
    );
}

#[test]
fn a_construct_through_a_proxy_of_itself_joins_its_call() {
    converges(
        r#"
let C: any = class { x = 1; };
C = new Proxy(C, {});
console.log(new C().x);
"#,
    );
}
