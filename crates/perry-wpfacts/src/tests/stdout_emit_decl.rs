//! CASCADE17 rule STDEMIT: `process.stdout.emit` (and the stderr / stdin
//! twins) is declared at its body (perry-runtime `os_process_streams_build.rs`,
//! `process_stream_emit_stub`): it calls no listener, keeps no argument and
//! returns true. pino's `stream.emit("message", { code: "PINO_CONFIG", .. })`
//! on process.stdout escaped its argument into unknown code.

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

#[test]
fn stdout_emit_keeps_its_argument() {
    let stops = stop_blocks(
        "class Cfg { levels = { info: 30 }; messageKey = \"msg\"; }\n\
         const cfg = { code: \"PINO_CONFIG\", config: new Cfg() };\n\
         const s: any = process.stdout;\n\
         const r: any = s.emit(\"message\", cfg);\n\
         console.log(typeof r, cfg.config.messageKey);\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}

#[test]
fn stderr_emit_keeps_its_argument() {
    let stops = stop_blocks(
        "const cfg = { code: \"X\", n: [1, 2] };\n\
         const r: any = process.stderr.emit(\"message\", cfg);\n\
         console.log(r, cfg.n.length);\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}
