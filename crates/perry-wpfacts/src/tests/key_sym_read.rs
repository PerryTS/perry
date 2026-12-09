//! CASCADE12 rule KEY-SYM-READ (ECMA-262 7.1.19 ToPropertyKey keeps a
//! Symbol; a Symbol key is no String key, 6.1.7): a computed read or call
//! whose key holds Symbols only reads the Symbol-keyed properties of the
//! chain and no String name. pino/lib/proto.js calls `this[setLevelSym](lvl)`
//! in a setter of an object whose [[Prototype]] is `EventEmitter.prototype`:
//! the call looked up every String member of that chain (`constructor`
//! gave `Object` and `EventEmitter`), and calling `EventEmitter` handed the
//! receiver to unknown code.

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

const EE: &str = "const { EventEmitter } = require(\"node:events\");\n\
                  class R { v: any; constructor(v: any) { this.v = v; } }\n";

/// pino's shape: a setter calls a Symbol-keyed method of the receiver,
/// whose chain ends in `EventEmitter.prototype`. The call finds the
/// object's own Symbol-keyed method and no String member of the chain:
/// nothing escapes (node v26.12.1 prints 3).
#[test]
fn symbol_key_call_on_an_emitter_chain_keeps_its_receiver() {
    let src = format!(
        "{EE}const setLevelSym = Symbol(\"pino.setLevel\");\n\
         const proto: any = {{\n\
           set level(lvl: any) {{ (this as any)[setLevelSym](lvl); }},\n\
           [setLevelSym]: function (this: any, l: any) {{ this.lv = l; }}\n\
         }};\n\
         Object.setPrototypeOf(proto, EventEmitter.prototype);\n\
         const o: any = Object.create(proto);\n\
         o.level = 3;\n\
         console.log(new R(o.lv).v);\n"
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(
        !v.top && v.prims & crate::model::prim::NUM != 0,
        "{}",
        v.desc()
    );
}

/// An inherited Symbol-keyed method is still found by a computed call
/// under a Symbols-only key.
#[test]
fn symbol_key_call_finds_an_inherited_symbol_method() {
    let src = format!(
        "{EE}const s = Symbol(\"m\");\n\
         const base: any = {{ [s](x: any) {{ return x; }} }};\n\
         const d: any = Object.create(base);\n\
         console.log(new R(d[s](5)).v);\n"
    );
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(
        !v.top && v.prims & crate::model::prim::NUM != 0,
        "{}",
        v.desc()
    );
}

/// A Symbols-only key reads no String member of a realm prototype: no
/// builtin value (the prototype declares no such Symbol key).
#[test]
fn symbol_key_reads_no_string_member_of_a_realm_prototype() {
    let src = format!(
        "{EE}const s = Symbol(\"k\");\n\
         console.log(new R((EventEmitter.prototype as any)[s]).v);\n"
    );
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(
        !v.top && v.builtin_objs == 0 && v.funcs == 0,
        "{}",
        v.desc()
    );
}

/// Control: a key that may be a String as well still reads the String
/// members (`emit` among them).
#[test]
fn string_or_symbol_key_still_reads_string_members() {
    let src = format!(
        "{EE}const s = Symbol(\"k\");\n\
         const k: any = Date.now() % 2 ? s : \"emit\";\n\
         console.log(new R((EventEmitter.prototype as any)[k]).v);\n"
    );
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(v.top || v.builtin_objs > 0 || v.funcs > 0, "{}", v.desc());
}
