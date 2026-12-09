//! PROCON1: an emitter method of the one process object (`process.on`,
//! `once`, `addListener`, `off`, ...; os_process_emitter.rs) runs the
//! runtime's EventEmitter contract with the process object as the emitter,
//! whether the HIR calls it by name (its receiver-less `NativeMethodCall`)
//! or the program calls the member's function value (read off `process`,
//! off `require("process")`, or out of a binding): the host calls a
//! registered listener with this = process and the event's arguments (what
//! it reports as uncaught among them), and a registration returns the
//! process object. No unknown code, no ⊤ (the nextjs first ⊤ after ALS2:
//! "argument of builtin Process.on [rule builtincallee]",
//! next/dist/server/lib/cpu-profile.js).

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

/// (declaration, callee prefix): the method called by name on `process`
/// (the HIR's receiver-less form), the member's value called with no
/// receiver, read off an alias of the process object, off the `process`
/// module, and out of a binding.
const FORMS: [(&str, &str); 5] = [
    ("", "process."),
    ("", "(0, process)."),
    ("const p: any = process;", "p."),
    ("const p: any = require(\"process\");", "p."),
    (
        "const p: any = { on: process.on, once: process.once };",
        "p.",
    ),
];

/// The cpu-profile.js shape: a registration under a condition, its
/// listener calling a module function. No ⊤ is created.
#[test]
fn a_registration_creates_no_top() {
    for (decl, pre) in FORMS {
        for m in ["on", "once"] {
            let src = format!(
                r#"
                {decl}
                let saved = false;
                function save(): void {{ saved = true; }}
                if (process.env.X) {{
                    {pre}{m}("exit", () => {{ save(); }});
                }}
                console.log(saved);
            "#
            );
            let stops = stop_blocks(&src);
            assert!(stops.is_empty(), "{pre}{m}: {stops:#?}");
        }
    }
}

/// The host calls the listener with what it reports as uncaught: the thrown
/// instance reaches the listener's parameter, and nothing else does (no ⊤).
#[test]
fn the_listener_gets_the_event_arguments() {
    for (decl, pre) in FORMS {
        let pf = facts(&format!(
            r#"
            class Boom {{ z: number; constructor() {{ this.z = 3; }} }}
            {decl}
            {pre}on("uncaughtException", (e: any) => {{ console.log(e.z); }});
            if (process.argv[2] === "z") throw new Boom();
        "#
        ));
        let rs = reads(&pf, "z");
        assert!(!rs.is_empty(), "{pre}: no read\n{}", pf.dump_text());
        for s in rs {
            assert!(
                !s.top && s.receivers.iter().any(|r| r.ends_with(":Boom")),
                "{pre}: {:?} top={}\n{}",
                s.receivers,
                s.top,
                pf.dump_text()
            );
        }
    }
}

/// The listener runs with this = the process object, and a registration
/// returns the process object: a read off either is no ⊤.
#[test]
fn this_is_undefined_and_the_result_is_the_process_object() {
    for (decl, pre) in FORMS {
        let pf = facts(&format!(
            r#""use strict";
            {decl}
            const r: any = {pre}once("exit", function (this: any) {{ console.log(this.pid); }});
            console.log(r.ppid);
        "#
        ));
        // PROCON5: the listener runs with `this` undefined
        // (`plain_call_receiver`): in strict code `this.pid` reads no object
        // (sloppy code binds globalThis, 10.2.1.2 OrdinaryCallBindThis).
        for (key, process) in [("pid", false), ("ppid", true)] {
            let rs = reads(&pf, key);
            assert!(!rs.is_empty(), "{pre}{key}: no read\n{}", pf.dump_text());
            for s in rs {
                assert!(
                    !s.top
                        && match process {
                            true => s.receivers.iter().all(|r| r == "builtin:Process"),
                            false => s.receivers.is_empty(),
                        },
                    "{pre}{key}: {:?} top={}\n{}",
                    s.receivers,
                    s.top,
                    pf.dump_text()
                );
            }
        }
    }
}
