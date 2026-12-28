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
        format!(
            "function test(p: any): number {{ return p ? 1 : 0; }}\nconsole.log(test(({f} as any).prototype));"
        )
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

/// The object MakeConstructor (ECMA-262 10.2.5) gives a host function has the
/// own key `constructor` alone and the chain `%Object.prototype%`: any other
/// key, a Symbol too, is absent until the program stores it, on the object
/// or on the chain.
#[test]
fn the_prototype_object_of_a_host_function_has_no_other_key() {
    let nullish = |before: &str, key: &str| {
        let src = format!(
            "function test(p: any): number {{ return p ? 1 : 0; }}\n{before}\nconst o: any = (setTimeout as any).prototype;\nconsole.log(test(o[{key}]));"
        );
        param_booleans(&src, "test", 0, FactsConfig::default()).1
    };
    let symbols = ["toPrimitive", "toStringTag", "iterator", "asyncIterator"];
    for s in symbols {
        let key = format!("Symbol.{s}");
        assert!(nullish("", &key), "{s}");
        for on in [
            "(setTimeout as any).prototype",
            "(queueMicrotask as any).prototype",
            "(globalThis as any)[String(process.argv[2])].prototype",
            "(Object.prototype as any)",
        ] {
            let store = format!("{on}[{key}] = function () {{ return 7; }};");
            assert!(!nullish(&store, &key), "{store}");
        }
    }
    assert!(nullish("", "'then'"));
    assert!(!nullish("", "'constructor'"));
    // `constructor` is the function itself, beside `Object` on the chain.
    let on = "(setTimeout as any).extra = [1];";
    assert!(!nullish(on, "'constructor'].extra['length'"));
    assert!(!nullish("", "'toString'"));
}

/// Whatever way the program or unknown code takes to the object, its store
/// is seen by a read of the object through any function that shares it.
#[test]
fn a_store_on_the_prototype_object_of_a_host_function_is_seen_whatever_its_way() {
    let nullish = |head: &str, before: &str| {
        let src = format!(
            "{head}\nfunction test(p: any): number {{ return p ? 1 : 0; }}\nconst f = function () {{ return 7; }};\n{before}\nconsole.log(test((setTimeout as any).prototype[Symbol.toPrimitive]));"
        );
        param_booleans(&src, "test", 0, FactsConfig::default()).1
    };
    let strict = "import { strict } from 'node:assert';";
    for object in [
        "(globalThis as any)[String(process.argv[2])].prototype",
        "(setTimeout as any)['proto' + process.argv[2]]",
        "(Object.getOwnPropertyDescriptor(setTimeout, 'prototype') as any).value",
        "(Object.getOwnPropertyDescriptors(setTimeout) as any).prototype.value",
        "(Reflect.getOwnPropertyDescriptor(setTimeout, 'prototype') as any).value",
        "(strict as any)['proto' + process.argv[2]]",
        "(Object.getOwnPropertyDescriptor(strict, 'prototype') as any).value",
    ] {
        let read = nullish(strict, &format!("const q: any = {object};"));
        assert!(read || object.starts_with("(globalThis"), "{object}");
        let store = format!("const q: any = {object};\nq[Symbol.toPrimitive] = f;");
        assert!(!nullish(strict, &store), "{store}");
    }
    // Unknown code that is handed one of the functions, also one that a
    // built-in was handed before.
    let util = "import * as util from 'node:util';\nimport * as assert from 'node:assert';\nfunction w(h: any): void { h.prototype[Symbol.toPrimitive] = f; }\nfunction u(h: any): void { (util as any)[String(process.argv[2])](w)(h, () => {}); }";
    assert!(nullish(util, ""));
    for hand in [
        "u(setTimeout);",
        "u(queueMicrotask);",
        "console.error(setTimeout); u(setTimeout);",
        "u((assert as any).strict);",
    ] {
        assert!(!nullish(util, hand), "{hand}");
    }
    // A module the program does not contain holds every function of the realm.
    let unseen = "import { unknown } from 'unseen-host';";
    assert!(!nullish(unseen, "unknown();"));
}

/// ToPrimitive (ECMA-262 7.1.1) of that object runs `Object.prototype`'s
/// `valueOf` and `toString`: nothing the program holds leaves.
#[test]
fn converting_the_prototype_object_of_a_host_function_lets_nothing_escape() {
    for convert in ["out[0] = o;", "console.log(`${o}`);"] {
        let src = format!(
            "class K {{ n = 0; put(v: boolean): void {{ if (v) this.n++; }} }}\nconst k = new K(); k.put(true); k.put(k.n > 3);\nconst o: any = (setTimeout as any).prototype;\nconst out = new Float32Array(2);\no.held = k;\n{convert}\nconsole.log(k.n);"
        );
        assert!(
            param_booleans(&src, "put", 0, FactsConfig::default()).0,
            "{convert}"
        );
    }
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

/// `constructor` of the object is the function that shares it, and a held
/// realm holds the object of `assert.strict`, a function too.
#[test]
fn the_prototype_object_and_its_function_reach_each_other() {
    let nullish = |head: &str, before: &str, read: &str| {
        let src = format!(
            "{head}\nfunction test(p: any): number {{ return p ? 1 : 0; }}\nconst f = function () {{ return 7; }};\n{before}\nconsole.log(test({read}));"
        );
        param_booleans(&src, "test", 0, FactsConfig::default()).1
    };
    let read = "(setTimeout as any)[Symbol.toPrimitive]";
    assert!(nullish("", "", read));
    let store = "(setTimeout as any).prototype.constructor[Symbol.toPrimitive] = f;";
    assert!(!nullish("", store, read));
    let strict = "import { strict } from 'node:assert';";
    let read = "(strict as any).prototype[Symbol.toPrimitive]";
    assert!(nullish(strict, "", read));
    let unseen = format!("{strict}\nimport {{ unknown }} from 'unseen-host';");
    assert!(!nullish(&unseen, "unknown();", read));
}
