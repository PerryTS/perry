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
    // Every declaration of `P`, by where it starts (`async` included).
    let declarations: Vec<u32> = [
        "function P",
        "function* P",
        "async function P",
        "async function* P",
    ]
    .iter()
    .flat_map(|head| source.match_indices(head))
    // `async function P` also matches at its `function`, which is not a start.
    .filter(|(at, _)| !source[..*at].ends_with("async "))
    .map(|(at, _)| at as u32)
    .collect();
    let declaration = *declarations.iter().min().expect("a declaration");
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
            } if name == "P" => Some(
                if declarations
                    .iter()
                    .any(|d| *byte_offset == base + (d - declaration))
                {
                    "decl"
                } else {
                    "init"
                },
            ),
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
        for (declarations, expected) in [
            ("function P() { return 1; }", &["decl", "old"][..]),
            ("async function P() { return 1; }", &["decl", "old"][..]),
            ("function* P() { yield 1; }", &["decl", "old"][..]),
            ("async function* P() { yield 1; }", &["decl", "old"][..]),
            (
                "function P() { return 1; } function P() { return 2; }",
                &["decl", "decl", "old"][..],
            ),
        ] {
            let body = format!("const old = P; {declarations} return old;");
            assert_eq!(order(&body, wrap), expected, "{}", wrap(&body));
        }
    }
}
