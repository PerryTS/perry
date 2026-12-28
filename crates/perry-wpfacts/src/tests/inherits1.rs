//! INHERITS1 (CASCADE8): `util.inherits(ctor, superCtor)` runs its declared
//! effects (`node:sys.inherits`: it reads both `prototype`s, keeps
//! `superCtor` in `ctor.super_` and sets the [[Prototype]] of
//! `ctor.prototype` to `superCtor.prototype`; Node lib/util.js inherits).
//! sonic-boom's shape: `function S() { EventEmitter.call(this) }`,
//! `inherits(S, EventEmitter)`, then `on` / `emit` on an instance. Main:
//! `inherits` declared no effects, an unknown native: both constructors
//! went to ⊤ and every member read on an instance with them.

use super::*;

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

const P: &str = "const EventEmitter = require(\"node:events\");\n\
                 const inherits = require(\"node:util\").inherits;\n\
                 class R { v: any; constructor(v: any) { this.v = v; } }\n\
                 function S(this: any) { EventEmitter.call(this); this.n = 1; }\n\
                 inherits(S, EventEmitter);\n\
                 S.prototype.size = function (this: any) { return this.n; };\n\
                 const s: any = new (S as any)();\n";

/// `on` and `emit` on an instance whose chain reaches
/// `EventEmitter.prototype` through `S.prototype`: no ⊤, and the
/// listener's parameter is no ⊤ value. (The emitted 7 does not reach the
/// listener yet with either spelling, `inherits` or
/// `Object.setPrototypeOf(S.prototype, EventEmitter.prototype)`: a
/// precision gap of instances of a constructor function, not of `inherits`.)
#[test]
fn emit_through_an_inherited_emitter_calls_the_listener() {
    let src =
        format!("{P}s.on(\"x\", (a: any) => {{ console.log(new R(a).v); }});\ns.emit(\"x\", 7);\n");
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(!v.top, "{}", v.desc());
}

/// The program's own method on `S.prototype` and `S.super_` (the base
/// constructor `inherits` keeps there): no ⊤.
#[test]
fn own_method_and_super_after_inherits_create_no_top() {
    let src = format!(
        "{P}console.log(s.size());\nconst B: any = (S as any).super_;\nconsole.log(new R(B === EventEmitter).v);\n"
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
}
