//! Only the function declaration is instantiated at entry (ECMA-262
//! FunctionDeclarationInstantiation). The initializer of a `var` with the same
//! name shares the local and runs where it stands.

use perry_hir::{Expr, Stmt, lower_module};
use perry_parser::parse_typescript;

/// The body of `f`: `decl` for a closure or function bound to `P` at the
/// position of its declaration, `init` for the `var`'s, `old` for `old`.
fn order(body: &str, wrap: fn(&str) -> String) -> Vec<&'static str> {
    let source = wrap(body);
    let parsed = parse_typescript(&source, "hoist.ts").expect("parse");
    let module = lower_module(&parsed, "hoist", "hoist.ts").expect("lower");
    let declaration = source.find("function P").expect("a declaration") as u32;
    let stmts = module
        .functions
        .iter()
        .find(|f| f.name == "f")
        .map(|f| &f.body)
        .or_else(|| {
            module.init.iter().find_map(|s| match s {
                Stmt::Let {
                    name,
                    init: Some(Expr::Closure { body, .. }),
                    ..
                } if name == "f" => Some(body),
                _ => None,
            })
        })
        .expect("the body of f");
    let base = source_base(stmts, declaration);
    stmts
        .iter()
        .filter_map(|s| match s {
            Stmt::Let {
                name,
                byte_offset,
                init: Some(Expr::Closure { .. } | Expr::FuncRef(_)),
                ..
            } if name == "P" => Some(if *byte_offset == base { "decl" } else { "init" }),
            Stmt::Let { name, .. } if name == "old" => Some("old"),
            _ => None,
        })
        .collect()
}

/// Spans count from the parser's own base: the declaration is the earlier `P`
/// of the source, `declaration` bytes in.
fn source_base(stmts: &[Stmt], declaration: u32) -> u32 {
    stmts
        .iter()
        .filter_map(|s| match s {
            Stmt::Let {
                name, byte_offset, ..
            } if name == "P" && *byte_offset >= declaration => Some(*byte_offset),
            _ => None,
        })
        .min()
        .expect("a binding of P")
}

const SHAPES: [fn(&str) -> String; 2] = [
    |body| format!("function f() {{ {body} }}"),
    |body| format!("const f = () => {{ {body} }};"),
];

#[test]
fn a_var_initializer_beside_a_function_runs_in_place() {
    for wrap in SHAPES {
        for init in ["function () { return 2; }", "() => 2", "async () => 2"] {
            let body = format!(
                "function P() {{ return 1; }} const old = P; var P: any = {init}; return old;"
            );
            assert_eq!(
                order(&body, wrap),
                ["decl", "old", "init"],
                "{}",
                wrap(&body)
            );
        }
    }
}

#[test]
fn a_function_declaration_still_moves_to_the_front() {
    for wrap in SHAPES {
        assert_eq!(
            order(
                "const old = P; function P() { return 1; } return old;",
                wrap
            ),
            ["decl", "old"]
        );
    }
}
