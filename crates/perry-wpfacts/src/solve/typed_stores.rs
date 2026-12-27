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
    /// Rule R-SEAL-NAME (TASEAL1): a store of exact name `a` into typed
    /// array `t` leaves its owner seal (`bindings::owner_metadata_written`)
    /// in a whole-program solve when `a` is a String name that is no
    /// CanonicalNumericIndexString (the caller) and that no object on the
    /// chain declares. TypedArray [[Set]] (10.4.5.5) under it is
    /// OrdinarySet (10.1.9): it runs a setter, defines an own data property
    /// or fails. None changes [[ArrayLength]], [[ByteOffset]],
    /// [[ContentType]] or [[ViewedArrayBuffer]]: only a setter's code can
    /// detach the buffer, and the store's chain walk (`accessor_walk`,
    /// `chain_set_rule`, below the key match) calls the setter, whose
    /// `.buffer` read is HARD. A unit's owner entry is read by other units
    /// (`gen::export::leave`), which see no stores: there every name refuses.
    pub(super) fn seal_name(&self, t: Tok, a: Atom) -> bool {
        if !self.typed_array_elements(t) {
            return false;
        }
        if self.seal_name_sabotage {
            return true;
        }
        let name = &self.atoms[a as usize];
        !self.unit_mode
            && !self.is_internal_atom(a)
            && !self.is_private_atom(a)
            && !self.atom_is_mark(a)
            && !name.starts_with("@@")
            && !crate::solve::numeric_key(name)
            && crate::builtins::typed_array_chain_absent(self, t, name)
    }

    /// Negative control `PERRY_FACTS_SABOTAGE=sealname`, second half: the
    /// seal of a typed array written under a kept name ignores what refuses
    /// it otherwise (HARD, escape, a buffer that is no fresh one), as if
    /// the setter of that name that reads `.buffer` were not there.
    pub(crate) fn seal_setter_sabotage(&self, t: Tok) -> bool {
        self.seal_name_sabotage
            && matches!(self.toks[t as usize], TokKind::Obj(tm, _) if self.seal_named.contains(&tm))
    }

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
                && self.birth_proto_kept(t)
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
