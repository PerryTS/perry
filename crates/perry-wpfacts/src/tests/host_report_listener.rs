//! CASCADE14 rule HOSTREPORT-LISTENER: what the host reports (a timer's or
//! a listener's throw, the uncaught module-body throw) and the process
//! events go to the process listeners the program registers and to the
//! runtime's own readers, never to unknown code. pino registers
//! `process.on("exit", ...)` (on-exit-leak-free, transport.js); a runtime
//! Error the host reports was then escaped (ESCRAISE), the first ⊤.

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

const SRC: &str = "class B { m(): number { return 1; } }\n\
const b = new B();\n\
process.on(\"exit\", (code: any) => { console.log(code); });\n\
setTimeout(() => { if (process.argv[2] === \"x\") throw b; JSON.parse(String(process.argv[3])); }, 0);\n\
b.m();\n";

/// A listener that only logs: the reported values stay the program's, no
/// ⊤ is created and `b.m()` stays B's.
#[test]
fn a_reported_value_goes_only_to_the_listener() {
    let stops = stop_blocks(SRC);
    assert!(stops.is_empty(), "{stops:#?}");
    let pf = facts(SRC);
    let s = pf
        .sites
        .iter()
        .find(|s| s.key == "m" && s.is_call)
        .expect("call site");
    assert_eq!(s.receivers.len(), 1, "{}", pf.dump_text());
}

/// Control: a listener that stores into what it is handed reaches the
/// reported program object.
#[test]
fn the_listener_still_gets_the_reported_value() {
    // The host hands a throw to the uncaughtException listener (R-PROCLISTEN).
    let src = SRC
        .replace("\"exit\"", "\"uncaughtException\"")
        .replace("console.log(code);", "code.m = 0;");
    let pf = facts(&src);
    let s = pf
        .sites
        .iter()
        .find(|s| s.key == "m" && s.is_call)
        .expect("call site");
    assert_ne!(s.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}
