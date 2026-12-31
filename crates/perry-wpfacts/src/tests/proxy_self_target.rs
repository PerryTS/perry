//! A Proxy whose target may hold the Proxy itself, or a Proxy of a chain of
//! Proxies (`f = new Proxy(f, h)`): the forward of its [[Call]] or
//! [[Construct]] reaches a Proxy of the chain again. Every forward names its
//! root call (`CallSite::fwd_of`), so it joins the class that call made on
//! that Proxy instead of making a trap call and a forward of its own.
use super::*;

/// The solve of `src` reaches its fixpoint within the work bound: no
/// widening, no abort. A solve that keeps minting forwards stops at the bound
/// (`cycle_stops`) and fails here.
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

/// A subclass whose heritage may be a Proxy of a bound function of itself:
/// the field it reads may hold a function, a bound function of the field's
/// values, a Proxy of them with a construct trap, and the subclass (the
/// solve holds every value the field is given). Its `super()` reaches the
/// bound parent, whose [[Construct]] reaches the Proxy, whose forward
/// constructs the subclass with the Proxy as newTarget (rule PXNEWT) inside
/// the constructor run of the object under construction. That object is
/// born in the birth context of the forward's root call (`proxy_nt_inst`),
/// which the maker walk reads (`proxy_nt_born`), never in the forward the
/// solve minted: the recursion reaches the object it started from (the
/// solve made a new object per level and never finished before).
#[test]
fn a_subclass_of_a_proxy_of_a_bound_self_reaches_its_proxy_birth_again() {
    converges(
        r#"
class Vec { constructor(n?: any) {} }
const lib: any = { Vec };
const V = lib.Vec;
lib.Vec = function Fake(n: any) {};
lib.Vec = V.bind(null, 8);
lib.Vec = new Proxy(V, { construct(t: any, args: any[]) { return { proxied: args.length }; } });
class Sub extends V { constructor() { super(11); } }
Object.defineProperty(lib, "Vec", { value: Sub, writable: true, configurable: true });
console.log(typeof new V(3), JSON.stringify(new lib.Vec()));
"#,
    );
}

/// A Proxy `f` whose target may be `f` or another callable Proxy. Its forward
/// reaches only Proxies, so the cycle of the negative control meets no other
/// check of the limits than the one each nested replay makes.
const CALL_CYCLE: &str = r#"
const q: any = new Proxy((v: number) => v + 1, {});
let f: any = q;
f = new Proxy(f, {});
console.log(f(1));
"#;
const CONSTRUCT_CYCLE: &str = r#"
const Q: any = new Proxy(class { x = 1; }, {});
let C: any = Q;
C = new Proxy(C, {});
console.log(new C().x);
"#;

/// #15705: a cycle that stays inside nested replays stops at the work limit,
/// or (`by_caller`) when the caller asks the analysis to stop. The negative
/// control `proxyfwd` removes the join of a Proxy's forward with its root
/// call, so each forward makes the next one. The control ends by itself at
/// `PROXY_FWD_CUT_CALLS` call sites: when no limit covers a replay, this fails
/// by the size of the graph, before the memory is full.
fn cycle_stops(src: &'static str, by_caller: bool) {
    use crate::solve::proxy::PROXY_FWD_CUT_CALLS;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::{Duration, Instant};
    const LIMIT: u64 = 500_000;
    let stop: &'static AtomicBool = Box::leak(Box::default());
    let progress: &'static crate::Progress = Box::leak(Box::default());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
            let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
            let cfg = FactsConfig {
                max_work: (!by_caller).then_some(LIMIT),
                stop: Some(stop),
                progress: Some(progress),
                sabotage: Some("proxyfwd".to_string()),
                ..FactsConfig::default()
            };
            let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
            let _ = tx.send((pf.stats.aborted, pf.stats.nodes, pf.sites.is_empty()));
        })
        .expect("spawns");
    let start = Instant::now();
    let (aborted, nodes, no_facts) = loop {
        match rx.recv_timeout(Duration::from_millis(1)) {
            Ok(done) => break done,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => panic!("the solve panicked"),
        }
        // `converges` solves such a program in less: this is inside the cycle.
        if by_caller && progress.steps.load(Ordering::Relaxed) > LIMIT {
            stop.store(true, Ordering::Relaxed);
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "the solve does not end"
        );
    };
    // Every forward makes a node.
    assert!(
        nodes < PROXY_FWD_CUT_CALLS,
        "no limit stopped the cycle: {nodes} nodes"
    );
    assert!(aborted && no_facts, "{nodes} nodes");
    assert_eq!(stop.load(Ordering::Relaxed), by_caller);
}

#[test]
fn a_call_cycle_stops_at_the_work_limit() {
    cycle_stops(CALL_CYCLE, false);
}

#[test]
fn a_construct_cycle_stops_at_the_work_limit() {
    cycle_stops(CONSTRUCT_CYCLE, false);
}

#[test]
fn a_call_cycle_stops_when_the_caller_asks() {
    cycle_stops(CALL_CYCLE, true);
}

#[test]
fn a_construct_cycle_stops_when_the_caller_asks() {
    cycle_stops(CONSTRUCT_CYCLE, true);
}

#[test]
fn the_cycle_programs_converge_without_the_control() {
    converges(CALL_CYCLE);
    converges(CONSTRUCT_CYCLE);
}
