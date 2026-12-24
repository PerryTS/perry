//! ECMA-262 15.7.10, 15.7.14, 13.3.7.3: which home object a `super` property names.

fn hir(source: &str) -> String {
    let source = format!(
        "class P {{ w: any; m(v?: any): any {{ return v; }} static m(v?: any): any {{ return v; }} }}\n{source}"
    );
    let parsed = perry_parser::parse_typescript(&source, "super-homes.ts").unwrap();
    let module = crate::lower::lower_module(&parsed, "super-homes", "super-homes.ts").unwrap();
    format!("{module:?}")
}

fn count(source: &str, what: &str) -> usize {
    hir(source).matches(what).count()
}

#[test]
fn a_static_element_names_its_home() {
    for body in [
        "static a = super.m(1);",
        "static a = () => super.m(1);",
        "static { super.m(1); }",
        "static #a = super.m(1);",
    ] {
        let class = format!("class A extends P {{ {body} }}");
        assert!(count(&class, "ObjectSuperMethodCall") > 0, "{body}");
        assert_eq!(count(&class, " SuperMethodCall"), 0, "{body}");
    }
}

#[test]
fn code_that_is_not_the_members_own_reads_a_bound_home() {
    let bound = |body: &str| {
        count(
            &format!("const k: any = 'm'; class A extends P {{ c: any; {body} }}"),
            "init: Some(ClassMethodHome",
        )
    };
    assert_eq!(bound("constructor() { super(); super.m(1); }"), 0);
    for value in [
        "() => super.m(1)",
        "{ a: super.m(1), get q() { return 1; } }",
        "class { [super.m(1)]() {} }",
        "class extends super.w {}",
    ] {
        let body = format!("constructor() {{ super(); this.c = {value}; }}");
        assert_eq!(bound(&body), 1, "{body}");
    }
    assert_eq!(
        bound("constructor() { super(); this.c = { get q() { return super.w; } }; }"),
        0
    );
}

#[test]
fn a_super_reference_is_updated_through_one_key() {
    let class = "function key(): any { return 1; } class A extends P { a() { super[key()]++; super[key()] += 1; ++super.w; } }";
    assert_eq!(count(class, "ObjectSuperPropertyGet"), 3);
    assert_eq!(count(class, "ObjectSuperPropertySet"), 3);
    // Four values are held once: the key of each computed reference (two) and
    // the old value of each update (two). `+=` holds no old value, and a
    // named property holds no key.
    assert_eq!(count(class, "ScopedTemp { id"), 4);
}

#[test]
fn parentheses_keep_the_receiver_of_a_chain() {
    let reads = |call: &str| {
        count(
            &format!("declare const o: any; const r = {call};"),
            "ReflectApply",
        )
    };
    for call in [
        "(o?.m)(1)",
        "(o?.a.m)(1)",
        "((o?.[1]) as any)(1)",
        "(o?.m)`x`",
    ] {
        assert_eq!(reads(call), 1, "{call}");
    }
    for call in ["o?.m(1)", "(0, o?.m)(1)", "(o.m)(1)"] {
        assert_eq!(reads(call), 0, "{call}");
    }
}
