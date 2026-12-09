//! RTOBJ33: MessageChannel / MessagePort as the runtime runs them
//! (perry-runtime messaging/, event_target.rs `dispatch_records` /
//! `hybrid_dispatch`, event_target/prototype.rs `port_handler_set`;
//! perry-stdlib worker_threads/channel_pump.rs). A channel's two ports are
//! one site template, so a port's peer is the port token itself. A posted
//! message reaches, as a later task whose throw the host reports, the
//! `onmessage` handler and the web listeners with a MessageEvent whose
//! `target` is the port and whose `data` is the structured clone of the
//! argument, and the node-style listeners (`on`/`once`) with the clone
//! itself; `this` is the port. The clone (HTML StructuredSerialize /
//! StructuredDeserialize) is fresh: plain objects and arrays mirroring
//! the source's own enumerable keys, primitives but symbols, never a
//! source object or function. Nothing here is ⊤.
use super::*;
use crate::model::prim;

const PRE: &str = "class M { go() { return 1; } }\n";

/// The values of `expr` at the end of `src`: receivers, primitives, ⊤.
fn probe(src: &str, expr: &str) -> (Vec<String>, u16, bool) {
    let pf = facts(&format!(
        "{PRE}{src}\nconst __p: any = {expr};\n__p.probe();\n"
    ));
    let v: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "probe" && s.is_call)
        .collect();
    assert!(!v.is_empty(), "no .probe call\n{}", pf.dump_text());
    let mut r = Vec::new();
    let (mut p, mut top) = (0u16, false);
    for s in v {
        r.extend(
            s.receivers
                .iter()
                .filter(|x| !x.starts_with("primitive:"))
                .cloned(),
        );
        p |= s.receiver_prims;
        top |= s.top;
    }
    eprintln!(
        "MSGPORT {expr}: recv {r:?} prims {} top {top}",
        prim::name(p)
    );
    (r, p, top)
}

fn has_m(r: &[String]) -> bool {
    r.iter().any(|x| x.ends_with(":M"))
}

fn is_port(r: &[String]) -> bool {
    !r.is_empty() && r.iter().all(|x| x.contains("MessagePort"))
}

const WEB: &str = "const ch = new MessageChannel();
let self_: any; let ev: any;
ch.port1.onmessage = function (e: any) { self_ = this; ev = e; };
ch.port2.postMessage({ a: { n: 1, m: new M() }, s: \"x\", f: () => 1 });
";

#[test]
fn msgport_onmessage_this_is_the_port_and_event_carries_the_clone() {
    let (r, _, top) = probe(WEB, "self_");
    assert!(is_port(&r) && !top, "{r:?}");
    let (r, _, top) = probe(WEB, "ev");
    assert!(
        !top && !r.is_empty() && r.iter().all(|x| x.contains("MessageEvent")),
        "{r:?}"
    );
    let (r, _, top) = probe(WEB, "ev.target");
    assert!(is_port(&r) && !top, "{r:?}");
    // The clone: fresh objects mirroring the keys, never the source's M.
    let (r, _, top) = probe(WEB, "ev.data.a.m");
    assert!(!has_m(&r) && !top && !r.is_empty(), "{r:?}");
    let (_, p, top) = probe(WEB, "ev.data.a.n");
    assert!(
        p & prim::NUM != 0 && p & prim::STR == 0 && !top,
        "{}",
        prim::name(p)
    );
    let (_, p, top) = probe(WEB, "ev.data.s");
    assert!(
        p & prim::STR != 0 && p & prim::NUM == 0 && !top,
        "{}",
        prim::name(p)
    );
    // A function is never cloned (DataCloneError): no value under `f`.
    let (r, p, top) = probe(WEB, "ev.data.f");
    assert!(
        r.is_empty() && !top && p == prim::UNDEF,
        "{r:?} {}",
        prim::name(p)
    );
    // The M copy holds none of M's keys.
    let (r, p, top) = probe(WEB, "ev.data.a.m.zz");
    assert!(
        r.is_empty() && !top && p == prim::UNDEF,
        "{r:?} {}",
        prim::name(p)
    );
}

#[test]
fn msgport_node_style_listener_gets_the_clone() {
    let src = "const ch = new MessageChannel();
let got: any; let me: any;
ch.port1.on(\"message\", function (d: any) { got = d; me = this; });
ch.port2.postMessage({ k: [1, new M()] });
";
    let (r, _, top) = probe(src, "me");
    assert!(is_port(&r) && !top, "{r:?}");
    let (r, _, top) = probe(src, "got.k[1]");
    assert!(!has_m(&r) && !top && !r.is_empty(), "{r:?}");
    let (_, p, top) = probe(src, "got.k[0]");
    assert!(p & prim::NUM != 0 && !top, "{}", prim::name(p));
}

#[test]
fn msgport_add_event_listener_and_getter() {
    let src = "const ch = new MessageChannel();
let ev: any;
const h = (e: any) => { ev = e; };
ch.port2.addEventListener(\"message\", h);
ch.port2.onmessage = () => 0;
const back: any = ch.port2.onmessage;
ch.port1.postMessage(5);
";
    let (_, p, top) = probe(src, "ev.data");
    assert!(
        p & prim::NUM != 0 && p & prim::STR == 0 && !top,
        "{}",
        prim::name(p)
    );
    let (r, _, top) = probe(src, "ev.currentTarget");
    assert!(is_port(&r) && !top, "{r:?}");
    let (r, _, top) = probe(src, "back");
    assert!(!top && !r.is_empty(), "{r:?}");
}

/// React's scheduler (nextjs): a port posts `null` to wake its peer.
#[test]
fn msgport_scheduler_shape_has_no_top() {
    let src = "let ran = 0;
const channel = new MessageChannel();
const port = channel.port2;
channel.port1.onmessage = function () { ran++; };
const schedule = () => { port.postMessage(null); };
schedule();
const p1: any = channel.port1;
";
    let (r, _, top) = probe(src, "p1");
    assert!(is_port(&r) && !top, "{r:?}");
    let (r, _, top) = probe(src, "channel");
    assert!(
        !top && r.iter().all(|x| x.contains("MessageChannel")),
        "{r:?}"
    );
}
