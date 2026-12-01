//! PROCON2: a process method whose effects the runtime declares at the body
//! its dispatch arm calls runs that declaration, called by name or as its
//! function value (read off `process`, off `require("process")`, or out of
//! a binding): `process.memoryUsage` returns a fresh object of five numbers
//! (env_misc.rs `js_process_memory_usage`), `process.uptime` a number. No
//! unknown code, no ⊤ (the nextjs first ⊤ after PROCON1: "result: argument
//! of builtin Process.memoryUsage [rule builtincallee]",
//! next/dist/server/lib/start-server.js).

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

/// (declaration, callee): the method called by name, its value called with
/// no receiver, read off an alias of the process object, off the `process` module, out of a
/// binding, and by an optional call.
const FORMS: [(&str, &str); 6] = [
    ("", "process.memoryUsage"),
    ("", "(0, process.memoryUsage)"),
    ("const p: any = process;", "p.memoryUsage"),
    ("const p: any = require(\"process\");", "p.memoryUsage"),
    ("const f: any = process.memoryUsage;", "f"),
    ("", "process.memoryUsage?."),
];

/// The start-server.js shape: the result's fields read into a log line.
/// No ⊤ is created, and each field read is no ⊤.
#[test]
fn memory_usage_value_call_creates_no_top() {
    for (decl, callee) in FORMS {
        let src = format!(
            r#"
            {decl}
            const u: any = {callee}();
            console.log(u.rss, u.heapUsed, u.heapTotal);
        "#
        );
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{callee}: {stops:#?}");
        let pf = facts(&src);
        for key in ["rss", "heapUsed", "heapTotal"] {
            let rs = reads(&pf, key);
            assert!(!rs.is_empty(), "{callee}{key}: no read\n{}", pf.dump_text());
            for s in rs {
                assert!(!s.top, "{callee} {key}: top\n{}", pf.dump_text());
            }
        }
    }
}

/// The other declared process methods of no argument take the same path:
/// their value calls create no ⊤.
#[test]
fn declared_process_methods_value_calls_create_no_top() {
    for name in ["uptime", "cwd"] {
        let src = format!(
            r#"
            const f: any = process.{name};
            const g: any = require("process").{name};
            console.log(f() + g(), (0, process.{name})());
        "#
        );
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{name}: {stops:#?}");
    }
}
