//! node:diagnostics_channel as declared (perry-runtime diagnostics*.rs,
//! native_submodule_exports.rs): `channel(name)` gives the one object the
//! runtime keeps for the name (`interned`: one object per constant name,
//! every channel object for any other name), `subscribe` keeps the function
//! in the program-wide subscribers pool, `publish` / `traceSync` call every
//! subscriber with the data and the name, `traceSync(fn, ctx, thisArg,
//! ...args)` calls `fn` with `thisArg` and the arguments, keeps its result in
//! `ctx.result` and what it threw in `ctx.error` (`thrown(1)`). No ⊤: pino's
//! first one (lib/tools.js:32 `tracingChannel('pino_asJson')`).

use super::*;
use crate::{Access, SiteFacts};

fn reads<'p>(pf: &'p ProgramFacts, key: &str) -> Vec<&'p SiteFacts> {
    let v: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call && matches!(s.access, Access::Read))
        .collect();
    assert!(!v.is_empty(), "no read of {key}\n{}", pf.dump_text());
    v
}

/// Every read of `key` is no ⊤ and reads some object.
fn known(pf: &ProgramFacts, key: &str) {
    for s in reads(pf, key) {
        assert!(
            !s.top && !s.receivers.is_empty(),
            "{key}: {:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

fn calls(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && s.is_call)
        .collect();
    s.sort_by_key(|s| s.byte_offset);
    let v: Vec<String> = s.iter().map(|s| format!("{:?}", s.verdict)).collect();
    assert!(!v.is_empty(), "no call site of {key}");
    v
}

fn mono(v: &[String]) -> bool {
    v.iter().all(|x| x == "T0Mono" || x.starts_with("T0Mono("))
}

/// pino's shape (lib/proto.js `write`, lib/tools.js `asJson`): the traced
/// function runs with `thisArg` and every argument; the store object and the
/// arguments reach no unknown code.
#[test]
fn pino_trace_sync() {
    let pf = facts(
        r#"
        import * as dc from "node:diagnostics_channel";
        const ch = dc.tracingChannel("pino_asJson");
        class Logger { level = 3; }
        function asJson(this: any, obj: any, msg: string, num: number) { return obj.q + msg + num + this.level; }
        function write(this: any, obj: any, msg: string) {
            const store = { instance: this, arguments };
            if (ch.hasSubscribers === false) return asJson.call(this, obj, msg, 1);
            return ch.traceSync(asJson, store, this, obj, msg, 1);
        }
        const r: any = write.call(new Logger(), { q: 2 }, "m");
        console.log(r.length);
    "#,
    );
    known(&pf, "q");
    known(&pf, "level");
}

/// A subscriber gets what `publish` and `traceSync` hand it; a tracing
/// channel's handlers are subscribers.
#[test]
fn subscribers_get_the_data() {
    let pf = facts(
        r#"
        import * as dc from "node:diagnostics_channel";
        dc.subscribe("a", (d: any, name: any) => { console.log(d.k); });
        dc.channel("b").subscribe((d: any) => { console.log(d.w); });
        const t = dc.tracingChannel("t");
        t.subscribe({ start(m: any) { console.log(m.s); } });
        dc.channel("a").publish({ k: 1 });
        dc.channel("b").publish({ w: 1 });
        t.traceSync(() => 1, { s: 1 });
    "#,
    );
    for k in ["k", "w", "s"] {
        known(&pf, k);
    }
}

/// `ctx.result` holds what `fn` returned, `ctx.error` what it threw.
#[test]
fn trace_sync_result_and_error() {
    let pf = facts(
        r#"
        import * as dc from "node:diagnostics_channel";
        class Boom { code = 1; }
        const t = dc.tracingChannel("t");
        const a: any = {};
        const b: any = {};
        t.traceSync(() => ({ k: 1 }), a);
        try { t.traceSync(() => { throw new Boom(); }, b); } catch (e) {}
        console.log(a.result.k, b.error.code);
    "#,
    );
    known(&pf, "k");
    known(&pf, "code");
}

/// One object per name: a store through `channel("a")` is seen by another
/// `channel("a")`, by the tracing channel's `start` of the same name, and
/// by a channel of a name no constant gives.
#[test]
fn one_channel_object_per_name() {
    let pf = facts(
        r#"
        import * as dc from "node:diagnostics_channel";
        class Box { v = 2; get() { return this.v; } }
        (dc.channel("a") as any).z = new Box();
        (dc.channel("tracing:t:start") as any).y = new Box();
        (dc.channel("a") as any).z.get();
        (dc.tracingChannel("t").start as any).y.get();
        (dc.channel(process.argv[2]) as any).z.get();
    "#,
    );
    // The receiver may also be `undefined` (a channel object has no own
    // `z` until the store): one body, no unknown receiver.
    let v = calls(&pf, "get");
    assert!(
        v.iter().all(|x| x.starts_with("T0")),
        "{v:?}\n{}",
        pf.dump_text()
    );
}
