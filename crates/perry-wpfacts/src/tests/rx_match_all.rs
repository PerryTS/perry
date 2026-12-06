//! RXMATCHALL: `RegExp.prototype[@@matchAll]` (ECMA-262 22.2.6.9) gives a
//! RegExp String Iterator (22.2.9, `%RegExpStringIteratorPrototype%`) over
//! what its matcher's `exec` returns but `null`; `s.matchAll(p)` invokes it
//! (22.1.3.14). Its values are the match records: `m[1]` is a capture, a
//! String or undefined, never an unknown value. `PERRY_FACTS_RXMATCHALL=0`:
//! off (the generic result of an undescribed method).
use super::call_shadow::call_of;
use super::*;

/// What the iterator yields is what the matcher's `exec` returned: a match
/// record, its `[0]` a String, never `null` or `undefined`.
#[test]
fn a_regexp_match_all_iterator_yields_the_exec_records() {
    let src = r#"
class V { k = 1; len() { return this.k; } }
const obj = new V();
for (const m of ("a1a2" as any).matchAll(/a(\d)/g)) {
  const v = m[1] || obj;
  console.log(v.len(), m.index);
}
"#;
    let pf = facts(src);
    let c = call_of(&pf, "len");
    assert!(!c.top, "{}", pf.dump_text());
    assert_ne!(
        c.receiver_prims & crate::model::prim::STR,
        0,
        "{}",
        pf.dump_text()
    );
}

/// `next()` of the iterator gives `{ value, done }` over the exec records
/// (22.2.9.2.1): the record's `[1]` is a capture, a String or undefined.
#[test]
fn a_regexp_match_all_next_gives_an_exec_record() {
    let src = r#"
class V { k = 1; len() { return this.k; } }
const obj = new V();
const it: any = ("a1a2" as any).matchAll(/a(\d)/g);
const r = it.next();
const v = (r.done ? obj : r.value[1]) || obj;
console.log(v.len());
"#;
    let pf = facts(src);
    let c = call_of(&pf, "len");
    assert!(!c.top, "{}", pf.dump_text());
    assert_ne!(
        c.receiver_prims & crate::model::prim::STR,
        0,
        "{}",
        pf.dump_text()
    );
}
