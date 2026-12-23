//! The `indices` of a match (ECMA-262 22.2.7.2 steps 34-35, 22.2.7.8
//! MakeMatchIndicesIndexPairArray): pair Arrays of two Numbers, never Strings,
//! `undefined` for a group that took no part, and `groups` without a
//! prototype.

use super::*;
use crate::derive::KindFact;
use crate::model::prim;

/// The kinds of `expr` (a value read from the match `m`), as a field holds it.
fn held(re: &str, expr: &str, sabotage: Option<&str>) -> KindFact {
    let src = format!(
        "class Box {{ v: any; constructor(v: any) {{ this.v = v; }} }}
const m: any = {re}.exec(\"on 2024-03\");
console.log(new Box({expr}).v);"
    );
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    field(tmpl(&facts_with(&src, cfg), "Box"), "v").kind.clone()
}

fn object(k: &KindFact) -> bool {
    !k.objs.is_empty() || k.builtin_objs > 0
}

const NAMED: &str = "/(?<year>\\d{4})-(\\d{2})/d";
const PLAIN: &str = "/(\\d{4})-(\\d{2})/d";
const NO_FLAG: &str = "/(?<year>\\d{4})-(\\d{2})/";
const DYNAMIC: &str = "new RegExp(\"(?<year>.)\", process.argv[2])";

#[test]
fn a_pair_is_an_array_of_numbers() {
    for re in [NAMED, PLAIN, DYNAMIC] {
        let k = held(re, "m.indices[1]", None);
        assert!(object(&k) && k.prims & prim::STR == 0, "{re}: {k:?}");
        let k = held(re, "m.indices[1][0]", None);
        assert!(!object(&k) && k.prims & prim::NUM != 0, "{re}: {k:?}");
        assert_eq!(k.prims & prim::STR, 0, "{re}: {k:?}");
    }
    assert!(
        !object(&held(NAMED, "m.indices[1]", Some("nomatchindices"))),
        "sabotage"
    );
}

#[test]
fn a_group_that_took_no_part_is_undefined() {
    let k = held("/(a)?o/d", "m.indices[1]", None);
    assert!(object(&k) && k.prims & prim::UNDEF != 0, "{k:?}");
}

#[test]
fn named_groups_hold_the_same_pairs() {
    for re in [NAMED, DYNAMIC] {
        let k = held(re, "m.indices.groups.year", None);
        assert!(object(&k) && k.prims & prim::STR == 0, "{re}: {k:?}");
    }
    let k = held(PLAIN, "m.indices.groups", None);
    assert!(!object(&k) && k.prims & prim::UNDEF != 0, "{k:?}");
}

#[test]
fn without_the_flag_there_are_no_indices() {
    assert!(!object(&held(NO_FLAG, "m.indices", None)));
}
