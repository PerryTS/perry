//! Element reads, stores and updates (`o[k]`, typed arrays and buffers).

use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    pub(crate) fn element_site(
        &mut self,
        fx: &Fx,
        expr: &Expr,
        recv: NodeId,
        idx: NodeId,
        key: Key,
        op: crate::derive::ElementOp,
    ) {
        let byte_offset = match expr {
            Expr::IndexGet { element_offset, .. }
            | Expr::IndexSet { element_offset, .. }
            | Expr::IndexUpdate { element_offset, .. }
            | Expr::PutValueSet { element_offset, .. }
            | Expr::Uint8ArrayGet { element_offset, .. }
            | Expr::BufferIndexGet { element_offset, .. }
            | Expr::Uint8ArraySet { element_offset, .. }
            | Expr::BufferIndexSet { element_offset, .. } => *element_offset,
            _ => 0,
        };
        let site = crate::r#gen::ElementSite {
            module: fx.module,
            byte_offset,
            op,
            recv,
            idx,
            key,
        };
        #[cfg(test)]
        self.m.packet_observe(
            site.byte_offset,
            format!("element {:?}", site.op),
            self.m.key_name(site.key),
            site.recv,
            Some(site.idx),
        );
        self.element_sites.push(site);
    }

    /// Element reads, stores and updates.
    pub(in crate::gen_expr) fn expr_element(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        match e {
            Expr::BufferLength(array) | Expr::Uint8ArrayLength(array) => {
                let o = self.expr(fx, array);
                let key = self.m.atom("length");
                self.load(o, Key::Named(key))
            }
            Expr::IndexGet { object, index, .. }
            | Expr::RegionOut { object, index, .. }
            | Expr::Uint8ArrayGet {
                array: object,
                index,
                ..
            }
            | Expr::BufferIndexGet {
                buffer: object,
                index,
                ..
            } => {
                // R-B1-CONV: the read is an operand of a numeric operator
                // (`Gen::conv_here`), taken before the object is walked.
                let conv = std::mem::take(&mut self.conv_here);
                let o = self.expr(fx, object);
                let o = match (object.as_ref(), index.as_ref()) {
                    // Rule RP2-false: a pattern reads an element of a guarded
                    // record's payload on the array arm only, where the
                    // payload is the array and never the iterator that
                    // GetIterator returned (`Cons::ArrayRecordEntry`).
                    (Expr::LocalGet(p), Expr::NativeMethodCall { module, method, .. })
                        if module == "__perry_runtime"
                            && method == "arrayRecordIndex"
                            && self.record_locals.contains(&(fx.module, *p)) =>
                    {
                        let array = self.tmp("record-array");
                        self.m.cons(o, Cons::ArrayRecordEntry { dst: array });
                        array
                    }
                    _ => o,
                };
                let i = self.index_key_node(fx, index);
                self.m.nodes[i as usize].set_int_use(true);
                self.to_property_key(i);
                let key = self.read_key(fx.module, index);
                let idx = self.for_in_key_of(fx.module, index).unwrap_or(i);
                // A split region's output read is no site of any kind.
                if !matches!(e, Expr::RegionOut { .. }) {
                    self.element_site(fx, e, o, idx, key, crate::derive::ElementOp::Read);
                }
                // A for-of walk's element (`Gen::for_of_walks`): the counter
                // is below the length, so the read is what the iteration of
                // the array yields (a hole's `undefined` included), as the
                // IteratorRecord loop's element is, and never the past-the-end
                // `undefined` of an arbitrary index.
                let walk = match (object.as_ref(), index.as_ref()) {
                    (Expr::LocalGet(a), Expr::LocalGet(k)) => {
                        self.for_of_walks.contains(&(fx.module, *a, *k))
                    }
                    _ => false,
                };
                if walk {
                    return self.iterate(o);
                }
                match key {
                    Key::Named(a) => self.load(o, Key::Named(a)),
                    Key::Any(_) => {
                        let dst = self.tmp("idxload");
                        // A for-in run's key is its key parameter (FVA 4.3b).
                        let idx = self.for_in_key_of(fx.module, index).unwrap_or(i);
                        let shape = self.key_shape(fx.module, index);
                        let enumerable = self.enum_read(fx.module, object, index);
                        // F-A: once the body may change the path, the
                        // ordinary read too (`Gen::path_watch`).
                        if let Some(g) = self.enum_gate(fx.module, object, index) {
                            self.m.cons(
                                g,
                                Cons::IdxLoad {
                                    idx,
                                    dst,
                                    shape,
                                    enumerable: false,
                                    kept: false,
                                    conv,
                                    region: self.region(),
                                },
                            );
                        }
                        match self.own_reads.remove(&(e as *const Expr as usize)) {
                            // Behind an own-property test (`gen/own_guard.rs`).
                            Some(bad) => {
                                self.m.cons(
                                    o,
                                    Cons::IdxOwnLoad {
                                        idx,
                                        dst,
                                        shape,
                                        enumerable,
                                        region: self.region(),
                                    },
                                );
                                self.m.cons(
                                    bad,
                                    Cons::OwnGate {
                                        obj: o,
                                        idx,
                                        dst,
                                        shape,
                                        enumerable,
                                        region: self.region(),
                                    },
                                );
                            }
                            // After a store of the same object and key
                            // (`gen/own_store.rs`).
                            None if self.own_store_reads.contains(&(e as *const Expr as usize)) => {
                                self.m.cons(
                                    o,
                                    Cons::IdxOwnLoad {
                                        idx,
                                        dst,
                                        shape,
                                        enumerable,
                                        region: self.region(),
                                    },
                                )
                            }
                            None => {
                                let kept = self.in_bounds_read(fx, object, index, o, idx);
                                let c = Cons::IdxLoad {
                                    idx,
                                    dst,
                                    shape,
                                    enumerable,
                                    kept,
                                    conv,
                                    region: self.region(),
                                };
                                self.m.cons(o, c)
                            }
                        }
                        dst
                    }
                }
            }
            Expr::IndexSet {
                object,
                index,
                value,
                ..
            }
            | Expr::Uint8ArraySet {
                array: object,
                index,
                value,
                ..
            }
            | Expr::BufferIndexSet {
                buffer: object,
                index,
                value,
                ..
            } => {
                let o = self.expr(fx, object);
                let i = self.index_key_node(fx, index);
                self.m.nodes[i as usize].set_int_use(true);
                self.to_property_key(i);
                let v = self.expr_zs(fx, value);
                if let Some(kp) = self.for_in_key_of(fx.module, index) {
                    // A for-in run's key decides the stored key (FVA 4.3b);
                    // rooted as any element store (DECISIONS 149b).
                    let site = self.store_site(fx.module, fx.f, "[]=".into(), None, false);
                    let named = self.same_key_proto_src(fx, index, value);
                    if let Some((nm, _)) = named {
                        self.m.stores[site as usize].proto_named = true;
                        let ps = self.store_site(fx.module, fx.f, "[]=-proto".into(), None, false);
                        self.m.stores[ps as usize].proto_of = Some(site);
                        let key = Key::Named(self.m.atom("__proto__"));
                        self.m.cons(
                            o,
                            Cons::Store {
                                key,
                                src: nm,
                                site: ps,
                                region: self.region(),
                            },
                        );
                    }
                    let mut subj = self.enum_key_subject(fx, index);
                    let copy = self.same_key_copy(fx, index, value, named, &mut subj);
                    // R-FNPROTO-NOENUM (b): `X[k] = v` in `for (k in X)`,
                    // `X` the never-written local the loop enumerates and
                    // `k` its key as yielded (ENUM1): the receiver is the
                    // enumerated object itself.
                    if copy.is_none() && self.enum_delete_subject(fx.module, object, index) {
                        self.m.enum_self_sites.insert(site);
                    }
                    self.m.cons(
                        kp,
                        Cons::StoreKeyed {
                            o,
                            src: v,
                            site,
                            subj,
                            region: self.region(),
                            copy: copy.into(),
                        },
                    );
                } else if let Some(ks) = self.const_key_set(fx.module, index) {
                    // One of a few constant keys: a named store under each.
                    for s in ks {
                        let key = Key::Named(self.m.atom(&s));
                        self.store_elem(fx, o, key, i, v, "[]=");
                    }
                } else {
                    // A key built from literal parts writes only names
                    // matching them (`Model::key_shape`).
                    let (key, widen) = match self.key_of(fx.module, index) {
                        Key::Any(_) => {
                            let (s, w) = self.store_key_shape(fx.module, index);
                            (Key::Any(s), w)
                        }
                        k => (k, None),
                    };
                    let site = self.store_elem(fx, o, key, i, v, "[]=");
                    // Rule SF-PAIR: what a replaced `Symbol.for` returns
                    // stores under any key.
                    if let Some(w) = widen {
                        let shape = self.m.key_shape(None);
                        self.m.cons(
                            w,
                            Cons::StoreIndexed {
                                o,
                                src: v,
                                site,
                                shape,
                                region: self.region(),
                            },
                        );
                    }
                    self.in_bounds_site(fx, e, o, key, site);
                }
                let key = match index.as_ref() {
                    Expr::String(s) => Key::Named(self.m.atom_index[s]),
                    _ => Key::any(),
                };
                let idx = self.for_in_key_of(fx.module, index).unwrap_or(i);
                self.element_site(fx, e, o, idx, key, crate::derive::ElementOp::Write);
                v
            }
            Expr::IndexUpdate {
                object, index, op, ..
            } => {
                let o = self.expr(fx, object);
                let i = self.index_key_node(fx, index);
                self.m.nodes[i as usize].set_int_use(true);
                self.to_property_key(i);
                let key = self.key_of(fx.module, index);
                self.element_site(fx, e, o, i, key, crate::derive::ElementOp::Read);
                self.element_site(fx, e, o, i, key, crate::derive::ElementOp::Write);
                // 13.4.2.1 / 13.4.4.1: the old value meets ToNumeric only
                // (rule R-B1-CONV); a computed key reads it as `o[k]` does.
                let cur = match key {
                    Key::Any(shape) => {
                        let dst = self.tmp("idxload");
                        self.m.cons(
                            o,
                            Cons::IdxLoad {
                                idx: i,
                                dst,
                                shape,
                                enumerable: false,
                                kept: false,
                                conv: true,
                                region: self.region(),
                            },
                        );
                        dst
                    }
                    Key::Named(_) => self.load(o, key),
                };
                let r2 = self.m.reason("ToNumeric");
                let ext = self.sync_region();
                self.m.cons(
                    cur,
                    Cons::Implicit {
                        reason: r2,
                        proto: Protocol::ToPrimitive,
                        region: ext,
                    },
                );
                let nv = self.tmp("update-val");
                self.m.cons(
                    cur,
                    Cons::Arith {
                        dst: nv,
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
                self.range_rule(crate::model::RangeOp::Step(step), cur, None, nv);
                self.store_elem(fx, o, key, i, nv, "[]++");
                nv
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_element"
            ),
        }
    }
}
