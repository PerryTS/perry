//! A call through a binding that holds a known builtin function lowers to the
//! builtin's own HIR. The read of the binding stays in front of it only
//! where the binding can be in its dead zone.

use crate::ir::*;
use crate::tdz_check::{self, is_read_check};

fn lower(source: &str) -> Module {
    let parsed = perry_parser::parse_typescript(source, "builtin_alias.ts").unwrap();
    crate::lower_module(&parsed, "builtin_alias", "builtin_alias.ts").unwrap()
}

/// The value `function use` returns.
fn returned(module: &Module) -> &Expr {
    let function = module.functions.iter().find(|f| f.name == "use");
    let body = &function.expect("function use").body;
    match body.last() {
        Some(Stmt::Return(Some(value), _)) => value,
        last => panic!("no returned value: {last:#?}"),
    }
}

/// The builtin, a use of its alias, and the check of the lowered use.
type AliasCase = (&'static str, &'static str, fn(&Expr) -> bool);

const ALIASES: [AliasCase; 4] = [
    ("Object.keys", "alias(p)", |e| {
        matches!(e, Expr::ObjectKeys(_))
    }),
    ("Object.keys", "alias(p).slice(1)", |e| {
        matches!(e, Expr::ArraySlice { array, .. }
            if matches!(tdz_check::without_checks(array), Expr::ObjectKeys(_)))
    }),
    ("Array.isArray", "alias(p)", |e| {
        matches!(e, Expr::ArrayIsArray(_))
    }),
    (
        "Response.json",
        "alias(p)",
        |e| matches!(e, Expr::NativeMethodCall { method, .. } if method == "static_json"),
    ),
];

#[test]
fn a_function_that_runs_after_the_declaration_has_no_read() {
    for (builtin, call, is_builtin) in ALIASES {
        let module = lower(&format!(
            "const alias = {builtin}; function use(p: any) {{ return {call}; }} use({{}});"
        ));
        let value = returned(&module);
        assert!(is_builtin(value), "{builtin}: {value:#?}");
        assert!(tdz_check::checked_ids(&module).is_empty(), "{builtin}");
    }
}

#[test]
fn a_function_that_can_run_before_the_declaration_checks_first() {
    for (builtin, call, is_builtin) in ALIASES {
        let module = lower(&format!(
            "use({{}}); const alias = {builtin}; function use(p: any) {{ return {call}; }}"
        ));
        let value = returned(&module);
        assert_eq!(tdz_check::checked_ids(&module).len(), 1, "{builtin}");
        assert!(
            is_builtin(tdz_check::without_checks(value)),
            "{builtin}: {value:#?}"
        );
    }
    let module =
        lower("use({}); const alias = Object.keys; function use(p: any) { return alias(p); }");
    assert!(
        matches!(returned(&module), Expr::Sequence(parts) if is_read_check(&parts[0])),
        "{:#?}",
        returned(&module)
    );
}

#[test]
fn a_later_case_of_a_switch_reads_the_binding() {
    let module = lower(
        "function use(p: any) { switch (p) { case 0: const alias = Object.keys; return alias(p); \
         default: return alias(p); } }",
    );
    let mut reads = 0;
    tdz_check::for_each_function_expr(&module.functions[0], &mut |e| {
        reads += usize::from(matches!(e, Expr::Sequence(parts)
            if matches!(parts.as_slice(), [Expr::LocalGet(_), Expr::ObjectKeys(_)])));
    });
    assert_eq!(reads, 2, "{:#?}", module.functions[0].body);
}
