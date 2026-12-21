//! FVA 3.4: a class object's statics are its own properties, created when
//! the class is evaluated. `C.k` is proven when k is one of C's statics,
//! nothing else stores it, and the class object reaches no unknown code.

use super::*;

fn sites<'a>(pf: &'a ProgramFacts, key: &str) -> Vec<&'a crate::SiteFacts> {
    pf.sites.iter().filter(|s| s.key == key).collect()
}

fn proven(pf: &ProgramFacts, key: &str) -> bool {
    let s = sites(pf, key);
    !s.is_empty()
        && s.iter()
            .all(|s| matches!(s.verdict, Verdict::T0Mono | Verdict::T0Set))
}

/// The class `Pk` is reached through a value (`k`), so its member reads and
/// calls are sites on the class object.
const PK: &str = r#"
    class Pk { static of(n: number) { return n * 3; } static x = 5; }
    function useIt(k: any) { return k.of(2) + k.x; }
    console.log(useIt(Pk));
"#;

#[test]
fn a_nested_class_static_is_defined_where_the_class_is_evaluated() {
    // A class inside a function (as every class of a CommonJS module is):
    // its static fields are stored where it is evaluated, once each.
    let pf = facts(
        r#"
        function mk() { class N { static t = 5; static of() { return N.t; } } return N; }
        function use(k: any) { return k.of() + k.t; }
        console.log(use(mk()));
        "#,
    );
    assert_eq!(
        tmpl(&pf, "N").statics,
        ["of", "prototype", "t"],
        "{}",
        pf.dump_text()
    );
    assert!(proven(&pf, "of") && proven(&pf, "t"), "{}", pf.dump_text());
}

#[test]
fn a_static_method_stored_after_its_definition_is_not_constant() {
    let src = PK.replace(
        "console.log(useIt(Pk));",
        "console.log(useIt(Pk)); (Pk as any).of = (n: number) => n; console.log(useIt(Pk));",
    );
    let pf = facts(&src);
    assert_eq!(
        tmpl(&pf, "Pk").statics,
        ["prototype", "x"],
        "{}",
        pf.dump_text()
    );
    assert!(
        // The `.of =` store is a known-object store (15.7.14: a static is a
        // writable own data property); the READS stay unproven (TESTRULE1 B7).
        sites(&pf, "of")
            .iter()
            .filter(|s| !s.access.is_store())
            .all(|s| s.verdict == Verdict::No("not a constant static of the class (3.4)".into())),
        "{}",
        pf.dump_text()
    );
    assert!(proven(&pf, "x"), "{}", pf.dump_text());
}

/// A top-level store right after the class, before any code can read it
/// (`gen::settled`), replaces the declared method all the same: a static call
/// must not enter the declaration's body.
#[test]
fn a_static_method_replaced_before_any_read_is_not_constant() {
    let pf = facts(
        "class Pk { static of(n: number) { return n; } static x = 1; }\n\
         (Pk as any).of = (n: number) => n + 1;\n\
         console.log(Pk.of(1), Pk.x);",
    );
    assert!(
        !tmpl(&pf, "Pk").statics.iter().any(|k| k == "of"),
        "{}",
        pf.dump_text()
    );
}

/// 15.7.14: the class body defines its static methods before it runs its
/// static fields, so a field of the same key replaces the method.
#[test]
fn a_static_method_under_a_static_field_of_its_key_is_not_constant() {
    let pf = facts(
        "class Pk { static of(n: number) { return n; } static of: any = (n: number) => n + 1; static x = 1; }\n\
         console.log((Pk as any).of(1), Pk.x);",
    );
    assert!(
        !tmpl(&pf, "Pk").statics.iter().any(|k| k == "of"),
        "{}",
        pf.dump_text()
    );
}

#[test]
fn a_class_reaching_unknown_code_or_deleted_from_has_no_constant_statics() {
    for extra in ["external(Pk);", "delete (Pk as any).x;"] {
        let src = PK.replace(
            "console.log(useIt(Pk));",
            &format!("{extra} console.log(useIt(Pk));"),
        );
        // `external` (undeclared) is the unseen module's.
        let src = if extra.starts_with("external") {
            unseen(&src)
        } else {
            src
        };
        let pf = facts(&src);
        assert!(
            tmpl(&pf, "Pk").statics.is_empty(),
            "{extra}\n{}",
            pf.dump_text()
        );
        assert!(!proven(&pf, "of"), "{extra}\n{}", pf.dump_text());
    }
}

#[test]
fn a_computed_static_member_or_a_static_accessor_is_not_constant() {
    let pf = facts(
        r#"
        const n = "c" + String(1);
        class Q { static of() { return 1; } static [n]() { return 2; } }
        class R { static of() { return 3; } static get g() { return 4; } }
        function use(q: any, r: any) { return q.of() + r.of() + r.g; }
        console.log(use(Q, R));
        "#,
    );
    assert!(tmpl(&pf, "Q").statics.is_empty(), "{}", pf.dump_text());
    let r = &tmpl(&pf, "R").statics;
    assert!(
        r.contains(&"of".to_string()) && !r.contains(&"g".to_string()),
        "{r:?}"
    );
}

#[test]
fn a_static_method_named_like_a_written_instance_field_is_constant() {
    // DeltaBlue's `Variable.value`: the instance field `value` is written
    // after construction; the static method `value` is the class object's
    // own property, which nothing stores.
    let src = r#"
        class Variable {
            value: number = 0;
            static value(n: number) { return n * 2; }
        }
        function useIt(k: any) { return k.value(3); }
        const v = new Variable();
        v.value = 7;
        console.log(useIt(Variable), v.value);
    "#;
    let pf = facts(src);
    assert!(
        tmpl(&pf, "Variable").statics.iter().any(|k| k == "value"),
        "{}",
        pf.dump_text()
    );
    let call: Vec<_> = sites(&pf, "value")
        .into_iter()
        .filter(|s| s.is_call)
        .collect();
    assert!(
        !call.is_empty()
            && call
                .iter()
                .all(|s| matches!(s.verdict, Verdict::T0Mono | Verdict::T0Set)),
        "{}",
        pf.dump_text()
    );
    // The instance field stays a written field.
    let f = tmpl(&pf, "Variable")
        .fields
        .iter()
        .find(|f| f.key == "value")
        .expect("the field");
    assert!(!f.readonly && f.writers_post > 0, "{f:?}");
}

/// EUC S: a class object holds its static methods as own data properties from
/// class evaluation, so the lookup stops at the class object even when a
/// computed store through an unknown object could have redefined a builtin
/// prototype member of that name (`Function.prototype.with`).
fn tracker(extra: &str) -> String {
    format!(
        r#"
        declare function external(x?: unknown): any;
    class Tracker {{
      items: number[] = [];
      static with(cb: (t: Tracker) => void): number {{ const t = new Tracker(); cb(t); return t.items.length; }}
      add(n: number): void {{ this.items.push(n); }}
    }}
    const g: any = (globalThis as any)["some" + String(Date.now() % 2)];
    const k = String(Date.now());
    {extra}
    function use(c: any) {{ return c.with((t: Tracker) => {{ t.add(1); }}); }}
    const r = use(Tracker);
    console.log(r);
"#
    )
}

#[test]
fn a_static_method_shadows_the_builtin_chain_past_a_top_store() {
    // Control: no store through an unknown object.
    let pf = facts(&tracker(""));
    assert!(proven(&pf, "with"), "{}", pf.dump_text());
    // The store through an unknown object reshapes builtin prototypes in the
    // model; the own static method still answers the call.
    let pf = facts(&tracker("if (g) g[k] = 1;"));
    assert!(proven(&pf, "with"), "{}", pf.dump_text());
}

#[test]
fn a_static_method_stays_unproven_when_it_can_be_deleted_or_the_class_escapes() {
    let pf = facts(&tracker(
        "if (g) g[k] = 1; if (Date.now() < 0) delete (Tracker as any).with;",
    ));
    assert!(!proven(&pf, "with"), "{}", pf.dump_text());
    // Handed to unknown code (a ⊤ value: the call of a global chosen by argv),
    // the class may be rewritten there.
    let pf = facts(&tracker(
        "const g2: any = (globalThis as any)[process.argv[2]](); g2.cb = Tracker;",
    ));
    assert!(!proven(&pf, "with"), "{}", pf.dump_text());
}
