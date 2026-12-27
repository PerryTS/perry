//! R-PROCLISTEN: a process listener is program code the host calls with
//! exactly what the runtime passes when it emits the listener's event
//! (`builtins::namespace_calls::statics::process_listener_registered`). A
//! registration hands nothing to unknown code: a signal listener next to an
//! HTTP handler whose runtime errors the host reports makes no ⊤ (skelpo
//! src/main.ts `process.on("SIGTERM", f)`), and an `uncaughtException`
//! listener reads the reported error exactly.

use super::*;
use crate::{Access, SiteFacts};

fn reads<'p>(pf: &'p ProgramFacts, key: &str) -> Vec<&'p SiteFacts> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && !s.is_call && matches!(s.access, Access::Read))
        .collect()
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

/// A request handler the host calls (its runtime errors are the host's to
/// report: `JSON.parse` of the URL may throw a SyntaxError) and signal
/// listeners registered by name: no ⊤. (The response methods are the next
/// slice: `end` is not declared yet.) The listeners exit rather than call
/// `server.close()`: `close` is a declared native whose connection teardown
/// has no effects declaration, so the server escapes through it; that is
/// `close`'s own ⊤, not the registration's this test is about.
const SIGNAL_SERVER: &str = r#"
    import * as http from "node:http";
    let last: any = null;
    const server: any = http.createServer((req: any, res: any) => {
        last = JSON.parse(req.url);
    });
    function shutdown(): void { process.exit(0); }
    process.on("SIGTERM", () => shutdown());
    process.on("SIGINT", () => shutdown());
    server.listen(0);
"#;

#[test]
#[ignore = "open: a wider answer than the exact one, sound: createServer calls writeContinue, writeHead and end of the response, whose realm declarations give no effects, so the response escapes"]
fn a_signal_listener_beside_a_request_handler_creates_no_top() {
    let stops = stop_blocks(SIGNAL_SERVER);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// The signal listener gets the signal's name and number from the host
/// (os_process_emitter.rs `js_process_signal_drain`): its parameter holds no
/// reported value.
#[test]
fn a_signal_listener_is_handed_no_report() {
    let pf = facts(
        r#"
        class Boom { z: number; constructor() { this.z = 3; } }
        process.on("SIGTERM", (e: any) => { console.log(e.z); });
        if (process.argv[2] === "z") throw new Boom();
    "#,
    );
    for s in reads(&pf, "z") {
        assert!(
            !s.top && !s.receivers.iter().any(|r| r.ends_with(":Boom")),
            "{:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

/// A signal listener's parameters hold the signal's name and number, however
/// the listener is registered.
#[test]
fn a_signal_listener_is_handed_the_name_and_the_number() {
    for register in ["on(\"SIGTERM\", ", "once(\"SIGINT\", ", "on(name, "] {
        let pf = facts(&format!(
            r#"
            class Seen {{ signal: any = null; code: any = null; }}
            const seen = new Seen();
            const name: any = process.argv[2];
            process.{register}(signal: any, code: any) => {{ seen.signal = signal; seen.code = code; }});
            setTimeout(() => console.log(seen.signal, seen.code), 10);
        "#
        ));
        for (key, prim) in [
            ("signal", crate::model::prim::STR),
            ("code", crate::model::prim::NUM),
        ] {
            let kind = &field(tmpl(&pf, "Seen"), key).kind;
            assert!(
                kind.top || kind.prims & prim != 0,
                "{register}{key}: {kind:?}\n{}",
                pf.dump_text()
            );
        }
    }
}

/// An `uncaughtException` listener reads the reported error exactly: the
/// program's thrown class and the runtime's own Error, no ⊤, and the
/// origin argument is a string.
#[test]
fn an_uncaught_exception_listener_reads_the_error_exactly() {
    let src = r#"
        class AppError extends Error { code: number; constructor() { super("x"); this.code = 7; } }
        const seen: any[] = [];
        process.on("uncaughtException", (e: any, origin: any) => { seen.push(e.code, origin); });
        setTimeout(() => { if (process.argv[2] === "z") throw new AppError(); JSON.parse(process.argv[3]); }, 0);
    "#;
    let stops = stop_blocks(src);
    assert!(stops.is_empty(), "{stops:#?}");
    let pf = facts(src);
    let rs = reads(&pf, "code");
    assert!(!rs.is_empty(), "no read\n{}", pf.dump_text());
    for s in rs {
        assert!(
            !s.top && s.receivers.iter().any(|r| r.ends_with(":AppError")),
            "{:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

/// An error the runtime raises reaches an error listener from any code, so what
/// the listener stores is seen though the program throws nothing.
#[test]
fn an_error_listener_runs_for_a_runtime_error() {
    let read = "const o: any = process.argv.length > 100 ? {} : undefined; o.x;";
    let recurse = "const f = (n: number): number => f(n + 1) + 1; f(0);";
    let rejects = format!("(async () => {{ {read} }})();");
    for (event, fail) in [
        ("uncaughtException", read),
        ("uncaughtException", recurse),
        ("uncaughtException", "JSON.parse(process.argv[2]);"),
        ("uncaughtExceptionMonitor", read),
        ("unhandledRejection", &rejects),
    ] {
        let pf = facts(&format!(
            r#"
            class Seen {{ v: any = 1; }}
            const seen = new Seen();
            process.on("{event}", (e: any) => {{ seen.v = "s" + e.name; }});
            setTimeout(() => console.log(seen.v), 1);
            {fail}
        "#
        ));
        let kind = &field(tmpl(&pf, "Seen"), "v").kind;
        assert!(
            kind.top || kind.prims & crate::model::prim::STR != 0,
            "{event}: {fail}: {kind:?}\n{}",
            pf.dump_text()
        );
    }
}

/// The event names the runtime emits with arguments, derived from its
/// sources (`emit_process_event("<name>", &[..])` with a non-empty argument
/// list, and the stdlib's `worker` emit
/// through `process.emit`), are exactly the cases of the rule.
#[test]
fn the_rule_covers_every_event_the_runtime_emits_with_arguments() {
    fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir)
            .expect("reads the source dir")
            .flatten()
        {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(std::fs::read_to_string(&p).expect("reads a source"));
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut srcs = Vec::new();
    walk(&root.join("perry-runtime/src"), &mut srcs);
    let mut found = std::collections::BTreeSet::new();
    for s in &srcs {
        let mut rest = s.as_str();
        while let Some(i) = rest.find("emit_process_event(") {
            rest = &rest[i + "emit_process_event(".len()..];
            let t = rest.trim_start();
            let Some(t) = t.strip_prefix('"') else {
                continue;
            };
            let name = &t[..t.find('"').unwrap()];
            let after = &t[name.len() + 1..];
            let args = after[..after.find(')').unwrap()].replace(char::is_whitespace, "");
            if args != ",&[]" {
                found.insert(name.to_string());
            }
        }
    }
    let mut stdlib = Vec::new();
    walk(&root.join("perry-stdlib/src"), &mut stdlib);
    for s in &stdlib {
        // `deliver_worker_message`: `let event = b"<name>"`, then
        // `os::js_process_emit(event, [args])`.
        if s.contains("os::js_process_emit(event_bits, args)") {
            let mut rest = s.as_str();
            while let Some(i) = rest.find("let event = b\"") {
                rest = &rest[i + "let event = b\"".len()..];
                found.insert(rest[..rest.find('"').unwrap()].to_string());
            }
        }
        if s.contains("call_process_method(\n        b\"emit\"")
            || s.contains("call_process_method(b\"emit\"")
        {
            let mut rest = s.as_str();
            while let Some(i) = rest.find("js_string_from_bytes(b\"") {
                rest = &rest[i + "js_string_from_bytes(b\"".len()..];
                found.insert(rest[..rest.find('"').unwrap()].to_string());
            }
        }
    }
    let cases: std::collections::BTreeSet<String> = crate::builtins::PROCESS_EVENTS_WITH_ARGS
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(found, cases);
}

/// A `message` listener under advanced IPC (`serialization: "advanced"`,
/// chosen by the parent process) and a `workerMessage` listener get a
/// structured clone (`%ProcessEventClone%`): a Date may arrive, so a read of
/// `getTime` on the argument has a Date receiver. `workerMessage`'s second
/// argument is the sender's thread id.
#[test]
fn a_message_listener_is_handed_a_structured_clone() {
    for event in ["message", "workerMessage"] {
        let src = format!(
            r#"
            const seen: any[] = [];
            process.on("{event}", (m: any, from: any) => {{ seen.push(m.getTime, from); }});
            console.log(seen.length);
        "#
        );
        let pf = facts(&src);
        let rs = reads(&pf, "getTime");
        assert!(!rs.is_empty(), "{event}: no read\n{}", pf.dump_text());
        for s in rs {
            assert!(
                s.receivers.iter().any(|r| r.contains("Date")),
                "{event}: {:?} top={}\n{}",
                s.receivers,
                s.top,
                pf.dump_text()
            );
        }
    }
}

/// `process.emitWarning(w)` hands `w` itself to the `warning` listeners
/// (env_misc.rs `js_process_emit_warning`), in the direct form and through
/// the member's value: the listener's parameter holds the program's object,
/// what it writes there is a value of the object's field, and nothing
/// unknown runs.
#[test]
fn a_warning_listener_is_handed_the_programs_warning() {
    for emit in [
        "process.emitWarning(w);",
        "const { emitWarning } = process; emitWarning(w);",
    ] {
        let src = format!(
            r#"
            class Notice extends Error {{ n: any = 1; }}
            const w = new Notice("x");
            process.on("warning", (e: any) => {{ e.n = "two"; }});
            {emit}
            setTimeout(() => console.log(w.n), 1);
        "#
        );
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{emit}: {stops:#?}");
        let pf = facts(&src);
        let n = field(tmpl(&pf, "Notice"), "n");
        assert!(
            !n.kind.top
                && n.kind.prims & crate::model::prim::STR != 0
                && n.kind.prims & crate::model::prim::NUM != 0,
            "{emit}: {:?}\n{}",
            n.kind,
            pf.dump_text()
        );
    }
}

/// Only a `warning` listener (or one of a computed event) gets the warning:
/// a signal listener's parameter does not hold it.
#[test]
fn a_signal_listener_is_handed_no_warning() {
    let src = r#"
        class Notice extends Error { n: any = 1; }
        const w = new Notice("x");
        process.on("SIGTERM", (e: any) => { e.n = "two"; });
        process.emitWarning(w);
        console.log(w.n);
    "#;
    let pf = facts(src);
    let n = field(tmpl(&pf, "Notice"), "n");
    assert!(
        !n.kind.top && n.kind.prims & crate::model::prim::STR == 0,
        "{:?}\n{}",
        n.kind,
        pf.dump_text()
    );
}

fn ipc_hit_runs(src: &str, sabotage: Option<&str>) -> bool {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let hit = hir.functions.iter().find(|f| f.name == "hit").unwrap().id;
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        sabotage: sabotage.map(str::to_owned),
        ..FactsConfig::default()
    };
    let reach = compute(&[("t.ts".into(), &hir)], &cfg).body_reach;
    let id = ("t.ts".into(), hit, String::new());
    assert!(reach.complete && reach.seen.contains(&id), "{reach:?}");
    !reach.inactive(&id)
}

#[test]
fn child_message_reaches_the_send_completion() {
    let src = r#"
        function hit() {}
        const proc = process as any;
        proc.on("message", (msg: any) => {
            proc.send({kind: "reply", got: msg.kind}, (err: any) => hit());
        });
    "#;
    assert!(ipc_hit_runs(src, None));
    assert!(!ipc_hit_runs(src, Some("processipc")));
}

#[test]
fn ipc_send_selects_the_last_callback_in_the_first_four_arguments() {
    let send = "function hit() {} const proc = process as any; const send = proc.send;";
    for args in ["hit", "null, hit", "null, {}, hit", "hit, {}, undefined"] {
        let src = format!("{send} send(1, {args});");
        assert!(ipc_hit_runs(&src, None), "{src}");
    }
    let skipped = format!("{send} send(1, hit, null, () => {{}}, hit);");
    assert!(!ipc_hit_runs(&skipped, None));
}
