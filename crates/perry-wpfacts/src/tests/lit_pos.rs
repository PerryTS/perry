//! Rule LIT-POS (TESTC1 C2(a)): an array literal with no hole and no spread
//! is born with its indices (ECMA-262 13.2.4.1 ArrayAccumulation): element
//! `i` is in index slot `i` (`Model::index_slot`), so a read under the
//! constant index `i` (`exact_index_slot`) or the name `"i"` (the
//! `Get(entry, "1")` of the Map constructor, 24.1.1.2 AddEntriesFromIterable)
//! reads element `i` only. Any write that does not keep every index, a move
//! of the elements or an escape merges the slots (`index_slots_merge`): the
//! read then sees every element again. `PERRY_FACTS_LITPOS=0`
//! (`PERRY_FACTS_SABOTAGE=litpos`) turns the rule off: the positive tests
//! go red.

use super::*;
use crate::model::prim;

const PRELUDE: &str = r#"
    class C { c: number; constructor(c: number) { this.c = c; } }
    declare function hostValue(): any;
    const unknown: any = hostValue;
"#;

/// The `.c` read site of `body` (one per program), rule on or off.
fn read(body: &str, off: bool) -> crate::SiteFacts {
    let src = format!("{PRELUDE}\n{body}\n");
    let cfg = FactsConfig {
        sabotage: off.then(|| "litpos".to_string()),
        ..Default::default()
    };
    let pf = facts_with(&src, cfg);
    site(&pf, "c").clone()
}

/// The read sees the string key beside the `C` value (or unknown code).
fn sees_key(s: &crate::SiteFacts) -> bool {
    s.top || s.receiver_prims & prim::STR != 0
}

/// Rule on: the read sees the value only; off: the key too.
fn exact(body: &str) {
    let on = read(body, false);
    assert!(!sees_key(&on), "rule on: {on:?}");
    let off = read(body, true);
    assert!(sees_key(&off), "rule off must see the key: {off:?}");
}

/// The slots merged: the read sees the key, rule on or off.
fn merged(body: &str) {
    let on = read(body, false);
    assert!(
        sees_key(&on),
        "a merged literal reads every element: {on:?}"
    );
}

/// node: `get("k")` is the `C` (24.1.1.2 reads entry index "1").
#[test]
fn map_from_literal_entries_gets_the_value() {
    exact(
        r#"const mp = new Map([["k", new C(3)]]); const g = mp.get("k"); if (g) console.log(g.c);"#,
    );
}

/// node: `p[1]` is the `C`.
#[test]
fn literal_tuple_index_read() {
    exact(r#"const p = ["k", new C(4)]; console.log((p[1] as C).c);"#);
}

/// node: `v` is the `C` of each literal pair.
#[test]
fn for_of_destructuring_literal_pairs() {
    exact(r#"for (const [k, v] of [["a", new C(5)]]) console.log(k, (v as C).c);"#);
}

/// node: `p[1]` is "z" after a computed-index store.
#[test]
fn computed_index_store_merges() {
    merged(
        r#"const p: any[] = ["k", new C(4)]; const i = unknown() ? 1 : 0; p[i] = p[0]; console.log(p[1].c);"#,
    );
}

/// node: `p[1]` is "k" after `reverse()`.
#[test]
fn reverse_merges() {
    merged(r#"const p: any[] = [new C(4), "k"]; p.reverse(); console.log(p[1].c);"#);
}

/// node: `p[1]` is "k" after `sort()` (string before object by ToString).
#[test]
fn sort_merges() {
    merged(r#"const p: any[] = ["z", new C(4)]; p.sort(); console.log(p[1].c);"#);
}

/// node: `p[1]` is "k" after `unshift`.
#[test]
fn unshift_merges() {
    merged(r#"const p: any[] = ["k", new C(4)]; p.unshift(new C(1)); console.log(p[1].c);"#);
}

/// node: `p[1]` is "k" after `copyWithin(1, 0)`.
#[test]
fn copy_within_merges() {
    merged(r#"const p: any[] = ["k", new C(4)]; p.copyWithin(1, 0); console.log(p[1].c);"#);
}

/// Unknown code may store any element anywhere.
#[test]
fn escape_merges() {
    merged(r#"const p: any[] = ["k", new C(4)]; unknown(p); console.log(p[1].c);"#);
}

/// node: after `delete p[1]` (E7) the read finds a hole; the slots merge.
#[test]
fn delete_merges() {
    merged(r#"const p: any[] = ["k", new C(4)]; delete p[1]; console.log(p[1]?.c);"#);
}

/// node: after `length = 0` and a push, `p[1]` is "k".
#[test]
fn length_store_and_push_merge() {
    merged(
        r#"const p: any[] = [new C(4), new C(5)]; p.length = 0; p.push(new C(1), "k"); console.log(p[1].c);"#,
    );
}
