//! A computed key on a primitive wrapper reads its realm chain: `Object(v)`
//! (20.1.1.1) is an ordinary object or, by ToObject (7.1.18), a wrapper of
//! `v`'s kind whose [[Prototype]] is `String`/`Number`/`Boolean`/`Symbol`/
//! `BigInt.prototype`. The runtime realm declares each of those prototypes
//! and `Object.prototype` exactly, so [[Get]] (10.1.8.1 OrdinaryGet) of a
//! key of unknown spelling finds the wrapper's own value, a member those
//! chains declare under a name the key may spell, or `undefined`: never a
//! builtin function the description does not name. The same holds for a
//! typed array (`%TypedArray%.prototype`) and an `ArrayBuffer`, whose
//! chains the realm declares too. Controls: a value the
//! program stored on the wrapper, or onto a prototype of its chain, under a
//! computed key, is read.
use super::*;

const WRAPPERS: [&str; 6] = [
    "Object(1)",
    "Object(\"a\")",
    "new Object(true)",
    "Object()",
    "new Uint8Array(2)",
    "new ArrayBuffer(8)",
];

/// `r` is passed to what `w[k]` reads (`k` a string the program does not
/// know), after `{give}`.
fn read(wrapper: &str, give: &str) -> crate::ProgramFacts {
    facts(&format!(
        r#"
        declare function external(x?: unknown): any;
        class R {{ y = 1; }}
        const o: any = {{ m(a: any) {{ return a.y; }} }};
        const r: any = new R();
        const w: any = {wrapper};
        const k: string = String(external());
        {give}
        const f: any = w[k];
        try {{ f(r); console.log(f.probe); }} catch (e) {{}}
        console.log(o.m(r));
    "#
    ))
}

fn opaque(pf: &crate::ProgramFacts) -> bool {
    tmpl(pf, "R").escape.as_deref() == Some("passed to an opaque builtin function value")
}

/// `w[k]` may be a value of the host: a read of the value has an unknown receiver.
fn reads_unknown(pf: &crate::ProgramFacts) -> bool {
    site(pf, "probe").top
}

#[test]
fn a_computed_key_on_a_wrapper_reads_its_realm_chain() {
    for w in WRAPPERS {
        let pf = read(w, "");
        assert!(!opaque(&pf), "{w}\n{}", pf.dump_text());
    }
}

/// ToObject exactly (7.1.18): `Object(1)` is a Number wrapper, so a key of
/// unknown spelling on it reads `Number.prototype`'s or `Object.prototype`'s
/// members, never another primitive kind's; `Object(null)` is a new
/// ordinary object (20.1.1.1 step 2): neither prototype's.
#[test]
fn object_of_a_primitive_is_a_wrapper_of_its_kind() {
    let recv = |w: &str| site(&read(w, ""), "probe").receivers.clone();
    let num = recv("Object(1)");
    assert!(
        num.iter().any(|r| r.contains("Number.prototype.")),
        "{num:?}"
    );
    assert!(
        !num.iter().any(|r| r.contains("String.prototype.")),
        "{num:?}"
    );
    let nul = recv("Object(null)");
    assert!(
        !nul.iter()
            .any(|r| r.contains("Number.prototype.") || r.contains("String.prototype.")),
        "{nul:?}"
    );
}

/// Control: a value of the host stored on the wrapper under a computed key.
#[test]
fn an_own_value_is_read() {
    let pf = read("Object(1)", "w[String(external())] = external();");
    assert!(reads_unknown(&pf), "{}", pf.dump_text());
}

/// Control: a value of the host stored onto `Number.prototype` under a
/// computed key.
#[test]
fn a_value_stored_on_the_chain_is_read() {
    let pf = read(
        "Object(1)",
        "(Number.prototype as any)[String(external())] = external();",
    );
    assert!(reads_unknown(&pf), "{}", pf.dump_text());
}
