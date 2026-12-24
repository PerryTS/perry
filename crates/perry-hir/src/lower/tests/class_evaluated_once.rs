//! 15.7.14 ClassDefinitionEvaluation: where a class expression's computed
//! names and static elements run, which evaluation a field initializer's
//! class belongs to, and which value NamedEvaluation (8.4.5) names.

fn lower(source: &str) -> crate::ir::Module {
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    super::lower_module(&module, "t", "t.ts").expect("source lowers")
}

/// The positions of `needles` in the module's init, each found once.
fn positions(hir: &crate::ir::Module, needles: &[&str]) -> Vec<usize> {
    let init = format!("{:?}", hir.init);
    needles
        .iter()
        .map(|needle| {
            assert_eq!(init.matches(needle).count(), 1, "{needle}: {init}");
            init.find(needle).unwrap()
        })
        .collect()
}

#[test]
fn computed_methods_and_fields_are_named_in_one_order_before_static_elements() {
    let hir = lower(
        r#"
        const A = class {
            static x = k("value");
            [k("field")] = 1;
            [k("method")]() {}
            static [k("static")] = 2;
        };
        "#,
    );
    let at = positions(
        &hir,
        &[
            "String(\"field\")",
            "String(\"method\")",
            "String(\"static\")",
            "String(\"value\")",
        ],
    );
    assert!(at.is_sorted(), "{at:?}: {:?}", hir.init);
}

#[test]
fn a_class_copied_from_a_mixin_runs_its_static_elements() {
    let hir = lower(
        r#"
        class P {}
        function mixin(Q) { return class extends Q { static s = 7; static { hit(); } }; }
        const A = mixin(P);
        "#,
    );
    let at = positions(
        &hir,
        &[
            "StaticFieldSet { class_name: \"A\", field_name: \"s\"",
            "method_name: \"__perry_static_init_0\"",
        ],
    );
    assert!(at.is_sorted(), "{:?}", hir.init);
}

#[test]
fn a_mixin_is_copied_only_when_the_copy_means_the_call() {
    let copies = |function: &str, call: &str| {
        let hir = lower(&format!("class P {{}} {function} const A = {call};"));
        hir.classes.iter().any(|class| class.name == "A")
    };
    assert!(copies(
        "function f(Q) { return class extends Q {}; }",
        "f(P)"
    ));
    for (function, call) in [
        // The body reads the parameter.
        (
            "function f(Q) { return class extends Q { m() { return Q; } }; }",
            "f(P)",
        ),
        ("async function f(Q) { return class extends Q {}; }", "f(P)"),
        ("function* f(Q) { return class extends Q {}; }", "f(P)"),
        (
            "function f(Q) { return class extends Q {}; } f = () => 5;",
            "f(P)",
        ),
        (
            "function f(Q) { return class extends Q {}; } function f(Q) { return 5; }",
            "f(P)",
        ),
        ("function f(Q) { return class extends Q {}; }", "f(...P)"),
    ] {
        assert!(!copies(function, call), "{function} {call}");
    }
}

#[test]
fn a_class_in_an_instance_field_is_evaluated_per_construction() {
    let field = |source: &str| {
        let hir = lower(source);
        let class = hir.classes.iter().find(|c| c.name == "O").unwrap();
        let fields = class.fields.iter().chain(&class.static_fields);
        format!("{:?}", fields.map(|f| &f.init).collect::<Vec<_>>())
    };
    assert!(field("class O { f = class {}; }").contains("ClassExprFresh"));
    assert!(field("class O { #f = [class {}]; }").contains("ClassExprFresh"));
    // A static initializer runs once, with its class.
    assert!(!field("class O { static f = class {}; }").contains("ClassExprFresh"));
}

#[test]
fn a_binding_names_its_function_and_nothing_inside_it() {
    let hir = lower(
        r#"
        const a = () => () => 1;
        const b = function () { return () => 2; };
        const c = () => class {};
        class O { f = class {}; }
        "#,
    );
    let mut functions: Vec<&str> = hir
        .closure_display_names
        .iter()
        .map(|(_, name)| name.as_str())
        .collect();
    functions.sort_unstable();
    assert_eq!(functions, ["a", "b", "c"]);
    let mut classes: Vec<(&str, Option<&str>)> = hir
        .classes
        .iter()
        .map(|class| {
            let shown = hir.class_display_names.get(&class.id).map(String::as_str);
            (class.name.as_str(), shown)
        })
        .collect();
    classes.sort_unstable();
    assert_eq!(classes.len(), 3, "{classes:?}");
    // The arrow's class is anonymous; the field's class has the field's name.
    assert!(classes.iter().any(|(_, shown)| *shown == Some("")));
    assert!(classes.contains(&("f", None)), "{classes:?}");
}

#[test]
fn an_accessor_field_is_refused() {
    for class in [
        "class A { accessor v = 4; }",
        "const A = class { static accessor v = 4; };",
    ] {
        let module = perry_parser::parse_typescript(class, "t.ts").expect("source parses");
        let error = super::lower_module(&module, "t", "t.ts").expect_err(class);
        assert!(
            format!("{error:?}").contains("`accessor` fields"),
            "{error:?}"
        );
    }
}
