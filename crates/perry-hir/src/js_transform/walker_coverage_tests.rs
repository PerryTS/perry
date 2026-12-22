//! The native-instance rewriters reach method calls and closures under every
//! `Expr` variant, not only the ones they enumerate (#10654). `typeof …`
//! lowers to `Expr::TypeOf` and `Math.sin(…)` to `Expr::MathSin`; neither is
//! named by the walkers below.

use std::collections::HashMap;

use crate::ir::{Module, Stmt};
use crate::lower::expr_function::closure_type_params_tests::lower_src;

fn native_calls_named(module: &Module, method: &str) -> usize {
    format!("{module:?}")
        .matches(&format!("method: {method:?}"))
        .count()
}

fn native_calls_named_in(stmts: &[Stmt], method: &str) -> usize {
    format!("{stmts:?}")
        .matches(&format!("method: {method:?}"))
        .count()
}

fn pool() -> (String, String) {
    ("mysql2/promise".to_string(), "Pool".to_string())
}

#[test]
fn a_local_native_call_under_an_unlisted_variant_is_rewritten() {
    let mut module = lower_src(
        r#"import * as net from "net";
        function f() { s.write("x"); return typeof s.write("x"); }
        const s = net.createConnection(80);"#,
    );
    super::fix_local_native_instances(&mut module);
    assert_eq!(
        native_calls_named(&module, "write"),
        2,
        "{:#?}",
        module.functions
    );
}

#[test]
fn an_imported_native_call_under_an_unlisted_variant_is_rewritten() {
    let mut module = lower_src(
        r#"import { pool } from "./db";
        pool.end();
        typeof pool.end();"#,
    );
    let instances = HashMap::from([("pool".to_string(), pool())]);
    for stmt in &mut module.init {
        super::cross_module_natives::fix_native_instance_stmt(stmt, &instances, &HashMap::new());
    }
    assert_eq!(native_calls_named(&module, "end"), 2, "{:#?}", module.init);
}

#[test]
fn a_native_return_in_a_closure_under_an_unlisted_variant_is_tracked() {
    let module = lower_src(
        r#"import { makePool } from "./db";
        (() => { const direct = makePool(); return 0; })();
        Math.sin((() => { const p = makePool(); return 0; })());"#,
    );
    let returns = HashMap::from([("makePool".to_string(), pool())]);
    let mut by_name = HashMap::new();
    let mut by_id = HashMap::new();
    for stmt in &module.init {
        if let Stmt::Expr(e) = stmt {
            super::cross_module_natives::scan_expr_for_closure_returns(
                e,
                &returns,
                &mut by_name,
                &mut by_id,
            );
        }
    }
    // Both locals are tracked by binding id; neither name is an imported one.
    assert_eq!(by_id.len(), 2, "{by_id:?}");
    assert!(by_name.is_empty(), "{by_name:?}");
}

#[test]
fn a_local_of_an_imported_name_keeps_the_two_bindings_apart() {
    // #17231: `helper` inside `f` is a local holding a pool; the imported
    // `helper` is no native instance. Only the local's call is native.
    let mut module = lower_src(
        r#"import { makePool, helper } from "./db";
        function f() { const helper = makePool(); return helper.query("local"); }
        helper.query("imported");"#,
    );
    for import in &mut module.imports {
        import.resolved_path = Some("/db.ts".to_string());
    }
    let info = crate::js_transform::ExportedNativeInstance {
        native_module: pool().0,
        native_class: pool().1,
    };
    let returns =
        std::collections::BTreeMap::from([(("/db.ts".to_string(), "makePool".to_string()), info)]);
    super::fix_cross_module_native_instances(&mut module, &Default::default(), &returns);
    assert_eq!(
        native_calls_named(&module, "query"),
        1,
        "{:#?}",
        module.functions
    );
    assert_eq!(
        native_calls_named_in(&module.init, "query"),
        0,
        "{:#?}",
        module.init
    );
}

#[test]
fn a_class_field_native_call_under_an_unlisted_variant_is_rewritten() {
    let mut module = lower_src(
        r#"import * as net from "net";
        class Link {
            s = net.createConnection(80);
            send() { this.s.write("x"); return typeof this.s.write("x"); }
        }"#,
    );
    super::fix_local_native_instances(&mut module);
    assert_eq!(
        native_calls_named(&module, "write"),
        2,
        "{:#?}",
        module.classes
    );
}
