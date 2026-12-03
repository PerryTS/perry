//! EEPROTO1 (CASCADE6): `EventEmitter.prototype` read from `node:events`
//! (pino proto.js: `Object.setPrototypeOf(prototype,
//! EventEmitter.prototype)`) is the object a class's `extends EventEmitter`
//! chain holds: one object, one token (`canonical_native_proto`). A
//! lookup passing it runs the EventEmitter summary: a key it does not own
//! (`child`, the program's own method found earlier on the chain) is no
//! member of it, `on` / `emit` keep and call the listener. Main: the
//! prototype was a second token under the module-qualified name, whose every
//! method call (`child`, `emit`) was an unknown native's: the receiver went
//! to ⊤. A call of the realm member `on` read off it runs the summary too
//! (`summarized_member_call`).

use super::*;
use crate::model::prim;

fn program(src: &str) -> ProgramFacts {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

fn stop_blocks(src: &str) -> Vec<String> {
    crate::topstop::capture_on();
    let _ = program(src);
    crate::topstop::take_captured()
}

const P: &str = "const { EventEmitter } = require(\"node:events\");\n\
                 class R { v: any; constructor(v: any) { this.v = v; } }\n\
                 function child(this: any) { return 1; }\n\
                 const proto: any = { child };\n\
                 Object.setPrototypeOf(proto, EventEmitter.prototype);\n\
                 const root: any = Object.create(proto);\n";

/// The program's own method found before the prototype: no ⊤.
#[test]
fn own_method_past_the_emitter_prototype_creates_no_top() {
    let src = format!("{P}console.log(root.child());\n");
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// `on` keeps the listener, `emit` calls it with the arguments after the
/// event name: no ⊤, and the listener's argument is the emitted value.
#[test]
fn emit_through_the_emitter_prototype_calls_the_listener() {
    let src = format!(
        "{P}root.on(\"x\", (a: any) => {{ console.log(new R(a).v); }});\nroot.emit(\"x\", 7);\n"
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(!v.top && v.prims & prim::NUM != 0, "{}", v.desc());
}
