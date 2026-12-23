//! Rule R-DESC-OBJ (`builtins/loads.rs` `declared_data_value`): the
//! descriptor read of a declared prototype gives, for an own data property
//! whose value is the realm's null-prototype record, that record
//! (`Array.prototype[@@unscopables]`, ECMA-262 23.1.3.41). Before, the
//! record had no representation there and every descriptor read of
//! `Array.prototype` that could name it was an unknown value: three.js
//! `getKeys` walks the prototype chain of a material with
//! `Object.getOwnPropertyDescriptors(proto)` and an Array among the
//! materials brought `Array.prototype` there.
//! Negative control: `PERRY_FACTS_SABOTAGE=descobj`.
use super::*;

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("descobj".into()),
        ..Default::default()
    }
}

/// `read` gives `v`; `v.witness` is read.
fn src(pre: &str, read: &str) -> String {
    format!(
        r#"
        class Cell {{ witness = 1; }}
        {pre}
        const v: any = {read};
        console.log(v.witness);
    "#
    )
}

const SYMBOL_KEYS: &[&str] = &[
    "Object.getOwnPropertyDescriptor(Array.prototype, Symbol.unscopables)!.value",
    "Object.getOwnPropertyDescriptor(Array.prototype, Symbol.iterator)!.value",
    "Reflect.getOwnPropertyDescriptor(Array.prototype, Symbol.unscopables)!.value",
];

const ALL_KEYS: &[&str] = &[
    "Object.getOwnPropertyDescriptors(Array.prototype)['push'].value",
    "Object.getOwnPropertyDescriptors(Array.prototype)[process.argv[2]].value",
];

/// A String key names no symbol-keyed property: known with the rule off too.
const STRING_KEY: &str =
    "Object.getOwnPropertyDescriptor(Array.prototype, process.argv[2] as any)!.value";

fn unknown(pf: &ProgramFacts) -> bool {
    site(pf, "witness").top
}

/// The descriptor value is known: the record, a function, a primitive.
#[test]
fn descriptor_of_array_prototype_is_complete() {
    let bad: Vec<_> = SYMBOL_KEYS
        .iter()
        .chain(ALL_KEYS)
        .chain([&STRING_KEY])
        .filter(|read| unknown(&facts(&src("", read))))
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The negative control: without the rule each read that may name the
/// symbol-keyed property is unknown.
#[test]
fn sabotage_makes_them_unknown() {
    let known: Vec<_> = SYMBOL_KEYS
        .iter()
        .chain(ALL_KEYS)
        .filter(|read| !unknown(&facts_with(&src("", read), sabotage())))
        .collect();
    assert!(known.is_empty(), "{known:#?}");
    assert!(!unknown(&facts_with(&src("", STRING_KEY), sabotage())));
}

/// The record is the one object a plain read gives: a store through the
/// read is seen through the descriptor, and the other way round.
#[test]
fn a_store_on_the_record_is_seen_by_both_reads() {
    let by_read = src(
        "(Array.prototype as any)[Symbol.unscopables].mark = new Cell();",
        "Object.getOwnPropertyDescriptor(Array.prototype, Symbol.unscopables)!.value.mark",
    );
    let by_descriptor = src(
        "Object.getOwnPropertyDescriptor(Array.prototype, Symbol.unscopables)!.value.mark = new Cell();",
        "(Array.prototype as any)[Symbol.unscopables].mark",
    );
    for s in [by_read, by_descriptor] {
        let pf = facts(&s);
        let w = site(&pf, "witness");
        assert!(
            !w.top && objects_of(&w.receivers).iter().any(|r| r.ends_with("Cell")),
            "{s}: {w:?}"
        );
    }
}

/// The record's own keys are the declaration's: reads of it are known.
#[test]
fn the_record_has_its_declared_keys() {
    let pf = facts(
        r#"
        const u: any = Object.getOwnPropertyDescriptor(Array.prototype, Symbol.unscopables)!.value;
        const a: any = u.flat;
        const b: any = u.toString;
        console.log(a.witness, b.other);
    "#,
    );
    assert!(!site(&pf, "witness").top && !site(&pf, "other").top);
}

/// A redefined property is not read as the realm's record alone: the
/// program's value joins, or the read is unknown.
#[test]
fn a_redefined_unscopables_is_seen() {
    let pf = facts(&src(
        "Object.defineProperty(Array.prototype, Symbol.unscopables, { value: new Cell(), configurable: true });",
        "Object.getOwnPropertyDescriptor(Array.prototype, Symbol.unscopables)!.value",
    ));
    let w = site(&pf, "witness");
    assert!(
        w.top || objects_of(&w.receivers).iter().any(|r| r.ends_with("Cell")),
        "{w:?}"
    );
}

/// Control (rule on and off): the other prototypes were complete before.
#[test]
fn other_prototypes_stay_complete() {
    for proto in [
        "Object.prototype",
        "Map.prototype",
        "Function.prototype",
        "Float32Array.prototype",
    ] {
        let read = format!("Object.getOwnPropertyDescriptors({proto})[process.argv[2]].value");
        assert!(!unknown(&facts(&src("", &read))), "{proto}");
        assert!(
            !unknown(&facts_with(&src("", &read), sabotage())),
            "{proto}"
        );
    }
}
