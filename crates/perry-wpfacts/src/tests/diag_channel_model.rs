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

const SUBSCRIBED: &str = r#"
        import * as dc from "node:diagnostics_channel";
        const unseen: any = new Function("x", process.argv[2]);
        const h: any = dc.channel("a");
        dc.subscribe("a", (d: any) => { const { p } = d; console.log(p.v); });
        h.publish({ w: 1 });
"#;

/// Rule HELD-POOL: does the subscriber's read of the message run with an
/// unknown message once `more` ran?
fn message_unknown(more: &str, cfg: FactsConfig) -> bool {
    let pf = facts_with(&format!("{SUBSCRIBED}{more}"), cfg);
    reads(&pf, "p").iter().all(|s| s.top)
}

/// Code the analysis does not see publishes on the channel it was handed,
/// directly, in a field, on a global, or through the function that gives it.
#[test]
fn a_channel_given_to_unknown_code_is_published_on() {
    for more in [
        "unseen(h);",
        "unseen({ w: { h } });",
        "unseen(h.publish);",
        "unseen(dc.channel);",
        "unseen(dc.tracingChannel);",
        "unseen(dc);",
        "unseen({ w: dc });",
    ] {
        assert!(message_unknown(more, FactsConfig::default()), "{more}");
        // Negative control: the rule off, the program's message is the only
        // one.
        assert!(
            !message_unknown(more, off(FactsConfig::default())),
            "{more}"
        );
    }
}

/// `cfg` with rule HELD-POOL off.
fn off(cfg: FactsConfig) -> FactsConfig {
    FactsConfig {
        sabotage: Some("heldpool".into()),
        ..cfg
    }
}

/// Interpreted code names the channel: it was handed nothing.
#[test]
fn interpreted_code_publishes_by_name() {
    assert!(message_unknown(
        "new Function(process.argv[2])();",
        interp_cfg()
    ));
    assert!(!message_unknown(
        "new Function(process.argv[2])();",
        off(interp_cfg())
    ));
}

/// No unknown code holds a channel function: the message stays known.
#[test]
fn a_channel_no_unknown_code_holds_stays_known() {
    assert!(!message_unknown(
        "unseen({ w: 1 }); console.log(h.name);",
        FactsConfig::default()
    ));
}

/// What unknown code subscribes is handed the messages of the program.
#[test]
fn unknown_code_subscribes() {
    let pf = facts(
        r#"
        import * as dc from "node:diagnostics_channel";
        const unseen: any = new Function("x", process.argv[2]);
        unseen(dc.subscribe);
        const o: any = { p: 1 };
        dc.channel("a").publish(o);
        console.log(o.p.v);
    "#,
    );
    assert!(reads(&pf, "v").iter().all(|s| s.top), "{}", pf.dump_text());
}

/// An object that hands a callback one of its internal slots (`[[held]]`,
/// `[[cancelReason]]`, `[[queue]]`): unknown code holding the object fills
/// it, before or after the program does.
#[test]
fn unknown_code_fills_the_slot_a_callback_is_handed() {
    let cb = "(e: any) => { console.log(e.p.v); return 1; }";
    for (mk, unknown) in [
        (
            format!("const h: any = new FinalizationRegistry({cb}); h.register({{}}, {{ p: 1 }});"),
            true,
        ),
        (
            format!("const h: any = new ReadableStream({{ cancel: {cb} }});"),
            true,
        ),
        (
            format!("const h: any = new ReadableStream({{ cancel: {cb} }}).getReader();"),
            true,
        ),
        (
            format!(
                "let h: any; new ReadableStream({{ start(c: any) {{ h = c; }} }}, {{ size: {cb} }});"
            ),
            true,
        ),
        (
            format!(
                "const r = new FinalizationRegistry({cb}); r.register({{}}, {{ p: 1 }}); const h: any = {{}};"
            ),
            false,
        ),
    ] {
        let pf = facts(&format!(
            r#"const unseen: any = new Function("x", process.argv[2]); {mk} unseen(h);"#
        ));
        assert!(
            reads(&pf, "p").iter().all(|s| s.top == unknown),
            "{mk}\n{}",
            pf.dump_text()
        );
    }
}
