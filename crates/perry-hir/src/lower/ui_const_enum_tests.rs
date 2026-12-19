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
/// unknown native exports: their members fold to the enum's values.
#[test]
fn ui_const_enum_members_are_enum_members() {
    for (import, read) in [
        ("Key", "Key.Escape"),
        ("Key as K", "K.Space"),
        ("Modifier", "Modifier.Shift"),
        ("MouseButton", "MouseButton.Right"),
    ] {
        let src = format!(
            "import {{ {import} }} from \"perry/ui\";\nfunction f() {{ return {read}; }}\n"
        );
        let ret = returned(&src, "f");
        assert!(ret.contains("EnumMember"), "{read}: {ret}");
        assert!(!ret.contains("not implemented"), "{read}: {ret}");
    }
}
