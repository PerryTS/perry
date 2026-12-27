use std::collections::HashMap;

use super::{ImportedClassRead, apply_local, guard_imported, strip_unused_markers};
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
    apply_local(&mut module, false);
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
    apply_local(&mut module, false);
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
    apply_local(&mut module, true);
    assert!(class_checks(&module).is_empty(), "{module:#?}");
}

#[test]
fn an_exported_function_is_checked_only_in_an_import_cycle() {
    let source = "export function make() { return new C(); }\nexport class C {}";
    let mut acyclic = lower(source);
    apply_local(&mut acyclic, false);
    assert!(class_checks(&acyclic).is_empty(), "{acyclic:#?}");
    let mut cyclic = lower(source);
    apply_local(&mut cyclic, true);
    assert_eq!(class_checks(&cyclic), ["C"], "{cyclic:#?}");
}

#[test]
fn an_earlier_class_body_is_checked() {
    let mut module = lower("class A { m() { return new B(); } }\nclass B {}\nexport {};");
    apply_local(&mut module, false);
    assert_eq!(class_checks(&module), ["B"], "{module:#?}");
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
    let mut module = lower(
        "function outer() { return typeof C; }\n\
         class C { static inner = typeof C; static a = outer(); static { outer(); } }\n\
         outer();\n\
         export {};",
    );
    apply_local(&mut module, false);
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
    apply_local(&mut module, false);
    strip_unused_markers(&mut module);
    assert!(!has_marker(&module));
    assert_eq!(first(&module), before);
}

/// The inliner copies a closure with its id, and one body is emitted for all
/// the copies.
#[test]
fn every_copy_of_a_closure_is_checked_when_one_runs_early() {
    for (early, checks) in [(true, 3), (false, 0)] {
        let mut module = lower(
            "const make = () => new C();\n\
             class C {}\n\
             function unused() {}\n\
             export {};",
        );
        let Stmt::Let {
            init: Some(closure),
            ..
        } = &module.init[0]
        else {
            panic!("{module:#?}")
        };
        let copy = Stmt::Expr(closure.clone());
        if !early {
            module.init.remove(0);
        }
        module.init.push(copy.clone());
        module.functions[0].body.push(copy);
        apply_local(&mut module, false);
        assert_eq!(class_checks(&module).len(), checks, "{module:#?}");
    }
}
