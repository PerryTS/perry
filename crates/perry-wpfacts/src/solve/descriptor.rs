//! The evaluated ToPropertyKey operand and the receiver grow independently.
//! Each key alternative installs a persistent own-property query on the receiver.

use super::*;

impl Model {
    pub(super) fn descriptor_keys(&mut self, n: NodeId) -> Vec<Key> {
        if let Some(&a) = self.key_nodes.get(&n) {
            return vec![Key::Named(a)];
        }
        let node = &self.nodes[n as usize];
        if !node.pts.is_empty() {
            // ToPrimitive on an object may supply either a String or a Symbol.
            return vec![Key::any()];
        }
        let (p, strings) = (node.prim, node.strs);
        let mut keys = Vec::new();
        if p & prim::STR != 0 {
            if strings & !STRS_RUN >= STRS_SET0 {
                // R-SUBSTR-SPAN: each member (listed).
                for a in self.flat_atoms(strings) {
                    let k = if self.atom_is_mark(a) {
                        let shape = self.entry_key_shape(a);
                        Key::Any(if shape == 0 {
                            self.any_string_shape()
                        } else {
                            shape
                        })
                    } else {
                        Key::Named(a)
                    };
                    keys.push(k);
                }
            } else {
                keys.push(Key::Any(self.any_string_shape()));
            }
        }
        if p & prim::SYMBOL != 0 {
            keys.push(Key::Any(self.any_symbol_shape()));
        }
        if p & (prim::NUM | prim::BIGINT) != 0 {
            let key = match self.num_literal_index(n) {
                Some(i) => Key::Named(self.atom(&i.to_string())),
                None => Key::Any(self.number_key_shape()),
            };
            keys.push(key);
        }
        for (bit, name) in [
            (prim::TRUE, "true"),
            (prim::FALSE, "false"),
            (prim::NULL, "null"),
            (prim::UNDEF, "undefined"),
        ] {
            if p & bit != 0 {
                keys.push(Key::Named(self.atom(name)));
            }
        }
        keys
    }

    /// The data slot of an own property. Both existing and future stores
    /// flow through the field graph. Accessor invocation is an ordinary Get.
    pub(super) fn descriptor_data(&mut self, t: Tok, key: Key, dst: NodeId) {
        self.rest_used(t);
        let declared_proto = self.with_b(|m| builtins::prototype_descriptor_data(m, t, key, dst));
        if t == TOP
            || (!self.own_props_modelled(t)
                && !declared_proto
                && (crate::host::current().is_some() || !builtins::global_object(self, t)))
        {
            self.add_top(dst, |_| "own values of an unmodeled object".into());
            self.add_prim(dst, prim::ALL);
        }
        if t == TOP {
            return;
        }
        let field = self.key_fields(t, key);
        self.edge(field, dst);
        let index = match key {
            Key::Named(a) => self.is_num_atom(a),
            Key::Any(shape) => self.shape_may_be_numeric(shape),
        };
        if index && self.typed_array_elements(t) {
            self.add_prim(dst, self.typed_array_elem_prim(t));
        }
        if self.may_wrap_string(t) {
            self.prim_own_load(prim::STR, key, dst);
        }
        if self.is_arr(t) && self.key_may_name_str(key, "length") {
            self.arr_len_into(t, dst);
        }
        if matches!(
            self.toks[t as usize],
            TokKind::Func(..) | TokKind::Bound(_) | TokKind::ClassObj(_) | TokKind::BuiltinFn(_)
        ) || builtins::builtin_function(self, t)
        {
            if self.key_may_name_str(key, "length") {
                self.add_prim(dst, prim::NUM);
            }
            if self.key_may_name_str(key, "name") {
                self.add_prim(dst, prim::STR);
            }
        }
        // A constructor function's prototype field is materialized by the
        // existing birth rule, including the owner-unit publication case.
        // Rule R-DESC-CLASS-PROTO: a class constructor has the own data
        // property `prototype` as a function has (ECMA-262 15.7.14
        // ClassDefinitionEvaluation, MakeConstructor 10.2.5 step 6); its
        // descriptor's value is that prototype object.
        // The class's is the field its birth fills (`Gen::register`), which
        // a read of every key leaves out (`class_any_read`).
        if self.key_may_name_str(key, "prototype") {
            let a = self.atom("prototype");
            match self.toks[t as usize] {
                TokKind::Func(..) => {
                    self.with_b(|m| builtins::tok_load(m, t, Key::Named(a), dst));
                }
                TokKind::ClassObj(_) if !self.desc_class_proto_sabotage => {
                    let f = self.field_r(t, a);
                    self.edge(f, dst);
                }
                _ => {}
            }
        }
        self.with_b(|m| builtins::host_prototype_any(m, t, key, dst));
        let li = self.atom("lastIndex");
        if self.key_may_name(key, li) && self.regexp_last_index(t, li) {
            let f = self.field_r(t, li);
            self.edge(f, dst);
        }
        if !declared_proto {
            self.with_b(|m| builtins::descriptor_birth_values(m, t, key, dst));
        }
    }
}
