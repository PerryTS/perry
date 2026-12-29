//! Rule R-VAR-MAP-KEYS (`Gen::note_var_maps`): `Object.defineProperties(o,
//! m)` / `Object.create(p, m)` with `m` a `var` names the keys of m's object
//! literal when the `var` has one declaration and no other write in its
//! function (1), the declaration runs first in the define's own statement
//! list (2), nothing else in the module writes it (3) and the map gains no
//! key before the define (4). Else an accessor may sit under any key: the
//! STAR atom is in `Model::accessor_atoms`, and every lookup walks accessors.
//!
//! The conditions decide which keys are named, not what a define does
//! (`Model::exact_keys` checks the map that arrives), so the tests look at
//! the names. `PERRY_FACTS_SABOTAGE=varmap1..4` drops one condition each.

use crate::model::Model;

/// `src` registered (keys are named before any body is walked), condition
/// `drop` (1..=4) off.
fn registered(src: &str, drop: Option<usize>) -> Model {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let path = super::fixture_source_path("t.ts");
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", &path).unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    if let Some(n) = drop {
        g.var_map_sabotage[n - 1] = true;
    }
    g.register_all();
    g.m
}

fn named(m: &mut Model, key: &str) -> bool {
    let a = m.atom(key);
    m.accessor_atoms.contains(&a)
}

/// The define names `keys` and nothing else is an accessor's key.
#[track_caller]
fn takes(src: &str, keys: &[&str]) {
    let mut m = registered(src, None);
    assert!(!named(&mut m, crate::STAR_KEY), "any key in\n{src}");
    for k in keys {
        assert!(named(&mut m, k), "{k} is named in\n{src}");
    }
}

#[track_caller]
fn any_key(src: &str) {
    assert!(
        named(&mut registered(src, None), crate::STAR_KEY),
        "only named keys in\n{src}"
    );
}

/// `src` breaks condition `n` and no other: it stays at any key whichever
/// other condition is dropped, and dropping `n` loses the STAR atom.
#[track_caller]
fn refused_by(n: usize, src: &str) {
    any_key(src);
    for other in (1..=4).filter(|o| *o != n) {
        assert!(
            named(&mut registered(src, Some(other)), crate::STAR_KEY),
            "varmap{other} takes\n{src}"
        );
    }
    assert!(
        !named(&mut registered(src, Some(n)), crate::STAR_KEY),
        "varmap{n} is no control of\n{src}"
    );
}

const P: &str = "function P(n) { this.n = n; }\n";
const B: &str = "{ b: { get: function () { return 'b' }, configurable: true } }";
const A: &str = "{ a: { get: function () { return 'a' }, configurable: true } }";
const DEFINE: &str = "Object.defineProperties(P.prototype, m);\n";

#[test]
fn a_var_map_names_its_keys() {
    takes(
        &format!(
            "{P}var m = {{ a: {{ configurable: true }}, b: {{ configurable: true }} }};
m.a.get = function () {{ return this.n + 1 }};
m.b.get = function () {{ return 'b' }};
{DEFINE}"
        ),
        &["a", "b"],
    );
    takes(
        &format!("{P}var m = {A};\nvar o = Object.create(P.prototype, m);"),
        &["a"],
    );
    // A mention after the last define, and two defines of one map.
    takes(
        &format!("{P}var m = {A};\n{DEFINE}Object.defineProperties({{}}, m);\nconsole.log(m);"),
        &["a"],
    );
}

/// The map of a function's body: each run makes its own.
#[test]
fn a_var_map_of_a_function_body_names_its_keys() {
    let body = format!("{P}var m = {A};\nm.a.set = function (v) {{}};\n{DEFINE}return P;");
    takes(&format!("function make() {{ {body} }}\nmake();"), &["a"]);
    takes(&format!("(function () {{ {body} }})();"), &["a"]);
}

/// A closure in front of the declaration that reads the `var`: the lowering
/// binds it to `undefined` first, which is no second declaration.
#[test]
fn the_hoisted_undefined_is_no_declaration() {
    takes(
        &format!("{P}var k = function () {{ return m.a.get }};\nvar m = {A};\n{DEFINE}k();"),
        &["a"],
    );
}

/// Condition 1 (fixture b01).
#[test]
fn a_reassigned_var_map_may_hold_any_key() {
    refused_by(
        1,
        &format!("{P}var m = {B};\nif (P.length === 1) m = {A};\n{DEFINE}"),
    );
}

/// Condition 1 (fixture b02).
#[test]
fn a_var_map_declared_twice_may_hold_any_key() {
    any_key(&format!("{P}var m = {B};\nvar m = {A};\n{DEFINE}"));
}

/// An `undefined` binding after the literal is a write.
#[test]
fn a_var_map_bound_to_undefined_later_may_hold_any_key() {
    any_key(&format!("{P}var m = {B};\nvar m = undefined;\n{DEFINE}"));
}

/// Condition 2 (fixture c02).
#[test]
fn a_conditional_var_map_may_hold_any_key() {
    refused_by(
        2,
        &format!(
            "{P}if (P.length === 2) {{ var m = {A}; }}
try {{ {DEFINE} }} catch (e) {{ console.log(e) }}"
        ),
    );
}

/// Condition 2 (fixtures c01, c03): a define in a function, in a loop, and
/// in front of the declaration.
#[test]
fn a_define_in_another_list_may_see_any_key() {
    any_key(&format!(
        "{P}function put() {{ {DEFINE} }}\nvar m = {A};\nput();"
    ));
    any_key(&format!(
        "{P}for (var i = 0; i < 3; i++) {{ var m = {A};\n{DEFINE} }}"
    ));
    any_key(&format!("{P}{DEFINE}var m = {A};"));
    any_key(&format!(
        "{P}var m = {A};\n{DEFINE}if (P.length) {{ {DEFINE} }}"
    ));
}

/// Condition 3 (fixture d01).
#[test]
fn a_var_map_a_closure_writes_may_hold_any_key() {
    refused_by(
        3,
        &format!("{P}var m = {B};\nfunction swap() {{ m = {A} }}\nswap();\n{DEFINE}"),
    );
}

/// Condition 3 (fixtures d02, d03): a direct eval of constant and of other
/// source, a `with`.
#[test]
fn a_var_map_beside_eval_or_with_may_hold_any_key() {
    any_key(&format!(
        "{P}var m = {B};\neval(\"m = {{ a: {{ value: 1 }} }}\");\n{DEFINE}"
    ));
    any_key(&format!(
        "{P}var m = {B};\neval(process.argv[2]);\n{DEFINE}"
    ));
    any_key(&format!(
        "{P}var m = {B};\nwith ({{ other: 1 }}) {{ m = {A} }}\n{DEFINE}"
    ));
}

/// Condition 4 (fixture e01).
#[test]
fn a_var_map_given_a_key_may_hold_any_key() {
    refused_by(
        4,
        &format!("{P}var m = {B};\nm.a = {{ value: 1 }};\n{DEFINE}"),
    );
}

/// Condition 4 (fixtures e02, e03): a computed key, an alias, a call, a
/// method of the map, a nested function that may run before the define.
#[test]
fn a_var_map_that_may_gain_a_key_may_hold_any_key() {
    for s in [
        "m[process.argv[2]] = { value: 1 };",
        "var q = m; q.a = { value: 1 };",
        "Object.assign(m, { c: { value: 3 } });",
        "m.b();",
    ] {
        any_key(&format!("{P}var m = {B};\n{s}\n{DEFINE}"));
    }
    any_key(&format!(
        "{P}var m = {B};\nadd();\n{DEFINE}function add() {{ m.a = {{ value: 1 }} }}"
    ));
}
