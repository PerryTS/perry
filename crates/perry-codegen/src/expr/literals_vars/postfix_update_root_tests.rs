//! #15566: postfix `v++` / `v--` on a local that is not proven a Number
//! returns its ToNumeric value, a BigInt pointer for a BigInt local. That value
//! is live across `js_numeric_step`, which allocates the stepped BigInt, so it
//! is held in a root slot across the call and the result is reloaded from it.
//! A prefix update and a discarded postfix update keep no such root.
use super::class_field_barrier_tests::ir_opts;
use crate::{compile_module, CompileOptions};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, ModuleInitKind, Param, Stmt, UpdateOp};

const V: u32 = 1;

fn opts() -> CompileOptions {
    let mut o = ir_opts();
    o.is_entry_module = false;
    o
}

/// `function probe(v: any) { <stmt with v++ / ++v> }`.
fn probe_ir(prefix: bool, discarded: bool) -> String {
    let update = Expr::Update {
        id: V,
        op: UpdateOp::Increment,
        prefix,
    };
    let body = if discarded {
        vec![Stmt::Expr(update), Stmt::Return(Some(Expr::LocalGet(V)), 0)]
    } else {
        vec![Stmt::Return(Some(update), 0)]
    };
    let mut m = Module::new("postfix_update_root.ts");
    m.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: V,
            name: "v".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    m.init_kind = ModuleInitKind::Eager;
    let ir =
        String::from_utf8(compile_module(&m, opts()).expect("module compiles")).expect("UTF-8 IR");
    let mut out = String::new();
    for function in ir.split("\ndefine ").skip(1) {
        let header = function.lines().next().unwrap_or("");
        if header.contains("probe") {
            out.push_str(function.split("\n}\n").next().unwrap_or(function));
            out.push('\n');
        }
    }
    assert!(!out.is_empty(), "no probe function in:\n{ir}");
    out
}

/// Whether the slow arm's postfix result is a value re-read after
/// `js_numeric_step` (from the root that held it across the call) rather
/// than the `js_to_numeric` register itself.
fn old_value_rooted_across_step(body: &str) -> bool {
    let lines: Vec<&str> = body.lines().collect();
    let def = |name: &str| {
        lines
            .iter()
            .position(|l| l.trim_start().starts_with(&format!("{name} = ")))
    };
    let Some(coerce) = lines.iter().find(|l| l.contains("@js_to_numeric(")) else {
        return false;
    };
    let Some(coerced) = coerce.trim().split(' ').next() else {
        return false;
    };
    let Some(step) = lines.iter().position(|l| l.contains("@js_numeric_step(")) else {
        return false;
    };
    // The first phi of the merge is the old value: `[ fast, ... ], [ slow, %update.num.slow.N ]`.
    let Some(phi) = lines
        .iter()
        .find(|l| l.contains("= phi double") && l.contains("update.num.slow"))
    else {
        return false;
    };
    let Some(slow) = phi
        .split('[')
        .find(|arm| arm.contains("update.num.slow"))
        .and_then(|arm| arm.split(',').next())
        .map(str::trim)
    else {
        return false;
    };
    slow != coerced && def(slow).is_some_and(|at| at > step)
}

#[test]
fn postfix_update_result_is_rooted_across_the_numeric_step() {
    let body = probe_ir(false, false);
    assert!(
        body.contains("@js_numeric_step("),
        "an any-typed local must reach the numeric step:\n{body}"
    );
    assert!(
        old_value_rooted_across_step(&body),
        "the postfix result must be stored to a root before js_numeric_step and reloaded after it:\n{body}"
    );
}

#[test]
fn prefix_and_discarded_updates_keep_no_old_value_root() {
    for (prefix, discarded) in [(true, false), (false, true)] {
        let body = probe_ir(prefix, discarded);
        assert!(
            !old_value_rooted_across_step(&body),
            "prefix={prefix} discarded={discarded}: the old value is not the result:\n{body}"
        );
    }
}
