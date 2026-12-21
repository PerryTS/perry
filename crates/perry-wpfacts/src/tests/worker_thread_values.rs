//! WORKERDECL1: the `node:worker_threads` members whose value depends on
//! the thread that reads them (Node lib/worker_threads.js): `parentPort`,
//! `workerData` and `resourceLimits` are `null`, `null` and `{}` on the
//! main thread, and a MessagePort, the clone of the `workerData` option and
//! the Worker's limits inside a Worker. A Worker runs modules of the same
//! program (the driver compiles its entry into the binary), so the realm
//! declares them runtime values of no one type (`runtime(.., any)`): a read
//! is every value, never the main thread's `null`, which judged
//! `parentPort.on(...)` and every callback behind it never-run in the
//! Worker's own module.
use super::*;
use crate::model::prim;

/// The receivers, primitive kinds and ⊤ of `__p` after `src` binds it.
fn probe(src: &str) -> (Vec<String>, u16, bool) {
    let pf = facts(&format!("{src}\n__p.probe();\n"));
    let (mut r, mut p, mut top) = (Vec::new(), 0u16, false);
    for s in pf.sites.iter().filter(|s| s.key == "probe" && s.is_call) {
        r.extend(s.receivers.iter().cloned());
        p |= s.receiver_prims;
        top |= s.top;
    }
    (r, p, top)
}

/// Every way a module reads `member`: a named import (the builtin ESM
/// export cell), a namespace import, the default export, `require`.
fn reads(member: &str) -> Vec<String> {
    vec![
        format!("import {{ {member} }} from \"node:worker_threads\";\nconst __p: any = {member};"),
        format!("import * as wt from \"node:worker_threads\";\nconst __p: any = wt.{member};"),
        format!("import wt from \"node:worker_threads\";\nconst __p: any = wt.{member};"),
        format!("const wt = require(\"node:worker_threads\");\nconst __p: any = wt.{member};"),
    ]
}

fn assert_every_value(member: &str) {
    for src in reads(member) {
        let (r, p, top) = probe(&src);
        assert!(
            top && p & prim::NULL != 0 && p & prim::UNDEF != 0,
            "{member} must read every value (main null, worker object): recv {r:?} prims {} top {top}\n{src}",
            prim::name(p)
        );
    }
}

#[test]
fn worker_parent_port_reads_every_value_not_main_null() {
    assert_every_value("parentPort");
}

#[test]
fn worker_data_reads_every_value_not_main_null() {
    assert_every_value("workerData");
}

#[test]
fn worker_resource_limits_reads_every_value_not_main_empty_object() {
    assert_every_value("resourceLimits");
}

/// The members whose value is of one kind on every thread keep that kind:
/// `isMainThread` a Boolean, `threadId` a Number, `threadName` a String
/// (never every value).
#[test]
fn worker_thread_primitives_keep_their_kind() {
    for (member, kind) in [
        ("isMainThread", prim::BOOL),
        ("threadId", prim::NUM),
        ("threadName", prim::STR),
    ] {
        for src in reads(member) {
            let (r, p, top) = probe(&src);
            assert!(
                !top && p & kind != 0 && p & prim::NULL == 0,
                "{member}: recv {r:?} prims {} top {top}\n{src}",
                prim::name(p)
            );
        }
    }
}

#[test]
fn mark_uncloneable_keeps_the_argument_private_and_returns_undefined() {
    for binding in reads("markAsUncloneable").into_iter().chain([
        r#"const { markAsUncloneable: __p } = require("node:worker_threads");"#.to_string(),
    ]) {
        let pf = facts(&format!(
            r#"{binding}
            class Packet {{ payload: number = 7; }}
            const p = new Packet();
            const result: any = __p(p);
            console.log(p.payload);
            function inspect(v: any) {{ return v.probe; }}
            inspect(result);"#
        ));
        let read = site(&pf, "payload");
        assert!(
            !matches!(read.verdict, crate::Verdict::No(_) | crate::Verdict::Throws),
            "{binding}: {read:?}"
        );
        let ret = site(&pf, "probe");
        assert!(
            !ret.top && ret.receiver_values.is_empty() && ret.receiver_prims == prim::UNDEF,
            "{binding}: {ret:?}"
        );
    }
}
