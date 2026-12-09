//! A store under a computed key that is one of a few constant strings
//! (`const k = w ? "a" : "b"; o[k] = v`) writes one of those keys and no
//! other: it is a named store under each. Through ⊤ (which may be a builtin
//! prototype) it writes those keys of the runtime objects, not every key.

use super::*;

/// `h` is a value from unmodeled code (node: `hostFn` returns
/// `Array.prototype`). `a[0]` is an element read on an array, which
/// consults the builtin prototypes under its index.
fn verdict(store: &str, read: &str) -> Verdict {
    verdict_with(store, read, false)
}

/// `verdict`, the program loaded beside an unseen module (`unseen`).
fn verdict_with(store: &str, read: &str, beside_unseen: bool) -> Verdict {
    let src = format!(
        r#"
        declare function external(x?: unknown): any;
        declare const w: boolean;
        declare const name: string;
        const h: any = external();
        {store}
        class Svc {{ size = 3; }}
        const a: any = [new Svc()];
        console.log(a[0].size);
        console.log(a.forWriting === undefined ? 0 : 1);
        "#
    );
    let src = if beside_unseen { unseen(&src) } else { src };
    site(&facts(&src), read).verdict.clone()
}

fn proven(v: &Verdict) -> bool {
    !matches!(v, Verdict::No(_))
}

const SET: &str = r#"const k = w ? "forWriting" : "forReading"; h[k] = 1;"#;

#[test]
fn a_constant_key_set_store_writes_only_its_keys() {
    let v = verdict(SET, "size");
    assert!(proven(&v), "{v:?}");
}

#[test]
fn a_key_of_the_constant_set_is_written() {
    // node: `[].forWriting` is 1 once the store went to `Array.prototype`.
    // A store through ⊤ writes a builtin prototype only where code beside
    // the program runs (P-N1, owner 2026-11-23): `external` is the unseen
    // module's.
    let v = verdict_with(SET, "forWriting", true);
    assert!(!proven(&v), "{v:?}");
}

#[test]
fn an_unknown_key_store_writes_no_index_key_of_the_array_chain() {
    // DEC 250: the runtime refuses an index add on `Array.prototype` and
    // `Object.prototype`, so a store under an unknown key writes no index
    // key the element read `a[0]` consults (named keys stay open: the
    // `forWriting` test above).
    let v = verdict("h[w ? name : \"forReading\"] = 1;", "size");
    assert!(proven(&v), "{v:?}");
}
