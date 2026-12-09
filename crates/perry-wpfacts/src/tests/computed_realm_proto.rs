//! CASCADE11: OrdinaryGet (ECMA-262 10.1.8.1) of a computed key on a realm
//! prototype (`loads::realm_proto_computed`). The key may name each property
//! the realm declares on the prototype's chain, and each reads as its named
//! read does; any other key is absent there or holds what a write onto the
//! prototype stored. pino/lib/proto.js extracts a method under a computed
//! key from an object whose [[Prototype]] is `EventEmitter.prototype` and
//! calls it on another receiver: the read gave an undescribed builtin
//! function and the receiver escaped.

use super::*;
use crate::model::{prim, BuiltinNs, Key, Native, Tok, TokKind};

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

/// pino's shape: a computed key no declared key matches reads the object's
/// own methods; called on an independent receiver, that receiver stays a
/// program object (node v26.12.1 prints 7).
#[test]
fn extracted_computed_method_keeps_its_receiver_local() {
    let src = format!(
        "{EE}const methods: any = {{ f0() {{ return (this as any).value; }}, f1() {{ return (this as any).value; }} }};\n\
         Object.setPrototypeOf(methods, EventEmitter.prototype);\n\
         const receiver: any = {{ value: 7, read: methods[\"f\" + (Date.now() % 2)] }};\n\
         console.log(new R(receiver.read()).v);\n"
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
    let pf = program(&src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(!v.top && v.prims & prim::NUM != 0, "{}", v.desc());
}

fn emitter(m: &mut crate::model::Model) -> Tok {
    let proto = crate::builtins::realm_proto_tok(m, "node:events.EventEmitter.prototype");
    assert!(crate::builtins::realm_proto_of(m, proto).is_some());
    proto
}

fn read(m: &mut crate::model::Model, t: Tok, key: Key) -> crate::model::NodeId {
    let dst = m.node_l("read");
    crate::builtins::tok_load(m, t, key, dst);
    m.solve();
    dst
}

/// A key that may name any string reads each declared method as its named
/// read does, and no undescribed builtin function.
#[test]
fn computed_key_reads_the_declared_inherited_methods() {
    let mut m = copy_solver_model();
    let proto = emitter(&mut m);
    let computed = read(&mut m, proto, Key::any());
    let any = m.tok(TokKind::BuiltinFn(Native::Any));
    assert!(!m.nodes[computed as usize].pts.contains_tok(any));
    for name in ["emit", "on", "listenerCount"] {
        let a = m.atom(name);
        let named = read(&mut m, proto, Key::Named(a));
        let pts = m.nodes[named as usize].pts.to_sorted();
        assert!(!pts.is_empty(), "{name}");
        for t in pts {
            assert!(
                m.nodes[computed as usize].pts.contains_tok(t),
                "{name}: {:?}",
                m.toks[t as usize]
            );
        }
    }
}

/// `constructor` is declared on `EventEmitter.prototype` and on
/// `Object.prototype`: the first declaration shadows the second, and the
/// summarized parent passes `Object.prototype`'s keys on to its own token.
#[test]
fn computed_key_keeps_the_first_declaration_of_a_shadowed_key() {
    let mut m = copy_solver_model();
    let proto = emitter(&mut m);
    let computed = read(&mut m, proto, Key::any());
    let object = m.tok(TokKind::Builtin(BuiltinNs::Object));
    assert!(!m.nodes[computed as usize].pts.contains_tok(object));
    let ctor = m.atom("constructor");
    let named = read(&mut m, proto, Key::Named(ctor));
    for t in m.nodes[named as usize].pts.to_sorted() {
        assert!(m.nodes[computed as usize].pts.contains_tok(t));
    }
}

/// A write onto the prototype after the read under a key the computed key
/// may name reaches the read; before it, the read holds no such value.
#[test]
fn computed_key_sees_a_later_prototype_write() {
    use crate::builtins::{note_native_data_write, WriteValue};
    let mut m = copy_solver_model();
    let proto = emitter(&mut m);
    let computed = read(&mut m, proto, Key::any());
    let marker = m.tok(TokKind::Builtin(BuiltinNs::Array));
    assert!(!m.nodes[computed as usize].pts.contains_tok(marker));
    let v = m.node_l("written");
    m.add_tok(v, marker);
    let key = Key::Named(m.atom("fx"));
    note_native_data_write(&mut m, proto, Some(key), "store", WriteValue::Value(v));
    m.solve();
    assert!(m.nodes[computed as usize].pts.contains_tok(marker));
}

/// A computed key whose shape names no declared key (`"f" + number`) reads
/// none of the declared methods.
#[test]
fn nonmatching_computed_key_reads_no_declared_method() {
    let src = format!(
        "{EE}const p: any = {{}};\n\
         Object.setPrototypeOf(p, EventEmitter.prototype);\n\
         const g = p[\"f\" + (Date.now() % 2)];\n\
         console.log(new R(typeof g).v);\n"
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// A declared getter a computed key may name runs on the receiver of the
/// read (`accessor_hit`): `URL.prototype.href` returns a string for the URL.
#[test]
fn computed_key_runs_a_declared_getter_on_the_receiver() {
    let src = "class R { v: any; constructor(v: any) { this.v = v; } }\n\
               const u: any = new URL(\"http://a/b\");\n\
               console.log(new R(u[process.argv[3]]).v);\n";
    let stops = stop_blocks(src);
    assert!(stops.is_empty(), "{stops:#?}");
    let pf = program(src);
    let v = &field(tmpl(&pf, "R"), "v").kind;
    assert!(!v.top && v.prims & prim::STR != 0, "{}", v.desc());
}
