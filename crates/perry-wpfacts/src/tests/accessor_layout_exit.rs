//! An accessor defined on a key a literal's layout holds (a key a program
//! store writes, an optional slot) leaves the layout: the runtime gives the
//! object its overflow and class id 0, so no field claim of the literal
//! survives it. A new key the layout does not hold stays an accessor key on
//! the layout (`accessor_keys`). SOUND3/SOUND5: language/object/defineProperty-accessor.

use super::*;

/// The READ sites of `_backing`: the setter's `this._backing = v` is a store
/// site, and the store of a data key is a known-object store (the key is a
/// data key; the accessor is on `value`; probe ac = node, TESTRULE1 B7).
fn backing(src: &str) -> Vec<Verdict> {
    let pf = facts(src);
    pf.sites
        .iter()
        .filter(|s| s.key == "_backing" && !s.access.is_store())
        .map(|s| s.verdict.clone())
        .collect()
}

#[test]
fn an_accessor_on_a_stored_key_leaves_the_layout() {
    for (name, src) in [
        (
            "store after the definition",
            r#"const a: any = { _backing: 5 };
Object.defineProperty(a, "value", { get() { return this._backing * 2; }, set(v: number) { this._backing = v; }, configurable: true });
console.log(a.value, a._backing);
a.value = 21;
console.log(a._backing);"#,
        ),
        (
            "store before the definition",
            r#"const a: any = { _backing: 5 };
a.value = 3;
Object.defineProperty(a, "value", { get() { return this._backing * 2; }, configurable: true });
console.log(a.value, a._backing);"#,
        ),
    ] {
        let vs = backing(src);
        assert!(
            !vs.is_empty() && vs.iter().all(|v| matches!(v, Verdict::No(_))),
            "{name}: {vs:?}"
        );
    }
}

/// Control: an accessor on a key no store writes keeps the other keys'
/// slots (the runtime keeps the object on its layout).
#[test]
fn an_accessor_on_a_new_key_keeps_the_layout() {
    let vs = backing(
        r#"const a: any = { _backing: 5 };
Object.defineProperty(a, "value", { get() { return this._backing * 2; }, configurable: true });
console.log(a.value, a._backing);"#,
    );
    assert!(vs.iter().any(|v| !matches!(v, Verdict::No(_))), "{vs:?}");
}

/// The READ sites of `q`, the birth key of the literals below.
fn q_reads(src: &str) -> Vec<Verdict> {
    let pf = facts(src);
    pf.sites
        .iter()
        .filter(|s| s.key == "q" && !s.access.is_store())
        .map(|s| s.verdict.clone())
        .collect()
}

/// A verdict that names no layout: refused, or own data wherever it is.
fn no_layout(v: &Verdict) -> bool {
    matches!(v, Verdict::No(_) | Verdict::OwnDataOrAbsent)
}

const DEFAULT: &str = "{ value: 5, writable: true, enumerable: true, configurable: true }";

/// A data or generic definition of a key a program store writes (a key the
/// layout holds) may meet the key present, and then the object leaves its
/// layout, with the default attributes too: no field claim of the literal
/// survives it (verify-facts stopped at the read of `q` with "receiver
/// class_id 0").
#[test]
fn a_data_definition_on_a_stored_key_leaves_the_layout() {
    for (name, body) in [
        (
            "store before the definition",
            format!(r#"f.y = 2; Object.defineProperty(f, "y", {DEFAULT});"#),
        ),
        (
            "definition before the store",
            format!(r#"Object.defineProperty(f, "y", {DEFAULT}); f.y = 2;"#),
        ),
        (
            "non-default attributes",
            r#"f.y = 2; Object.defineProperty(f, "y", { value: 5, writable: false, enumerable: false, configurable: true });"#.to_string(),
        ),
        (
            "two definitions, then the store",
            format!(
                r#"Object.defineProperty(f, "y", {DEFAULT}); Object.defineProperty(f, "y", {DEFAULT}); f.y = 2;"#
            ),
        ),
        (
            "generic descriptor",
            r#"f.y = 2; Object.defineProperty(f, "y", { enumerable: true });"#.to_string(),
        ),
        (
            "Reflect.defineProperty",
            format!(r#"f.y = 2; Reflect.defineProperty(f, "y", {DEFAULT});"#),
        ),
        (
            "Object.defineProperties",
            format!(r#"f.y = 2; Object.defineProperties(f, {{ y: {DEFAULT} }});"#),
        ),
        (
            "the store on another object of the literal",
            format!(
                r#"const g: any = {{ q: 2 }}; g.y = 2; console.log(g.q); Object.defineProperty(f, "y", {DEFAULT});"#
            ),
        ),
    ] {
        let vs = q_reads(&format!(
            "const f: any = {{ q: 1 }};\n{body}\nconsole.log(f.q, f.y);"
        ));
        assert!(
            !vs.is_empty() && vs.iter().all(no_layout),
            "{name}: {vs:?}"
        );
    }
}

/// Control: a key no program store writes is no layout key. Its definitions
/// (one, two, another key beside a stored one) keep the layout.
#[test]
fn a_data_definition_on_a_new_key_keeps_the_layout() {
    for (name, body) in [
        (
            "one definition",
            format!(r#"Object.defineProperty(f, "y", {DEFAULT});"#),
        ),
        (
            "two definitions",
            format!(
                r#"Object.defineProperty(f, "y", {DEFAULT}); Object.defineProperty(f, "y", {DEFAULT});"#
            ),
        ),
        (
            "a stored key beside the defined one",
            format!(r#"f.z = 2; Object.defineProperty(f, "y", {DEFAULT});"#),
        ),
    ] {
        let vs = q_reads(&format!(
            "const f: any = {{ q: 1 }};\n{body}\nconsole.log(f.q, f.y);"
        ));
        assert!(
            !vs.is_empty() && vs.iter().all(|v| !no_layout(v)),
            "{name}: {vs:?}"
        );
    }
}
