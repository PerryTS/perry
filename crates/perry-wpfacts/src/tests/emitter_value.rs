//! An emitter reached as a VALUE: `emit` calls the listeners the object
//! keeps, with the arguments after the event name, whichever way the method
//! is named: off an alias of the process object, off its function value, or
//! under a computed key (rule EE-KEY); and the runtime's own events of a
//! host emitter (an inspector session, `node:cluster`) reach the listeners
//! of the call that has them delivered.

use super::*;

/// The listener's parameter holds the emitted instance, never an unknown
/// value, and the instance emitted for another event does not reach it.
fn listener_gets(decl: &str, on: &str, emit: &str) -> (bool, bool, String) {
    let pf = facts(&format!(
        r#"
        class V {{ z: number = 3; }}
        class Other {{ z: number = 4; }}
        class H {{ v: any = 0; }}
        const h = new H();
        {decl}
        {on}("custom", (x: any) => {{ h.v = x; }});
        {emit}
        console.log(h.v);
    "#
    ));
    let v = field(tmpl(&pf, "H"), "v");
    let has = |c: &str| v.kind.objs.iter().any(|o| o.ends_with(c));
    (
        v.kind.top || has(":V"),
        !v.kind.top && has(":V") && !has(":Other"),
        format!("{:?}\n{}", v.kind, pf.dump_text()),
    )
}

/// `emit` read off the process object is the process object's own method:
/// exact, as `process.emit(..)` written directly.
#[test]
fn emit_on_a_process_value_calls_its_listeners_exactly() {
    const OTHER: &str = r#"p.emit("other", new Other());"#;
    for (decl, emit) in [
        ("const p: any = process;", r#"p.emit("custom", new V());"#),
        (
            "const p: any = require(\"process\");",
            r#"p.emit("custom", new V());"#,
        ),
        (
            "const o: any = { p: process }; const p = o.p;",
            r#"o.p.emit("custom", new V());"#,
        ),
        ("const p: any = process;", r#"p.emit?.("custom", new V());"#),
        ("const p = process;", r#"process.emit("custom", new V());"#),
    ] {
        let (_, exact, why) = listener_gets(decl, "p.on", &format!("{emit} {OTHER}"));
        assert!(exact, "{decl} {emit}: {why}");
    }
}

/// The method's function value called with the process object as `this`.
#[test]
fn the_process_emit_value_calls_the_listeners() {
    for emit in [
        r#"p.emit.apply(p, ["custom", new V()]);"#,
        r#"const e = p.emit.bind(p); e("custom", new V());"#,
        r#"Reflect.apply(p.emit, p, ["custom", new V()]);"#,
        r#"const q: any = { e: p.emit }; q.e.call(p, "custom", new V());"#,
    ] {
        let (reached, _, why) = listener_gets("const p: any = process;", "p.on", emit);
        assert!(reached, "{emit}: {why}");
    }
}

/// Rule EE-KEY: a computed key may name `emit` or a registration, on the
/// process object, on `node:cluster` and on an emitter the realm made.
#[test]
fn a_computed_key_may_name_an_emitter_method() {
    for obj in [
        "const p: any = process;",
        "import cluster from \"node:cluster\"; const p: any = cluster;",
        "import http from \"node:http\"; const p: any = http.createServer();",
    ] {
        let emit = format!("{obj} const k: any = [\"em\", \"it\"].join(\"\");");
        let (reached, _, why) = listener_gets(&emit, "p.on", r#"p[k]("custom", new V());"#);
        assert!(reached, "{obj} emit: {why}");
        let on = format!("{obj} const k: any = [\"o\", \"n\"].join(\"\");");
        let (reached, _, why) = listener_gets(&on, "p[k]", r#"p.emit("custom", new V());"#);
        assert!(reached, "{obj} on: {why}");
    }
}

/// The host's events: `post` delivers a protocol notification, a setup call
/// the merged settings. The listener runs with a value.
#[test]
fn host_events_reach_the_listeners() {
    for (what, src) in [
        (
            "inspector",
            r#"import inspector from "node:inspector"; const p: any = new inspector.Session();
               p.connect(); p.on("Runtime.executionContextCreated", (m: any) => { h.v = m; });
               p.post("Runtime.enable");"#,
        ),
        (
            "cluster",
            r#"import cluster from "node:cluster"; const p: any = cluster;
               p.on("setup", (m: any) => { h.v = m; }); p.setupPrimary({ silent: true });"#,
        ),
    ] {
        let pf = facts(&format!(
            "class H {{ v: any = 0; }} const h = new H();\n{src}\nconsole.log(h.v);"
        ));
        let v = field(tmpl(&pf, "H"), "v");
        assert!(
            v.kind.top || !v.kind.objs.is_empty() || v.kind.builtin_objs > 0,
            "{what}: {:?}\n{}",
            v.kind,
            pf.dump_text()
        );
    }
}
