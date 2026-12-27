//! `subarray` constructs its result with the species of the receiver
//! (ECMA-262 23.2.3.30, TypedArraySpeciesCreate). A species that is no
//! intrinsic typed-array constructor receives the view's [[ViewedArrayBuffer]]
//! as its first argument, as a `.buffer` read hands it out, never the view.
//! `PERRY_FACTS_SABOTAGE=viewspecies` constructs every species with the view:
//! the `species_*` tests go red.

use crate::bindings::{ElemRep, Rep};
use crate::{FactsConfig, ProgramFacts, compute};

fn cfg() -> FactsConfig {
    FactsConfig {
        max_work: Some(50_000_000),
        sabotage: std::env::var("PERRY_FACTS_SABOTAGE").ok(),
        ..FactsConfig::default()
    }
}

/// Is the view `v` a sealed owner once `setup` and `v.subarray(1)` ran? `F`
/// is a species that keeps what it is given in `got`.
fn owner(setup: &str) -> bool {
    let src = format!(
        "let got: any;\n\
         const F: any = function (b: any) {{ got = b; return new Uint8Array(1); }};\n\
         const v = new Uint8Array(8);\n\
         {setup}\n\
         console.log(v[0]);"
    );
    let ast = perry_parser::parse_typescript(&src, "s.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "s", "s.ts").expect("lowers");
    let facts: ProgramFacts = compute(&[("s.ts".to_string(), &hir)], &cfg());
    assert!(!facts.stats.aborted);
    let id = hir
        .init
        .iter()
        .find_map(|s| match s {
            perry_hir::Stmt::Let { id, name, .. } if name == "v" => Some(*id),
            _ => None,
        })
        .expect("v");
    facts
        .bindings_for("s.ts")
        .expect("module bindings")
        .locals
        .iter()
        .any(|(i, b)| *i == id && b.indexed_owner.is_some())
}

/// The element rep of the Array the species of `v` fills with element 0 of
/// its first argument `b`: `F64` for Numbers alone, `Boxed` once it may be
/// `undefined`. `ctor` declares the `constructor` `C`, `FILL` in it fills.
fn element_of_the_argument(ctor: &str) -> ElemRep {
    let ctor = ctor.replace("FILL", "put(a, b[0])");
    let src = format!(
        "const a = [0, 0, 0, 0];\n\
         function put(dst: any, x: any) {{ for (let i = 0; i < 4; i++) dst[i] = x; }}\n\
         {ctor}\n\
         const v: any = new Uint8Array(8);\n\
         v.constructor = C;\n\
         v.subarray(1);\n\
         console.log(a[0] + a[3]);"
    );
    match super::array_reps::reps_with(&src, cfg()).get("a") {
        Some(Rep::Arr(x)) => x.elem,
        other => panic!("no Arr rep for a: {other:?}"),
    }
}

#[test]
fn control_the_intrinsic_species() {
    assert!(owner(""));
    assert!(owner("v.subarray(1);"));
    assert!(owner("const w = v.subarray(1, 4); w[0] = 3;"));
}

#[test]
fn control_a_buffer_read() {
    assert!(!owner("got = v.buffer;"));
}

#[test]
fn control_the_argument_of_a_plain_call_is_the_view() {
    assert!(owner("F(v);"));
}

#[test]
fn species_replaced_on_the_constructor() {
    assert!(!owner(
        "Object.defineProperty(Uint8Array, Symbol.species, { value: F, configurable: true });\n\
         v.subarray(1);"
    ));
}

#[test]
fn control_an_unknown_constructor() {
    assert!(!owner(
        "(v as any).constructor = (globalThis as any).elsewhere; v.subarray(1);"
    ));
}

#[test]
fn species_function_receives_a_buffer() {
    // An ArrayBuffer has no elements.
    let ctor = "const C: any = { [Symbol.species]: function (b: any) { FILL; return new Uint8Array(1); } };";
    assert_eq!(element_of_the_argument(ctor), ElemRep::Boxed);
}

#[test]
fn species_subclass_receives_a_buffer() {
    let ctor = "class C extends Uint8Array { constructor(b: any, o: any, l: any) { super(b, o, l); FILL; } }";
    assert_eq!(element_of_the_argument(ctor), ElemRep::Boxed);
}
