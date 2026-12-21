//! TypedArray [[Set]] (10.4.5.5). The ordinary store walk already
//! propagates the receiver and value to setters. Export the complementary
//! proof for a site whose key cannot reach one.
use super::*;
use crate::ta_protos::typed_array_protos;

pub(super) fn canonical(name: &str) -> bool {
    name == "-0"
        || name
            .parse::<f64>()
            .is_ok_and(|n| perry_hir::js_number_to_string(n) == name)
}

impl Model {
    /// The family walk starts at %TypedArray%.prototype. A concrete
    /// prototype's own accessors are mirrored on ObjectProto, but its
    /// [[Prototype]] can change independently. ObjectProto is immutable
    /// (given_prototype), so it cannot carry the new link to a Proxy
    /// or accessor. Subscribe to that link with the original receiver.
    pub(super) fn typed_store_prototypes(&mut self, t: Tok, key: Key, src: NodeId) {
        let origin = self.store_recv.unwrap_or(t);
        let region = self.store_region.unwrap_or(self.thrown);
        for name in typed_array_protos(self, t) {
            let proto = crate::builtins::native_proto(self, name);
            self.accessor_walk(origin, proto, key, ChainAct::Store(src, region));
            self.chain_set_rule(origin, proto, key, src, region);
        }
    }

    pub(crate) fn quiet_ta_store_key(&self, recv: NodeId, idx: NodeId, numeric_only: bool) -> bool {
        let receiver = &self.nodes[recv as usize];
        let k = &self.nodes[idx as usize];
        if receiver.prim != 0 || receiver.pts.is_empty() || k.prim == 0 || !k.pts.is_empty() {
            return false;
        }
        let strings = self.str_atoms(k.strs);
        let exact = !strings.is_empty() && strings.iter().all(|&a| !self.atom_is_mark(a));
        let numeric = k.prim & !(prim::NUM | prim::STR) == 0
            && (k.prim & prim::STR == 0
                || exact && strings.iter().all(|&a| canonical(&self.atoms[a as usize])));
        let admits = |a: Atom| {
            let name = self.atoms[a as usize].as_str();
            name == crate::STAR_KEY
                || name == NUM_KEY
                || !canonical(name)
                    && (k.prim & prim::STR != 0 && (!exact || strings.contains(&a))
                        || k.prim & (prim::BIGINT | prim::SYMBOL) != 0
                        || k.prim & prim::UNDEF != 0 && name == "undefined"
                        || k.prim & prim::NULL != 0 && name == "null"
                        || k.prim & prim::TRUE != 0 && name == "true"
                        || k.prim & prim::FALSE != 0 && name == "false")
        };
        receiver.pts.to_sorted().into_iter().all(|t| {
            if !self.typed_array_elements(t) {
                return false;
            }
            if numeric {
                return true;
            }
            if numeric_only {
                return false;
            }
            let TokKind::Obj(tm, _) = self.toks[t as usize] else {
                return false;
            };
            if self.is_escaped(t)
                || self.foreign.contains_key(&tm)
                || self.unseen_builtin_writer()
                || self.virt_protos.contains_key(&t)
                || self
                    .hard
                    .get(&t)
                    .is_some_and(|(why, _)| *why != Hard::B1Exposed)
            {
                return false;
            }
            // An unknown writer or a relink can put an arbitrary setter or
            // Proxy on the chain. For a known descriptor the key and the
            // setter half both matter.
            // `native_proto_alias` mirrors writes through described
            // prototypes on ObjectProto. Match that shared holder too.
            let protos = typed_array_protos(self, t);
            let holder = |h: Tok| {
                h == t
                    || h == TOP
                    || match &self.toks[h as usize] {
                        TokKind::ObjectProto => true,
                        TokKind::NativeProto(n, _) => {
                            n == "%TypedArray%" || protos.contains(&n.as_str())
                        }
                        _ => false,
                    }
            };
            !self.super_relink.iter().copied().any(holder)
                && !self.native_given.iter().any(|&(h, _)| holder(h))
                && !self.native_writes.iter().any(|(&(h, a), w)| {
                    (w.accessor || !w.setters.is_empty()) && holder(h) && a.is_none_or(admits)
                })
                && !self
                    .accessors
                    .iter()
                    .any(|(&(h, a), (_, setters))| !setters.is_empty() && holder(h) && admits(a))
        })
    }
}
