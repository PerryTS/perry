//! PROCON4 (process emitter): what perry-runtime's process object does with
//! its listeners (os_process_emitter.rs). A direct `process.emit(e, ..args)`
//! (the HIR's receiver-less call; codegen lowers it to `js_process_emit`)
//! calls every listener registered for the event with `args`
//! (`emit_process_event`), and the runtime calls every process listener,
//! from `emit` and from its own events alike, with `this` undefined
//! (`plain_call_receiver`), never the process object.

use super::*;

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

/// `process.emit(e, v)` hands `v` to the listener: its parameter holds the
/// emitted instance, and nothing unknown runs.
#[test]
fn process_emit_calls_the_listeners_with_the_arguments() {
    let src = r#"
        class V { z: number = 3; }
        class H { v: any = 0; }
        const h = new H();
        process.on("custom", (x: any) => { h.v = x; });
        class Other {}
        process.emit("custom", new V());
        process.emit("other", new Other());
        console.log(h.v);
    "#;
    let stops = stop_blocks(src);
    assert!(stops.is_empty(), "{stops:#?}");
    let pf = facts(src);
    let v = field(tmpl(&pf, "H"), "v");
    assert!(
        !v.kind.top
            && v.kind.objs.iter().any(|o| o.ends_with(":V"))
            && !v.kind.objs.iter().any(|o| o.ends_with(":Other")),
        "{:?}\n{}",
        v.kind,
        pf.dump_text()
    );
}

/// A process listener runs with `this` undefined, whether `emit` or the
/// host's own event calls it: in strict code `this` holds no object (sloppy
/// code binds globalThis, 10.2.1.2 OrdinaryCallBindThis).
#[test]
fn process_listeners_run_with_this_undefined() {
    for ev in ["custom", "exit"] {
        let src = format!(
            r#""use strict";
            class H {{ t: any = 0; }}
            const h = new H();
            process.on("{ev}", function (this: any) {{ h.t = this; }});
            process.emit("{ev}");
            console.log(h.t);
        "#
        );
        let pf = facts(&src);
        let t = field(tmpl(&pf, "H"), "t");
        assert!(
            !t.kind.top && t.kind.objs.is_empty() && t.kind.builtin_objs == 0,
            "{ev}: {:?}\n{}",
            t.kind,
            pf.dump_text()
        );
    }
}
