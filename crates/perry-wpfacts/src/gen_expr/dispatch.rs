//! Constraint generation, part 2: expressions.
//!
//! `expr` returns the node holding the expression's value. `expr_inner`
//! routes each variant group to the module that models it and every other
//! variant to `expr_rest` (`gen_rest.rs`), whose match has no wildcard arm:
//! every HIR variant is either modeled, grouped as a primitive-only operation
//! (`prim_op`), or fails closed (`fail_closed`: operands escape to ⊤, the
//! result is ⊤). A new HIR variant is therefore a compile error, never a
//! silent hole (design 3.5).

use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// Every node an expression makes belongs to the function walking it.
    pub(crate) fn expr(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let prev = std::mem::replace(&mut self.m.cur_fn, fx.f);
        let zs_ok = std::mem::take(&mut self.zs_ok);
        // R-B1-CONV: only the operand itself is converted; every nested
        // `expr` takes the flag again, so no wrapper passes it on.
        let conv = std::mem::take(&mut self.conv_operand);
        self.conv_here = conv
            && matches!(
                e,
                Expr::IndexGet { .. } | Expr::Uint8ArrayGet { .. } | Expr::BufferIndexGet { .. }
            );
        self.conv_wrap = conv
            && matches!(
                e,
                Expr::Sequence(..) | Expr::Conditional { .. } | Expr::Logical { .. }
            );
        let seq = self.expr_seq;
        self.expr_seq += 1;
        let member_ops = self.member_ops.len();
        let pos0 = match self.m.stop_top.as_mut() {
            Some(s) => {
                let p0 = (s.gen_pos, s.gen_kind);
                s.gen_kind = crate::topstop::expr_kind(e);
                if let Some(k) = crate::topstop::unlocated_kind(e) {
                    *s.self_gap.entry(k).or_default() += 1;
                    if std::env::var("PERRY_HIRPOS_SAMPLE").is_ok_and(|v| v == k) {
                        let d = format!("{e:?}");
                        let path = s.paths.get(fx.module as usize).map_or("", |p| p.as_str());
                        eprintln!(
                            "HPSAMPLE {k} m{} {path} near {} {}",
                            fx.module,
                            s.gen_pos.1,
                            &d[..d.len().min(600)]
                        );
                    }
                }
                if let Some(o) = crate::topstop::expr_offset(e) {
                    s.gen_pos = (fx.module, o);
                }
                Some(p0)
            }
            None => None,
        };
        self.webs_note_expr(fx.module, e);
        // DECISIONS 217: every store site `e` itself makes is checked by the
        // program when `e` is a [[Set]] with a non-literal key
        // (`perry_hir::proto_key`, the definition codegen uses); a nested
        // expression takes its own answer and gives this one back.
        let set_checked = std::mem::replace(
            &mut self.set_checked,
            perry_hir::proto_key::checked_set_key(e).is_some(),
        );
        let conv_read = self.conv_here;
        let tail =
            !self.tail_exprs.is_empty() && self.tail_exprs.remove(&(e as *const Expr as usize));
        let term =
            !self.tail_args.is_empty() && self.tail_args.remove(&(e as *const Expr as usize));
        let own_at = self.tail_own.len();
        let c0 = self.m.calls.len();
        let n = self.expr_inner(fx, e);
        // Rule R-ELEM-GUARD (`gen/narrow.rs`): a guarded element read of a
        // rest array.
        let n = match conv_read {
            true => n,
            false => self.elem_read(fx, e, n),
        };
        let n = match tail {
            true => self.tail_value(fx, e, n, c0),
            false => n,
        };
        if term {
            self.tail_term(own_at, n);
        }
        // Rule R-FORIN-SELF: an argument `X[k]`.
        if self.forin_self.is_some() {
            self.forin_self_arg(e, n);
        }
        // Rule R-CELL-GUARD (`gen/narrow.rs`): an interleaving point ends
        // the live cell narrowings.
        self.cell_step(e);
        self.set_checked = set_checked;
        self.conv_here = false;
        self.conv_wrap = false;
        if let (Some(p0), Some(s)) = (pos0, self.m.stop_top.as_mut()) {
            (s.gen_pos, s.gen_kind) = p0;
        }
        self.member_op_class(fx.module, e, member_ops);
        // A namespace pair's argument (`namespace_pair`): the pair is built
        // from one argument list (perry-hir `try_patched_builtin_call`), so
        // the intrinsic arm holds each argument once, as subtrees that do not
        // nest (each is evaluated once, ECMA-262 13.3.8.1). A structural
        // match found while this expression was walked (at or after `seq`)
        // lies inside it: when this expression is itself an argument, that
        // match is part of it, not another argument (`Math.max(h(f()), f())`:
        // the inner `f()` is not the second argument), so it is dropped and
        // the argument it took is matched again by what follows.
        if let Some(pa) = self.pair_args.as_mut()
            && let Some(i) = pa
                .iter()
                .position(|(a, s)| s.is_none() && perry_hir::stable_hash::same_expr_structure(a, e))
        {
            for (_, s) in pa.iter_mut() {
                if s.is_some_and(|(_, q)| q >= seq) {
                    *s = None;
                }
            }
            pa[i].1 = Some((n, seq));
        }
        self.zs_mark(n, zs_ok);
        self.note_element_value(fx, e, n);
        // A converted element read (R-B1-CONV) holds what the conversion
        // sees, not the value: no claim, for no read that shares its site
        // either (`a[i][j]` is two element reads at one position).
        if self.verify_values
            && let Some((offset, key)) = e.value_site()
        {
            // The `next` a for-of keeps (`Cons::IterNext`) is in its node
            // only where a program function is it: a builtin iterator is
            // stepped by `Gen::iterate`.
            let next_method = matches!(e, Expr::NativeMethodCall { module, method, .. }
                    if module == "__perry_runtime" && method == "iteratorNextMethod");
            let value = (!conv_read && !next_method).then_some(n);
            self.value_sites.push((fx.module, offset, key, value));
        }
        if self.diagnostic.is_some() {
            self.diagnostic_expr(fx, e, n);
        }
        self.m.cur_fn = prev;
        n
    }

    fn expr_inner(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        match e {
            Expr::Undefined => self.prim_node(prim::UNDEF),
            Expr::Null => self.prim_node(prim::NULL),
            Expr::Bool(true) => self.prim_node(prim::TRUE),
            Expr::Bool(false) => self.prim_node(prim::FALSE),
            Expr::Number(v) => self.num_literal(*v),
            Expr::Integer(v) => self.num_literal(*v as f64),
            Expr::BigInt(_) => self.prim_node(prim::BIGINT),
            Expr::String(s) => self.str_literal(s),
            Expr::WtfString(_) => self.prim_node(prim::STR),
            Expr::I18nString { params, .. } => {
                let ops: Vec<&Expr> = params.iter().map(|(_, e)| e.as_ref()).collect();
                self.prim_op(fx, &ops, prim::STR, "i18n param", Protocol::ToPrimitive)
            }
            Expr::LocalGet(..)
            | Expr::LocalSet(..)
            | Expr::ScopedTemp { .. }
            | Expr::GlobalGet(..)
            | Expr::GlobalSet(..)
            | Expr::WithGet { .. }
            | Expr::WithSet { .. } => self.expr_binding(fx, e),
            Expr::Update { .. }
            | Expr::Binary { .. }
            | Expr::Unary { .. }
            | Expr::TypeOf(..)
            | Expr::Void(..) => self.expr_arithmetic(fx, e),
            Expr::Compare { .. } | Expr::InstanceOf { .. } | Expr::In { .. } => {
                self.expr_relational(fx, e)
            }
            Expr::Logical { .. }
            | Expr::Conditional { .. }
            | Expr::Sequence(..)
            | Expr::Await(..)
            | Expr::Yield { .. } => self.expr_control(fx, e),

            Expr::PropertyGet { .. } | Expr::PropertySet { .. } | Expr::PropertyUpdate { .. } => {
                self.expr_named_property(fx, e)
            }
            Expr::PutValueSet { .. } => self.expr_put_value(fx, e),
            Expr::BufferLength(..)
            | Expr::Uint8ArrayLength(..)
            | Expr::IndexGet { .. }
            | Expr::RegionOut { .. }
            | Expr::Uint8ArrayGet { .. }
            | Expr::BufferIndexGet { .. }
            | Expr::IndexSet { .. }
            | Expr::Uint8ArraySet { .. }
            | Expr::BufferIndexSet { .. }
            | Expr::IndexUpdate { .. } => self.expr_element(fx, e),
            Expr::Delete(..) => self.expr_delete(fx, e),

            Expr::Object(..)
            | Expr::EnumImage { .. }
            | Expr::ObjectSpread { .. }
            | Expr::ObjectAssign { .. }
            | Expr::ObjectRest { .. }
            | Expr::Array(..)
            | Expr::ArraySpread(..) => self.expr_literal(fx, e),

            Expr::Call { .. }
            | Expr::RegionCall { .. }
            | Expr::CallSpread { .. }
            | Expr::FuncRef(..)
            | Expr::ExternFuncRef { .. }
            | Expr::Closure { .. } => self.expr_call(fx, e),

            Expr::New { .. }
            | Expr::LiteralChunks(..)
            | Expr::LiteralChunkObject
            | Expr::LiteralSlotInit { .. }
            | Expr::NewDynamic { .. }
            | Expr::NewDynamicSpread { .. }
            | Expr::NewTarget => self.expr_construct(fx, e),
            Expr::ClassRef(..)
            | Expr::EnumMember { .. }
            | Expr::StaticFieldGet { .. }
            | Expr::StaticFieldSet { .. }
            | Expr::ClassStaticSymbolSet { .. }
            | Expr::RegisterClassStaticSymbol { .. }
            | Expr::StaticMethodCall { .. } => self.expr_class_static(fx, e),
            Expr::RegisterClassParentDynamic { .. }
            | Expr::RegisterClassCaptures { .. }
            | Expr::RefreshClassExprCaptures { .. }
            | Expr::ClassEnvGet { .. }
            | Expr::ClassEnvSet { .. }
            | Expr::ClassEnvStamp { .. }
            | Expr::ClassEnvCurrent { .. }
            | Expr::ClassCaptureValue { .. }
            | Expr::RegisterClassComputedMethod { .. }
            | Expr::RegisterClassComputedAccessor { .. } => self.expr_class_registration(fx, e),
            Expr::ClassExprFresh { .. } | Expr::ClassIsFirstEvaluation { .. } => {
                self.expr_class_expr(fx, e)
            }
            Expr::SetFunctionPrototype { .. }
            | Expr::RegisterPrototypeMethod { .. }
            | Expr::RegisterFunctionPrototypeMethod { .. }
            | Expr::GetFunctionPrototypeMethod { .. } => self.expr_function_proto(fx, e),
            Expr::This
            | Expr::ModuleTopThis
            | Expr::SuperCall(..)
            | Expr::SuperCallSpread(..)
            | Expr::SuperMethodCall { .. }
            | Expr::SuperMethodCallSpread { .. }
            | Expr::SuperPropertyGet { .. }
            | Expr::SuperPropertySet { .. } => self.expr_this_super(fx, e),

            // ----------------------------------------------- the rest
            _ => self.expr_rest(fx, e),
        }
    }
}
