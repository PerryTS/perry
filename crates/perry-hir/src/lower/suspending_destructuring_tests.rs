//! A destructuring assignment whose value is used lowers to the statement
//! builder even when its pattern suspends, so the suspension passes replay
//! every target in source order, and the source and each computed key are
//! evaluated once.

use crate::walker::{stmt_any_expr, walk_expr_children};
use crate::{Expr, Module, Stmt};
use perry_diagnostics::SourceCache;

fn lower(src: &str) -> Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "assign.ts", &mut cache)
                .expect("parses");
            crate::lower_module(&parsed.module, "test", "assign.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

fn returned(m: &Module, name: &str) -> Expr {
    let f = m
        .functions
        .iter()
        .find(|f| f.name == name)
        .expect("function");
    f.body
        .iter()
        .find_map(|s| match s {
            Stmt::Return(Some(e), _) => Some(e.clone()),
            _ => None,
        })
        .expect("return")
}

fn count(e: &Expr, hit: &impl Fn(&Expr) -> bool) -> usize {
    let mut n = usize::from(hit(e));
    walk_expr_children(e, &mut |child| n += count(child, hit));
    n
}

fn count_in(body: &[Stmt], hit: impl Fn(&Expr) -> bool) -> usize {
    let mut n = 0;
    for stmt in body {
        stmt_any_expr(stmt, &mut |e| {
            n += count(e, &hit);
            false
        });
    }
    n
}

fn has_return(stmt: &Stmt) -> bool {
    let mut found = matches!(stmt, Stmt::Return(..));
    crate::walker::stmt_for_each_child(stmt, &mut |s| found = found || has_return(s));
    found
}

#[test]
fn a_suspending_destructuring_assignment_keeps_the_builder() {
    let m = lower(
        "function k(): string { return \"x\"; }\n\
         async function obj(o: any, src: any): Promise<any> {\n\
           let a: any, d: any, r: any;\n\
           return ({ a, [k()]: d = await 1, m: o[await \"p\"], ...r } = src);\n\
         }\n\
         function* arr(o: any, src: any): any {\n\
           let a: any, r: any;\n\
           return ([a = yield 0, o[yield 1], ...r] = src);\n\
         }",
    );
    for name in ["obj", "arr"] {
        let e = returned(&m, name);
        let Expr::Call { callee, args, .. } = &e else {
            panic!("{name}: {e:?}");
        };
        assert_eq!(args.len(), 1, "{name}");
        let Expr::Closure {
            params,
            body,
            is_async: false,
            is_generator: false,
            ..
        } = callee.as_ref()
        else {
            panic!("{name}: {callee:?}");
        };
        let [param] = params.as_slice() else {
            panic!("{name}: {params:?}");
        };
        let (last, steps) = body.split_last().expect("body");
        assert!(
            matches!(last, Stmt::Return(Some(Expr::LocalGet(id)), _) if *id == param.id),
            "{name}: {last:?}"
        );
        assert!(!steps.iter().any(has_return), "{name}: {steps:?}");
    }
    let e = returned(&m, "obj");
    let Expr::Call { callee, .. } = &e else {
        unreachable!()
    };
    let Expr::Closure { body, .. } = callee.as_ref() else {
        unreachable!()
    };
    let key_calls = count_in(
        body,
        |e| matches!(e, Expr::Call { callee, .. } if matches!(callee.as_ref(), Expr::FuncRef(_))),
    );
    assert_eq!(key_calls, 1, "{body:?}");
}
