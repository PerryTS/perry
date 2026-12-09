//! ALS1: `new AsyncLocalStorage()` (node:async_hooks) runs its runtime
//! contract (perry-runtime async_local_storage.rs): an instance of the
//! canonical prototype; `run(store, fn, ...args)` keeps the store in the
//! instance's context entry and calls `fn(...args)` with `this` undefined,
//! returning what it returns; `exit(fn, ...args)` the same without a store;
//! `enterWith(store)` keeps the store; `getStore()` gives back a store kept
//! for that instance, or undefined. No unknown code, no ⊤ (the nextjs first
//! ⊤ after FINREG1: "argument of unknown constructor AsyncLocalStorage",
//! next/dist/experimental/testmode/context.js).

use super::*;
use crate::{Access, SiteFacts};

fn reads<'p>(pf: &'p ProgramFacts, key: &str) -> Vec<&'p SiteFacts> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && !s.is_call && matches!(s.access, Access::Read))
        .collect()
}

/// Every read of `key` has receivers of class `classes` and no ⊤; besides
/// them only `undefined` (a TypeError read): `getStore` declares it, and the
/// runtime dispatch of a method call on the instance gives it where its
/// member is no callee (the solver proves no realm instance's inherited
/// member present).
fn reads_only(pf: &ProgramFacts, key: &str, classes: &[&str], at: &str) {
    let rs = reads(pf, key);
    assert!(!rs.is_empty(), "{at}: no read of {key}\n{}", pf.dump_text());
    let of = |r: &String| classes.iter().any(|c| r.ends_with(&format!(":{c}")));
    for s in rs {
        assert!(
            !s.top
                && s.receivers.iter().any(of)
                && s.receivers
                    .iter()
                    .all(|r| of(r) || r.starts_with("primitive:undefined")),
            "{at}: {key}: {:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

/// Every STOP block of a facts-only solve of `src`.
fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// (module binding, constructor expression): the HIR's fold of
/// `new <module>.AsyncLocalStorage()` (by class name) and the imported
/// constructor value.
const CTORS: [(&str, &str); 2] = [
    (
        r#"const h = require("node:async_hooks");"#,
        "h.AsyncLocalStorage",
    ),
    (
        r#"import { AsyncLocalStorage } from "node:async_hooks";"#,
        "AsyncLocalStorage",
    ),
];

/// `run` hands the callback the forwarded arguments at their positions and
/// returns its result; `exit` the same.
#[test]
fn als1_run_forwards_args_and_returns_the_result() {
    for (decl, ctor) in CTORS {
        let pf = facts(&format!(
            r#"
            {decl}
            class St {{ s: number; constructor() {{ this.s = 0; }} }}
            class A {{ a: number; constructor() {{ this.a = 1; }} }}
            class B {{ b: number; constructor() {{ this.b = 2; }} }}
            class R {{ r: number; constructor() {{ this.r = 3; }} }}
            class E {{ e: number; constructor() {{ this.e = 4; }} }}
            const s: any = new {ctor}();
            const out: any = s.run(new St(), (x: any, y: any) => {{
                console.log(x.a, y.b);
                return new R();
            }}, new A(), new B());
            console.log(out.r);
            const ex: any = s.exit((q: any) => {{ console.log(q.e); return new R(); }}, new E());
            console.log(ex.r);
        "#
        ));
        reads_only(&pf, "a", &["A"], ctor);
        reads_only(&pf, "b", &["B"], ctor);
        reads_only(&pf, "e", &["E"], ctor);
        reads_only(&pf, "r", &["R"], ctor);
    }
}

/// `getStore` gives back the stores `run` and `enterWith` kept for that
/// instance only (or undefined).
#[test]
fn als1_get_store_yields_the_stored_values_only() {
    for (decl, ctor) in CTORS {
        let pf = facts(&format!(
            r#"
            {decl}
            class S1 {{ v: number; constructor() {{ this.v = 1; }} }}
            class S2 {{ v: number; constructor() {{ this.v = 2; }} }}
            class Other {{ v: number; constructor() {{ this.v = 3; }} }}
            const s: any = new {ctor}();
            const s2: any = new {ctor}();
            s.run(new S1(), () => {{
                const st: any = s.getStore();
                console.log(st.v);
            }});
            s.enterWith(new S2());
            s2.run(new Other(), () => 0);
            const g: any = s.getStore();
            if (g) {{ console.log(g.v); }}
        "#
        ));
        reads_only(&pf, "v", &["S1", "S2"], ctor);
    }
}

/// The nextjs shape (next/dist/experimental/testmode/context.js): a module
/// storage whose `run` gets the request's callback and whose `getStore`
/// result is returned when set. No STOP block.
#[test]
fn als1_testmode_context_no_top() {
    let b = stop_blocks(
        r#"
        const _nodeasync_hooks = require("node:async_hooks");
        const testStorage = new _nodeasync_hooks.AsyncLocalStorage();
        function extractTestInfoFromRequest(req: any, reader: any) {
            const proxyPortHeader = reader.header(req, "next-test-proxy-port");
            if (!proxyPortHeader) {
                return undefined;
            }
            const url = reader.url(req);
            const proxyPort = Number(proxyPortHeader);
            const testData = reader.header(req, "next-test-data") || "";
            return { url, proxyPort, testData };
        }
        function withRequest(req: any, reader: any, fn: any) {
            const testReqInfo = extractTestInfoFromRequest(req, reader);
            if (!testReqInfo) {
                return fn();
            }
            return testStorage.run(testReqInfo, fn);
        }
        function getTestReqInfo(req: any, reader: any) {
            const testReqInfo = testStorage.getStore();
            if (testReqInfo) {
                return testReqInfo;
            }
            if (req && reader) {
                return extractTestInfoFromRequest(req, reader);
            }
            return undefined;
        }
        const reader = {
            header: (r: any, k: string) => r[k],
            url: (r: any) => r.url,
        };
        const req = { url: "/", "next-test-proxy-port": "1" };
        const info: any = withRequest(req, reader, () => getTestReqInfo(req, reader));
        console.log(info.proxyPort);
    "#,
    );
    assert!(b.is_empty(), "STOP blocks:\n{}", b.join("\n"));
}
