//! PCFB4 rule MIXED-KEY (ECMA-262 7.1.19 ToPropertyKey runs per value): a
//! computed key that may be a Number beside String constants reads, for its
//! String part, the names those constants spell, and for its Number part the
//! elements and numeric names (ToString of a Number). The workbench key-code
//! table: `seen[scanCode]` with `scanCode` a destructured tuple element that
//! holds every slot's Numbers and String constants read every member of
//! `Array.prototype` under any key, and those builtin methods then flowed
//! into program stores and calls (the PCFB3 cascade seed). Node v26.12.1
//! prints `undefined true` for the fixture's two reads.
//!
//! LIT-POS (array literals get exact index slots): a tuple slot holds only
//! the values written at that index, so the key slot (slot 1) itself holds
//! a Number and the String constant under test (`[1, 0, ..]` and
//! `[0, NAME, ..]`). Node v26.12.1 prints `undefined` then `function` for
//! NAME = "push", `undefined undefined` for NAME = "VK_ESCAPE".

use super::*;

const CLASSES: &str = "class Out { v: any; constructor(v: any) { this.v = v; } }\n";

/// The key-code table: tuples of Numbers and String constants, a key read
/// from a tuple slot, an Array read and written under it. `names` is the
/// String constant in the key slot (slot 1).
fn table(names: &str) -> String {
    table_with(names, "\"VK_ESCAPE\"")
}

/// The table with `key` in the key slot (1) and `names` in slot 6.
fn table_with(key: &str, names: &str) -> String {
    format!(
        "{CLASSES}
const empty2 = \"\";
const mappings: any[] = [
  [1, 0, empty2, 0, empty2, 0, \"VK_UNKNOWN\", empty2, empty2],
  [0, {key}, \"Hyper\", 9, \"Esc\", 27, {names}, \"Escape\", \"esc\"],
];
const seen: any[] = [];
for (const mapping of mappings) {{
  const [immutable, scanCode, scanCodeStr, keyCode, keyCodeStr, ekc, vkey, a, b] = mapping;
  console.log(new Out(seen[scanCode]).v);
  seen[scanCode] = true;
  console.log(immutable, scanCodeStr, keyCode, keyCodeStr, ekc, vkey, a, b);
}}
console.log(seen[1]);
"
    )
}

fn v_of(pf: &ProgramFacts) -> crate::KindFact {
    field(tmpl(pf, "Out"), "v").kind.clone()
}

fn no_member(v: &crate::KindFact) -> bool {
    v.funcs == 0 && v.builtin_objs == 0 && !v.top
}

fn fallback() -> FactsConfig {
    // Past the precise bound at once: the finite fallback domain.
    FactsConfig {
        max_work: Some(1),
        ..Default::default()
    }
}

#[test]
fn mixed_number_and_string_constant_key_reads_no_chain_member() {
    let src = table("\"VK_ESCAPE\"");
    for (mode, pf) in [
        ("precise", facts(&src)),
        ("fallback", facts_with(&src, fallback())),
    ] {
        if mode == "fallback" {
            assert!(pf.stats.widened, "the fallback ran");
        }
        let v = v_of(&pf);
        assert!(no_member(&v), "{mode}: {v:?}\n{}", pf.dump_text());
    }
}

/// Twin: a String constant of the key that names a member reads it.
#[test]
fn mixed_key_constant_naming_a_member_reads_it() {
    let src = table("\"push\"");
    for (mode, pf) in [
        ("precise", facts(&src)),
        ("fallback", facts_with(&src, fallback())),
    ] {
        let v = v_of(&pf);
        assert!(!no_member(&v), "{mode}: push must be read: {v:?}");
    }
}

/// Negative control: with rule MIXED-KEY off the key reads every member.
#[test]
fn sabotage_mixedkey_reads_every_member() {
    let src = table("\"VK_ESCAPE\"");
    let pf = facts_with(
        &src,
        FactsConfig {
            sabotage: Some("mixedkey".into()),
            ..Default::default()
        },
    );
    let v = v_of(&pf);
    assert!(!no_member(&v), "sabotage: {v:?}");
}

/// LIT-POS: a String constant in ANOTHER slot of the tuples (slot 6) is
/// not a value of the key: slot 1 holds the Numbers 0 and 1 only, so the
/// key reads elements, never a member (Node: `undefined undefined true`).
/// RED with PERRY_FACTS_LITPOS=0: every slot read every element.
#[test]
fn litpos_constant_in_another_slot_is_not_the_key() {
    let src = table_with("1", "\"push\"");
    let v = v_of(&facts(&src));
    assert!(no_member(&v), "push is not a key: {v:?}");
}
