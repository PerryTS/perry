use std::collections::HashMap;

use super::{ImportedClassRead, apply_in_cycle, guard_imported, strip_unused_markers};
use crate::ir::*;
use crate::tdz_check;

fn lower(source: &str) -> Module {
    let parsed = perry_parser::parse_typescript(source, "class_tdz.ts").unwrap();
    crate::lower_module(&parsed, "class_tdz", "class_tdz.ts").unwrap()
}

/// The class each class dead-zone check in `module` tests.
fn class_checks(module: &Module) -> Vec<String> {
    let markers: HashMap<_, _> = module
        .init
        .iter()
        .filter_map(|stmt| match stmt {
            Stmt::Let { id, name, .. } => super::class_of_binding(name).map(|c| (*id, c)),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    tdz_check::for_each_module_expr(module, &mut |expr| {
        if let Some(id) = tdz_check::checked_binding(expr) {
            if let Some(class) = markers.get(&id) {
                out.push(class.to_string());
            }
        }
    });
    out
}

fn has_marker(module: &Module) -> bool {
    module.init.iter().any(
        |stmt| matches!(stmt, Stmt::Let { name, .. } if super::class_of_binding(name).is_some()),
    )
}

#[test]
fn straight_line_reads_after_the_declaration_carry_no_check() {
    let mut module = lower(
        "class C { static s = 1; }\n\
         const a = new C();\n\
         console.log(typeof C, C.name, C.s, a instanceof C);\n\
         function f() { return new C(); }\n\
         f();\n\
         export {};",
    );
    assert!(has_marker(&module));
    assert!(class_checks(&module).is_empty(), "{module:#?}");
    strip_unused_markers(&mut module);
    assert!(!has_marker(&module));
}

#[test]
fn reads_that_can_run_before_the_declaration_are_checked() {
    let mut module = lower(
        "function early() { return typeof C; }\n\
         try { early(); } catch (e) {}\n\
         try { console.log(typeof C); } catch (e) {}\n\
         class C {}\n\
         export {};",
    );
    // `early`'s body and the top-level read.
    assert_eq!(class_checks(&module), ["C", "C"], "{module:#?}");
    strip_unused_markers(&mut module);
    assert!(has_marker(&module));
}

#[test]
fn the_class_own_body_reads_its_inner_binding() {
    let mut module = lower(
        "class C { static make() { return new C(); } m() { return C; } static s = C.name; }\n\
         export {};",
    );
    apply_in_cycle(&mut module);
    assert!(class_checks(&module).is_empty(), "{module:#?}");
}

#[test]
fn an_exported_function_is_checked_only_in_an_import_cycle() {
    let source = "export function make() { return new C(); }\nexport class C {}";
    let acyclic = lower(source);
    assert!(class_checks(&acyclic).is_empty(), "{acyclic:#?}");
    let mut cyclic = lower(source);
    apply_in_cycle(&mut cyclic);
    assert_eq!(class_checks(&cyclic), ["C"], "{cyclic:#?}");
}

#[test]
fn an_earlier_class_body_is_checked() {
    let module = lower("class A { m() { return new B(); } }\nclass B {}\nexport {};");
    assert_eq!(class_checks(&module), ["B"], "{module:#?}");
}

/// The inliner copies a check with its access. Where the copy runs only after the
/// declaration, the check goes.
#[test]
fn a_copied_check_is_dropped_where_the_class_is_declared() {
    let mut module = lower(
        "early();\n\
         class C {}\n\
         later();\n\
         function early() { return new C(); }\n\
         function later() {}\n\
         export {};",
    );
    let copy = module.functions[0].body.clone();
    module.functions[1].body = copy.clone();
    module.init.push(copy[0].clone());
    super::super::module_tdz::drop_needless_class_checks(&mut module);
    let checked = |body: &[Stmt]| format!("{body:?}").contains(tdz_check::TDZ_CHECK);
    assert!(checked(&module.functions[0].body), "{module:#?}");
    assert!(!checked(&module.functions[1].body), "{module:#?}");
    assert!(!checked(&module.init[1..]), "{module:#?}");
}

#[test]
fn imported_reads_carry_the_binding_read_in_their_own_shape() {
    let mut module = lower(
        "import * as nsA from './a';\n\
         import { C } from './a';\n\
         export function g() { return [typeof C, new C(), (nsA as any).C, C.s, new nsA.C()]; }",
    );
    let binding = "__perry_class_binding_C__from_a".to_string();
    guard_imported(
        &mut module,
        &[
            (ImportedClassRead::Binding("C".into()), binding.clone()),
            (
                ImportedClassRead::Namespace {
                    namespace: "nsA".into(),
                    member: "C".into(),
                },
                binding.clone(),
            ),
        ],
    );
    let ir = format!("{module:?}");
    assert_eq!(ir.matches(binding.as_str()).count(), 5, "{ir}");
    // The guard is lifted out of the member read: `C.s` stays a read of `C`.
    assert!(!ir.contains("object: Sequence"), "{ir}");
    assert!(!ir.contains("callee: Sequence"), "{ir}");
}

#[test]
fn a_function_a_static_element_calls_reads_the_outer_binding() {
    let module = lower(
        "function outer() { return typeof C; }\n\
         class C { static inner = typeof C; static a = outer(); static { outer(); } }\n\
         outer();\n\
         export {};",
    );
    // Only `outer`'s read: the static elements themselves read the inner binding.
    assert_eq!(class_checks(&module), ["C"], "{module:#?}");
}

#[test]
fn removing_markers_keeps_each_class_on_its_first_statement() {
    let mut module = lower(
        "class A { static x = 1; }\n\
         class B { static y = 2; }\n\
         console.log(A.x + B.y);\n\
         export {};",
    );
    let first = |module: &Module| -> Vec<String> {
        module
            .classes
            .iter()
            .map(|c| format!("{:?}", module.init[c.decl_stmt.unwrap() as usize]))
            .collect()
    };
    let before = first(&module);
    assert!(
        before.iter().all(|s| s.contains("StaticFieldSet")),
        "{before:?}"
    );
    strip_unused_markers(&mut module);
    assert!(!has_marker(&module));
    assert_eq!(first(&module), before);
}

/// `new C()` as the class it names, or by the value its binding holds.
fn constructs_by_name(source: &str) -> bool {
    format!("{:?}", lower(source).init).contains("New { class_name: \"C\"")
}

#[test]
fn a_class_var_constructed_above_its_value_is_an_ordinary_binding() {
    assert!(!constructs_by_name("new C(); var C = class { v = 1; };"));
    assert!(!constructs_by_name(
        "{ try { new C(); } catch {} } var C = class {};"
    ));
    // The function runs later, when the binding holds its class.
    assert!(constructs_by_name(
        "const f = () => new C(); var C = class {}; new C(); f();"
    ));
}

#[test]
fn an_immediately_constructed_class_in_a_function_is_evaluated_each_time() {
    let source = |new: &str| format!("function f() {{ return {new}; }} f(); f();");
    let inside = lower(&source("new (class { v = 1; })()"));
    let body = format!("{:?}", inside.functions[0].body);
    assert!(body.contains("NewDynamic"), "{body}");
    let top = lower("const o = new (class { v = 1; })();");
    assert!(!format!("{:?}", top.init).contains("NewDynamic"));
}

#[test]
fn a_binding_of_a_class_expression_is_checked_where_the_class_is_named() {
    for declaration in [
        "const C = class { static s = 1; };",
        "let C = class { static s = 1; };",
        "const C = class Inner { static s = new Inner(); };",
        "export const C = class { static s = 1; };",
    ] {
        let module = lower(&format!(
            "early();\n\
             {declaration}\n\
             function early() {{ return [new C(), C.s]; }}\n\
             export {{}};"
        ));
        assert_eq!(class_checks(&module), ["C", "C"], "{module:#?}");
    }
}

#[test]
fn a_nested_class_reads_its_superclass_where_it_is_evaluated() {
    // One call from the top level: the definition runs once. Otherwise each
    // evaluation makes a class.
    for early in ["make();", "make(); () => make();"] {
        for body in [
            "class D extends C {} return D;",
            "return class extends C {};",
            "return new (class extends C {})();",
        ] {
            let source = |before: &str, after: &str| {
                format!(
                    "{before}\nclass C {{}}\n{after}\nfunction make() {{ {body} }}\nexport {{}};"
                )
            };
            let module = lower(&source(early, ""));
            assert_eq!(class_checks(&module), ["C"], "{module:#?}");
            let mut module = lower(&source("", early));
            assert!(class_checks(&module).is_empty(), "{module:#?}");
            strip_unused_markers(&mut module);
            assert!(!format!("{module:?}").contains("class heritage "));
        }
    }
}

#[test]
fn a_binding_of_a_class_expression_read_only_later_has_no_marker() {
    let mut module = lower(
        "const C = class { static s = 1; };\n\
         early();\n\
         function early() { return [new C(), C.s]; }\n\
         export {};",
    );
    assert!(class_checks(&module).is_empty(), "{module:#?}");
    strip_unused_markers(&mut module);
    assert!(!has_marker(&module));
}

#[test]
fn a_var_that_holds_a_class_expression_has_no_dead_zone() {
    let module = lower(
        "early();\n\
         var C = class {};\n\
         function early() { return new C(); }\n\
         export {};",
    );
    assert!(!has_marker(&module));
    assert!(class_checks(&module).is_empty(), "{module:#?}");
}

#[test]
fn a_class_nested_in_its_superclass_reads_the_inner_binding() {
    let mut module = lower(
        "class C { static make() { class D extends C {} return D; } static d = C.make(); }\n\
         export {};",
    );
    apply_in_cycle(&mut module);
    assert!(class_checks(&module).is_empty(), "{module:#?}");
}

#[test]
fn a_class_registered_under_another_key_reports_its_binding() {
    // An exported binding has its own check between its declarator and the marker.
    for (import, export) in [("", "export {};"), ("import './peer';", "export { C };")] {
        let mut module = lower(&format!(
            "{import}\n\
             early();\n\
             {{ const C = class {{}}; new C(); }}\n\
             const C = class {{ x = 1; }};\n\
             function early() {{ return new C(); }}\n\
             {export}"
        ));
        apply_in_cycle(&mut module);
        assert_eq!(class_checks(&module).len(), 1, "{module:#?}");
        tdz_check::for_each_module_expr(&module, &mut |expr| {
            if let (Some(_), Expr::Call { args, .. }) = (tdz_check::checked_binding(expr), expr) {
                assert!(
                    matches!(args.get(1), Some(Expr::String(name)) if name == "C"),
                    "{module:#?}"
                );
            }
        });
    }
}

#[test]
fn the_superclass_is_read_before_computed_names_and_after_a_comma() {
    // The names of the class come after the check, the operands of a comma before.
    for (made, before) in [
        ("new (class extends C { [key()]() {} })()", false),
        ("(key(), new (class extends C {})())", true),
    ] {
        let module = lower(&format!(
            "make();\nclass C {{}}\nfunction key() {{}}\n\
             function make() {{ return {made}; }}\nexport {{}};"
        ));
        let make = module.functions.iter().find(|f| f.name == "make").unwrap();
        let body = format!("{:?}", make.body);
        let check = body.find(tdz_check::TDZ_CHECK).expect("a check");
        let key = body.find("FuncRef(").expect("a call of key");
        assert_eq!(key < check, before, "{body}");
    }
}

#[test]
fn a_default_value_that_carries_a_check_stays_one_assignment() {
    for default in ["new C().x", "C.n", "keys({ a: 1 }).length"] {
        let module = lower(&format!(
            "f();\nclass C {{ static n = 1; x = 2; }}\nconst keys = Object.keys;\n\
             function f(n = {default}) {{ return n; }}\nexport {{}};"
        ));
        let f = module.functions.iter().find(|f| f.name == "f").unwrap();
        let Some(Stmt::If { then_branch, .. }) = f.body.first() else {
            panic!("no default: {f:#?}");
        };
        let [Stmt::Expr(Expr::LocalSet(id, value))] = then_branch.as_slice() else {
            panic!("not one assignment: {then_branch:#?}");
        };
        assert_eq!(*id, f.params[0].id);
        assert!(format!("{value:?}").contains(tdz_check::TDZ_CHECK));
    }
}

#[test]
fn an_evaluated_class_is_stored_after_the_check() {
    let module = lower(
        "make(1);\n() => make(2);\nclass C {}\n\
         function make(k) { return class extends C { y = k; }; }\nexport {};",
    );
    assert_eq!(class_checks(&module), ["C"], "{module:#?}");
    let mut stored = 0;
    tdz_check::for_each_module_expr(&module, &mut |expr| {
        if let Expr::LocalSet(_, value) = expr {
            stored += usize::from(matches!(value.as_ref(), Expr::ClassExprFresh { .. }));
        }
    });
    assert_eq!(stored, 1, "{module:#?}");
}

/// The body of a class sees its inner binding, which is initialized while the
/// static elements run, and so does a class nested in it at any depth.
#[test]
fn a_class_nested_in_a_class_reads_its_inner_binding() {
    for name in ["class C", "const B = class C"] {
        for used in [
            "new C()",
            "C.n",
            "class extends C {}",
            "new (class extends C {})()",
        ] {
            let module = lower(&format!(
                "{name} {{\n\
                 static n = 1;\n\
                 static make() {{\n\
                 class D {{ static go() {{\n\
                 class E {{ static go() {{ return {used}; }} }}\n\
                 return E.go(); }} }}\n\
                 return D.go(); }}\n\
                 static x = C.make();\n\
                 }}\n\
                 export {{}};"
            ));
            assert!(class_checks(&module).is_empty(), "{module:#?}");
        }
    }
}

#[test]
fn a_name_of_the_program_is_no_marker() {
    let mut module = lower(
        "let __perry_class_heritage_User = make();\n\
         class User {}\n\
         function make() { class D extends User {} return D; }\n\
         export {};",
    );
    strip_unused_markers(&mut module);
    assert_eq!(class_checks(&module), ["User"], "{module:#?}");
    assert!(
        module
            .init
            .iter()
            .any(|stmt| matches!(stmt, Stmt::Let { name, init: Some(_), .. }
            if name == "__perry_class_heritage_User")),
        "{module:#?}"
    );
}

/// A generator that is declared in a class body becomes a function of the module.
/// It reads the inner binding, as a closure there does, and one outside the body
/// the outer binding.
#[test]
fn a_function_declared_in_a_class_body_reads_its_inner_binding() {
    for function in [
        "function* f() { yield new C(); }",
        "function f() { function g() { return new C(); } return g(); }",
    ] {
        let checks = |inside: &str, outside: &str| {
            class_checks(&lower(&format!(
                "class C {{\n\
                 static make() {{ {inside} return f(); }}\n\
                 static x = C.make();\n\
                 }}\n\
                 {outside}\n\
                 export {{}};"
            )))
        };
        assert!(checks(function, "").is_empty(), "{function}");
        assert_eq!(checks("", function), ["C"], "{function}");
    }
}

/// Lowering checks what the module alone shows, and a later pass over the module
/// gives no access a second check.
#[test]
fn an_access_is_checked_once() {
    let mut module = lower(
        "let first = 1;\n\
         early({});\n\
         export function early(v: any) { return [new C(), C.n, v instanceof C, v.x instanceof C, C.n = 1]; }\n\
         class C { static n = 0; }\n\
         export {};",
    );
    assert_eq!(class_checks(&module), ["C"; 5], "{module:#?}");
    let lowered = format!("{module:?}");
    apply_in_cycle(&mut module);
    assert_eq!(format!("{module:?}"), lowered);
}

/// `B` in the body of the class it will hold is the outer binding, which is
/// initialized after the static elements; `Named` is the class's own name.
#[test]
fn the_body_of_a_class_expression_reads_the_outer_binding_by_its_name() {
    let checked = |read: &str| {
        let module = lower(&format!(
            "const B = class Named {{ static n = 0; static m() {{}} static x = [{read}]; }};\n\
             export {{}};"
        ));
        let text = format!("{module:?}");
        text.contains(tdz_check::TDZ_CHECK) || text.contains(tdz_check::TDZ_THROW)
    };
    for read in ["new B()", "B.n", "B.m()", "(B.n = 1)", "() => new B()"] {
        assert!(checked(read), "{read}");
        let own = read.replace('B', "Named");
        assert!(!checked(&own), "{own}");
    }
}
