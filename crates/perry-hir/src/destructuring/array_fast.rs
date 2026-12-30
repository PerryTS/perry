//! Array binding sources share the compiler-owned IteratorRecord lowering
//! used by for-of. Only the step representation differs after the entry proof.
use super::*;

/// The locals that drive one iterator: the iterator, its `next` method and the
/// flag that says it is exhausted.
#[derive(Clone, Copy)]
pub(crate) struct IteratorLocals {
    pub(crate) iter: LocalId,
    pub(crate) next: LocalId,
    pub(crate) done: LocalId,
}

/// How one array pattern reaches its elements.
pub(crate) enum ArraySource {
    /// Drive the spec iterator protocol on this expression, unguarded: the path for a source
    /// statically known not to be an array.
    Iterator(Box<Expr>),
    /// The source admits the non-iterator arm: [`FastPlan`] carries both the
    /// runtime guard and the fast element source.
    Guarded(Box<FastPlan>),
}

impl ArraySource {
    /// The initializer for the pattern's iterator local.
    pub(crate) fn iter_init(&mut self, iter_id: LocalId) -> Expr {
        match self {
            ArraySource::Iterator(source) => Expr::GetIterator(source.clone()),
            ArraySource::Guarded(plan) => plan.guarded_get_iterator(iter_id),
        }
    }

    pub(crate) fn next_init(&self, iter_id: LocalId, byte_offset: u32) -> Expr {
        match self {
            Self::Iterator(_) => crate::lower::iterator_next_method_call(iter_id, byte_offset),
            Self::Guarded(plan) => plan.next_init(iter_id),
        }
    }

    /// Produce element `idx` into `value_id`. `iter_pull` is the caller's
    /// existing iterator-step sequence, used verbatim on the protocol arm.
    pub(crate) fn pull(
        &self,
        idx: usize,
        _value_id: LocalId,
        mut iter_pull: Vec<Stmt>,
    ) -> Vec<Stmt> {
        match self {
            ArraySource::Iterator(_) => iter_pull,
            ArraySource::Guarded(plan) => {
                for stmt in &mut iter_pull {
                    plan.rewrite_at(stmt, None, true, Some(idx));
                }
                iter_pull
            }
        }
    }

    /// Drain through the same record step used by ordinary bindings. Each
    /// value is pushed, so rest produces dense undefined entries for holes.
    pub(crate) fn rest(
        &self,
        ctx: &mut LoweringContext,
        id: LocalId,
        name: String,
        iterator: IteratorLocals,
        byte_offset: u32,
    ) -> Vec<Stmt> {
        let IteratorLocals { iter, next, done } = iterator;
        if let Self::Iterator(_) = self {
            return vec![Stmt::Let {
                lexical: false,
                byte_offset,
                id,
                name,
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::NativeMethodCall {
                    byte_offset,
                    module: "__perry_runtime".into(),
                    class_name: None,
                    object: None,
                    method: "iteratorRestToArray".into(),
                    args: vec![
                        Expr::LocalGet(iter),
                        Expr::LocalGet(next),
                        Expr::LocalGet(done),
                    ],
                }),
            }];
        }
        let Self::Guarded(plan) = self else {
            unreachable!()
        };
        let ty = Type::Array(Box::new(Type::Any));
        ctx.locals
            .iter_mut()
            .find(|(_, local, _)| *local == id)
            .unwrap()
            .2 = ty.clone();
        let value = ctx.fresh_local();
        let value_name = format!("__iterator_rest_value_{value}");
        ctx.locals.push((value_name.clone(), value, Type::Any));
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset,
                id,
                name,
                ty,
                mutable: true,
                init: Some(Expr::Array(vec![], None)),
            },
            Stmt::Let {
                lexical: false,
                byte_offset,
                id: value,
                name: value_name,
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Undefined),
            },
            Stmt::If {
                condition: Expr::Compare {
                    byte_offset,
                    op: CompareOp::Eq,
                    left: Box::new(Expr::LocalGet(done)),
                    right: Box::new(Expr::Bool(true)),
                },
                then_branch: vec![],
                else_branch: Some(vec![Stmt::While {
                    condition: Expr::Bool(true),
                    body: vec![Stmt::If {
                        condition: plan.step(crate::lower::iterator_step_call(
                            iter,
                            next,
                            value,
                            byte_offset,
                        )),
                        then_branch: vec![Stmt::Break],
                        else_branch: Some(vec![Stmt::Expr(Expr::LocalSet(
                            id,
                            Box::new(Expr::NativeMethodCall {
                                byte_offset,
                                module: "__perry_runtime".into(),
                                class_name: None,
                                object: None,
                                method: "iteratorRestAppend".into(),
                                args: vec![Expr::LocalGet(id), Expr::LocalGet(value)],
                            }),
                        ))]),
                    }],
                }]),
            },
        ]
    }

    pub(crate) fn release(&self, extra: &[LocalId]) -> Vec<Stmt> {
        match self {
            Self::Iterator(_) => Vec::new(),
            Self::Guarded(plan) => plan.release(extra),
        }
    }

    /// Close runs only where an iterator was actually created.
    pub(crate) fn close(&self, mut close: Stmt) -> Stmt {
        match self {
            ArraySource::Iterator(_) => close,
            ArraySource::Guarded(plan) => {
                plan.rewrite(&mut close, None, false);
                close
            }
        }
    }
}

pub(crate) use crate::iterator_record::IteratorRecordPlan as FastPlan;

pub(crate) fn plan_for_literal(
    ctx: &mut LoweringContext,
    elems: &[&ast::Expr],
    out: &mut Vec<Stmt>,
    byte_offset: u32,
) -> Result<FastPlan> {
    let values = elems
        .iter()
        .map(|e| lower_expr(ctx, e))
        .collect::<Result<Vec<_>>>()?;
    Ok(FastPlan::literal(ctx, values, out, byte_offset))
}

pub(crate) fn plan_for_proven_array(
    ctx: &mut LoweringContext,
    source: Expr,
    out: &mut Vec<Stmt>,
    byte_offset: u32,
) -> FastPlan {
    FastPlan::new(ctx, source, out, byte_offset)
}

pub(crate) fn plan_for_unproven_source(
    ctx: &mut LoweringContext,
    source: Expr,
    out: &mut Vec<Stmt>,
    byte_offset: u32,
) -> FastPlan {
    FastPlan::new(ctx, source, out, byte_offset)
}

/// A spread-free array literal's element expressions, or `None` for anything
/// else. Holes are rejected: a hole is a genuinely ABSENT index whose read walks
/// the prototype chain, which substituting `undefined` would not do.
pub(crate) fn spread_free_array_literal(expr: &ast::Expr) -> Option<Vec<&ast::Expr>> {
    let mut expr = expr;
    loop {
        expr = match expr {
            ast::Expr::Paren(inner) => &inner.expr,
            ast::Expr::TsAs(inner) => &inner.expr,
            ast::Expr::TsTypeAssertion(inner) => &inner.expr,
            ast::Expr::TsNonNull(inner) => &inner.expr,
            ast::Expr::TsSatisfies(inner) => &inner.expr,
            _ => break,
        };
    }
    let ast::Expr::Array(arr) = expr else {
        return None;
    };
    let mut out = Vec::with_capacity(arr.elems.len());
    for elem in &arr.elems {
        let elem = elem.as_ref()?;
        if elem.spread.is_some() {
            return None;
        }
        out.push(elem.expr.as_ref());
    }
    Some(out)
}

/// Does `expr`'s static type prove a plain Array? The same predicate the
/// `for…of` desugar uses to decide it may read `.length` / `[i]` directly
/// (`stmt_loops.rs`'s `proven_array`).
pub(crate) fn proven_array(ctx: &LoweringContext, expr: &ast::Expr) -> bool {
    match infer_type_from_expr(expr, ctx) {
        Type::Array(_) => true,
        Type::Generic { base, .. } => base == "Array",
        _ => false,
    }
}

/// #10524: is `expr`'s static type one whose runtime value can still be an
/// Array? Types that provably cannot (a primitive, a `Map`/`Set`/generator
/// instantiation, …) keep the plain protocol: the runtime guard would always
/// decline for them, so the fast arm would be dead code.
pub(crate) fn may_be_array_at_runtime(ctx: &LoweringContext, expr: &ast::Expr) -> bool {
    // Generator declarations are known even when return inference is Any.
    // This is an existing compile-time callee fact, not a runtime name guard.
    if let ast::Expr::Call(call) = expr
        && let ast::Callee::Expr(callee) = &call.callee
        && let ast::Expr::Ident(ident) = callee.as_ref()
        && ctx.generator_func_names.contains(&ident.sym.to_string())
    {
        return false;
    }
    match infer_type_from_expr(expr, ctx) {
        Type::Void
        | Type::Null
        | Type::Boolean
        | Type::Number
        | Type::Int32
        | Type::BigInt
        | Type::String
        | Type::StringLiteral(_)
        | Type::Symbol
        | Type::Never
        | Type::Function(_)
        | Type::Promise(_) => false,
        Type::Generic { base, .. } => base == "Array" || base == "ReadonlyArray",
        _ => true,
    }
}

/// Build the array representation of the shared record when the source can
/// be an Array. GetIterator still runs when its shape proof declines, including
/// empty patterns and invalid non-iterable values.
pub(crate) fn plan_for_source(
    ctx: &mut LoweringContext,
    _elems: &[Option<ast::Pat>],
    source: &ast::Expr,
    byte_offset: u32,
) -> Result<Option<(Vec<Stmt>, FastPlan)>> {
    let mut setup = Vec::new();
    if let Some(literal) = spread_free_array_literal(source) {
        let plan = plan_for_literal(ctx, &literal, &mut setup, byte_offset)?;
        return Ok(Some((setup, plan)));
    }
    if proven_array(ctx, source) {
        let lowered = lower_expr(ctx, source)?;
        let plan = plan_for_proven_array(ctx, lowered, &mut setup, byte_offset);
        return Ok(Some((setup, plan)));
    }
    if may_be_array_at_runtime(ctx, source) {
        let lowered = lower_expr(ctx, source)?;
        let plan = plan_for_unproven_source(ctx, lowered, &mut setup, byte_offset);
        return Ok(Some((setup, plan)));
    }
    Ok(None)
}
