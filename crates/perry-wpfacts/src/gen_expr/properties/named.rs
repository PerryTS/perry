//! Named property reads, stores and updates (`o.k`).

use crate::r#gen::{Fx, Gen, ReadSite};
use crate::gen_expr::properties::stores::PhasedOwner;
use crate::gen_expr::properties::stores::StoreParts;
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// `E.prototype.K` (`object` is `E.prototype`, `property` is `K`):
    /// `E`'s node, the `E.prototype` read (its read site as any read's) and
    /// `K`'s atom. `None`: another shape.
    fn proto_member(
        &mut self,
        fx: &Fx,
        object: &Expr,
        property: &str,
    ) -> Option<(NodeId, NodeId, Atom)> {
        let Expr::PropertyGet {
            object: inner,
            property: p,
            byte_offset,
            ..
        } = object
        else {
            return None;
        };
        if p != "prototype" || matches!(inner.as_ref(), Expr::PrivateGuard { .. }) {
            return None;
        }
        let mi = fx.module;
        let e = self.expr(fx, inner);
        let pa = self.member_atom(inner, p);
        self.read_sites.push(ReadSite {
            global_get: false,
            access: crate::derive::Access::Read,
            module: mi,
            byte_offset: *byte_offset,
            key: pa,
            recv: e,
            is_call: false,
            value_call: false,
            func: fx.f,
        });
        let o = self.load(e, Key::Named(pa));
        if self.diagnostic.is_some() {
            self.diagnostic_expr(fx, object, o);
        }
        let a = self.member_atom(object, property);
        Some((e, o, a))
    }

    /// `o.k`, `o.k = v` and `o.k++`.
    pub(in crate::gen_expr) fn expr_named_property(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::PropertyGet {
                object,
                property,
                byte_offset,
                ..
            } => {
                // A compound's GetValue is its `UpdateGet` site (the
                // PropertySet arm records it), not a read site of its own.
                let component = self.compound_get.is_some_and(|g| std::ptr::eq(g, e));
                // `E.prototype.K`: the read of `K` runs per value of `E`
                // (`Cons::ProtoKey`), so that a builtin namespace's prototype
                // member is the native it names.
                if let Some((e, o, a)) = self.proto_member(fx, object, property) {
                    if !component {
                        self.read_sites.push(ReadSite {
                            global_get: false,
                            access: crate::derive::Access::Read,
                            module: mi,
                            byte_offset: *byte_offset,
                            key: a,
                            recv: o,
                            is_call: false,
                            value_call: false,
                            func: fx.f,
                        });
                    }
                    let dst = self.tmp("load");
                    self.m.cons(e, Cons::ProtoKey { key: a, dst });
                    return dst;
                }
                let o = self.expr(fx, object);
                let a = self.member_atom(object, property);
                if !component {
                    self.read_sites.push(ReadSite {
                        global_get: false,
                        access: crate::derive::Access::Read,
                        module: mi,
                        byte_offset: *byte_offset,
                        key: a,
                        recv: o,
                        is_call: false,
                        value_call: false,
                        func: fx.f,
                    });
                }
                // A guarded private method read (`this.#m`) is the declaring
                // brand's member, as its call is: the runtime takes it from
                // the class registry, never from the receiver's chain.
                if let Some(callee) = self.private_method_callee(mi, object) {
                    return callee;
                }
                // R-EXPORTS-KEY: a read tied to one `require_x()` whose
                // callback surely stored the key (`exports_key`).
                let tied = self
                    .exports_keys
                    .get(mi as usize)
                    .is_some_and(|x| x.tied(object, property));
                let dst = if tied {
                    self.exports_load(o, Key::Named(a))
                } else {
                    self.private_getter_or_load(mi, object, o, a)
                };
                // S8: on the global sentinel a name the main realm does not
                // declare is [[Get]] on the global object (`loads::tok_load`);
                // in a module a Worker may run, also what the Worker global's
                // own member of that name holds, as the realm declares it
                // (`builtins::worker_global_member`).
                if self.bare_user_global(mi, object, property) && self.m.worker_side_module(mi) {
                    crate::builtins::worker_global_member(&mut self.m, property, dst);
                }
                self.field_reads.push(dst);
                if !component {
                    self.load_sites.push((mi, *byte_offset, a, dst));
                }
                dst
            }
            Expr::PropertySet {
                object,
                property,
                value,
                byte_offset,
                ..
            } => {
                let o = self.expr(fx, object);
                // ACCSITE1 P4: a compound `o.k op= v` (13.15.3): GetValue
                // then PutValue of one reference, one base evaluation: two
                // sites at the member's offset. The GetValue is the value's
                // read of the same key at the same offset (the HIR pair).
                let get = e.compound_get();
                let compound = get.is_some();
                let outer =
                    std::mem::replace(&mut self.compound_get, get.map(|g| g as *const Expr));
                let v = self.expr_zs(fx, value);
                self.compound_get = outer;
                let a = self.member_atom(object, property);
                if compound {
                    for access in [
                        crate::derive::Access::UpdateGet,
                        crate::derive::Access::Set {
                            strict: false,
                            uint_value: false,
                        },
                    ] {
                        self.store_sites.push(ReadSite {
                            global_get: false,
                            module: mi,
                            byte_offset: *byte_offset,
                            key: a,
                            recv: o,
                            is_call: false,
                            value_call: false,
                            func: fx.f,
                            access,
                        });
                    }
                }
                // A private setter is its declaring class's, never one the
                // receiver's chain holds, as a private getter is.
                if self.private_setter_call(mi, object, o, v) {
                    return v;
                }
                let owner = self.phase_owner(fx, e, object);
                self.store_phased(
                    fx,
                    e,
                    object,
                    StoreParts {
                        recv: o,
                        key: Key::Named(a),
                        src: v,
                        desc: format!(".{property}="),
                    },
                    PhasedOwner {
                        owner,
                        key_value: None,
                        run_own: self.run_own(fx, object),
                    },
                );
                v
            }
            Expr::PropertyUpdate {
                object,
                property,
                op,
                ..
            } => {
                let o = self.expr(fx, object);
                let a = self.member_atom(object, property);
                let cur = self.private_getter_or_load(mi, object, o, a);
                self.field_reads.push(cur);
                let r = self.m.reason("ToNumeric");
                let ext = self.sync_region();
                self.m.cons(
                    cur,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: ext,
                    },
                );
                let nv2 = self.tmp("update-val");
                self.m.cons(
                    cur,
                    Cons::Arith {
                        dst: nv2,
                        other: crate::model::NO_NODE,
                    },
                );
                // The interval (and rule INT-OR-NAN) of ToNumeric(cur) ± 1,
                // the hull of the old and the new value (prefix or postfix).
                let step = if *op == perry_hir::BinaryOp::Sub {
                    -1
                } else {
                    1
                };
                self.range_rule(crate::model::RangeOp::Step(step), cur, None, nv2);
                if self.private_setter_call(mi, object, o, nv2) {
                    return nv2;
                }
                let owner = self.phase_owner(fx, e, object);
                self.store_phased(
                    fx,
                    e,
                    object,
                    StoreParts {
                        recv: o,
                        key: Key::Named(a),
                        src: nv2,
                        desc: format!(".{property}++"),
                    },
                    PhasedOwner {
                        owner,
                        key_value: None,
                        run_own: self.run_own(fx, object),
                    },
                );
                nv2
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_named_property"
            ),
        }
    }
}
