//! A receiver typed by a type-only import is not an Array: its calls stay
//! calls, so the whole-program facts can resolve them.

use crate::ir::{Expr, Module};

fn lower(source: &str) -> Module {
    let parsed = perry_parser::parse_typescript(source, "main.ts").unwrap();
    crate::lower::lower_module(&parsed, "main", "main.ts").unwrap()
}

/// (calls of `method` through a property, `Expr::Array*` nodes) in `module`.
fn calls_and_folds(module: &Module, method: &str) -> (usize, usize) {
    let (mut calls, mut folds) = (0, 0);
    crate::for_each_module_expr(module, &mut |expr| match expr {
        Expr::Call { callee, .. } => {
            calls += matches!(callee.as_ref(),
                Expr::PropertyGet { property, .. } if property == method)
                as usize;
        }
        other => folds += format!("{other:?}").starts_with("Array") as usize,
    });
    (calls, folds)
}

const METHODS: &[(&str, &str)] = &[
    ("push", "1"),
    ("pop", ""),
    ("shift", ""),
    ("unshift", "1"),
    ("splice", "0, 1"),
    ("indexOf", "1"),
    ("includes", "1"),
    ("join", "'-'"),
    ("forEach", "(v) => {}"),
    ("map", "(v) => v"),
    ("find", "(v) => v"),
    ("reduce", "(a, b) => a, 0"),
    ("flat", ""),
];

#[test]
fn a_type_only_imported_receiver_keeps_its_method_calls() {
    for import in [
        "import type { Stack } from './stack';",
        "import { type Stack } from './stack';",
        "import type { Base as Stack } from './stack';",
        "import type Stack from './stack';",
        "import { Stack } from './stack';",
    ] {
        for ty in ["Stack", "Stack | null", "Stack | undefined"] {
            for (method, args) in METHODS {
                let source =
                    format!("{import}\nfunction f(s: {ty}) {{ return s.{method}({args}); }}");
                let found = calls_and_folds(&lower(&source), method);
                assert_eq!(found, (1, 0), "{source}");
            }
        }
    }
}

/// `import` declarations are hoisted: one after the use binds the name too.
#[test]
fn a_type_only_import_below_its_use_counts() {
    let source = "function f(s: Stack) { return s.pop(); }\nimport type { Stack } from './stack';";
    assert_eq!(calls_and_folds(&lower(source), "pop"), (1, 0));
}

/// The walker of the loop that motivated the rule: the binding is reassigned
/// from the call itself.
#[test]
fn a_reassigned_type_only_receiver_keeps_its_method_call() {
    let source = "import type { Stack } from './stack';
        function depth(s: Stack) {
            let n = 0;
            for (let node: Stack | null = s; node; node = node.pop()) n++;
            return n;
        }";
    assert_eq!(calls_and_folds(&lower(source), "pop"), (1, 0));
}

#[test]
fn an_array_receiver_beside_a_type_only_import_keeps_the_fold() {
    let source = "import type { Stack } from './stack';
        function f(s: Stack[]) { return s.pop(); }
        function g(s: number[]) { return s.pop(); }";
    assert_eq!(calls_and_folds(&lower(source), "pop"), (0, 2));
}

/// The specifier still binds no value (`Array` below is the global).
#[test]
fn a_type_only_import_still_binds_no_value() {
    let module = lower("import type { Array } from './types'; const r = Array.isArray([1]);");
    assert!(
        !format!("{:?}", module.init).contains("ExternFuncRef { name: \"Array\""),
        "{:?}",
        module.init
    );
}
