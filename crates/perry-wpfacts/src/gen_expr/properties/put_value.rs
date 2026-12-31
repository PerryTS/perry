//! PutValue of a computed reference (`o[k] = v` with a receiver).

use crate::r#gen::{Fx, Gen, ReadSite};
use crate::gen_expr::properties::stores::PhasedOwner;
use crate::gen_expr::properties::stores::StoreParts;
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// `Expr::PutValueSet`: ACCSITE1 store sites, for-in and constant keys.
    pub(in crate::gen_expr) fn expr_put_value(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            } => {
                let t = self.expr(fx, target);
                let k = self.key_expr(fx, key, true);
                self.convert_to_property_key(k);
                if let (
                    Expr::Array(v, _),
                    Expr::String(_),
                    Expr::PutValueSet { element_offset, .. },
                ) = (value.as_ref(), key.as_ref(), e)
                    && *element_offset != 0
                    && v.is_empty()
                {
                    self.direct_arr = Some(crate::records::ArrBirth::Store(mi, *element_offset));
                }
                // R-FNPROTO-NOENUM (b): `X[k] = v` in `for (k in X)`,
                // target and receiver both the never-written local the
                // loop enumerates and `k` its key as yielded (ENUM1): the
                // object stored into is the enumerated object itself.
                let paired = self.enum_delete_subject(fx.module, target, key)
                    && self.enum_delete_subject(fx.module, receiver, key);
                // Rule R-FORIN-SELF: `X[k] = f(.., X[k], ..)`.
                let form = match paired {
                    true => self.forin_self_form(fx, target, key, value),
                    false => None,
                };
                let outer = std::mem::replace(&mut self.forin_self, form);
                let v = self.expr_zs(fx, value);
                let form = std::mem::replace(&mut self.forin_self, outer);
                self.direct_arr = None;
                let rv = self.expr(fx, receiver);
                // ACCSITE1 P1: a named store `o.k = v` (13.15.2 PutValue,
                // 10.1.9 [[Set]]) is a site at the member's offset.
                if let (
                    Expr::String(s),
                    Expr::PutValueSet {
                        element_offset,
                        strict,
                        ..
                    },
                ) = (key.as_ref(), e)
                    && *element_offset != 0
                    && !s.starts_with('#')
                {
                    let a = self.m.atom(s);
                    let uint_value = match value.as_ref() {
                        Expr::Integer(n) => (0..=u32::MAX as i64).contains(n),
                        Expr::Number(n) => n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(n),
                        _ => false,
                    };
                    self.store_sites.push(ReadSite {
                        global_get: false,
                        module: mi,
                        byte_offset: *element_offset,
                        key: a,
                        recv: rv,
                        is_call: false,
                        value_call: false,
                        func: fx.f,
                        access: crate::derive::Access::Set {
                            strict: *strict,
                            uint_value,
                        },
                    });
                }
                let owner = self.phase_owner(fx, e, target);
                // R-RUN-OWN: the store may reach either object.
                let run_own = match self.run_own(fx, target) {
                    own if own == self.run_own(fx, receiver) => own,
                    _ => RunOwn::No,
                };
                // Rule R-IDX-SELF: `a[i] = f(a[i])`.
                let idx_self = self.idx_self_form(fx, target, receiver, key, value, v);
                if let Some(kp) = self.for_in_key_of(fx.module, key) {
                    // A for-in run's key decides the stored key (FVA 4.3b).
                    let mut subj = self.enum_key_subject(fx, key);
                    let named = self.same_key_proto_src(fx, key, value);
                    let copy = self.same_key_copy(fx, key, value, named, &mut subj);
                    let paired = paired && copy.is_none();
                    for (o, what) in [(t, "putvalue"), (rv, "putvalue-receiver")] {
                        let site = self.store_site(fx.module, fx.f, what.into(), owner, false);
                        if paired {
                            self.m.enum_self_sites.insert(site);
                        }
                        if let Some((nm, _)) = named {
                            self.m.stores[site as usize].proto_named = true;
                            let ps = self.store_site(
                                fx.module,
                                fx.f,
                                format!("{what}-proto"),
                                owner,
                                false,
                            );
                            self.m.stores[ps as usize].proto_of = Some(site);
                            self.mark_fn_phase(fx, e, target, ps);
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
                        self.mark_fn_phase(fx, e, target, site);
                        let store = Cons::StoreKeyed {
                            o,
                            src: v,
                            site,
                            subj,
                            region: self.region(),
                            copy: copy.into(),
                        };
                        if !self.forin_self_store(kp, &form, store) {
                            self.m.cons(kp, store);
                        }
                    }
                } else if let Some(ks) = self.const_key_set(fx.module, key) {
                    // One of a few constant keys: a named store under each.
                    for s in ks {
                        let key = Key::Named(self.m.atom(&s));
                        for (o, what) in [(t, "putvalue"), (rv, "putvalue-receiver")] {
                            self.store_phased(
                                fx,
                                e,
                                target,
                                StoreParts {
                                    recv: o,
                                    key,
                                    src: v,
                                    desc: what.into(),
                                },
                                PhasedOwner {
                                    owner,
                                    key_value: Some(k),
                                    run_own,
                                },
                            );
                        }
                    }
                } else {
                    // A key built from literal parts writes only names
                    // matching them (`Model::key_shape`).
                    let (key, widen) = match self.key_of(fx.module, key) {
                        Key::Any(_) => {
                            let (s, w) = self.store_key_shape(fx.module, key);
                            (Key::Any(s), w)
                        }
                        k => (k, None),
                    };
                    // A receiver other than the target gets the own data store.
                    for (o, what) in [(t, "putvalue"), (rv, "putvalue-receiver")] {
                        let site = self.store_site(fx.module, fx.f, what.into(), owner, false);
                        self.mark_fn_phase(fx, e, target, site);
                        self.m.stores[site as usize].key_value = Some(k);
                        self.m.stores[site as usize].run_own = run_own;
                        if idx_self {
                            self.m.idx_self.sites.insert(site);
                        }
                        self.in_bounds_site(fx, e, o, key, site);
                        match key {
                            Key::Named(_) => self.m.cons(
                                o,
                                Cons::Store {
                                    key,
                                    src: v,
                                    site,
                                    region: self.region(),
                                },
                            ),
                            // The key's values decide: an index or any key.
                            Key::Any(shape) => self.m.cons(
                                k,
                                Cons::StoreIndexed {
                                    o,
                                    src: v,
                                    site,
                                    shape,
                                    region: self.region(),
                                },
                            ),
                        }
                        // Rule SF-PAIR: what a replaced `Symbol.for`
                        // returns stores under any key.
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
                    }
                }
                // Observing a key must not intern atoms or add solver work.
                let atom = match key.as_ref() {
                    Expr::String(s) => self.m.atom_index.get(s).copied(),
                    Expr::WellKnownSymbol(name) => self
                        .m
                        .atom_index
                        .get(&format!("{}{name}", crate::builtins::WK_PREFIX))
                        .copied(),
                    _ => None,
                };
                let element_key = atom.map_or(Key::any(), Key::Named);
                let idx = self.for_in_key_of(fx.module, key).unwrap_or(k);
                self.element_site(fx, e, rv, idx, element_key, crate::derive::ElementOp::Write);
                v
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_put_value"
            ),
        }
    }
}
