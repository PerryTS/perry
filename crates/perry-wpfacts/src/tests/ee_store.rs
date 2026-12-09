//! Rule EE-STORE: a program's writes into an emitter's runtime `_events`
//! map (the map `events_part::MAP` excludes: a native emitter's layout
//! `_events`, rule EE-REALM) are kept under their event key, and the map
//! mirrors the kept listeners. Node v26.12.1 (lib/events.js): `emit(type)`
//! calls `_events[type]`, a function or each element of a list, so
//! `server._events.ping = fn` and readable-stream's `prependListener`
//! (`_events[ev] = [fn, existing]`, `_events[ev].unshift(fn)`) reach `emit`.
//! Switch PERRY_FACTS_EESTORE=0 (the writes are lost: these tests fail).
use super::*;

fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

const PRELUDE: &str = r#"
    import * as http from "node:http";
    class Ping {}
    class Pong {}
    class Seen { a: any = 0; b: any = 0; c: any = 0; }
    const seen = new Seen();
    const server: any = http.createServer();
"#;

fn has(pf: &ProgramFacts, f: &str, class: &str) -> bool {
    let k = &field(tmpl(pf, "Seen"), f).kind;
    k.objs.iter().any(|o| o.ends_with(&format!(":{class}")))
}

fn exact(pf: &ProgramFacts, f: &str) -> bool {
    !field(tmpl(pf, "Seen"), f).kind.top
}

/// Node (fixture r1): `server._events.ping = fn; server.emit("ping", 1)`
/// calls `fn`; `emit("pong")` does not.
const LITERAL: &str = r#"
    server._events.ping = (v: any) => { seen.a = v; };
    server.emit("ping", new Ping());
    server.emit("pong", new Pong());
    console.log(seen.a);
"#;

#[test]
fn a_literal_store_into_a_server_map_reaches_emit() {
    let src = format!("{PRELUDE}{LITERAL}");
    let pf = facts(&src);
    assert!(
        exact(&pf, "a") && has(&pf, "a", "Ping"),
        "{:?}",
        field(tmpl(&pf, "Seen"), "a").kind
    );
    assert!(
        !has(&pf, "a", "Pong"),
        "{:?}",
        field(tmpl(&pf, "Seen"), "a").kind
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// Node (fixture r2): readable-stream's `prependListener` on a server:
/// both the prepended and the registered listener run on `emit("ping")`;
/// a `pong` listener never sees the ping.
const PREPEND: &str = r#"
    function prepend(emitter: any, event: string, fn: any) {
        if (!emitter._events || !emitter._events[event]) emitter.on(event, fn);
        else if (Array.isArray(emitter._events[event])) emitter._events[event].unshift(fn);
        else emitter._events[event] = [fn, emitter._events[event]];
    }
    server.on("ping", (v: any) => { seen.b = v; });
    server.on("pong", (v: any) => { seen.c = v; });
    prepend(server, "ping", (v: any) => { seen.a = v; });
    server.emit("ping", new Ping());
    server.emit("pong", new Pong());
    console.log(seen.a, seen.b, seen.c);
"#;

#[test]
fn a_prepended_list_in_a_server_map_reaches_emit() {
    let src = format!("{PRELUDE}{PREPEND}");
    let pf = facts(&src);
    for f in ["a", "b", "c"] {
        assert!(exact(&pf, f), "{f}: {:?}", field(tmpl(&pf, "Seen"), f).kind);
    }
    assert!(has(&pf, "a", "Ping") && has(&pf, "b", "Ping"));
    assert!(
        has(&pf, "c", "Pong") && !has(&pf, "c", "Ping"),
        "{:?}",
        field(tmpl(&pf, "Seen"), "c").kind
    );
    assert!(
        !has(&pf, "b", "Pong"),
        "{:?}",
        field(tmpl(&pf, "Seen"), "b").kind
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// Node (fixture r3): a store under a computed key reaches `emit` of any
/// event that key may name.
const COMPUTED: &str = r#"
    const k = process.argv[2];
    server._events[k] = (v: any) => { seen.a = v; };
    server.emit("ping", new Ping());
    console.log(seen.a);
"#;

#[test]
fn a_computed_store_into_a_server_map_reaches_emit() {
    let src = format!("{PRELUDE}{COMPUTED}");
    let pf = facts(&src);
    assert!(
        exact(&pf, "a") && has(&pf, "a", "Ping"),
        "{:?}",
        field(tmpl(&pf, "Seen"), "a").kind
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// Node (fixture r1): `listeners("ping")` lists a stored listener; the map
/// holds a registered one (`server._events.ping === f`).
#[test]
fn queries_and_reads_see_both_kinds_of_listener() {
    let src = format!(
        r#"{PRELUDE}
        server._events.ping = (v: any) => {{ seen.a = v; }};
        server.on("pong", (v: any) => {{ seen.b = v; }});
        const l = server.listeners("ping")[0];
        l(new Ping());
        const h = server._events.pong;
        if (typeof h === "function") h(new Pong());
        console.log(seen.a, seen.b);
    "#
    );
    let pf = facts(&src);
    assert!(
        exact(&pf, "a") && has(&pf, "a", "Ping"),
        "{:?}",
        field(tmpl(&pf, "Seen"), "a").kind
    );
    assert!(
        exact(&pf, "b") && has(&pf, "b", "Pong"),
        "{:?}",
        field(tmpl(&pf, "Seen"), "b").kind
    );
    assert!(
        !has(&pf, "b", "Ping"),
        "{:?}",
        field(tmpl(&pf, "Seen"), "b").kind
    );
}

/// An EventEmitter subclass instance (fixtures s1-s3): its `_events` is the
/// runtime's (⊤ on this branch), so the stored listener escapes and runs
/// with what unknown code may pass; `emit` reaches it either way.
#[test]
fn a_store_into_a_subclass_map_reaches_emit() {
    let pf = facts(
        r#"
        import { EventEmitter } from "events";
        class S extends EventEmitter {}
        class Ping {}
        class Seen { a: any = 0; }
        const seen = new Seen();
        const s: any = new S();
        s._events.ping = (v: any) => { seen.a = v; };
        s.emit("ping", new Ping());
        console.log(seen.a);
    "#,
    );
    let k = &field(tmpl(&pf, "Seen"), "a").kind;
    assert!(
        k.top || k.objs.iter().any(|o| o.ends_with(":Ping")),
        "{k:?}"
    );
}

/// Node: past one listener `_events.ping` is node's list, and a program
/// that grows it in place (readable-stream's `prependListener` on a
/// watched event) adds a listener `emit` calls; a function there becomes
/// the program's pair. Either write reaches `emit("ping")`.
#[test]
fn a_list_grown_or_stored_over_registered_listeners_reaches_emit() {
    let src = format!(
        r#"{PRELUDE}
        server.on("ping", (v: any) => {{ seen.b = v; }});
        server.on("ping", (v: any) => {{ seen.b = v; }});
        const ex = server._events.ping;
        if (Array.isArray(ex)) ex.unshift((v: any) => {{ seen.a = v; }});
        else server._events.ping = [(v: any) => {{ seen.c = v; }}, ex];
        server.emit("ping", new Ping());
        console.log(seen.a, seen.b, seen.c);
    "#
    );
    let pf = facts(&src);
    for f in ["a", "b"] {
        assert!(
            exact(&pf, f) && has(&pf, f, "Ping"),
            "{f}: {:?}",
            field(tmpl(&pf, "Seen"), f).kind
        );
    }
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
}
