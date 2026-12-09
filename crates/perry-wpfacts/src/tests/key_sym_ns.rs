//! CASCADE13 rule KEY-SYM-NS (ECMA-262 7.1.19 ToPropertyKey keeps a Symbol;
//! 10.1.8.1 OrdinaryGet): a computed call on a builtin namespace whose own
//! keys are described, under a key that holds Symbols only, finds its own
//! Symbol-keyed members the key may name (its well-known ones), what the
//! program stored, and the chain's Symbol-keyed members
//! (`Function.prototype[@@hasInstance]`, 20.2.3.6). pino/lib/proto.js calls
//! `this[setLevelSym](lvl)` in a setter whose receiver came to hold builtin
//! methods; the call ignored the key's shape and ran an unknown method.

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

/// A member of `Object.prototype` read under an unknown String key
/// (`constructor` gives `Object`, any other method a builtin method) called
/// under a Symbol key: no own member of either is Symbol-keyed, so nothing
/// unknown runs (node v26.12.1 prints `none`).
#[test]
fn symbol_key_call_on_an_object_prototype_member() {
    let src = "const sym = Symbol(\"m\");\n\
               const k = Date.now().toString(36);\n\
               const m: any = ({} as any)[k];\n\
               let r = \"none\";\n\
               if (typeof m === \"function\") {\n\
                 try { r = String(m[sym]()); } catch (e: any) { r = e.constructor.name; }\n\
               }\n\
               console.log(r);\n";
    let stops = stop_blocks(src);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// The `Object` constructor called under a Symbol key with an object
/// argument: the call runs no unknown code, so the argument does not escape
/// (node v26.12.1 prints `TypeError`).
#[test]
fn symbol_key_call_on_the_object_namespace() {
    let src = "const s = Symbol(\"k\");\n\
               const O: any = Object;\n\
               let r = \"none\";\n\
               try { r = String(O[s]({ a: 1 })); } catch (e: any) { r = e.constructor.name; }\n\
               console.log(r);\n";
    let stops = stop_blocks(src);
    assert!(stops.is_empty(), "{stops:#?}");
}
