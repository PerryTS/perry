//! Rule STR-KEYS: the own keys of a String value are its index names
//! (ECMA-262 10.4.3.3 [[OwnPropertyKeys]] of a String exotic object, plus
//! the non-enumerable `length` for `getOwnPropertyNames`), never a member
//! name of `String.prototype` or `Object.prototype`. So a computed read of
//! a string under one of its own keys is a one-character string, and a
//! generic key copy whose source may be a string (nodemailer
//! `shared.assign`, skelpo-shop) moves no builtin function into the target
//! and stores nothing onto an intrinsic. Rule EK-INTRINSIC, the same for
//! the own enumerable keys of an intrinsic (`Object.prototype`, a builtin
//! function): only the keys the program put on it.

use super::*;

const CLASSES: &str = "class A { a = 1; }
class Out { v: any; constructor(v: any) { this.v = v; } }
";

fn v_of(pf: &ProgramFacts) -> crate::KindFact {
    field(tmpl(pf, "Out"), "v").kind.clone()
}

/// `s[k]` with `k` an own key of the string `s` reads a character: no
/// builtin function or object reaches what it reads.
#[test]
fn a_string_read_under_its_own_keys_is_a_character() {
    for keys in ["Object.keys(s)", "Object.getOwnPropertyNames(s)"] {
        let pf = facts(&format!(
            "{CLASSES}
            const s: any = process.argv[2];
            {keys}.forEach((k: string) => {{ console.log(new Out(s[k]).v); }});"
        ));
        let v = v_of(&pf);
        assert!(
            v.funcs == 0 && v.builtin_objs == 0 && v.objs.is_empty() && !v.top,
            "{keys}: {v:?}\n{}",
            pf.dump_text()
        );
    }
}

/// Control: the same read on an object reads its value.
#[test]
fn an_object_read_under_its_own_keys_reads_its_values() {
    let pf = facts(&format!(
        "{CLASSES}
        const o: any = {{ x: new A() }};
        for (const k of Object.keys(o)) {{ console.log(new Out(o[k]).v); }}"
    ));
    let v = v_of(&pf);
    assert!(v.objs.iter().any(|o| o.ends_with(":A")), "{v:?}");
}

/// The q7 shape: a generic `assign` whose source may be the unknown
/// string; the nested branch copies the members of `source[key]` into
/// `target[key]`. A string source contributes no builtin to `target[key]`,
/// so the nested store writes onto no intrinsic and `A` keeps its facts.
fn assign(target: &str, src2: &str) -> ProgramFacts {
    facts(&format!(
        "{CLASSES}
        function assign(target: any, ...args: any[]): any {{
          args.forEach((source) => {{
            Object.keys(source || {{}}).forEach((key) => {{
              if ([\"tls\", \"auth\"].includes(key) && source[key] && typeof source[key] === \"object\") {{
                if (!target[key]) target[key] = {{}};
                Object.keys(source[key]).forEach((sub) => {{ target[key][sub] = source[key][sub]; }});
              }} else target[key] = source[key];
            }});
          }});
          return target;
        }}
        const s = process.argv[2];
        const t = assign({target}, {{ host: \"x\" }}, s, {src2});
        console.log(new A().a, t.host);"
    ))
}

#[test]
fn a_key_copy_from_a_string_source_stores_onto_no_intrinsic() {
    let pf = assign("{}", "{ tls: { ca: new A() } }");
    assert!(tmpl(&pf, "A").escape.is_none(), "{}", pf.dump_text());
}

/// Control: a store through a member that holds an intrinsic object
/// stores onto it, and `A` escapes.
#[test]
fn a_store_onto_an_intrinsic_member_still_escapes() {
    let pf = facts(&format!(
        "{CLASSES}
        const t: any = {{ tls: String.prototype }};
        const k = process.argv.length > 3 ? \"tls\" : \"x\";
        t[k].ca = new A();
        console.log(t.tls);"
    ));
    assert!(tmpl(&pf, "A").escape.is_some(), "{}", pf.dump_text());
}

/// Rule EK-INTRINSIC: an intrinsic's realm properties are all
/// non-enumerable (ECMA-262 18), so `Object.keys` of `Object.prototype`,
/// of a builtin function or of a value an unknown key read on a literal
/// (which may be an inherited `Object.prototype` member, `__proto__`
/// among them) lists only the keys the program put on it: the generic
/// copy moves no member into the target and the nested store writes onto
/// no intrinsic.
#[test]
fn a_key_copy_from_an_intrinsic_source_stores_onto_no_intrinsic() {
    for src in [
        "process.argv.length > 3 ? Object.prototype : { host: \"y\" }",
        "process.argv.length > 3 ? Object.prototype.toString : { host: \"y\" }",
        "((n: any) => n[process.argv[4]])({ [process.argv[3]]: { host: \"y\" } })",
    ] {
        let pf = assign("{}", &format!("{src}, {{ tls: {{ ca: new A() }} }}"));
        assert!(tmpl(&pf, "A").escape.is_none(), "{src}\n{}", pf.dump_text());
    }
}

/// Control: a key the program writes on `Object.prototype` is one of its
/// own enumerable keys, and the read under it finds the stored value.
#[test]
fn a_key_written_on_object_prototype_is_listed() {
    let pf = facts(&format!(
        "{CLASSES}
        const p: any = Object.prototype;
        p.extra = new A();
        for (const k of Object.keys(p)) {{ console.log(new Out(p[k]).v); }}"
    ));
    let v = v_of(&pf);
    assert!(v.objs.iter().any(|o| o.ends_with(":A")), "{v:?}");
}

/// Rule EK-OWN: `Object.keys` of a literal lists its own keys only
/// (ECMA-262 20.1.2.18, 7.3.23 EnumerableOwnProperties), so a program
/// write onto `Object.prototype` adds no key to it: the read under each
/// key finds the literal's own value, no `Object.prototype` member.
#[test]
fn a_write_onto_object_prototype_adds_no_own_key_to_a_literal() {
    let pf = facts(&format!(
        "{CLASSES}
        const p: any = Object.prototype;
        p.extra = 7;
        const o: any = {{ x: new A() }};
        for (const k of Object.keys(o)) {{ console.log(new Out(o[k]).v); }}"
    ));
    let v = v_of(&pf);
    assert!(
        v.objs.iter().all(|o| o.ends_with(":A")) && v.funcs == 0 && v.builtin_objs == 0 && !v.top,
        "{v:?}\n{}",
        pf.dump_text()
    );
}

/// Control: a for-in over the same literal visits the inherited
/// enumerable key too (14.7.5.9 EnumerateObjectProperties): the read
/// under it may find the value written on `Object.prototype`.
#[test]
fn a_for_in_still_visits_a_key_written_on_object_prototype() {
    let pf = facts(&format!(
        "{CLASSES}
        const p: any = Object.prototype;
        p.extra = new Out(1);
        const o: any = {{ x: new A() }};
        for (const k in o) {{ console.log(new Out(o[k]).v); }}"
    ));
    let v = v_of(&pf);
    assert!(v.objs.iter().any(|o| o.ends_with(":Out")), "{v:?}");
}

/// Rule EK-ARRAY: `Object.keys` of an Array lists its index names
/// (ECMA-262 10.4.2, `length` is not enumerable), never a member name of
/// `Array.prototype`: the read under each key finds an element only.
#[test]
fn an_array_read_under_its_own_keys_reads_its_elements() {
    let pf = facts(&format!(
        "{CLASSES}
        const xs: any = [new A()];
        Object.keys(xs).forEach((k: string) => {{ console.log(new Out(xs[k]).v); }});"
    ));
    let v = v_of(&pf);
    assert!(
        v.objs.iter().all(|o| o.ends_with(":A")) && v.funcs == 0 && v.builtin_objs == 0 && !v.top,
        "{v:?}\n{}",
        pf.dump_text()
    );
}

/// The r61 shape (nodemailer well-known services): a generic `assign`
/// whose source's members include an Array (`aliases`); the nested
/// branch copies the Array's own keys, which name no `Array.prototype`
/// member, so nothing is stored onto an intrinsic.
#[test]
fn a_key_copy_whose_source_member_is_an_array_stores_onto_no_intrinsic() {
    let pf = assign("{}", "{ aliases: [\"Google Mail\"], tls: { ca: new A() } }");
    assert!(tmpl(&pf, "A").escape.is_none(), "{}", pf.dump_text());
}

/// Rule EK-ENTRY: a literal written under a Number key and under a key of
/// known entries (an index name of a string) owns only keys those spell,
/// none a member name of `Object.prototype`: the read under each of its
/// own keys finds what was stored, no builtin function. (A read under a
/// Number key, `o[process.argv.length]`, reaches two builtin objects with
/// or without this rule, so they are not counted.)
#[test]
fn a_literal_written_under_entry_keys_lists_their_entries() {
    let pf = facts(&format!(
        "{CLASSES}
        const s: any = process.argv[2];
        const o: any = {{ x: new A() }};
        o[process.argv.length] = new A();
        Object.keys(s).forEach((k: string) => {{ o[k] = new A(); }});
        Object.keys(o).forEach((k: string) => {{ console.log(new Out(o[k]).v); }});"
    ));
    let v = v_of(&pf);
    assert!(
        v.objs.iter().all(|o| o.ends_with(":A")) && v.funcs == 0 && !v.top,
        "{v:?}\n{}",
        pf.dump_text()
    );
}
