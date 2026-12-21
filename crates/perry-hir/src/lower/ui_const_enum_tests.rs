use super::closure_type_params_tests::{function_body, lower_src};
use crate::ir::Stmt;

fn returned(src: &str, name: &str) -> String {
    let module = lower_src(src);
    let expr = function_body(&module, name)
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Return(Some(expr), _) => Some(expr.clone()),
            _ => None,
        });
    format!("{expr:?}")
}

/// #1991: `Key`, `Modifier` and `MouseButton` imported from perry/ui are const enums, not
/// unknown native exports: a named import (aliased or not) reads them as enum members, and a
/// namespace import folds them to their numbers.
#[test]
fn ui_const_enum_members_are_enum_members() {
    for (import, read, expect) in [
        ("{ Key }", "Key.Escape", "EnumMember"),
        ("{ Key as K }", "K.Space", "EnumMember"),
        ("{ Modifier }", "Modifier.Shift", "EnumMember"),
        ("{ MouseButton }", "MouseButton.Right", "EnumMember"),
        ("* as ui", "ui.Key.Escape", "Number(56.0)"),
        ("* as ui", "ui.Modifier.Shift", "Number(2.0)"),
    ] {
        let src =
            format!("import {import} from \"perry/ui\";\nfunction f() {{ return {read}; }}\n");
        let ret = returned(&src, "f");
        assert!(ret.contains(expect), "{read}: {ret}");
        assert!(!ret.contains("not implemented"), "{read}: {ret}");
    }
}
