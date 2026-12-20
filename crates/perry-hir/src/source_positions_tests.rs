use super::*;

/// The variants of `Expr` that carry a source position, read from the enum's
/// declaration: a `u32` field named as a position, or the `u32` a tuple
/// variant ends in.
fn declared_variants() -> Vec<String> {
    let source = include_str!("ir/expr.rs");
    let body = &source[source.find("pub enum Expr {").unwrap()..];
    let body = &body[..body.find("\n}\n").unwrap()];
    let mut out = Vec::new();
    let mut variant = String::new();
    for line in body.lines() {
        let text = line.trim_start();
        let indent = line.len() - text.len();
        if text.starts_with("//") {
            continue;
        }
        if indent == 4 && text.starts_with(|c: char| c.is_ascii_uppercase()) {
            variant = text
                .split(|c: char| !c.is_alphanumeric())
                .next()
                .unwrap()
                .to_string();
            if text.contains(", u32)") {
                out.push(variant.clone());
            }
        }
        if ["byte_offset: u32", "byte_end: u32", "element_offset: u32"]
            .iter()
            .any(|field| text.contains(field))
            && out.last() != Some(&variant)
        {
            out.push(variant.clone());
        }
    }
    out
}

#[test]
fn every_variant_with_a_position_is_visited() {
    let visited = include_str!("source_positions.rs");
    let variants = declared_variants();
    assert!(variants.len() > 35, "{variants:?}");
    for variant in variants {
        assert!(
            visited.contains(&format!("Expr::{variant} {{"))
                || visited.contains(&format!("Expr::{variant}(")),
            "the positions of Expr::{variant} are not moved"
        );
    }
}

fn read(at: u32) -> Expr {
    Expr::IndexGet {
        object: Box::new(Expr::PropertyGet {
            object: Box::new(Expr::LocalGet(1)),
            property: "a".into(),
            byte_offset: at,
            byte_end: at + 3,
        }),
        index: Box::new(Expr::Integer(0)),
        byte_offset: 0,
        byte_end: 0,
        element_offset: at,
    }
}

fn function(id: crate::types::FuncId, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: format!("f{id}"),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: crate::types::Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn positions(f: &mut Function) -> Vec<u32> {
    let mut out = Vec::new();
    in_function(f, &mut |p| out.push(*p));
    out.retain(|&p| p != 0);
    out
}

fn destination() -> Module {
    let mut module = Module::new("m");
    module
        .functions
        .push(function(1, vec![Stmt::Return(Some(read(40)), 33)]));
    module
}

#[test]
fn a_copied_body_stands_past_the_modules_own_positions() {
    let mut module = destination();
    let mut copy = function(2, vec![Stmt::Return(Some(read(40)), 33)]);
    let mut positions_of = ForeignPositions::new(&mut module);
    positions_of.function(&mut copy);
    // Own positions end at 43: the span 33..=43 moves to 44..=54.
    assert_eq!(positions(&mut copy), vec![44, 51, 51, 54]);
    let mut second = function(3, vec![Stmt::Return(Some(read(7)), 0)]);
    positions_of.function(&mut second);
    assert_eq!(positions(&mut second), vec![55, 55, 58]);
}

#[test]
fn a_candidate_that_is_not_copied_moves_nothing() {
    let mut module = destination();
    let mut foreign = ForeignPositions::new(&mut module);
    let mut unused = function(2, vec![Stmt::Expr(read(5_000))]);
    let mut used = function(3, vec![Stmt::Expr(read(40))]);
    foreign.provisional(&mut unused);
    foreign.provisional(&mut used);
    // Inlined twice: one construct, one position.
    module.functions.push(used.clone());
    module.functions.push(used);
    foreign.settle(&mut module);
    assert_eq!(positions(&mut module.functions[0]), vec![33, 40, 40, 43]);
    assert_eq!(positions(&mut module.functions[1]), vec![44, 44, 47]);
    assert_eq!(positions(&mut module.functions[2]), vec![44, 44, 47]);
}
