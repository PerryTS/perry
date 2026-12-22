//! Rule R-HELD: a value a declared runtime body keeps in runtime-held state
//! (a `pool(..)`, or an internal slot `islot(..)`) escapes, so the runtime
//! may call it from bodies no declaration names, with unknown arguments.
//! Each shape below is a corpus file whose callback the solve judged never
//! run while the runtime runs it (`PERRY_VERIFY_FACTS=1` stopped on the
//! body's entry): the callback's body must be active.

use super::*;

/// The `go` call inside the callback is a site with a receiver: the body
/// runs (a body the solve judged never run has no sites).
fn runs(pf: &ProgramFacts) -> bool {
    let s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "go" && s.is_call)
        .collect();
    !s.is_empty() && s.iter().all(|s| s.top || !s.receivers.is_empty())
}

const MARK: &str = "class Mark { go() { return 1; } }\n";

/// diagnostics_channel/instrumentation/console-methods.ts: `subscribe` keeps
/// the function in the subscribers pool; `console.log` publishes to the
/// `console.log` channel, which no declaration names.
#[test]
fn console_channel_subscriber_runs() {
    let pf = facts(&format!(
        r#"{MARK}
        import {{ channel }} from "node:diagnostics_channel";
        channel("console.log").subscribe((args: any) => {{ new Mark().go(); }});
        console.log("x", {{ key: 1 }});
    "#
    ));
    assert!(runs(&pf), "subscriber judged never run\n{}", pf.dump_text());
}

/// events/test_gap_10508_event_emitter_object.ts: `removeAllListeners` emits
/// `removeListener` from the runtime. The max-listeners warning is kept as
/// the process event (`islot(local(0), ProcessEvent)`, process.emitWarning)
/// and holds the emitter, so what the emitters hold escapes too.
#[test]
fn remove_listener_listener_runs() {
    let pf = facts(&format!(
        r#"{MARK}
        import {{ EventEmitter }} from "node:events";
        const o = new EventEmitter();
        o.setMaxListeners(1);
        o.on("w", () => {{}});
        o.on("w", () => {{}});
        const r = new EventEmitter();
        r.on("removeListener", (n: any) => {{ new Mark().go(); }});
        r.on("q1", () => {{}});
        r.removeAllListeners("q1");
    "#
    ));
    assert!(
        runs(&pf),
        "removeListener listener judged never run\n{}",
        pf.dump_text()
    );
}

/// events/test_gap_10508_event_emitter_helpers.ts: with captureRejections the
/// runtime emits `error` when an async listener rejects.
#[test]
fn capture_rejections_error_listener_runs() {
    let pf = facts(&format!(
        r#"{MARK}
        import {{ EventEmitter }} from "node:events";
        const cr = new EventEmitter({{ captureRejections: true }});
        cr.on("error", (er: any) => {{ new Mark().go(); }});
        cr.on("ev", async () => {{ throw new Error("async boom"); }});
        cr.emit("ev");
        const o = new EventEmitter();
        o.setMaxListeners(1);
        o.on("w", () => {{}});
        o.on("w", () => {{}});
    "#
    ));
    assert!(
        runs(&pf),
        "error listener judged never run\n{}",
        pf.dump_text()
    );
}

/// capture-rejections-held.ts: with a `Symbol.for("nodejs.rejection")`
/// method the runtime calls it for a rejected async listener.
#[test]
fn capture_rejections_rejection_method_runs() {
    let pf = facts(&format!(
        r#"{MARK}
        import {{ EventEmitter }} from "node:events";
        const cr: any = new EventEmitter({{ captureRejections: true }});
        cr[Symbol.for("nodejs.rejection")] = (er: any, ev: any) => {{ new Mark().go(); }};
        cr.on("ev", async () => {{ throw new Error("c2"); }});
        cr.emit("ev");
    "#
    ));
    assert!(
        runs(&pf),
        "nodejs.rejection method judged never run\n{}",
        pf.dump_text()
    );
}

/// cluster/cluster_4962.ts: the primary's `listening` listener, which the
/// runtime calls when a worker listens.
#[test]
fn cluster_listening_listener_runs() {
    let pf = facts(&format!(
        r#"{MARK}
        import cluster from "node:cluster";
        cluster.on("listening", (_w: any, address: any) => {{ new Mark().go(); }});
        for (let i = 0; i < 2; i++) cluster.fork();
    "#
    ));
    assert!(
        runs(&pf),
        "listening listener judged never run\n{}",
        pf.dump_text()
    );
}

/// Control: a function no runtime body keeps stays never run (the rule
/// escapes what runtime-held state holds, nothing else).
#[test]
fn function_no_runtime_body_keeps_stays_inactive() {
    let pf = facts(&format!(
        r#"{MARK}
        import {{ channel }} from "node:diagnostics_channel";
        channel("console.log").subscribe((args: any) => {{ console.log("s"); }});
        const box: any = {{ f: () => {{ new Mark().go(); }} }};
        console.log("x", typeof box);
    "#
    ));
    assert!(
        !runs(&pf),
        "a function nothing calls runs\n{}",
        pf.dump_text()
    );
}
