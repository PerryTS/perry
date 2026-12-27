//! Booleans (`booleans`): a binding or a field whose every value is `true`
//! or `false`, read off the solved value lattice.

use super::*;
use crate::FactsConfig;

/// `FieldFacts::booleans` of `class.key`.
fn field_fact(src: &str, class: &str, key: &str, cfg: FactsConfig) -> bool {
    let pf = facts_with(src, cfg);
    field(tmpl(&pf, class), key).booleans
}

/// `BindingFacts::booleans` of parameter `i` of function `func`.
fn param_fact(src: &str, func: &str, i: usize, cfg: FactsConfig) -> bool {
    param_booleans(src, func, i, cfg).0
}

/// `BindingFacts::{booleans, nullish_booleans}` of parameter `i` of `func`.
fn param_booleans(src: &str, func: &str, i: usize, cfg: FactsConfig) -> (bool, bool) {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let id = hir
        .functions
        .iter()
        .chain(
            hir.classes
                .iter()
                .flat_map(|c| c.methods.iter().chain(c.static_methods.iter())),
        )
        .find(|f| f.name == func)
        .unwrap_or_else(|| panic!("function {func}"))
        .params[i]
        .id;
    let pf = facts_with(src, cfg);
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    let b = &mb
        .locals
        .iter()
        .find(|(l, _)| *l == id)
        .unwrap_or_else(|| panic!("local {id} of {func}"))
        .1;
    (b.booleans, b.nullish_booleans)
}

/// A host function's `prototype` is an object its declaration gives no value:
/// read as the absent `undefined`, its condition would be `word == TAG_TRUE`,
/// false for the object (#18520).
#[test]
fn the_prototype_of_a_host_function_is_no_nullish_boolean() {
    let src = |f: &str| {
        format!("function test(p: any): number {{ return p ? 1 : 0; }}\nconsole.log(test(({f} as any).prototype));")
    };
    for f in ["setTimeout", "queueMicrotask", "structuredClone", "fetch"] {
        assert!(
            !param_booleans(&src(f), "test", 0, FactsConfig::default()).1,
            "{f}"
        );
    }
    // The fact is live: an absent argument holds only `undefined`.
    assert!(param_booleans(GAME, "opt", 0, FactsConfig::default()).1);
}

const GAME: &str = r#"
class Game {
  done = false;
  note: boolean | undefined = undefined;
  mixed: boolean | number = false;
  n = 0;
  make(tracked: boolean, loose: boolean, count: number): void {
    if (tracked) this.n += count;
    if (loose) this.n++;
    this.done = tracked || this.n > 3;
  }
  flag(v: boolean): void { this.note = v; }
  mix(v: number): void { this.mixed = v; }
}
function opt(x?: boolean): number { return x ? 1 : 0; }
function any(x: any): number { return x ? 1 : 0; }
const g = new Game();
g.make(true, false, 2); g.make(false, 0 as any, 1); g.flag(true); g.mix(3);
console.log(g.done, g.note, g.mixed, g.n, opt(), opt(true), any(1), any(true));
"#;

#[test]
#[ignore = "open: a wider answer than the exact one, sound: parameter `v` of `flag` gets no Boolean fact; `make`'s does"]
fn a_parameter_passed_only_booleans_holds_booleans() {
    assert!(param_fact(GAME, "make", 0, FactsConfig::default()));
    assert!(param_fact(GAME, "flag", 0, FactsConfig::default()));
}

#[test]
fn an_annotation_proves_nothing() {
    // `loose: boolean` is passed a Number, `x?: boolean` may be missing,
    // `x: any` is passed a Number and a Boolean.
    assert!(!param_fact(GAME, "make", 1, FactsConfig::default()));
    assert!(!param_fact(GAME, "opt", 0, FactsConfig::default()));
    assert!(!param_fact(GAME, "any", 0, FactsConfig::default()));
    // A Number parameter holds no Boolean at all.
    assert!(!param_fact(GAME, "make", 2, FactsConfig::default()));
}

#[test]
fn a_field_written_only_booleans_holds_booleans() {
    assert!(field_fact(GAME, "Game", "done", FactsConfig::default()));
}

#[test]
fn a_field_that_may_hold_anything_else_does_not() {
    assert!(!field_fact(GAME, "Game", "note", FactsConfig::default()));
    assert!(!field_fact(GAME, "Game", "mixed", FactsConfig::default()));
    assert!(!field_fact(GAME, "Game", "n", FactsConfig::default()));
}

#[test]
fn the_negative_control_claims_a_mixed_binding() {
    let cfg = || FactsConfig {
        sabotage: Some("bools".into()),
        ..Default::default()
    };
    assert!(param_fact(GAME, "make", 1, cfg()));
    assert!(param_fact(GAME, "opt", 0, cfg()));
    assert!(field_fact(GAME, "Game", "mixed", cfg()));
    // No Boolean at all: nothing to claim.
    assert!(!param_fact(GAME, "make", 2, cfg()));
}

#[test]
fn the_probe_lists_locals_and_fields() {
    let module = perry_parser::parse_typescript(GAME, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        diagnostics: true,
        ..Default::default()
    };
    let d = crate::compute(&[("t.ts".to_string(), &hir)], &cfg).dump_text();
    assert!(
        d.lines()
            .any(|l| l.starts_with("# booleans field ") && l.ends_with("Game.done")),
        "{d}"
    );
    assert!(
        d.lines()
            .any(|l| l.starts_with("# booleans module=0 local=")),
        "{d}"
    );
}

/// `FieldFacts::nullish_booleans` of `class.key`.
fn field_nullish(src: &str, class: &str, key: &str) -> bool {
    let pf = facts_with(src, FactsConfig::default());
    field(tmpl(&pf, class), key).nullish_booleans
}

/// `BindingFacts::nullish_booleans` of parameter 0 of function `func`.
fn param_nullish(src: &str, func: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == func)
        .unwrap_or_else(|| panic!("function {func}"))
        .params[0]
        .id;
    let pf = facts_with(src, FactsConfig::default());
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    mb.locals
        .iter()
        .find(|(l, _)| *l == id)
        .unwrap_or_else(|| panic!("local {id} of {func}"))
        .1
        .nullish_booleans
}

#[test]
fn a_field_of_booleans_and_undefined_is_nullish_booleans_only() {
    // `note` holds `undefined` and `true`: ToBoolean is `v === true`.
    assert!(field_nullish(GAME, "Game", "note"));
    assert!(!field_fact(GAME, "Game", "note", FactsConfig::default()));
    // A pure Boolean field is both.
    assert!(field_nullish(GAME, "Game", "done"));
    // A Number reaches `mixed` and `n`.
    assert!(!field_nullish(GAME, "Game", "mixed"));
    assert!(!field_nullish(GAME, "Game", "n"));
}

#[test]
fn a_missing_argument_keeps_a_parameter_nullish_booleans() {
    // `opt()` and `opt(true)`: undefined and true.
    assert!(param_nullish(GAME, "opt"));
    // `any(1)`: a Number.
    assert!(!param_nullish(GAME, "any"));
}
