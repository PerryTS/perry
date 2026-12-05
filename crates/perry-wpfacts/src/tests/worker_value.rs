//! W-VAL: `new` of the node:worker_threads Worker constructor read off the
//! module as a value (`const { Worker } = require("worker_threads")`,
//! `wt.Worker`) is the host Worker construct perry-runtime runs for it
//! (class_registry/construct.rs `worker_threads_construct` ->
//! perry-stdlib `worker_new_prepared`), the W-HOST model of
//! `Expr::WorkerNew`: a fresh host Worker, its listeners called with the
//! message clone. No unknown value (pino thread-stream
//! `new Worker(toExecute, {...})`).
//! `PERRY_FACTS_WORKERVAL=0`: off (the unknown constructor).
use super::*;

const POST: &str = r#"
    class R { v: any; constructor(v: any) { this.v = v; } }
    function onMsg(m: any): any { return new R(m); }
    w.on("message", onMsg);
    const r = new R(w);
    console.log(r.v);
"#;

/// `R.v`: the Worker and each message the listener gets.
fn v(pre: &str) -> crate::derive::KindFact {
    let pf = facts(&format!("{pre}{POST}"));
    let v = field(tmpl(&pf, "R"), "v").kind.clone();
    eprintln!("v {v:?}");
    v
}

fn worker_only(k: &crate::derive::KindFact) -> bool {
    !k.top && k.funcs == 0
}

#[test]
fn destructured_require_constructs_the_host_worker() {
    let v = v(
        // The CommonJS wrapper's `require` returns the module namespace
        // (cjs_wrap: a switch on the specifier); its `Worker` is a value.
        r#"function req(s: string): any { if (s === "worker_threads") { return require("worker_threads"); } return {}; }
        const { Worker } = req("worker_threads");
        const w: any = new Worker(String(process.argv[2]), { workerData: { a: 1 }, name: "t" });
        "#,
    );
    assert!(worker_only(&v) && v.builtin_objs >= 1, "{v:?}");
}

#[test]
fn namespace_member_constructs_the_host_worker() {
    let v = v(
        r#"const wt = require("node:worker_threads");
        const W: any = wt.Worker;
        const w: any = new W(String(process.argv[2]));
        "#,
    );
    assert!(worker_only(&v) && v.builtin_objs >= 1, "{v:?}");
}
