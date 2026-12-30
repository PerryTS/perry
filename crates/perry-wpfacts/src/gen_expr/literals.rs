//! Object and array literals: one template per literal expression.

use crate::r#gen::{Fx, Gen};
use crate::gen_expr::properties::stores::StoreOwner;
use crate::model::*;
use perry_hir::{ArrayElement, Expr, ObjectPart};

impl<'a> Gen<'a> {
    fn new_lit(&mut self, mi: u32, e: &Expr, keys: &[&str]) -> (TmplId, Tok) {
        // One template per literal expression.
        let at = e as *const Expr as usize;
        if let Some(&tt) = self.lit_births.get(&at) {
            return tt;
        }
        let tt = self.new_lit_tmpl(mi, keys);
        if self
            .exports_keys
            .get(mi as usize)
            .is_some_and(|x| x.literals.contains(&at))
        {
            self.m.exports_tmpls.insert(tt.0);
        }
        self.lit_births.insert(at, tt);
        tt
    }

    pub(crate) fn new_lit_tmpl(&mut self, mi: u32, keys: &[&str]) -> (TmplId, Tok) {
        let site = self.next_site(mi);
        let tm = self.m.tmpls.len() as TmplId;
        self.note_birth_fn(tm);
        let mut atoms = Vec::new();
        for k in keys {
            let a = self.m.atom(k);
            crate::r#gen::push_unique(&mut atoms, a);
        }
        self.m.tmpls.push(Template {
            kind: TmplKind::Lit {
                module: mi,
                site,
                enum_image: false,
            },
            // Per unit the site ordinal counts this unit's literals only, so
            // the unit names the literal (DECISIONS 94: a published plain
            // literal is a layout contract, its display the key).
            display: format!("{}:{{lit#{site}}}", self.mods[mi as usize].path_short(),),
            birth_keys: atoms.clone(),
            definite: atoms,
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: vec![],
            has_computed_members: false,
            named_writes: false,
            field_init: None,
            proto_members: vec![],
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
        (tm, t)
    }

    /// Object, enum and array literals.
    pub(in crate::gen_expr) fn expr_literal(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::Object(props) => {
                let keys: Vec<&str> = props
                    .iter()
                    .map(|(k, _)| k.as_str())
                    .filter(|k| *k != "__proto__")
                    .collect();
                let (tm, t) = self.new_lit(mi, e, &keys);
                let obj = self.tok_node(t);
                for (k, v) in props {
                    let vn = self.expr_zs(fx, v);
                    if k == "__proto__" {
                        // E6 literal form: a proto-carrying literal template.
                        let pn = self.m.proto_node(t);
                        self.m.edge(vn, pn);
                        continue;
                    }
                    let a = self.m.atom(k);
                    self.store(
                        fx,
                        obj,
                        Key::Named(a),
                        vn,
                        format!("lit.{k}"),
                        StoreOwner {
                            owner: Some(tm),
                            birth: true,
                        },
                    );
                }
                obj
            }
            // A fresh enum object: a literal of its stores' keys, each
            // holding the numbers and strings stored there.
            Expr::EnumImage { stores, .. } => {
                let mut seen = std::collections::HashSet::new();
                let keys: Vec<&str> = stores
                    .iter()
                    .map(|(k, _)| k.as_str())
                    .filter(|k| seen.insert(*k))
                    .collect();
                let (tm, t) = self.new_lit(mi, e, &keys);
                let obj = self.tok_node(t);
                for (k, v) in stores {
                    let vn = self.prim_node(match v {
                        perry_hir::EnumValue::Number(_) | perry_hir::EnumValue::Computed => {
                            prim::NUM
                        }
                        perry_hir::EnumValue::String(_) => prim::STR,
                    });
                    let a = self.m.atom(k);
                    self.store(
                        fx,
                        obj,
                        Key::Named(a),
                        vn,
                        format!("enum.{k}"),
                        StoreOwner {
                            owner: Some(tm),
                            birth: true,
                        },
                    );
                }
                obj
            }
            Expr::ObjectSpread { parts } => {
                let named: Vec<&str> = parts
                    .iter()
                    .filter_map(|p| match p {
                        ObjectPart::Define(k, _) => Some(k.as_str()),
                        _ => None,
                    })
                    .collect();
                let has_spread = parts.iter().any(|p| !matches!(p, ObjectPart::Define(..)));
                let (tm, t) = self.new_lit(mi, e, if has_spread { &[] } else { &named });
                let obj = self.tok_node(t);
                if has_spread {
                    let named = named.iter().map(|k| self.m.atom(k)).collect();
                    self.m.lit_spread.insert(
                        tm,
                        crate::model::LitSpread {
                            named,
                            sites: Vec::new(),
                        },
                    );
                }
                if parts
                    .iter()
                    .any(|p| matches!(p, ObjectPart::Computed { .. }))
                {
                    // A computed key defines a key known only at run time
                    // (as `js_object_literal_set_computed` on the builder).
                    let tmpl = &mut self.m.tmpls[tm as usize];
                    tmpl.birth_keys.clear();
                    tmpl.definite.clear();
                    tmpl.has_computed_members = true;
                }
                for part in parts {
                    if let ObjectPart::Computed { key, value } = part {
                        // As the builder: the key, then ToPropertyKey
                        // (`js_object_literal_to_property_key`: an object
                        // key's `@@toPrimitive` / `toString` / `valueOf` is
                        // program code), then the value, then the define of a
                        // run-time key (`js_object_literal_set_computed`,
                        // with its U8 own computed key).
                        let kn = self.expr(fx, key);
                        self.convert_to_property_key(kn);
                        let vn = self.expr(fx, value);
                        if self.m.spread_key_sabotage {
                            self.store(
                                fx,
                                obj,
                                Key::any(),
                                vn,
                                "lit[]".into(),
                                StoreOwner {
                                    owner: Some(tm),
                                    birth: true,
                                },
                            );
                        } else {
                            // Rule SPREAD-KEY: the member is defined under the
                            // key its value names (CreateDataPropertyOrThrow,
                            // ECMA-262 13.2.5.5), as in a literal without a
                            // spread (`js_object_literal_set_computed`): a
                            // String constant or a Symbol of known identity
                            // defines the one property it names, any other key
                            // the Any key. A define, never a [[Set]]: under
                            // `"__proto__"` it is an own property.
                            let site =
                                self.store_site(mi, fx.f, "define lit[]".into(), Some(tm), true);
                            self.m.stores[site as usize].key_value = Some(kn);
                            self.m.cons(
                                kn,
                                Cons::StoreIndexed {
                                    o: obj,
                                    src: vn,
                                    site,
                                    shape: 0,
                                    region: self.region(),
                                },
                            );
                        }
                        let this = crate::model::NO_NODE;
                        self.m.cons(
                            obj,
                            Cons::OwnComputedKey {
                                key: kn,
                                val: vn,
                                this,
                            },
                        );
                        continue;
                    }
                    let vn = self.expr(fx, part.value());
                    match part {
                        ObjectPart::Computed { .. } => unreachable!("handled above"),
                        ObjectPart::Define(k, _) => {
                            let a = self.m.atom(k);
                            self.store(
                                fx,
                                obj,
                                Key::Named(a),
                                vn,
                                format!("lit.{k}"),
                                StoreOwner {
                                    owner: Some(tm),
                                    birth: true,
                                },
                            );
                        }
                        ObjectPart::Spread(_) => {
                            // Own enumerable keys of the source, key by key
                            // (getters run): `Cons::Spread`.
                            let site = self.store_site(mi, fx.f, "lit...".into(), Some(tm), true);
                            self.m.stores[site as usize].copy_define = true;
                            if let Some(l) = self.m.lit_spread.get_mut(&tm) {
                                l.sites.push((site, None));
                            }
                            self.m.lit_spread_site.insert(site, tm);
                            self.m.cons(vn, Cons::Spread { into: obj, site });
                        }
                    }
                }
                obj
            }
            Expr::ObjectAssign { target, sources } => {
                // E4: a writer of every key the sources can carry. The
                // result, and what the sources copy into, is ToObject(target)
                // (ECMA-262 20.1.2.1 step 1): never a primitive.
                let target = self.expr(fx, target);
                // One wrapper per primitive kind (`builtins::to_object_into`).
                let ws = ["BoxedNumber", "BoxedString", "BoxedBoolean", "Object(prim)"]
                    .map(|what| self.bobj(mi, what));
                let t = self.tmp("to-object");
                crate::builtins::to_object_into(&mut self.m, target, ws, t);
                for s in sources {
                    let sv = self.expr(fx, s);
                    let site = self.store_site(mi, fx.f, "Object.assign".into(), None, false);
                    self.m.stores[site as usize].assign = true;
                    // DECISIONS 217: the runtime's Set funnel checks every key.
                    self.m.stores[site as usize].proto_checked = true;
                    self.m.cons(sv, Cons::Spread { into: t, site });
                }
                t
            }
            Expr::ObjectRest {
                object,
                computed_keys,
                ..
            } => {
                for key in computed_keys {
                    self.expr(fx, key);
                }
                let o = self.expr(fx, object);
                let (tm, t) = self.new_lit(mi, e, &[]);
                let obj = self.tok_node(t);
                let site = self.store_site(mi, fx.f, "rest".into(), Some(tm), true);
                self.m.stores[site as usize].copy_define = true;
                self.m.cons(o, Cons::Spread { into: obj, site });
                obj
            }
            Expr::Array(elems, _) => {
                let tm = self.new_arr_birth(mi, "lit", true, true);
                self.m.ordinary_arrays.insert(tm);
                if let Some(h) = self.direct_arr.take() {
                    self.m.arr_birth_holder.insert(tm, h);
                }
                if self.arr_lengths {
                    self.m.arr_birth_len.insert(tm, elems.len() as i64);
                    self.m.literal_width.insert(tm, elems.len() as i64);
                }
                // A push-filled birth is born with its final length.
                let filled = crate::push_fills::born_at(self, e, tm);
                if self.m.const_arrays
                    && !filled
                    && let Some(c) = crate::const_arrays::literal_elems(mi, elems)
                {
                    self.m.arr_const.insert(tm, c);
                }
                let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
                let fa = self.m.field_any(t);
                let mut vs = Vec::with_capacity(elems.len());
                // Rule LIT-POS: ArrayAccumulation (ECMA-262 13.2.4.1)
                // defines element i at index i, so a literal with no hole
                // and no spread (`Expr::Array`) is born with its indices:
                // element i is in slot i (`index_slot`), which flows into
                // the elements. Every write that is not index-exact, a move
                // of its elements or its escape merges the slots
                // (`index_slots_merge`).
                for (i, el) in elems.iter().enumerate() {
                    let v = self.expr_zs(fx, el);
                    self.m.edge(v, fa);
                    if !self.m.litpos_off {
                        let s = self.m.index_slot(t, i as u32);
                        self.m.edge(v, s);
                    }
                    vs.push(v);
                }
                let n = self.tok_node(t);
                self.m.arr_lit_elems.insert(n, vs);
                n
            }
            Expr::ArraySpread(elems) => {
                let dense = !elems.iter().any(|e| matches!(e, ArrayElement::Hole));
                let tm = self.new_arr_birth(mi, "spread", dense, true);
                self.m.ordinary_arrays.insert(tm);
                let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
                let fa = self.m.field_any(t);
                for el in elems {
                    match el {
                        ArrayElement::Expr(x) => {
                            let v = self.expr(fx, x);
                            self.m.edge(v, fa);
                        }
                        ArrayElement::Spread(x) => {
                            let v = self.expr(fx, x);
                            let it = self.iterate(v);
                            self.m.edge(it, fa);
                        }
                        ArrayElement::Hole => self.m.add_prim(fa, prim::UNDEF),
                    }
                }
                self.tok_node(t)
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_literal"
            ),
        }
    }
}
