//! CREATE-EXACT: an `Object.create(p)` object is born by
//! OrdinaryObjectCreate(p) (ECMA-262 20.1.2.2 step 2, 10.1.12): its
//! [[Prototype]] is `p` and nothing else. `Object.create(null)` has no
//! `Object.prototype` member, so a computed key it does not own reads its
//! own values or `undefined` (10.1.8.1 OrdinaryGet step 3.b), never
//! `constructor` or another builtin member. pino `_asJson`:
//! `serializers[key](value)` on the null-prototype serializers copy made by
//! `child` read `Object.prototype.constructor`, and `Object(value)` made a
//! String wrapper. Witnesses: `Object("abc")` (a wrapper, no `witness`) and
//! `__defineGetter__` called on `parent` (an accessor under a computed key
//! on its chain). Control: `Object.create(Object.prototype)` reaches the
//! builtin members. `PERRY_FACTS_CREATE_EXACT=0` fails the first test.
use super::*;

/// The ways the object is made: the direct form, the intrinsic called as a
/// value, and a summary function called from two places.
fn makers(p: &str) -> Vec<String> {
    vec![
        format!("Object.create({p})"),
        format!("create({p})"),
        format!("(mk({p}), mk({p}))"),
    ]
}

fn src(make: &str, body: &str) -> String {
    format!(
        r#"
        class Cell {{ witness = 1; }}
        class Parent {{ x = 1; }}
        const create: any = Object.create;
        function mk(p: any): any {{ return Object.create(p); }}
        const s: any = {make};
        s.own = new Cell();
        const parent = new Parent();
        const k: any = String(process.argv[2]);
        const got: any = s[k];
        {body}
        console.log(parent.x);
    "#
    )
}

/// What a computed read of the object `make` gives leaves `Cell`'s
/// `witness` site and `Parent` proven: the read gives no builtin member.
fn no_builtin_member(make: &str) -> Result<(), String> {
    let pf = facts(&src(
        make,
        r#"if (got) { const r: any = got("abc"); console.log(r.witness); }"#,
    ));
    if matches!(site(&pf, "witness").verdict, Verdict::No(_)) {
        return Err(format!("{make}: the read may be `Object` (wrapper)"));
    }
    let pf = facts(&src(
        make,
        r#"if (got) got.call(parent, "x", function () { return 2; });"#,
    ));
    if let Some(e) = tmpl(&pf, "Parent").escape.clone() {
        return Err(format!("{make}: the read may be a builtin method: {e}"));
    }
    Ok(())
}

/// A computed key of an `Object.create(null)` object reads no builtin member.
#[test]
fn a_null_prototype_create_reads_no_builtin_member() {
    let bad: Vec<String> = makers("null")
        .iter()
        .filter_map(|m| no_builtin_member(m).err())
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Control (the fixture can fail): `Object.create(Object.prototype)` has
/// the builtin members.
#[test]
fn an_object_prototype_create_reads_builtin_members() {
    for m in makers("Object.prototype") {
        assert!(
            no_builtin_member(&m).is_err(),
            "{m}: no builtin member read"
        );
    }
}
