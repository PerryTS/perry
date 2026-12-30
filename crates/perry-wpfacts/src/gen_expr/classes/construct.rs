//! `new` and the chunked literal births it carries.

use crate::r#gen::{Fx, Gen};
use crate::gen_expr::properties::stores::StoreOwner;
use crate::model::*;
use perry_hir::Expr;

/// `e` evaluates to a value that is never a Number: an object (`new`, an
/// object or array literal), a String, a Boolean, `null` or
/// `undefined`. `Array(x)` of such an `x` is the Array of the one element
/// `x` (ECMA-262 23.1.1.1 step 5: "If len is not a Number", ArrayCreate(0)
/// then CreateDataPropertyOrThrow(array, "0", len), length 1).
fn never_number(e: &Expr) -> bool {
    matches!(
        e,
        Expr::New { .. }
            | Expr::Object(_)
            | Expr::Array(..)
            | Expr::String(_)
            | Expr::Bool(_)
            | Expr::Null
            | Expr::Undefined
    )
}

impl<'a> Gen<'a> {
    /// The captures a `new` passes to its class, where the constructor's
    /// parameters do not take them by position: a class with a capture
    /// environment reads them there (its constructor writes them into it),
    /// and a constructor with a rest parameter (every default derived one)
    /// has them after it. For `new (class { .. })()` that is their only way
    /// in: the class has no declaration that registers its captures.
    fn publish_captures(&mut self, mi: u32, class_name: &str, forwards: &[NodeId]) {
        let ctor = self.mods[mi as usize]
            .classes
            .get(class_name)
            .and_then(|&tm| self.m.tmpls[tm as usize].ctor)
            .map(|f| &self.m.funcs[f as usize]);
        if !ctor.is_some_and(|f| !f.captures.is_empty() || f.rest.is_some()) {
            return;
        }
        for (i, &value) in forwards.iter().enumerate() {
            let slot = self.class_env(mi, class_name, i);
            self.m.edge(value, slot);
        }
    }

    /// `new`, its literal chunks and `new.target`.
    pub(in crate::gen_expr) fn expr_construct(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        match e {
            Expr::New {
                class_name,
                args,
                cap_args_appended,
                ..
            } => {
                // A chunked literal birth: its chunk calls receive the object
                // being born, whose chunked slots they initialize.
                let chunked = args.iter().any(|a| matches!(a, Expr::LiteralChunks(_)));
                if chunked {
                    let x = self.tmp("literal chunk object");
                    self.chunk_objects.push(x);
                }
                // The appended capture forwards are snapshot reads.
                let caps = args.len().saturating_sub(*cap_args_appended as usize);
                let a: Vec<NodeId> = args
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        if i >= caps {
                            self.snapshot_read(fx, e)
                        } else {
                            self.expr_zs(fx, e)
                        }
                    })
                    .collect();
                self.publish_captures(fx.module, class_name, &a[caps..]);
                let x = if chunked {
                    self.chunk_objects.pop()
                } else {
                    None
                };
                self.new_array_elem =
                    class_name == "Array" && args.len() == 1 && never_number(&args[0]);
                let mi = fx.module as usize;
                if self
                    .exports_keys
                    .get(mi)
                    .is_some_and(|x| x.literals.contains(&(e as *const Expr as usize)))
                    && let Some(&tm) = self.mods[mi].classes.get(class_name)
                {
                    self.m.exports_tmpls.insert(tm);
                }
                // R-DV-READONLY: `new DataView(x.buffer, ..)` (`dv_watch`):
                // `new_builtin` takes the read node when the callee is the
                // intrinsic by name.
                self.dv_buf_arg = match args.first() {
                    Some(Expr::PropertyGet {
                        property,
                        byte_offset,
                        ..
                    }) if class_name == "DataView" && property == "buffer" && caps > 0 => {
                        a.first().map(|&n| (n, *byte_offset))
                    }
                    _ => None,
                };
                let born = self.new_named(fx, class_name, a, vec![]);
                self.dv_buf_arg = None;
                self.new_array_elem = false;
                if let Some(x) = x {
                    self.m.edge(born, x);
                }
                born
            }
            // The chunked slots' values reach the object through the chunk
            // functions' `LiteralSlotInit` stores, not through the argument.
            Expr::LiteralChunks(calls) => {
                for c in calls {
                    self.expr(fx, c);
                }
                self.tmp("literal chunk slot")
            }
            Expr::LiteralChunkObject => match self.chunk_objects.last() {
                Some(&x) => x,
                None => self.m.top_val("literal chunk object outside its birth"),
            },
            // A define of a slot of an unpublished literal birth: a birth
            // initializer, like the literal's own positional stores.
            Expr::LiteralSlotInit {
                object, key, value, ..
            } => {
                let o = self.expr(fx, object);
                let v = self.expr(fx, value);
                let a = self.m.atom(key);
                self.store(
                    fx,
                    o,
                    Key::Named(a),
                    v,
                    format!(".{key} (literal chunk)"),
                    StoreOwner {
                        owner: None,
                        birth: true,
                    },
                );
                self.prim_node(prim::UNDEF)
            }
            Expr::NewDynamic {
                callee,
                args,
                byte_offset,
                ..
            } => {
                let c = self.expr(fx, callee);
                self.new_callees_at.push((fx.module, *byte_offset, c));
                let a = self.evaluate_all(fx, args);
                let (call, ret) = self.new_call(ThisArg::Undef, a, vec![]);
                let at = self.callee_gate(fx, c);
                self.m.cons(at, Cons::New { call });
                ret
            }
            Expr::NewDynamicSpread { callee, args, .. } => {
                let c = self.expr(fx, callee);
                self.new_callees_at.push((fx.module, 0, c));
                let (a, s) = self.call_args(fx, args);
                let (call, ret) = self.new_call(ThisArg::Undef, a, s);
                let at = self.callee_gate(fx, c);
                self.m.cons(at, Cons::New { call });
                ret
            }
            Expr::NewTarget => self.new_target_value(fx),
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_construct"
            ),
        }
    }
}
