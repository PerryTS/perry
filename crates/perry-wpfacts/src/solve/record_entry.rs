//! Rule RP2: the protocol arm of a guarded iterator record never sees an
//! ordinary Array whose iteration is the intrinsic one (`Cons::RecordEntry`).
//!
//! A destructuring record takes its protocol arm only when
//! `arrayRecordNeedsIterator(s)` is true. The runtime
//! (`js_array_record_needs_iterator`, `array_record_enter`) answers false
//! for every Array object while the program never makes the `@@iterator` of an Array
//! other than the intrinsic one and never changes
//! `%ArrayIteratorPrototype%.next` (`Model::array_iteration_writes`), and
//! for an Array whose own and inherited `@@iterator` is the intrinsic one
//! otherwise. So the `GetIterator(s)` and the steps of that arm never see such an
//! Array: the filter holds it back while
//! - its template is born an Array (`Model::ordinary_arrays`: a literal, a
//!   spread literal, an `Object.entries` pair; never an iterator model),
//! - no code outside the program may hold it (not escaped, not HARD),
//! - it has no own `@@iterator` (no field or accessor under it, no write
//!   under a String or Symbol key no name lists; a Number key names a
//!   numeric String, never `@@iterator`, ECMA-262 7.1.19) and its chain is
//!   the one it was born with,
//! - and no write onto `%Array.prototype%`, `%ArrayIteratorPrototype%`, a
//!   prototype on their chains (they collapse into `ObjectProto`) or ⊤ may
//!   change the `@@iterator` it inherits or the iterator's `next` / `return`
//!   (`Model::array_proto_iteration_writes`).
//!
//! A write that may make another Array's `@@iterator` other than the
//! intrinsic one (`Model::array_member_write`, a computed-key store on an
//! Array, an Array subclass's member) sets the runtime's
//! `ITERATION_MEMBER_WRITABLE`; `array_record_enter` then asks each Array
//! for its own and inherited `@@iterator` (`array_iterator_property`), which
//! for this token is the intrinsic one by the conditions above: the array
//! arm still takes it.
//!
//! Once one of them fails, `settle_record_entry` passes the token
//! (monotone: a released token stays released).
//!
//! Rule R-ITER-DIRECT: the same filter stands before the protocol of every
//! iteration whose iterator only the engine holds (`Gen::iterate`,
//! `Gen::iterate_closed`, `builtins::iterate`, the close of an array
//! record). GetIterator of a held Array gives an iterator over it whose
//! `next` is the intrinsic one and which has no `return` (ECMA-262 23.1.5),
//! so all it yields is `Get(O, k)`, which the consumer reads off the Array
//! itself. Every other value takes the protocol: a subclass, an Array with
//! an own `@@iterator`, another prototype or in unknown hands, a Proxy, ⊤,
//! an `arguments` object, a typed array, a string, a Map, a Set.
//!
//! Rule RP2-false: the array arm (`arrayRecordNeedsIterator(s)` false) sees
//! `s` only as a value the runtime answers false for
//! (`Cons::ArrayRecordEntry`). `array_record_enter` answers false only for
//! an object whose header is an array (`GC_TYPE_ARRAY`: an Array, an
//! `arguments` object, an instance a native `Array` parent allocates) or a
//! lazy JSON array; it refuses every other value (a primitive, a function,
//! a Proxy, a Map or Set, an ordinary object) and the protocol arm runs.
use crate::model::*;

impl Model {
    /// Does the protocol arm of a guarded record never see `t` now?
    pub(crate) fn record_entry_holds(&self, t: Tok, of: RecordOf) -> bool {
        if t == TOP {
            return false;
        }
        if of == RecordOf::Spreadable {
            return self.index_copy_sabotage != crate::solve::index_copy_sabotage::OFF
                && (self.concat_spreads(t)
                    || self.index_copy_sabotage == crate::solve::index_copy_sabotage::SPREADS
                        && self.is_arr(t));
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        if self.iter_direct_sabotage {
            return self.is_arr(t);
        }
        self.ordinary_arrays.contains(&tm) && self.iterates_intrinsically(t)
    }

    /// `born_iteration`, and no write may change the `@@iterator` a builtin
    /// prototype gives or `%ArrayIteratorPrototype%`'s `next` / `return`
    /// (`Model::array_proto_iteration_writes`).
    pub(crate) fn iterates_intrinsically(&self, t: Tok) -> bool {
        self.born_iteration(t) && self.array_proto_iteration_writes() == (None, None)
    }

    /// `t` (an object token) is in no code outside the program (not escaped,
    /// not HARD), has no own `@@iterator` (an `arguments` object: none but
    /// the `%Array.prototype.values%` it is born with, 10.4.4.6 step 7,
    /// 10.4.4.7 step 20) and keeps the chain it was born with.
    fn born_iteration(&self, t: Tok) -> bool {
        if self.is_escaped(t) || self.hard.contains_key(&t) {
            return false;
        }
        let wk = self.atom_index.get(crate::builtins::WK_ITERATOR).copied();
        let star = |a: Atom| self.atoms[a as usize] == crate::STAR_KEY;
        let born = self
            .tok_index
            .get(&crate::builtins::ARGUMENTS_VALUES)
            .copied()
            .filter(|_| self.is_args(t));
        // A field node a read made holds nothing until a store fills it.
        let filled = |f: NodeId| {
            let nd = &self.nodes[f as usize];
            nd.prim != 0 || nd.pts.to_sorted().iter().any(|&v| Some(v) != born)
        };
        if wk.is_some_and(|a| self.fields.get(&(t, a)).is_some_and(|&f| filled(f)))
            || self
                .accessor_keys
                .get(&t)
                .is_some_and(|ks| ks.iter().any(|&a| Some(a) == wk || star(a)))
            || self.any_key_written(t)
        {
            return false;
        }
        self.proto_node.get(&t).is_none_or(|&pn| {
            let nd = &self.nodes[pn as usize];
            nd.prim == 0 && nd.pts.to_sorted().iter().all(|&p| self.collapsed_end(t, p))
        })
    }

    /// Once the worklist is empty: pass every held token that no longer
    /// qualifies (`record_entry_holds`).
    pub(crate) fn settle_record_entry(&mut self) -> bool {
        if self.record_entry_held.is_empty() {
            return false;
        }
        let held = std::mem::take(&mut self.record_entry_held);
        let mut kept = Vec::with_capacity(held.len());
        // One answer per token and round. A token released here may change
        // an answer, and then there is work left and another round.
        let mut holds: crate::pts::FxHashMap<(Tok, RecordOf), bool> = Default::default();
        for (t, dst, of) in held {
            let h = match holds.get(&(t, of)) {
                Some(&h) => h,
                None => {
                    let h = self.record_entry_holds(t, of);
                    holds.insert((t, of), h);
                    h
                }
            };
            if h {
                kept.push((t, dst, of));
            } else {
                self.add_tok(dst, t);
            }
        }
        self.record_entry_held = kept;
        !self.wl.is_empty()
    }

    /// Rule SPREAD-POS (ECMA-262 13.3.8.1 ArgumentListEvaluation, 23.1.5.1
    /// %ArrayIteratorPrototype%.next): a token whose iteration is
    /// `%Array.prototype.values%` / `%TypedArray%.prototype.values` over an
    /// unchanged `%ArrayIteratorPrototype%` yields element `k` as its `k`th
    /// value (`Get(O, k)`): an ordinary Array, an `arguments` object (its own
    /// `@@iterator` is `%Array.prototype.values%`, 10.4.4.6 step 7, 10.4.4.7
    /// step 20) or a typed array, while it iterates intrinsically
    /// (`iterates_intrinsically`). Once it fails, `settle_spread_other`
    /// passes the token to the join (monotone).
    pub(crate) fn spread_positional(&self, t: Tok) -> bool {
        self.spread_pos_kind(t) && self.iterates_intrinsically(t)
    }

    /// The kinds `spread_positional` admits (`Cons::SpreadPosSrc`).
    pub(crate) fn spread_pos_kind(&self, t: Tok) -> bool {
        if t == TOP {
            return false;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        self.ordinary_arrays.contains(&tm)
            || matches!(
                self.tmpls[tm as usize].kind,
                TmplKind::Args { .. }
                    | TmplKind::BObj {
                        what: "TypedArray",
                        ..
                    }
            )
    }

    /// Once the worklist is empty: pass every held token that no longer
    /// qualifies (`spread_positional`).
    pub(crate) fn settle_spread_other(&mut self) -> bool {
        if self.spread_other_held.is_empty() {
            return false;
        }
        let held = std::mem::take(&mut self.spread_other_held);
        let mut kept = Vec::with_capacity(held.len());
        for (t, dst) in held {
            if self.spread_positional(t) {
                kept.push((t, dst));
            } else {
                self.add_tok(dst, t);
            }
        }
        self.spread_other_held = kept;
        !self.wl.is_empty()
    }

    /// Rule RP2-false: may the array arm of a guarded record see `t`
    /// (array_record_enter answers false for it)? TOP may be an Array, as may an
    /// Array or
    /// builtin value whose kind may be an array (`builtins::bobj_may_be_array`,
    /// `builtins::ns_may_be_array`), an instance of a class whose chain
    /// reaches a native parent or a value parent (`class A extends Array`),
    /// and `ObjectProto`, which stands for `%Array.prototype%` too (an Array
    /// exotic object, ECMA-262 23.1.3). No function, Proxy, prototype object,
    /// module namespace, ordinary object or plain class instance is.
    pub(crate) fn array_arm_may_see(&self, t: Tok) -> bool {
        if t == TOP {
            return true;
        }
        match &self.toks[t as usize] {
            TokKind::Top | TokKind::ObjectProto => true,
            TokKind::Obj(tm, _) => match &self.tmpls[*tm as usize].kind {
                TmplKind::Arr { .. } | TmplKind::Args { .. } => true,
                TmplKind::BObj { what, .. } => crate::builtins::bobj_may_be_array(what),
                TmplKind::Class { .. } => !self.plain_class_chain(*tm),
                TmplKind::Lit { .. } | TmplKind::FnInst { .. } | TmplKind::ObjCreate { .. } => {
                    false
                }
            },
            TokKind::Builtin(ns) => crate::builtins::ns_may_be_array(*ns),
            TokKind::Func(..)
            | TokKind::Bound(_)
            | TokKind::Proxy(_)
            | TokKind::ClassObj(_)
            | TokKind::Proto(_)
            | TokKind::BuiltinFn(_)
            | TokKind::ModNs(_)
            | TokKind::NativeProto(..) => false,
        }
    }

    /// Is IsArray(`t`) (ECMA-262 7.2.2) false for every value of `t`? A
    /// function, a class, a module namespace, an `arguments` object (10.4.4),
    /// an ordinary object. A Proxy answers by its target, a prototype object
    /// of the realm may be `%Array.prototype%` and a native-born value may be
    /// an Array: not known.
    pub(crate) fn no_array(&self, t: Tok) -> bool {
        match self.toks[t as usize] {
            TokKind::Obj(..) if self.is_args(t) => true,
            TokKind::Obj(..) => !self.is_native_value(t) && !self.array_arm_may_see(t),
            TokKind::Func(..)
            | TokKind::Bound(_)
            | TokKind::ClassObj(_)
            | TokKind::BuiltinFn(_)
            | TokKind::ModNs(_) => true,
            _ => false,
        }
    }

    /// May `t` be a typed array (a TypedArray exotic object, ECMA-262
    /// 10.4.5)? ⊤, a view's birth and an instance of a class whose
    /// chain reaches a native or a value parent may; the kind of any other
    /// object is fixed at its birth, whatever its [[Prototype]] is later.
    pub(crate) fn may_be_typed_array(&self, t: Tok) -> bool {
        if t == TOP {
            return true;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        match &self.tmpls[tm as usize].kind {
            TmplKind::BObj { what, .. } => matches!(*what, "TypedArray" | "Buffer"),
            TmplKind::Class { .. } => !self.plain_class_chain(tm),
            _ => false,
        }
    }

    /// Is every link of class `c`'s `extends` chain a program class with
    /// neither a native parent nor a value parent? Its instances are then
    /// ordinary objects the program allocates.
    fn plain_class_chain(&self, mut c: TmplId) -> bool {
        let mut seen = 0usize;
        loop {
            let tp = &self.tmpls[c as usize];
            if tp.native_parent.is_some() || tp.parent_value.is_some() {
                return false;
            }
            match tp.parent {
                None => return true,
                Some(p) if p != c && seen < self.tmpls.len() => {
                    c = p;
                    seen += 1;
                }
                Some(_) => return false,
            }
        }
    }
}
