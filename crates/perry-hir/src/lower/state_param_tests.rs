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

/// A `State<T>` parameter (a keyed `ForEach` row) reads `.value` through the
/// native getter, like a local `State(...)`.
#[test]
fn generic_state_param_reads_value_natively() {
    let src = r#"
        import { State } from "perry/ui";
        function row(item: State<number>) {
            return item.value;
        }
    "#;
    let ret = returned(src, "row");
    assert!(
        ret.starts_with("Some(NativeMethodCall") && ret.contains("method: \"value\""),
        "{ret}"
    );
}

/// A State read nested inside an interpolation still makes the Text reactive.
#[test]
fn nested_state_read_in_text_template_subscribes() {
    let src = r#"
        import { State, Text } from "perry/ui";
        function row(todo: State<{ title: string }>, index: State<number>) {
            return Text(`${index.value + 1}. ${todo.value.title}`);
        }
    "#;
    let ret = returned(src, "row");
    assert_eq!(ret.matches("method: \"stateOnChange\"").count(), 2, "{ret}");
}

#[test]
fn untyped_param_is_not_a_state() {
    let src = r#"
        import { Text } from "perry/ui";
        function row(todo: any) {
            return Text(`${todo.value}`);
        }
    "#;
    let ret = returned(src, "row");
    assert!(!ret.contains("stateOnChange"), "{ret}");
}
