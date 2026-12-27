//! `list.push(await f())` reads `list.push` before the argument, so a null
//! `list` throws before `f` runs (13.3.6.1). A call lowered to a typed operation
//! reads its receiver with the arguments; this states the read ahead of it.
//! An ordinary call needs nothing here: `perry_transform::suspension_order`
//! orders its member read.

use super::super::expr_assign::suspends;
use super::*;

pub(super) fn read_before_arguments(
    ctx: &mut LoweringContext,
    call: &ast::CallExpr,
    mut lowered: Expr,
) -> Result<Expr> {
    let ast::Callee::Expr(callee) = &call.callee else {
        return Ok(lowered);
    };
    let ast::Expr::Member(member) = unwrap_call_callee_ts_wrappers(callee) else {
        return Ok(lowered);
    };
    let Some(name) = static_call_prop_name(&member.prop) else {
        return Ok(lowered);
    };
    if matches!(lowered, Expr::Call { .. } | Expr::CallSpread { .. }) || !suspends(&call.args) {
        return Ok(lowered);
    }
    // The read of `name` throws for null and for undefined, with its own text.
    let read = |receiver: Expr| Expr::Conditional {
        byte_offset: 0,
        condition: Box::new(Expr::Compare {
            byte_offset: 0,
            op: CompareOp::LooseEq,
            left: Box::new(receiver.clone()),
            right: Box::new(Expr::Null),
        }),
        then_expr: Box::new(Expr::PropertyGet {
            object: Box::new(receiver),
            property: name.to_string(),
            byte_offset: member.span.lo.0,
            byte_end: 0,
        }),
        else_expr: Box::new(Expr::Undefined),
    };
    if let ast::Expr::Ident(_) = unwrap_call_callee_ts_wrappers(&member.obj) {
        let receiver = lower_expr(ctx, &member.obj)?;
        let mut is_operand = matches!(receiver, Expr::LocalGet(_));
        crate::walker::walk_expr_children(&lowered, &mut |operand| {
            is_operand |= crate::stable_hash::same_expr_structure(operand, &receiver);
        });
        return Ok(match is_operand {
            true => Expr::Sequence(vec![read(receiver), lowered]),
            false => lowered,
        });
    }
    // An array operation on any other receiver holds it as `object`.
    match &mut lowered {
        Expr::NativeMethodCall {
            module,
            object: Some(object),
            ..
        } if module == "array" => {
            let id = ctx.fresh_local();
            let value = std::mem::replace(object.as_mut(), Expr::LocalGet(id));
            Ok(Expr::ScopedTemp {
                id,
                value: Box::new(value),
                body: Box::new(Expr::Sequence(vec![read(Expr::LocalGet(id)), lowered])),
            })
        }
        _ => Ok(lowered),
    }
}

#[cfg(test)]
mod tests {
    /// The HIR of `f`, whose body is `body`.
    fn hir(body: &str) -> String {
        let source =
            format!("async function f(list: number[], map: Map<number, any>, g: any) {{ {body} }}");
        let module = perry_parser::parse_typescript(&source, "t.ts").expect("parse");
        let module = crate::lower_module(&module, "t", "t.ts").expect("lower");
        format!("{:?}", module.functions[0].body)
    }

    #[test]
    fn a_typed_receiver_is_read_before_an_argument_that_suspends() {
        for call in ["list.push(await g())", "map.set(1, await g())"] {
            assert!(hir(call).contains("Sequence([Conditional"), "{call}");
        }
        for call in ["list.push(g())", "map.set(1, async () => await g())"] {
            assert!(!hir(call).contains("Sequence"), "{call}");
        }
        assert!(!hir("Math.max(1, await g())").contains("Sequence"));
    }
}
