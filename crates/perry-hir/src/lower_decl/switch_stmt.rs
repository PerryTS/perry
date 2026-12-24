//! `switch`, at module level and in functions.

use anyhow::Result;
use swc_ecma_ast as ast;

use super::block::block_fns;
use super::{
    enter_class_rename_scope, enter_forward_class_scope, enter_interface_scope,
    exit_class_rename_scope, exit_forward_class_scope, exit_interface_scope, lower_body_stmt,
    rebind_nested_forward_scope_lets, register_switch_case_tdz_lets,
};
use crate::ir::*;
use crate::lower::{dead_zone, lower_expr, LoweringContext};
use crate::types::Type;

pub(crate) fn lower_switch_stmt(
    ctx: &mut LoweringContext,
    switch_stmt: &ast::SwitchStmt,
    result: &mut Vec<Stmt>,
) -> Result<()> {
    let mut discriminant = lower_expr(ctx, &switch_stmt.discriminant)?;
    let interfaces =
        enter_interface_scope(ctx, switch_stmt.cases.iter().flat_map(|case| &case.cons))?;
    let mut cases = Vec::new();
    let switch_scope_mark = ctx.push_block_scope();
    // Case statement-lists share the switch's block scope without
    // being a `BlockStmt`, so they don't pass through
    // `lower_block_stmt_scoped` — re-bind their pre-registered
    // forward-captured lets here (all cases up front: one scope), and
    // (#9466) disambiguate the `class` declarations they hold for the
    // same reason. Every case shares ONE lexical scope.
    let mut saved_class_renames = Vec::new();
    let mut saved_forward_classes = Vec::new();
    let mut tdz_boxes = Vec::new();
    register_switch_case_tdz_lets(ctx, &switch_stmt.cases);
    for case in &switch_stmt.cases {
        tdz_boxes.extend(rebind_nested_forward_scope_lets(ctx, &case.cons));
        saved_class_renames.extend(enter_class_rename_scope(ctx, &case.cons));
        saved_forward_classes.extend(enter_forward_class_scope(ctx, &case.cons));
    }

    let fns = block_fns::enter(ctx, switch_stmt.cases.iter().flat_map(|case| &case.cons));
    let zone = dead_zone::enter(ctx, dead_zone::case_items(&switch_stmt.cases));
    for case in &switch_stmt.cases {
        let test = case.test.as_ref().map(|e| lower_expr(ctx, e)).transpose()?;

        let mut body = Vec::new();
        for stmt in &case.cons {
            body.extend(lower_body_stmt(ctx, stmt)?);
        }

        cases.push(SwitchCase { test, body });
    }

    dead_zone::leave_switch(ctx, zone, &mut cases);
    let fn_ids = block_fns::leave(ctx, fns);
    let mut lists: Vec<_> = cases.iter_mut().map(|case| &mut case.body).collect();
    let functions = block_fns::take_out(ctx, &fn_ids, &mut lists);
    exit_forward_class_scope(ctx, saved_forward_classes);
    exit_class_rename_scope(ctx, saved_class_renames);
    exit_interface_scope(ctx, interfaces);
    ctx.pop_block_scope(switch_scope_mark);

    if !tdz_boxes.is_empty() || !functions.is_empty() {
        // Evaluate the discriminant before entering the case block.
        // All cases share one environment, including fallthrough.
        let id = ctx.fresh_local();
        result.push(Stmt::Let {
            lexical: false,
            byte_offset: switch_stmt.span.lo.0,
            id,
            name: "__switch_discriminant".into(),
            ty: Type::Any,
            mutable: false,
            init: Some(discriminant),
        });
        if !tdz_boxes.is_empty() {
            result.push(Stmt::PreallocateTdzBoxes(tdz_boxes));
        }
        result.extend(functions);
        discriminant = Expr::LocalGet(id);
    }
    result.push(Stmt::Switch {
        byte_offset: switch_stmt.span.lo.0,
        discriminant,
        cases,
    });
    Ok(())
}
