//! Rule FORIN-KEYS: a for-in key names an enumerable String-keyed property
//! of the iterated object or of its chain (ECMA-262 14.7.5.9
//! EnumerateObjectProperties, 14.7.5.10 %ForInIteratorPrototype%.next), and
//! no built-in member of an intrinsic prototype is enumerable (clause 18).
//! So a for-in over an Array visits its element keys and the names the
//! program wrote on it (rule EK-ARRAY), over a String its indices (rule
//! STR-KEYS), over a Number, Boolean, BigInt or Symbol nothing: `x[k]` in
//! the body reads no `Array.prototype` / `String.prototype` member. A key
//! the program writes onto a builtin prototype is enumerable and visited:
//! then the loop runs with every key. The fixtures let the keys leave the
//! loop (`ks`) and read `x[k]` outside it, where the read is no ENUM read
//! of the loop subject: what it reads follows from the keys alone.

use super::*;

const CLASSES: &str = "class A { a = 1; }
class B { b = 2; }
class Out { v: any; constructor(v: any) { this.v = v; } }
";

fn v_of(pf: &ProgramFacts) -> crate::KindFact {
    field(tmpl(pf, "Out"), "v").kind.clone()
}

fn sabotage(name: &str) -> FactsConfig {
    FactsConfig {
        sabotage: Some(name.into()),
        ..Default::default()
    }
}

/// The value `x[k]` reads under a key a for-in over `x` visited is an
/// element, a character or nothing: no builtin member, no ⊤.
fn no_member(v: &crate::KindFact) -> bool {
    v.funcs == 0 && v.builtin_objs == 0 && !v.top
}

/// `decl` declares `x`; the loop's keys leave it, and `x[k]` reads each.
fn keys_of(decl: &str) -> String {
    format!(
        "{CLASSES}
        {decl}
        const ks: any[] = [];
        for (const k in x) ks.push(k);
        for (const k of ks) console.log(k, new Out(x[k]).v);"
    )
}

const ARRAY: &str = "const x: any = [new A(), new A()];";
const STRING: &str = "const x: any = process.argv.length > 9 ? process.argv[2] : \"ab\";";
const NUMBER: &str = "const x: any = process.argv.length > 9 ? true : 5;";

#[test]
fn a_for_in_over_an_array_visits_its_element_keys() {
    let pf = facts(&keys_of(ARRAY));
    let v = v_of(&pf);
    assert!(
        no_member(&v) && v.objs.iter().any(|o| o.ends_with(":A")),
        "{v:?}\n{}",
        pf.dump_text()
    );
}

#[test]
fn a_for_in_over_a_string_visits_its_indices() {
    let pf = facts(&keys_of(STRING));
    let v = v_of(&pf);
    assert!(
        no_member(&v) && v.objs.is_empty(),
        "{v:?}\n{}",
        pf.dump_text()
    );
}

#[test]
fn a_for_in_over_a_number_or_boolean_visits_no_key() {
    let pf = facts(&keys_of(NUMBER));
    let v = v_of(&pf);
    assert!(
        no_member(&v) && v.objs.is_empty(),
        "{v:?}\n{}",
        pf.dump_text()
    );
}

/// Control: a key the program writes onto `Array.prototype` is enumerable
/// and visited (node prints `0` and `extra`); the read under it finds the
/// value.
#[test]
fn a_key_written_on_array_prototype_is_visited() {
    let pf = facts(&keys_of(&format!(
        "(Array.prototype as any).extra = new B(); {ARRAY}"
    )));
    let v = v_of(&pf);
    assert!(
        v.objs.iter().any(|o| o.ends_with(":B")),
        "{v:?}\n{}",
        pf.dump_text()
    );
}

/// Control: a key the program writes onto `String.prototype` is visited
/// by a for-in over a string.
#[test]
fn a_key_written_on_string_prototype_is_visited() {
    let pf = facts(&keys_of(&format!(
        "(String.prototype as any).extra = new B(); {STRING}"
    )));
    let v = v_of(&pf);
    assert!(
        v.objs.iter().any(|o| o.ends_with(":B")),
        "{v:?}\n{}",
        pf.dump_text()
    );
}

/// Negative control: with the rule off (every key) each loop's keys may
/// name a builtin member, and the read outside finds one.
#[test]
fn sabotage_forinarr_reads_builtin_members() {
    for decl in [ARRAY, STRING, NUMBER] {
        let pf = facts_with(&keys_of(decl), sabotage("forinarr"));
        assert!(!no_member(&v_of(&pf)), "{decl}: {:?}", v_of(&pf));
    }
}
