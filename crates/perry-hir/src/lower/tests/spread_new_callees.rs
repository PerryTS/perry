use crate::ir::{CallArg, Expr, Module, Stmt};

fn result(source: &str) -> Expr {
    let parsed = perry_parser::parse_typescript(source, "spread-new.ts").unwrap();
    let module: Module =
        crate::lower::lower_module(&parsed, "spread-new", "spread-new.ts").unwrap();
    module
        .init
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Let {
                name,
                init: Some(init),
                ..
            } if name == "result" => Some(init.clone()),
            _ => None,
        })
        .expect("result is initialized")
}

#[test]
fn every_callee_keeps_its_spread_argument() {
    for callee in ["F", "(F as any)", "(1 < 2 ? F : F)"] {
        let hir = result(&format!(
            "function F(this: any, a: any) {{ this.a = a; }} const xs: any[] = [1]; const result = new {callee}(0, ...xs);"
        ));
        let Expr::NewDynamicSpread { args, .. } = &hir else {
            panic!("new {callee}(0, ...xs) loses its spread: {hir:?}");
        };
        assert!(matches!(
            args.as_slice(),
            [CallArg::Expr(_), CallArg::Spread(_)]
        ));
    }
}

#[test]
fn reflect_construct_folds_only_a_plain_list() {
    let class = "class C { a: any; constructor(a: any) { this.a = a; } } const xs: any[] = [1];";
    let plain = result(&format!(
        "{class} const result = Reflect.construct(C, [1]);"
    ));
    assert!(matches!(plain, Expr::New { .. }), "{plain:?}");
    for list in ["[...xs]", "[, 1]"] {
        let hir = result(&format!(
            "{class} const result = Reflect.construct(C, {list});"
        ));
        assert!(matches!(hir, Expr::ReflectConstruct { .. }), "{hir:?}");
    }
}
