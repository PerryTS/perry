//! A class expression reserves the keys its constructor stores as the
//! declaration with the same body does (ECMA-262 15.7.14: both evaluate one
//! ClassTail).
use perry_diagnostics::SourceCache;
use perry_hir::ClassFieldOrigin::{self, ConstructorStore, Definition};
use perry_hir::lower::lower_module_full;
use perry_parser::parse_typescript_with_cache;

type Fields = Vec<(String, ClassFieldOrigin)>;

/// The own fields of every class of `src` but the ones named `Parent..` and
/// the shapes of object literals.
fn classes(src: &str, assign: bool) -> Vec<(String, Fields)> {
    let mut cache = SourceCache::new();
    let parsed = parse_typescript_with_cache(src, "test.ts", &mut cache).unwrap();
    let (module, _) = lower_module_full(
        &parsed.module,
        "test",
        "test.ts",
        1,
        perry_hir::LowerOptions {
            is_entry_module: true,
            assign_class_fields: assign,
            ..perry_hir::LowerOptions::default()
        },
    )
    .unwrap();
    let own = |c: &perry_hir::Class| {
        c.fields
            .iter()
            .map(|f| (f.name.clone(), f.origin))
            .collect()
    };
    module
        .classes
        .iter()
        .filter(|c| !c.name.starts_with("Parent") && !c.name.starts_with("__AnonShape_"))
        .map(|c| (c.name.clone(), own(c)))
        .collect()
}

/// Lowers `tail` (heritage and body) in every form a class can take and
/// asserts one field list for all of them.
fn assert_all_forms(parents: &str, tail: &str, assign: bool, want: &[(&str, ClassFieldOrigin)]) {
    let forms = [
        format!("class X {tail}"),
        format!("var X = class {tail};"),
        format!("const X = class _X {tail};"),
        format!("let X; X = class {tail};"),
        format!("const o = {{ K: class {tail} }};"),
        format!("f(class {tail});"),
        format!("function make() {{ return class {tail}; }}"),
        format!("new (class {tail})();"),
    ];
    let want: Fields = want.iter().map(|(n, o)| (n.to_string(), *o)).collect();
    for form in forms {
        let got = classes(&format!("{parents}\n{form}"), assign);
        assert_eq!(got.len(), 1, "one class in `{form}`: {got:?}");
        assert_eq!(got[0].1, want, "{form}");
    }
}

#[test]
fn stores_are_reserved_in_first_store_order() {
    assert_all_forms(
        "",
        "{ d = 0; constructor(f) { this.before(); if (f) this.b = 2; this.a = 1; this.a = 3; } \
         before() { this.first = 0; } later() { this.unreserved = 0; } }",
        false,
        &[
            ("d", Definition),
            ("first", ConstructorStore),
            ("b", ConstructorStore),
            ("a", ConstructorStore),
        ],
    );
}

#[test]
fn accessors_methods_and_private_names_are_no_reservations() {
    assert_all_forms(
        "",
        "{ static s() {} set b(v) {} get c() { return 1; } m() {} \
         constructor() { this.b = 1; this.c = 2; this.m = 3; this.s = 4; this['k'] = 5; } }",
        false,
        &[("s", ConstructorStore)],
    );
}

#[test]
fn inherited_names_are_not_reserved_again() {
    let parent = "class Parent { set b(v) {} m() {} constructor() { this.kind = 0; } }";
    let tail = "extends Parent { constructor() { super(); \
                this.kind = 1; this.b = 2; this.m = 3; this.own = 4; } }";
    assert_all_forms(parent, tail, false, &[("own", ConstructorStore)]);
}

#[test]
fn a_parent_value_names_nothing_inherited() {
    // A variable that holds the parent is a value too, in every class form.
    let parent = "const Parent = class { constructor() { this.kind = 0; } };";
    let tail = "extends Parent { constructor() { super(); this.kind = 1; this.own = 2; } }";
    let want = [("kind", ConstructorStore), ("own", ConstructorStore)];
    assert_all_forms(parent, tail, false, &want);
    for form in [
        "const mix = (B) => class extends B { constructor() { super(); this.kind = 1; } };",
        "function mix(B) { class X extends B { constructor() { super(); this.kind = 1; } } return X; }",
    ] {
        let got = classes(form, false);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].1, [("kind".to_string(), ConstructorStore)], "{form}");
    }
}

#[test]
fn parameter_properties_take_the_declaration_order() {
    let tail = "{ a = 1; constructor(public p: number) { this.q = 1; } }";
    assert_all_forms(
        "",
        tail,
        false,
        &[
            ("p", Definition),
            ("a", Definition),
            ("q", ConstructorStore),
        ],
    );
    assert_all_forms(
        "",
        tail,
        true,
        &[
            ("p", ConstructorStore),
            ("a", ConstructorStore),
            ("q", ConstructorStore),
        ],
    );
}
