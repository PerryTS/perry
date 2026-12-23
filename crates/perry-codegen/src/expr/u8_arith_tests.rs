//! R-LANE-UPDATE: the shape of a key tree (`arm_tree`). The key slot of an
//! element update's exit is not scanned, and a read's cold exit evaluates the
//! rest of the key as ordinary JavaScript once: a key tree never holds a
//! selection (`?:`, `&&`, `||`, which would evaluate an arm's read with a
//! receiver that is not a binding, or not at all) nor a read whose receiver
//! is a property get.

use super::arm_tree;
use perry_hir::{BinaryOp, Expr, LogicalOp};

fn read(object: Expr, index: Expr) -> Expr {
    Expr::IndexGet {
        object: Box::new(object),
        index: Box::new(index),
        byte_offset: 0,
        byte_end: 0,
        element_offset: 1,
    }
}

fn binding_read() -> Expr {
    read(Expr::LocalGet(1), Expr::LocalGet(2))
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
        byte_offset: 0,
    }
}

fn property_get(object: Expr) -> Expr {
    Expr::PropertyGet {
        object: Box::new(object),
        property: "f".to_owned(),
        byte_offset: 0,
        byte_end: 0,
    }
}

#[test]
fn key_tree_admits_reads_of_bindings_literals_operators_and_abs() {
    assert!(arm_tree(&binding_read()));
    assert!(arm_tree(&add(binding_read(), Expr::Integer(1))));
    assert!(arm_tree(&Expr::MathAbs(Box::new(add(
        binding_read(),
        Expr::Integer(-3)
    )))));
    assert!(arm_tree(&read(
        Expr::LocalGet(1),
        add(Expr::LocalGet(2), Expr::Integer(4))
    )));
}

#[test]
fn key_tree_refuses_a_conditional() {
    let cond = Expr::Conditional {
        condition: Box::new(Expr::LocalGet(3)),
        then_expr: Box::new(binding_read()),
        else_expr: Box::new(Expr::Integer(0)),
        byte_offset: 0,
    };
    assert!(!arm_tree(&cond));
    // Nested under an operator and under a read's own index.
    assert!(!arm_tree(&add(cond.clone(), Expr::Integer(1))));
    assert!(!arm_tree(&read(Expr::LocalGet(1), cond)));
}

#[test]
fn key_tree_refuses_logical_operators() {
    for op in [LogicalOp::And, LogicalOp::Or, LogicalOp::Coalesce] {
        let logical = Expr::Logical {
            op,
            left: Box::new(binding_read()),
            right: Box::new(Expr::Integer(1)),
            byte_offset: 0,
        };
        assert!(!arm_tree(&logical), "{op:?}");
        assert!(!arm_tree(&add(Expr::Integer(1), logical)), "{op:?} nested");
    }
}

#[test]
fn key_tree_refuses_a_property_get_receiver() {
    let through_property = read(property_get(Expr::LocalGet(1)), Expr::LocalGet(2));
    assert!(!arm_tree(&through_property));
    assert!(!arm_tree(&add(through_property, Expr::Integer(1))));
    // A property get as an index, and as a bare operand.
    assert!(!arm_tree(&read(
        Expr::LocalGet(1),
        property_get(Expr::LocalGet(2))
    )));
    assert!(!arm_tree(&property_get(Expr::LocalGet(1))));
}

/// `source` compiled with every element site proven a `Uint8Array` owner and
/// every `const` a double, as the facts give an element read that may miss.
fn u8_ir(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "lane.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "lane", "lane.ts").unwrap();
    let mut elision = crate::codegen::ElisionFacts::default();
    for f in &m.functions {
        for s in &f.body {
            if let perry_hir::Stmt::Let { id, .. } = s {
                elision
                    .local_reps
                    .insert(*id, crate::codegen::FactsRep::F64);
            }
        }
        crate::collectors::for_each_expr_in_stmts(&f.body, &mut |e| {
            let site = match e {
                Expr::PutValueSet { element_offset, .. } => *element_offset,
                _ => crate::expr::ta_element_read::element_offset_of(e),
            };
            if site != 0 {
                elision.ta_elements.insert(site, 1);
            }
        });
    }
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.program_facts = crate::codegen::ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    String::from_utf8(crate::compile_module(&m, opts).expect("module compiles")).unwrap()
}

/// The instruction that decides each lane-local witness of `ir`.
fn witness_tests(ir: &str) -> Vec<&str> {
    let lines: Vec<&str> = ir.lines().map(str::trim).collect();
    // The block a branch to `label` arrives at, past the stack guard that may
    // be spliced into the edge.
    let arrives = |label: &str| {
        let mut label = label.to_owned();
        while label.starts_with("stack_guard.") {
            let next = lines
                .iter()
                .skip_while(|l| **l != format!("{label}:"))
                .take_while(|l| **l != "unreachable")
                .find(|l| l.starts_with("br "))
                .and_then(|l| {
                    l.split("label %")
                        .skip(1)
                        .map(|t| t.split([',', ' ']).next().unwrap())
                        .find(|t| !t.starts_with("stack_guard.overflow"))
                });
            match next {
                Some(next) => label = next.to_owned(),
                None => break,
            }
        }
        label
    };
    let mut tests = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let Some(rest) = line.strip_prefix("br i1 ") else {
            continue;
        };
        // A witness branch follows its tick; other branches may lead on to the
        // same block through a guard of their own.
        if !(at > 0 && lines[at - 1].contains("@perry_verify_facts_tick")) {
            continue;
        }
        let taken = rest.split("label %").nth(1).expect("a target");
        let taken = taken.split([',', ' ']).next().unwrap();
        if arrives(taken).starts_with("u8.local.verified") {
            let flag = format!("{} = ", rest.split(',').next().unwrap());
            let def = lines[..at].iter().rev().find(|l| l.starts_with(&flag));
            tests.push(*def.expect("the witness flag is defined"));
        }
    }
    tests
}

const DISCARDED: &str = r#"
export function f(u: Uint8Array, o: Uint8Array): void { const b = u[9]; o[0] = b; }
"#;
const RETURNED: &str = r#"
export function f(u: Uint8Array, o: Uint8Array): any { const b = u[9]; return (o[0] = b); }
"#;

/// The check-mode half of [`check_mode_compares_an_image_slot_as_int32`], in
/// a process of its own (`PERRY_VERIFY_FACTS` is read once).
#[test]
fn check_mode_witness_child() {
    if !crate::verify_facts::enabled() {
        return;
    }
    // Every use is ToInt32: the slot holds 0 where the read missed.
    let ir = u8_ir(DISCARDED);
    let tests = witness_tests(&ir);
    assert!(!tests.is_empty(), "no witness:\n{ir}");
    assert!(tests.iter().all(|t| t.contains("icmp eq i32")), "{tests:?}");
    // The assignment's value is read: `undefined` must be told from 0.
    let ir = u8_ir(RETURNED);
    let tests = witness_tests(&ir);
    assert!(tests.iter().all(|t| t.contains("icmp eq i64")), "{tests:?}");
    println!("witness child ran, {} raw", tests.len());
}

#[test]
fn check_mode_compares_an_image_slot_as_int32() {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "expr::u8_arith::tests::check_mode_witness_child",
            "--nocapture",
        ])
        .env("PERRY_VERIFY_FACTS", "1")
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success() && out.contains("witness child ran"),
        "{out}\n{}",
        String::from_utf8_lossy(&child.stderr)
    );
}
