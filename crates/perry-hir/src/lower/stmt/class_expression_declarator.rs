//! Shared lowering of a direct class-expression variable declarator.
//!
//! Export syntax changes the visibility of the binding, not NamedEvaluation
//! or the class identity used by forward references to that binding.

use super::*;

pub(crate) fn lower_class_expression_declarator(
    ctx: &mut LoweringContext,
    module: &mut Module,
    decl: &ast::VarDeclarator,
    mutable: bool,
    is_var: bool,
) -> Result<bool> {
    let (ast::Pat::Ident(ident), Some(init)) = (&decl.name, &decl.init) else {
        return Ok(false);
    };
    let mut inner_expr = init.as_ref();
    loop {
        inner_expr = match inner_expr {
            ast::Expr::Paren(p) => &p.expr,
            ast::Expr::TsAs(a) => &a.expr,
            ast::Expr::TsNonNull(n) => &n.expr,
            ast::Expr::TsTypeAssertion(a) => &a.expr,
            _ => break,
        };
    }
    let ast::Expr::Class(class_expr) = inner_expr else {
        return Ok(false);
    };
    let bind_name = ident.id.sym.to_string();
    // A registry collision and a binding that holds other values too use the
    // general expression path, which assigns a distinct template key and
    // preserves the evaluated binding value.
    if ctx.lookup_class(&bind_name).is_some()
        || ctx
            .assigned_bindings
            .rebound_class_exprs
            .contains(&class_expr.class.span.lo.0)
    {
        return Ok(false);
    }
    let own_name = class_expr.ident.as_ref().map(|i| i.sym.to_string());
    // A NAMED class expression's `.name` is its own name (`Named` in
    // `const B = class Named {}`), not the binding's; an anonymous one takes
    // the binding's (NamedEvaluation).
    let display_name = own_name.clone().filter(|name| *name != bind_name);
    lower_class_value_binding(
        ctx,
        module,
        &class_expr.class,
        own_name,
        display_name,
        ClassBinding {
            name: &bind_name,
            mutable,
            is_var,
        },
    )?;
    Ok(true)
}

/// The variable that a class expression initializes.
#[derive(Clone, Copy)]
pub(super) struct ClassBinding<'a> {
    pub(super) name: &'a str,
    pub(super) mutable: bool,
    pub(super) is_var: bool,
}

/// One evaluation of `class` at module top (ClassDefinitionEvaluation,
/// 15.7.14) whose value initializes `binding`. The class is
/// registered under the binding's name, so `new BindName(..)` and `instanceof`
/// resolve statically; `display_name` is its `.name` when that differs.
/// `own_name` is the class's inner binding, visible only inside its body.
pub(super) fn lower_class_value_binding(
    ctx: &mut LoweringContext,
    module: &mut Module,
    class: &ast::Class,
    own_name: Option<String>,
    display_name: Option<String>,
    binding: ClassBinding<'_>,
) -> Result<()> {
    let ClassBinding {
        name: bind_name,
        mutable,
        is_var,
    } = binding;
    if own_name.as_deref().is_some_and(|name| name != bind_name) {
        // Allocate the class id under the outer binding, so that
        // `lower_class_from_ast` picks up the same id. The inner name is not
        // registered: it would leak out of the class body.
        let class_id = ctx.fresh_class(bind_name);
        ctx.register_class(bind_name.to_string(), class_id);
    }
    // Resolves the inner name inside the body, and guards assignments to it.
    ctx.pending_class_inner_name = own_name;
    let lowered_class = crate::lower_decl::lower_class_from_ast(ctx, class, bind_name, false)?;
    if let Some(display_name) = display_name {
        ctx.class_display_names
            .insert(lowered_class.id, display_name);
    }
    // The marker of a class declaration (`class_tdz`): it checks the reads that
    // name the class, not the binding (`new BindName(..)`). A `var` has no dead
    // zone.
    let class_offset = class.span.lo.0;
    if !is_var {
        push_class_start(ctx, module, &lowered_class, class_offset);
    }
    // The heritage is evaluated first. A parent that is a runtime value (an
    // unknown class, a lexical value binding) is registered here, where its
    // expression resolves.
    if let Some(parent_expr) = lowered_class.extends_expr.clone() {
        module
            .init
            .push(Stmt::Expr(Expr::RegisterClassParentDynamic {
                class_name: bind_name.to_string(),
                parent_expr,
            }));
    }
    // Then every computed member name, methods and fields in one source order;
    // then the static fields and blocks, in source order.
    let (computed_name_evaluations, _) = crate::lower_decl::prepare_ordered_class_computed_names(
        &class.body,
        &lowered_class,
        bind_name,
    );
    module
        .init
        .extend(computed_name_evaluations.into_iter().map(Stmt::Expr));
    module.init.extend(
        crate::lower_decl::build_interleaved_static_init_stmts_after_computed_names(
            &class.body,
            bind_name,
            &lowered_class.static_fields,
            &lowered_class.static_methods,
        ),
    );
    // Register the alias so `new X()` -> `new X()` (a no-op lookup that marks
    // the binding as a class).
    ctx.class_expr_aliases
        .insert(bind_name.to_string(), bind_name.to_string());
    emit_class_expression_value_binding(ctx, module, bind_name, mutable, is_var);
    if !is_var {
        push_class_binding(ctx, module, &lowered_class, class_offset);
    }
    push_class_dedup(module, lowered_class);
    Ok(())
}
