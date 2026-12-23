//! Every place that can hold a closure is handed out, once per HIR node, with
//! the `this` it has.

use super::*;
use crate::lower::expr_function::closure_type_params_tests::lower_src;
use std::collections::HashMap;

/// The marker strings (`"@..."`) of each root, with the root's instance class.
fn markers(src: &str) -> HashMap<String, Vec<Option<String>>> {
    let mut module = lower_src(src);
    let mut found: HashMap<String, Vec<Option<String>>> = HashMap::new();
    module_for_each_code_root_mut(&mut module, &mut |root| {
        let class = root.instance_class.map(str::to_string);
        super::super::module_ref::stmts_for_each_expr(root.stmts, &mut |e| {
            if let Expr::String(s) = e {
                if s.starts_with('@') {
                    found.entry(s.clone()).or_default().push(class.clone());
                }
            }
        });
    });
    found
}

#[test]
fn every_place_that_can_hold_a_closure_is_handed_out() {
    let found = markers(
        "declare const k: any; declare function mix(f: any): any;
        function plain(a: any = () => '@default') { return () => '@function'; }
        class C extends mix(() => '@heritage') {
            field: any = () => '@field';
            object: any = { nested: { f: () => '@nested' } };
            [k(() => '@field key')]: any = 1;
            static sfield: any = () => '@static field';
            static { k(() => '@static block'); }
            constructor() { super(); k(() => '@constructor'); }
            method() { return () => '@method'; }
            static smethod() { return () => '@static method'; }
            get g() { return () => '@getter'; }
            set g(v: any) { k(() => '@setter'); }
            static get sg() { return () => '@static getter'; }
            [k(() => '@method key')]() { return () => '@computed'; }
            static [k.b]() { return () => '@static computed'; }
        }
        const expr = class { inner: any = () => '@class expression'; };
        const object: any = { get a() { return () => '@accessor'; } };
        namespace N { export const f: any = () => '@namespace'; }
        enum E { A = k(() => '@enum') }
        k(() => '@module');",
    );
    for (marker, this) in [
        ("@default", None),
        ("@function", None),
        ("@heritage", None),
        ("@field", Some("C")),
        ("@nested", Some("C")),
        ("@field key", None),
        ("@static field", None),
        ("@static block", None),
        ("@constructor", Some("C")),
        ("@method", Some("C")),
        ("@static method", None),
        ("@getter", Some("C")),
        ("@setter", Some("C")),
        ("@static getter", None),
        ("@method key", None),
        ("@computed", Some("C")),
        ("@static computed", None),
        ("@accessor", None),
        ("@namespace", None),
        ("@enum", None),
        ("@module", None),
    ] {
        let places = found
            .get(marker)
            .unwrap_or_else(|| panic!("{marker} is not handed out: {found:?}"));
        assert!(
            places.iter().all(|class| class.as_deref() == this),
            "{marker}: {places:?}"
        );
    }
    assert!(found.contains_key("@class expression"), "{found:?}");
}

#[test]
fn a_rewritten_expression_goes_back_to_its_place() {
    let mut module = lower_src("class C { field: any = 'before'; }");
    module_for_each_code_root_mut(&mut module, &mut |root| {
        for stmt in root.stmts.iter_mut() {
            if let Stmt::Expr(e @ Expr::String(_)) = stmt {
                *e = Expr::String("after".into());
            }
        }
    });
    let field = module.classes[0].fields.iter().find(|f| f.name == "field");
    let init = field.and_then(|f| f.init.as_ref());
    assert!(matches!(init, Some(Expr::String(s)) if s == "after"));
}
