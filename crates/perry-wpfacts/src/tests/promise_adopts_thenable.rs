//! A promise is never fulfilled with a thenable (ECMA-262 27.2.1.3.2
//! Promise Resolve Functions steps 7-15, 27.2.2.1
//! NewPromiseResolveThenableJob): a value whose `then` read is callable is
//! adopted (a native promise passes on its settled value, a program
//! thenable's `then` is called with fresh resolve/reject functions); a
//! value whose `then` read holds no function fulfils as itself. The same
//! rule holds for a resolve function, a then-callback's result,
//! `Promise.resolve` and `await`.
use super::*;

fn sites(pf: &ProgramFacts, key: &str, call: bool) -> Vec<Verdict> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && s.is_call == call)
        .map(|s| s.verdict.clone())
        .collect()
}

fn mono(v: &[Verdict]) -> bool {
    !v.is_empty() && v.iter().all(|v| matches!(v, Verdict::T0Mono))
}

fn open(v: &[Verdict]) -> bool {
    !v.is_empty() && v.iter().any(|v| matches!(v, Verdict::No(_)))
}

const T: &str = "class T { m() { return 1; } }\nclass U { m() { return 2; } }\n";

fn run(src: &str) -> ProgramFacts {
    facts(&format!("{T}{src}"))
}

/// A then-callback returns a promise: the next callback gets its value.
#[test]
fn then_callback_promise_is_adopted() {
    let pf = run(r#"
        Promise.resolve(1)
            .then(() => new Promise<T>((r) => r(new T())))
            .then((t: any) => console.log(t.m()));
    "#);
    let v = sites(&pf, "m", true);
    assert!(mono(&v), "{v:?}\n{}", pf.dump_text());
}

/// A resolve function given a promise adopts it.
#[test]
fn resolver_adopts_a_promise() {
    let pf = run(r#"
        new Promise<any>((res) => res(new Promise<T>((r) => r(new T()))))
            .then((t: any) => console.log(t.m()));
    "#);
    let v = sites(&pf, "m", true);
    assert!(mono(&v), "{v:?}\n{}", pf.dump_text());
}

/// `await` of an async function that returns a promise.
#[test]
fn await_of_returned_promise_is_its_value() {
    let pf = run(r#"
        async function f(): Promise<any> { return new Promise<T>((r) => r(new T())); }
        async function g() { const t: any = await f(); console.log(t.m()); }
        g();
    "#);
    let v = sites(&pf, "m", true);
    assert!(mono(&v), "{v:?}\n{}", pf.dump_text());
}

/// A program thenable: its `then` runs with resolve functions, the next
/// callback gets what it resolves, not the thenable.
#[test]
fn program_thenable_runs_its_then() {
    let pf = run(r#"
        const th: any = { then(settle: any) { settle(new U()); } };
        Promise.resolve(1)
            .then(() => th)
            .then((u: any) => console.log(u.m()));
    "#);
    let v = sites(&pf, "m", true);
    assert!(mono(&v), "{v:?}\n{}", pf.dump_text());
    // `settle(new U())` runs: its callee is the runtime's resolve function.
    let s = sites(&pf, "()", true);
    assert!(
        s.len() == 1 && format!("{s:?}").contains("runtime function"),
        "settle {s:?}\n{}",
        pf.dump_text()
    );
}

/// A data property `then: 5` is no function: the object fulfils as itself.
#[test]
fn noncallable_then_fulfils_with_itself() {
    let pf = run(r#"
        Promise.resolve(1)
            .then(() => ({ then: 5, k() { return 3; } }))
            .then((o: any) => console.log(o.k()));
    "#);
    let v = sites(&pf, "k", true);
    assert!(mono(&v), "{v:?}\n{}", pf.dump_text());
}

/// Control: an own `then` of unknown code on the inner promise.
#[test]
fn unknown_own_then_stays_open() {
    let pf = run(r#"
        Promise.resolve(1)
            .then(() => {
                const p: any = new Promise<T>((r) => r(new T()));
                p.then = new Function(process.argv[2]);
                return p;
            })
            .then((t: any) => console.log(t.m()));
    "#);
    let v = sites(&pf, "m", true);
    assert!(open(&v), "{v:?}\n{}", pf.dump_text());
}

/// Control: an executor of unknown code.
#[test]
fn unknown_executor_stays_open() {
    let pf = run(r#"
        new Promise<any>(new Function(process.argv[2]) as any)
            .then((t: any) => console.log(t.m()));
    "#);
    let v = sites(&pf, "m", true);
    assert!(open(&v), "{v:?}\n{}", pf.dump_text());
}

/// Control: an unknown value returned from the callback.
#[test]
fn unknown_value_stays_open() {
    let pf = run(r#"
        Promise.resolve(1)
            .then(() => (new Function(process.argv[2]) as any)())
            .then((t: any) => console.log(t.m()));
    "#);
    let v = sites(&pf, "m", true);
    assert!(open(&v), "{v:?}\n{}", pf.dump_text());
}

fn assert_method_call(site: &SiteFacts, verdict: Verdict, receivers: &[&str], target: &str) {
    assert_eq!(site.verdict, verdict, "{:?}", site.receivers);
    assert_eq!(
        site.receivers.len(),
        receivers.len(),
        "{:?}",
        site.receivers
    );
    for expected in receivers {
        assert!(
            site.receivers.iter().any(|r| r == *expected),
            "{:?}",
            site.receivers
        );
    }
    assert!(
        matches!(site.targets.as_slice(), [name] if name.starts_with(target)),
        "{:?}",
        site.targets
    );
}

#[test]
fn public_result_property_and_fulfilment_reach_separate_methods() {
    let pf = run(r#"
        const p: any = Promise.resolve(new T());
        if (process.argv.length > 2) p["[[PromiseResult]]"] = new U();
        p.then((value: any) => value.m());
        p["[[PromiseResult]]"].m();
    "#);
    let mut calls: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "m" && s.is_call)
        .collect();
    calls.sort_by_key(|s| s.byte_offset);
    let [settled, property] = calls.as_slice() else {
        panic!("{} sites", calls.len())
    };
    assert_method_call(settled, Verdict::T0Mono, &["t.ts:T"], "t.ts:T::m#");
    assert_method_call(
        property,
        Verdict::T0Mono,
        &["t.ts:U", "primitive:undefined (TypeError)"],
        "t.ts:U::m#",
    );
}

#[test]
fn an_explicitly_fulfilled_undefined_keeps_the_type_error_arm() {
    let pf = run(r#"
        Promise.resolve(process.argv.length > 2 ? new T() : undefined)
            .then((value: any) => value.m());
    "#);
    let calls: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "m" && s.is_call)
        .collect();
    let [site] = calls.as_slice() else {
        panic!("{} sites", calls.len())
    };
    assert_method_call(
        site,
        Verdict::T0Mono,
        &["t.ts:T", "primitive:undefined (TypeError)"],
        "t.ts:T::m#",
    );
}

#[test]
fn adopting_a_proxy_reads_then_without_loading_a_public_result_property() {
    let pf = run(r#"
        const view = new Proxy({}, { get() { return new U(); } });
        Promise.resolve(view).then((value: any) => value.seen);
    "#);
    let calls: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "seen" && !s.is_call)
        .collect();
    let [site] = calls.as_slice() else {
        panic!("{} sites", calls.len())
    };
    // Get(view, "then") returns a non-callable U. The promise fulfils
    // with the proxy itself (27.2.1.3.2), which runs the get trap at seen.
    assert!(
        !site.top && site.receivers.len() == 1,
        "{:?} {:?}",
        site.verdict,
        site.receivers
    );
    assert!(
        matches!(site.verdict, Verdict::ProxyTrap),
        "{:?} {:?}",
        site.verdict,
        site.receivers
    );
}

#[test]
fn an_inherited_result_spelling_is_only_an_ordinary_getter() {
    let pf = run(r#"
        class Holder {
            get ["[[PromiseResult]]"]() { return new U(); }
            own() { return 1; }
        }
        const item: any = new Holder();
        Promise.resolve(item).then((value: any) => value.own());
        const other: any = process.argv.length > 2 ? item : {};
        other["[[PromiseResult]]"].m();
    "#);
    let call = |key| {
        let sites: Vec<_> = pf
            .sites
            .iter()
            .filter(|s| s.key == key && s.is_call)
            .collect();
        assert_eq!(sites.len(), 1, "{key}");
        sites[0]
    };
    assert_method_call(
        call("own"),
        Verdict::T0Mono,
        &["t.ts:Holder"],
        "t.ts:Holder::own#",
    );
    assert_method_call(
        call("m"),
        Verdict::T0Mono,
        &["t.ts:U", "primitive:undefined (TypeError)"],
        "t.ts:U::m#",
    );
}
