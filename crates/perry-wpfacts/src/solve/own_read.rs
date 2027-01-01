//! OWN1: a computed read behind an own-property test of the same object and
//! key (`gen/own_guard.rs`) reads own properties only.
//!
//! `hasOwnProperty.call(o, k) ? o[k] : …`: the read runs only when `o` holds
//! `k` as an own property, and nothing runs between the test and the read,
//! so it never reaches `o`'s prototype chain (the inherited `constructor`,
//! the `Object.prototype` methods). It reads the own fields the key may name
//! and runs an own getter as any read does (`accessor_walk`; a getter on
//! the chain stays a superset). The rule holds for program objects whose
//! properties the model holds (literals, instances, `Object.create`
//! results); any other value, an object or ⊤ key (its ToPropertyKey runs
//! code at the test and again at the read), and a test whose callee may be
//! anything but the own-property builtin or a body-derived own-test
//! helper read as `IdxLoad` does.

use super::*;
use crate::model::{
    EnumFiled, IDX_OWN_ANY, IDX_OWN_GATE, IDX_OWN_KEY, IDX_OWN_NUM, IDX_OWN_PRIM, IDX_OWN_STR,
};

/// Which keys an indexed read takes.
#[derive(Clone, Copy)]
pub(super) struct IdxMode {
    pub(super) enumerable: bool,
    pub(super) kept: bool,
}

/// Rule R-FORIN-ENUM is on; `PERRY_FACTS_FORIN_ENUM=0` turns it off (a
/// for-in read of a typed array is the ordinary read, and a built-in member
/// a definition made enumerable is not read).
fn forin_enum_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PERRY_FACTS_FORIN_ENUM").is_none_or(|v| v != "0"))
}

impl Model {
    /// Concrete object tokens and function values
    /// use key ranges. A function value (program function, bound function,
    /// class, built-in function, built-in constructor such as `Object`
    /// (IsCallable, `surely_callable`), `Object.prototype` method) holds
    /// every property the program wrote in its field table: a number key
    /// names one numeric string (ECMA-262 7.1.19), so `IdxKey` reads its
    /// numeric fields and the chain, never a named field. A program
    /// prototype (`C.prototype`) is an ordinary object: `O[P]` is
    /// ToPropertyKey, then OrdinaryGet (ECMA-262 13.3.2.1, 7.3.2, 10.1.8.1),
    /// so it yields property P and its chain only; `IdxKey` reads the names
    /// the key admits (every field for a key of unknown content), never all
    /// methods and the `constructor` under a known key.
    pub(super) fn index_needs_all_own_fields(&self, t: Tok) -> bool {
        !(matches!(
            self.toks[t as usize],
            TokKind::Obj(..)
                | TokKind::Proto(_)
                | TokKind::Builtin(BuiltinNs::ObjectProtoMethod | BuiltinNs::ObjectProtoOwn(_))
        ) || crate::builtins::surely_callable(self, t))
    }
    /// The key of an index read `o[k]` on a primitive `o`: the for-in run's
    /// one key (FVA 4.3b), else every key of the site's shape.
    pub(super) fn prim_index_key(&self, idx: NodeId, shape: KeyShapeId) -> Key {
        match self.key_nodes.get(&idx) {
            Some(&a) => Key::Named(a),
            None => Key::Any(shape),
        }
    }

    /// An own-only read of a primitive under `key` (10.4.3.5
    /// StringGetOwnProperty; a Number, Boolean, Symbol or BigInt wrapper has
    /// no own property): `undefined`, and on a String a one-character
    /// String under an index key, its length under `length`.
    pub(super) fn prim_own_load(&mut self, prim: u16, key: Key, dst: NodeId) {
        if prim & (prim::NULL | prim::UNDEF) == prim {
            return; // TypeError
        }
        self.add_prim(dst, prim::UNDEF);
        if prim & prim::STR == 0 {
            return;
        }
        let (index, length) = match key {
            Key::Named(a) => {
                let s = self.atoms[a as usize].as_str();
                (crate::builtins::members::is_index_name(s), s == "length")
            }
            Key::Any(s) => (
                self.shape_may_be_numeric(s),
                self.key_may_name_str(key, "length"),
            ),
        };
        if index {
            self.add_prim(dst, prim::STR);
        }
        if length {
            self.add_prim(dst, prim::NUM);
        }
    }

    /// `Cons::IdxLoad` for one object token `t`.
    pub(super) fn idx_load_tok(
        &mut self,
        idx: NodeId,
        t: Tok,
        dst: NodeId,
        shape: KeyShapeId,
        enumerable: bool,
        kept: bool,
    ) {
        self.idx_load_from(t, idx, t, dst, shape, IdxMode { enumerable, kept })
    }

    /// `idx_load_tok` with receiver `origin` (rule PXRECV: a Proxy's
    /// forward reads its target with the original receiver): the getters
    /// the read runs have `this` = `origin`.
    pub(super) fn idx_load_from(
        &mut self,
        origin: Tok,
        idx: NodeId,
        t: Tok,
        dst: NodeId,
        shape: KeyShapeId,
        IdxMode { enumerable, kept }: IdxMode,
    ) {
        if enumerable && self.enum_own_covered(t) {
            let e = EnumFiled::Idx {
                origin,
                idx,
                dst,
                shape,
                kept,
            };
            if self.enum_kept(t) {
                self.enum_file(t, e);
                // Rule REQLIT: the key of a run of one Number is an index.
                let key = match self.key_nodes.get(&idx) {
                    Some(&a) if self.num_run_key(idx).is_none() => Key::Named(a),
                    _ => Key::Any(shape),
                };
                self.enum_elements(t, key, dst);
                return self.enum_read_tok(origin, idx, t, dst, shape);
            }
            // E7DEL2: `o[k]` of the walk on an object a delete may have
            // taken keys from: OrdinaryGet under the keys of the walk.
            if self.enum_lost_exact(t) {
                if let Some(&a) = self.key_nodes.get(&idx) {
                    return self.load_from(origin, t, Key::Named(a), dst);
                }
                self.enum_lost_read(t, e);
                return self.enum_read_tok(origin, idx, t, dst, shape);
            }
        }
        // A for-in run's key (FVA 4.3b): `o[k]` reads that one key. The key
        // of a run of one Number (rule REQLIT) on an array-like reads as
        // any Number key does (its elements, 10.4.2).
        let num_arr = self.num_run_key(idx).is_some() && (t == TOP || self.is_array_like(t));
        if let Some(&a) = self.key_nodes.get(&idx).filter(|_| !num_arr) {
            self.load_from(origin, t, Key::Named(a), dst);
            return;
        }
        if t == TOP {
            self.add_tok(dst, TOP);
            return;
        }
        // A String wrapper's index keys are own properties whose values are
        // its one-character Strings (10.4.3.5 StringGetOwnProperty).
        if self.may_wrap_string(t) {
            self.add_prim(dst, prim::STR);
        }
        // An object's own fields: by the key's values (`IdxKey`: a number
        // key names only its numeric fields). A namespace keeps
        // every field. The global object under a key of known shape keeps
        // the fields the shape can spell (`global_read_split`).
        if self.index_needs_all_own_fields(t) {
            let own = self.key_fields(t, Key::Any(shape));
            self.edge(own, dst);
        }
        // PR-C1: a program Array with a length interval reads `undefined`
        // past its end only (`Cons::ElemUndef`, watching the key and the
        // length); below it, an element or a hole (`hole`).
        let watched = self.elem_undef_watched(t);
        // The in-bounds read (`gen/in_bounds.rs`): the key was below the
        // length of an Array that only grows, so the read is past its end
        // only under a key that is no index (`Model::kept_read`).
        let kept = (kept || self.exec_index_present(t, idx)) && self.kept_read(t);
        // A key of String constants only (`const_str_key`) reads, per
        // constant, the named [[Get]] (`IdxKey`), which decides the absent
        // key's `undefined` itself; any other key may name a key `t` lacks.
        // A key that holds nothing yet is decided by `IdxKey` when it does.
        let key_decides = !self.is_arr(t) && {
            let k = &self.nodes[idx as usize];
            (k.prim == 0 && k.pts.is_empty()) || self.const_str_key(idx)
        };
        if !watched && !kept && !key_decides {
            self.add_prim(dst, prim::UNDEF);
        }
        if self.idx_done.insert((idx, t, dst, 0)) {
            if watched || kept {
                // A typed array has no holes (rule TA-LEN): an index below
                // its length always names an element (10.4.5.15).
                if self.is_arr(t) {
                    let h = self.hole(t);
                    self.edge(h, dst);
                }
                let c = Cons::ElemUndef {
                    obj: t,
                    key: idx,
                    dst,
                };
                if kept {
                    self.kept_reads.entry(t).or_default().push((idx, dst));
                }
                self.cons(idx, c);
                if watched {
                    let len = self.arr_len(t);
                    self.cons(len, c);
                }
            }
            // Rule KEY-SYM-CHAIN (`key_may_be_non_symbol`): the Number-key
            // chain walk is `IdxKey`'s, per value the key holds.
            if self.shape_may_be_numeric(shape) && !super::sym_chain_on() {
                self.plain_key_from(origin, t, ChainAct::Load(dst, self.read_region()));
            }
            self.cons(
                idx,
                Cons::IdxKey {
                    obj: t,
                    origin,
                    prim: 0,
                    dst,
                    shape,
                    region: self.read_region(),
                },
            );
        }
    }

    /// ENUM1/ENUM2: `o[k]` of `for (k in o)` on built-in object `t` none of
    /// whose built-in properties is enumerable, or on a program object
    /// (`enum_obj`): `k` is a key the program wrote on `t` or on its chain
    /// (`Cons::EnumChain`, up to the first prototype with enumerable
    /// built-in members), while no delete may have taken a key of `t`
    /// (`enum_kept`). No built-in
    /// member of a link the rule covers, no generic member. The getters it
    /// runs have `this` = `origin` (ECMA-262 10.1.8.1 OrdinaryGet step 7).
    pub(super) fn enum_read_tok(
        &mut self,
        origin: Tok,
        idx: NodeId,
        t: Tok,
        dst: NodeId,
        shape: KeyShapeId,
    ) {
        let key = match self.key_nodes.get(&idx) {
            Some(&a) => Key::Named(a),
            None => Key::Any(shape),
        };
        self.enum_read_key_kept(origin, idx, t, key, dst);
    }

    /// F-A on a primitive subject: `s[k]` inside `for (k in s)` reads an
    /// enumerable String key of ToObject(s) (ECMA-262 14.7.5.6
    /// ForIn/OfHeadEvaluation step 6: `null` / `undefined` run no
    /// iteration, any other value is ToObject'ed; 14.7.5.9
    /// EnumerateObjectProperties: own, then inherited, enumerable String
    /// keys). A String object's own enumerable keys are its indices, each
    /// a one-character String (10.4.3.1, 10.4.3.5 StringGetOwnProperty);
    /// its `length` is not enumerable (10.4.3.4 StringCreate). A Number,
    /// Boolean, BigInt or Symbol wrapper has no own property (21.1.1.1,
    /// 20.3.1.1, 21.2.1.1, 20.4.1.1). On the chain (the kind's prototype,
    /// then Object.prototype) every built-in member is non-enumerable
    /// (clause 18), so an inherited key is one the program made enumerable
    /// there: the enumerable read of the kind's prototype (`enum_read_key`),
    /// the rule of an object subject's inherited keys.
    pub(super) fn enum_read_prim(&mut self, idx: NodeId, prim: u16, key: Key, dst: NodeId) {
        let p = prim & !(prim::NULL | prim::UNDEF);
        if p & prim::STR != 0 {
            self.add_prim(dst, prim::STR);
        }
        for (b, ns) in [
            (prim::STR, BuiltinNs::String),
            (prim::NUM, BuiltinNs::Number),
            (prim::BOOL, BuiltinNs::Boolean),
            (prim::BIGINT, BuiltinNs::BigInt),
            (prim::SYMBOL, BuiltinNs::Symbol),
        ] {
            if p & b == 0 {
                continue;
            }
            let pt = self.with_b(|m| builtins::realm_proto_tok(m, &format!("{ns:?}")));
            self.enum_read_key(idx, pt, key, dst);
        }
    }

    /// The enumerable read of `key` on `t` (`Cons::EnumLoad`, a primitive
    /// subject's prototype) while no delete may have taken a key of `t`
    /// (`enum_kept`); the ordinary read once one may.
    pub(super) fn enum_read_key(&mut self, idx: NodeId, t: Tok, key: Key, dst: NodeId) {
        if !self.enum_kept(t) {
            return self.load_from(t, t, key, dst);
        }
        self.enum_file(t, EnumFiled::Key { key, dst });
        self.enum_read_key_kept(t, idx, t, key, dst)
    }

    /// B-del: does every object `t` denotes keep the own keys it had when a
    /// for-in or an `Object.keys` walk listed them? A key the walk yields
    /// may be deleted before `o[k]` reads it (by the body, a callee, an
    /// alias: ECMA-262 14.7.5.9 skips a key deleted before it is processed,
    /// not after; `Object.keys` snapshots the keys first, 20.1.2.18); the
    /// read is then OrdinaryGet (10.1.8.1), which goes on to the prototype
    /// and finds its NON-enumerable builtin members. So the enumerable read
    /// holds only for an object no delete (`Hard::E7Delete`) or `with`
    /// (`E15With`) met, and, once a delete went through ⊤, that ⊤ does not
    /// denote: not escaped (DECISIONS 234/150) and not a builtin object (a
    /// delete through ⊤ "changes that key of whatever it is, a builtin
    /// prototype included", `Cons::DeleteKey`). Only turns false: the reads
    /// it allowed are filed (`enum_file`) and run again (`enum_flush`).
    pub(crate) fn enum_kept(&self, t: Tok) -> bool {
        !self.enum_lost.contains(&t) && !(self.enum_top_lost && self.enum_top_reach(t))
    }

    fn enum_top_reach(&self, t: Tok) -> bool {
        self.escaped.contains_key(&t) || self.is_builtin_proto(t)
    }

    /// Files enumerable read `e` of `t` for `enum_flush`.
    pub(crate) fn enum_file(&mut self, t: Tok, e: EnumFiled) {
        if self.enum_filed_seen.insert((t, e)) {
            self.enum_filed.entry(t).or_default().push(e);
        }
    }

    /// A delete or `with` met `t`: its enumerable reads are ordinary reads.
    pub(crate) fn enum_lose(&mut self, t: Tok) {
        if t != TOP && self.enum_lost.insert(t) {
            self.enum_flush(t);
        }
    }

    /// A delete went through ⊤: so on every token ⊤ may denote.
    pub(crate) fn enum_top_lose(&mut self) {
        if std::mem::replace(&mut self.enum_top_lost, true) {
            return;
        }
        if std::env::var_os("PERRY_FACTS_ENUMDEL_DIAG").is_some() {
            eprintln!("perry: wpfacts enumdel top-lost");
        }
        let mut ts: Vec<Tok> = self
            .enum_filed
            .keys()
            .copied()
            .filter(|&t| self.enum_top_reach(t))
            .collect();
        ts.sort_unstable();
        for t in ts {
            self.enum_flush(t);
        }
    }

    /// `t` escaped: after a delete through ⊤ it is one ⊤ denotes.
    pub(crate) fn enum_note_escape(&mut self, t: Tok) {
        if self.enum_top_lost {
            self.enum_flush(t);
        }
    }

    /// The enumerable reads filed on `t` run again as the ordinary read.
    fn enum_flush(&mut self, t: Tok) {
        let Some(reads) = self.enum_filed.remove(&t) else {
            return;
        };
        if std::env::var_os("PERRY_FACTS_ENUMDEL_DIAG").is_some() {
            let why = match self.escaped.get(&t) {
                Some(&r) if !self.enum_lost.contains(&t) => {
                    format!("top-delete+escaped: {}", self.reasons[r as usize])
                }
                _ => "delete".to_string(),
            };
            eprintln!(
                "perry: wpfacts enumdel tok={} reads={} {why}",
                self.tok_name(t),
                reads.len()
            );
        }
        for e in reads {
            match e {
                EnumFiled::Idx {
                    origin,
                    idx,
                    dst,
                    shape,
                    kept,
                } => self.idx_load_from(
                    origin,
                    idx,
                    t,
                    dst,
                    shape,
                    IdxMode {
                        enumerable: true,
                        kept,
                    },
                ),
                EnumFiled::Chain { of, key, dst } => self.enum_chain_lost(of, t, key, dst),
                EnumFiled::Key { key, dst } => self.load_from(t, t, key, dst),
            }
        }
    }

    /// E7DEL2 (B-del, exact): does the walk of `t` still yield only the
    /// keys the program wrote on it? `t` is a program object whose own
    /// properties are its fields (`enum_obj`, not an array), not escaped
    /// (unknown code may make any own key enumerable, `enum_own`), not
    /// joined with other units' keys, and met no HARD operation but a
    /// delete (a delete stores no key, ECMA-262 10.1.10 OrdinaryDelete;
    /// a definition or `with` may). A delete through ⊤ never denotes it
    /// (`enum_top_reach`: it did not escape).
    pub(crate) fn enum_lost_exact(&self, t: Tok) -> bool {
        t != TOP
            && self.enum_obj(t)
            && !self.is_array_like(t)
            && !self.is_escaped(t)
            && self
                .hard
                .get(&t)
                .is_none_or(|&(k, _)| k == crate::model::Hard::E7Delete)
    }

    /// E7DEL2 (B-del, exact): enumerable read `e` of `t` once a delete may
    /// have taken a key of `t`. The key `k` the walk gives is one of the
    /// enumerable String keys of `t` and its chain when the walk lists it
    /// (ECMA-262 14.7.5.9 EnumerateObjectProperties; a key added later is
    /// one the program writes on `t` too); a delete may take it before
    /// `o[k]` reads it, and the read is then OrdinaryGet(o, k) (10.1.8.1):
    /// `undefined`, or the member named `k` further up the chain, a
    /// non-enumerable builtin one included. So per key the walk can give:
    /// a named key reads that name on `t` and its chain; the numeric keys
    /// (a Number-keyed store, an index) read the numeric fields and the
    /// chain under a numeric name (`plain_key_from`, which names no
    /// builtin member); a key no name lists (a store under a key of
    /// unknown content, `*`) may be any String: the ordinary read. The
    /// keys of the chain's links are their own walk reads (`EnumChain`).
    /// Keys `t` gains later are read as they appear (`enum_key_gained`,
    /// `enum_index_field`).
    pub(super) fn enum_lost_read(&mut self, t: Tok, e: EnumFiled) {
        if !self.enum_lost_seen.insert((t, e)) {
            return;
        }
        self.enum_lost_reads.entry(t).or_default().push(e);
        let dst = match e {
            EnumFiled::Idx { dst, .. }
            | EnumFiled::Chain { dst, .. }
            | EnumFiled::Key { dst, .. } => dst,
        };
        self.add_prim(dst, prim::UNDEF);
        let mut keys: Vec<Atom> = Vec::new();
        for a in self.field_keys.get(&t).cloned().unwrap_or_default() {
            let f = self.fields[&(t, a)];
            if self.enum_own(t, f, a) {
                keys.push(a);
            }
        }
        let num = self.atom(crate::model::NUM_KEY);
        if self.fields.contains_key(&(t, num)) && !keys.contains(&num) {
            keys.push(num);
        }
        for a in keys {
            self.enum_lost_key(t, e, a);
        }
    }

    /// E7DEL2: key `a` of the walk of `t` for lost read `e` (`enum_lost_read`).
    fn enum_lost_key(&mut self, t: Tok, e: EnumFiled, a: Atom) {
        if !self.enum_lost_keys.insert((t, e, a)) {
            return;
        }
        let star = self.atoms[a as usize] == crate::STAR_KEY;
        let num = self.atoms[a as usize] == crate::model::NUM_KEY;
        match e {
            EnumFiled::Idx {
                origin,
                idx,
                dst,
                shape,
                kept,
            } => {
                if star {
                    self.idx_load_from(
                        origin,
                        idx,
                        t,
                        dst,
                        shape,
                        IdxMode {
                            enumerable: false,
                            kept,
                        },
                    );
                } else if num {
                    let f = self.num_fields(t);
                    self.edge(f, dst);
                    self.plain_key_from(origin, t, ChainAct::Load(dst, self.read_region()));
                } else {
                    self.load_from(origin, t, Key::Named(a), dst);
                }
            }
            EnumFiled::Chain { of, key, dst } => {
                if star {
                    self.load_from(of, t, key, dst);
                } else if num {
                    let f = self.num_fields(t);
                    self.edge(f, dst);
                    self.plain_key_from(of, t, ChainAct::Load(dst, self.read_region()));
                } else {
                    self.load_from(of, t, Key::Named(a), dst);
                }
            }
            EnumFiled::Key { key, dst } => self.load_from(t, t, key, dst),
        }
    }

    /// E7DEL2: key `a` (`NUM_KEY`: a numeric one) joined the walk of `t`.
    pub(super) fn enum_lost_gained(&mut self, t: Tok, a: Atom) {
        if let Some(v) = self.enum_lost_reads.get(&t).cloned() {
            for e in v {
                self.enum_lost_key(t, e, a);
            }
        }
    }

    /// E7DEL2: `t` stopped holding only its walk's keys (`enum_lost_exact`:
    /// it escaped, or met a definition or `with`): its lost reads are the
    /// ordinary read.
    pub(crate) fn enum_lost_widen(&mut self, t: Tok) {
        let Some(v) = self.enum_lost_reads.remove(&t) else {
            return;
        };
        for e in v {
            match e {
                EnumFiled::Idx {
                    origin,
                    idx,
                    dst,
                    shape,
                    kept,
                } => self.idx_load_from(
                    origin,
                    idx,
                    t,
                    dst,
                    shape,
                    IdxMode {
                        enumerable: false,
                        kept,
                    },
                ),
                EnumFiled::Chain { of, key, dst } => self.load_from(of, t, key, dst),
                EnumFiled::Key { key, dst } => self.load_from(t, t, key, dst),
            }
        }
    }

    /// B-del on chain link `q` of `of` (`Cons::EnumChain`) a delete may have
    /// taken a key from: OrdinaryGet under `key`; under a computed key, per
    /// key of `q`'s walk (`enum_lost_read`) beside its enumerable read.
    pub(super) fn enum_chain_lost(&mut self, of: Tok, q: Tok, key: Key, dst: NodeId) {
        if matches!(key, Key::Any(_)) && self.enum_lost_exact(q) {
            self.enum_lost_read(q, EnumFiled::Chain { of, key, dst });
            self.enum_fields(of, q, key, dst);
            self.accessor_walk(of, q, key, ChainAct::Load(dst, self.read_region()));
            let up = self.proto_node(q);
            self.cons(
                up,
                Cons::EnumChain {
                    key,
                    dst,
                    of,
                    from: q,
                },
            );
            return;
        }
        self.load_from(of, q, key, dst);
    }

    /// `enum_read_key` once `enum_kept(t)` holds; `idx` keys its one-time
    /// chain walk (a `dst` belongs to one receiver `origin`).
    fn enum_read_key_kept(&mut self, origin: Tok, idx: NodeId, t: Tok, key: Key, dst: NodeId) {
        self.add_prim(dst, prim::UNDEF);
        self.enum_fields(origin, t, key, dst);
        if self
            .idx_done
            .insert((idx, t, dst, crate::model::IDX_ENUM_READ))
        {
            self.accessor_walk(origin, t, key, ChainAct::Load(dst, self.read_region()));
            let pn = self.proto_node(t);
            self.cons(
                pn,
                Cons::EnumChain {
                    key,
                    dst,
                    of: origin,
                    from: t,
                },
            );
        }
    }

    /// ENUM3: `o[k] = src` where `k` is the key of `for (k in s)` over a
    /// local `s` the ENUM1/ENUM2 read rule scopes (`Gen::enum_scope`): `k`
    /// is one of the enumerable String keys of `s` and its chain (ECMA-262
    /// 14.7.5.9 EnumerateObjectProperties, 14.7.5.10 %ForInIteratorPrototype%.next:
    /// own keys whose [[Enumerable]] is true, then the prototype's), so on
    /// a link the read rule covers (`enum_free`, `enum_obj`,
    /// `enum_free_instance` for `s`, `enum_link` up the chain) the store
    /// writes only the names the program wrote there, never a built-in
    /// member such as `Object.prototype.valueOf` (non-enumerable, clause
    /// 18, 20.1.3). Names gained later are stored too (`enum_key_gained`).
    /// Any String key for: ⊤, a primitive subject (a String's indices), an
    /// array (its index keys), a link the read rule does not cover, a link
    /// written under an unknown key (its any-key field holds a value: a
    /// computed store, a `JSON.parse` object, unknown code's write) and a
    /// built-in link a store into ⊤ may have written (`enum_top_written_any`).
    pub(super) fn enum_key_store(
        &mut self,
        o: NodeId,
        src: NodeId,
        site: SiteId,
        from: Option<Tok>,
        toks: crate::delta::Tokens<'_>,
        prim: u16,
    ) {
        if from.is_none() && prim & !(prim::NULL | prim::UNDEF) != 0 {
            if enum_diag() {
                eprintln!("perry: wpfacts enumdiag site={site} reason=prim prim={prim}");
            }
            self.enum_key_any(o, src, site);
        }
        for &t in toks {
            self.enum_key_store_tok(o, src, site, from, t);
        }
    }

    /// R-FNPROTO-NOENUM (b), the pairing: `X[k] = src` in `for (k in X)`
    /// with `X` one binding not written between the head and the store and
    /// `k` the key as yielded (`Model::enum_self_sites`): the object stored
    /// into is the object enumerated, so each subject token `r` is written
    /// only under the keys the enumeration of `r` itself yields (ECMA-262
    /// 14.7.5.6 ForIn/OfHeadEvaluation evaluates `X` once, 14.7.5.10 yields
    /// the enumerable String keys of that object and its chain; keys added
    /// or deleted in the loop are still keys of `r`), never under a key of
    /// another value of `X`. The stores of `r`'s keys (`enum_key_store_tok`,
    /// the unpaired rule, its chain walk and late keys included) go to a
    /// node that holds `r` alone. A Proxy token keeps every String key (its
    /// ownKeys trap chooses them), into itself alone
    /// (`proxy_apply`); so does a value from unmodeled code. A primitive
    /// subject is its own receiver too: the any-key store into the
    /// primitives of `X`.
    pub(super) fn enum_pair_store(
        &mut self,
        o: NodeId,
        src: NodeId,
        site: SiteId,
        toks: crate::delta::Tokens<'_>,
        prim: u16,
    ) {
        let p = prim & !(prim::NULL | prim::UNDEF);
        if p != 0 {
            let pn = self.enum_pair_prims(p);
            self.enum_key_any(pn, src, site);
        }
        for &t in toks {
            if t == TOP {
                if self.enum_key_done.insert((t, o, src, site)) {
                    let key = Key::Any(self.any_string_shape());
                    let saved = (self.store_at, self.store_region);
                    self.store_at = Some(o);
                    self.store_region = Some(self.thrown);
                    self.store_into(t, key, src, site);
                    (self.store_at, self.store_region) = saved;
                }
                continue;
            }
            let ot = self.enum_pair_recv(t);
            self.enum_key_store_tok(ot, src, site, None, t);
        }
    }

    /// The node of the primitive subjects of paired for-in stores
    /// (`enum_pair_store`), which holds `p` too.
    pub(crate) fn enum_pair_prims(&mut self, p: u16) -> NodeId {
        let pn = match self.enum_pair_prim {
            Some(n) => n,
            None => {
                let n = self.node_l("enum-pair-prim");
                self.enum_pair_prim = Some(n);
                n
            }
        };
        self.add_prim(pn, p);
        pn
    }

    /// The node that holds subject token `t` of a paired for-in store
    /// alone (`enum_pair_store`).
    pub(crate) fn enum_pair_recv(&mut self, t: Tok) -> NodeId {
        if let Some(&n) = self.enum_pair_recv.get(&t) {
            return n;
        }
        let n = self.node_l("enum-pair-recv");
        self.enum_pair_recv.insert(t, n);
        self.enum_pair_of.insert(n, t);
        self.add_tok(n, t);
        n
    }

    /// R-FNPROTO-NOENUM: the key of a for-in store no rule names, into
    /// receiver node `o`: any String; for the paired receiver of a function
    /// born with `prototype` (`enum_pair_recv`, `born_fixed_enum`) every
    /// String but `prototype`, which no enumeration of that function yields
    /// (its own key is non-enumerable for life and hides an inherited one,
    /// 14.7.5.10).
    fn enum_self_key(&mut self, o: NodeId) -> Key {
        let fixed = match self.enum_pair_of.get(&o) {
            Some(&t) => self.born_proto_fn(t),
            None => self.fnproto_noenum_sabotage == 2,
        };
        match fixed {
            true => Key::Any(self.except_shape(vec!["prototype".to_owned()])),
            false => Key::Any(self.any_string_shape()),
        }
    }

    /// `enum_key_store` for one token `t` of the subject (`from: None`) or
    /// of the prototype node of chain link `from`.
    fn enum_key_store_tok(
        &mut self,
        o: NodeId,
        src: NodeId,
        site: SiteId,
        from: Option<Tok>,
        t: Tok,
    ) {
        {
            // An unknown String and a known enumerable name give separate
            // stores. Only a known "__proto__" can invoke the inherited
            // setter under decision 217.
            let covered = match from {
                None => self.enum_subject(t),
                Some(f) => t != TOP && self.enum_link(f, t),
            };
            if enum_diag() {
                let r = if t == TOP {
                    "top".to_string()
                } else if covered {
                    "exact".to_string()
                } else if let Some(from) = from {
                    format!("uncovered-link from={}", self.tok_name(from))
                } else {
                    "uncovered-subject".to_string()
                };
                eprintln!(
                    "perry: wpfacts enumdiag site={site} reason={r} depth={} tok={}",
                    from.is_some() as u8,
                    if t == TOP {
                        "TOP".to_string()
                    } else {
                        self.tok_name(t)
                    }
                );
            }
            if !covered {
                self.enum_key_any(o, src, site);
                // Index keys leave an array's enumeration open. Its own
                // named fields and its prototype still supply concrete keys.
                // So do a typed array's.
                if !self.enum_obj(t) && !self.is_elem_array(t) && !self.enum_typed_array(t) {
                    return;
                }
            }
            if !self.enum_key_done.insert((t, o, src, site)) {
                return;
            }
            self.enum_key_stores
                .entry(t)
                .or_default()
                .push((o, src, site));
            let star = self.atom(crate::STAR_KEY);
            if self
                .accessor_keys
                .get(&t)
                .is_some_and(|ks| ks.contains(&star))
            {
                self.enum_key_any(o, src, site);
            }
            // Once the generic store is installed, another wildcard cannot
            // add a constraint. Keep the concrete setter name and its late
            // field notifications, including those on prototype links.
            if self.enum_any_stores.contains(&(o, src, site)) {
                let proto = self.atom("__proto__");
                if self
                    .fields
                    .get(&(t, proto))
                    .is_some_and(|&f| self.nodes[f as usize].enum_key())
                {
                    self.enum_key_named(o, src, site, proto);
                }
            } else {
                let names = self.field_keys.get(&t).cloned().unwrap_or_default();
                for a in names {
                    if self.nodes[self.fields[&(t, a)] as usize].enum_key() {
                        self.enum_key_named(o, src, site, a);
                    }
                }
                let w = self.enum_key_watch(t);
                self.cons(w, Cons::EnumKeyAny { o, src, site });
                if !self.enum_obj(t) {
                    let w = self.node_l("enum-key-top-written");
                    builtins::enum_top_written_any(self, t, w);
                    self.cons(w, Cons::EnumKeyAny { o, src, site });
                }
            }
            let up = self.proto_node(t);
            self.cons(up, Cons::enum_key_store(o, src, site, Some(t), None));
        }
    }

    /// ENUM3: a for-in subject whose enumerable String keys are the names
    /// the program wrote on it (`Node::enum_key` fields) and what
    /// `enum_key_watch` collects: a built-in object of `enum_free`, a
    /// program value (`enum_obj`) or a built-in instance
    /// (`builtins::enum_free_instance`); not ⊤, not an array (its index
    /// keys). The one predicate of the keyed store (`enum_key_store`) and
    /// of the per-key for-in runs (`Model::for_in_keys`).
    pub(crate) fn enum_subject(&self, t: Tok) -> bool {
        t != TOP
            && (self.enum_free(t)
                || self.enum_obj(t)
                || builtins::enum_free_instance(self, t)
                || builtins::enum_free_buffer(self, t))
            && !self.is_elem_array(t)
            && !self
                .tmpl_of(t)
                .is_some_and(|tm| matches!(self.tmpls[tm as usize].kind, TmplKind::Arr { .. }))
    }

    /// The for-in subjects whose enumerable own properties are what the
    /// program wrote on them and, for a typed array, its elements: the
    /// enumerable read of one (`enum_read_tok`) has no other member.
    pub(super) fn enum_own_covered(&self, t: Tok) -> bool {
        t != TOP
            && (self.enum_free(t)
                || self.enum_obj(t)
                || builtins::enum_free_instance(self, t)
                || builtins::enum_free_buffer(self, t)
                || self.enum_typed_array(t))
    }

    /// R-FORIN-ENUM: a typed array under a for-in key. Its own String keys
    /// are its indices and what the program added (ECMA-262 10.4.5.7
    /// [[OwnPropertyKeys]]), and the built-in members of its chain are born
    /// non-enumerable (clause 18), so the walk (14.7.5.9) names an element
    /// or a key the program wrote or redefined. Not a host `Buffer`: the
    /// members of Node's `Buffer.prototype` are enumerable.
    pub(super) fn enum_typed_array(&self, t: Tok) -> bool {
        forin_enum_on()
            && t != TOP
            && matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what: "TypedArray", .. }))
    }

    /// The elements typed array `t` is born with are of its kind, where the
    /// token keeps one (`Model::ta_elem`): Numbers, or BigInts for the two
    /// BigInt kinds (ECMA-262 10.4.5.15 TypedArrayGetElement).
    pub(crate) fn typed_array_birth_prim(&self, t: Tok) -> u16 {
        match forin_enum_on() {
            true => self.typed_array_elem_prim(t),
            false => prim::NUM | prim::BIGINT,
        }
    }

    /// The enumerable own properties a typed array is born with are its
    /// elements (ECMA-262 10.4.5.1): a Number or BigInt under an index key.
    pub(super) fn enum_elements(&mut self, t: Tok, key: Key, dst: NodeId) {
        let index = match key {
            Key::Any(_) => true,
            Key::Named(a) => {
                let s = self.atoms[a as usize].as_str();
                !s.is_empty()
                    && s.len() <= 10
                    && s.bytes().all(|b| b.is_ascii_digit())
                    && (s == "0" || !s.starts_with('0'))
            }
        };
        if index && self.typed_array_elements(t) {
            let p = self.typed_array_elem_prim(t);
            self.add_prim(dst, p);
        }
    }

    /// R-FORIN-ENUM: `key` (`None`: any key) of built-in object `t` may be
    /// enumerable from now on. A definition without `value`, `get` and `set`
    /// changes [[Enumerable]] alone (ECMA-262 10.1.6.3
    /// ValidateAndApplyPropertyDescriptor), so a for-in whose walk reaches
    /// `t` names the built-in member (14.7.5.9), and its read of that key is
    /// the ordinary [[Get]] from `t` on.
    pub(crate) fn enum_member_defined(&mut self, t: Tok, key: Option<Atom>) {
        if !forin_enum_on() || self.enum_member_sabotage || !self.is_builtin_proto(t) {
            return;
        }
        let ks = self.enum_member_keys.entry(t).or_default();
        if ks.contains(&key) {
            return;
        }
        ks.push(key);
        for (of, k, dst) in self.enum_member_reads.get(&t).cloned().unwrap_or_default() {
            self.enum_member_read(of, t, k, key, dst);
        }
    }

    /// Enumerable read `key` of `of` reached built-in object `t`: it reads
    /// the members a definition made enumerable there, now and later
    /// (`enum_member_defined`).
    fn enum_member_file(&mut self, of: Tok, t: Tok, key: Key, dst: NodeId) {
        if !forin_enum_on() || !self.enum_member_seen.insert((of, t, key, dst)) {
            return;
        }
        self.enum_member_reads
            .entry(t)
            .or_default()
            .push((of, key, dst));
        for k in self.enum_member_keys.get(&t).cloned().unwrap_or_default() {
            self.enum_member_read(of, t, key, k, dst);
        }
    }

    /// Enumerable read `key` of `of` at built-in object `t`, whose `member`
    /// a definition may have made enumerable: OrdinaryGet with receiver `of`.
    fn enum_member_read(&mut self, of: Tok, t: Tok, key: Key, member: Option<Atom>, dst: NodeId) {
        let read = match (key, member) {
            (Key::Named(a), Some(m)) if a != m => return,
            (Key::Any(_), Some(m)) if self.enum_string_key(m) => Key::Named(m),
            (Key::Any(_), Some(_)) => return,
            _ => key,
        };
        self.load_from(of, t, read, dst);
    }

    /// ENUM3: does what `enum_key_watch(t)` collects hold a value now: was
    /// `t` written under a key no name lists (its any-key field, a shaped
    /// computed-key store)? Read without making the watch node.
    pub(crate) fn enum_any_written(&self, t: Tok) -> bool {
        // The numeric range (`numeric_field`): a Number or BigInt key's
        // store names a numeric string no name lists (7.1.19).
        let numeric = self
            .atom_index
            .get(crate::model::NUM_KEY)
            .and_then(|&a| self.fields.get(&(t, a)));
        self.any_key_written(t) || numeric.is_some_and(|&n| self.node_held(n))
    }

    /// Was `t` written under a String or Symbol key no name lists: its
    /// any-key field or a shaped computed-key store (`enum_any_written`
    /// without the numeric range)?
    pub(crate) fn any_key_written(&self, t: Tok) -> bool {
        let any = match self.is_elem_array(t) {
            true => self.named_any.get(&t),
            false => self.field_any.get(&t),
        };
        any.is_some_and(|&n| self.node_held(n))
            || self
                .shaped_of
                .get(&t)
                .is_some_and(|v| v.iter().any(|&(_, n, store)| store && self.node_held(n)))
    }

    pub(crate) fn node_held(&self, n: NodeId) -> bool {
        let nd = &self.nodes[n as usize];
        !nd.pts.is_empty() || nd.prim != 0
    }

    /// ENUM3: is `a` a key a for-in may yield? String keys only (ECMA-262
    /// 14.7.5.9 EnumerateObjectProperties): never a private name, a symbol
    /// (a well-known symbol's `@@` key, `util.inspect.custom`'s) nor an
    /// internal slot.
    pub(crate) fn enum_string_key(&self, a: Atom) -> bool {
        let name = &self.atoms[a as usize];
        !(self.is_private_atom(a)
            || name.starts_with("@@")
            || name == crate::model::INSPECT_CUSTOM_METHOD
            || self.is_internal_atom(a))
    }

    /// ENUM3: what `t` holds under keys no name lists: its any-key field and
    /// every shaped computed-key store into it (`key_store_node`), now and
    /// later. A node of its own: a field node of an observed token runs no
    /// rule (`sum_skip`).
    pub(crate) fn enum_key_watch(&mut self, t: Tok) -> NodeId {
        if let Some(&w) = self.enum_key_watch.get(&t) {
            return w;
        }
        let w = self.node_l("enum-key-any");
        self.enum_key_watch.insert(t, w);
        // A JSON object's children under the keys no read names sit in its
        // any-key field (`json_pos`: the wildcard class), each an own
        // enumerable data property (ECMA-262 25.5.1 CreateDataProperty);
        // `any_key_node` is where an unknown-key WRITE lands (`named_any`),
        // and that flows on into the any-key field.
        let fa = match self.is_json_obj_pos(t) {
            true => self.field_any(t),
            false => self.any_key_node(t),
        };
        self.edge(fa, w);
        for (_, n, store) in self.shaped_of.get(&t).cloned().unwrap_or_default() {
            if store {
                self.edge(n, w);
            }
        }
        w
    }

    /// ENUM2: what `t` holds under the keys a for-in over it yields: its
    /// enumerable own fields (`Node::enum_key`, the one predicate the
    /// keyed store of ENUM3 uses too; a key marked later joins,
    /// `enum_key_mark`), its index keys (an element: every write of one,
    /// [[Set]] or CreateDataProperty, makes an enumerable data property,
    /// 10.1.9.2, 7.3.5; `enum_index_field`) and what it holds under keys
    /// no name lists (`enum_key_watch`). Not a non-enumerable own property: a class
    /// prototype's `constructor` and methods (ECMA-262 15.7.14
    /// ClassDefinitionEvaluation, MakeConstructor 10.2.5; 10.2.8
    /// DefineMethodProperty, enumerable false), which `all_fields` holds.
    pub(crate) fn enum_key_fields(&mut self, t: Tok) -> NodeId {
        if let Some(&n) = self.enum_key_fields.get(&t) {
            return n;
        }
        let n = self.node_l("enum-key-fields");
        self.enum_key_fields.insert(t, n);
        let w = self.enum_key_watch(t);
        self.edge(w, n);
        // An element array's (a typed array's) elements are its any-key
        // field (its non-index keys, `named_any`, are in `w`).
        if self.elems_apart(t) {
            let fa = self.field_any(t);
            self.edge(fa, n);
        }
        // The numeric range (`numeric_field`: values stored under a Number
        // or BigInt key, ToPropertyKey 7.1.19, made by OrdinarySet as
        // enumerable data properties 10.1.9.2) made before this node; a
        // later one links itself (`enum_index_field`). It is no
        // `field_keys` entry.
        let num = self.atom(crate::model::NUM_KEY);
        if let Some(&nf) = self.fields.get(&(t, num)) {
            self.edge(nf, n);
        }
        for a in self.field_keys.get(&t).cloned().unwrap_or_default() {
            let f = self.fields[&(t, a)];
            if self.enum_own(t, f, a) {
                self.edge(f, n);
            }
        }
        n
    }

    /// ENUM2: index field `f` of `t` (an element key, or the element node)
    /// made after `enum_key_fields(t)`: one of its enumerable keys.
    pub(super) fn enum_index_field(&mut self, t: Tok, f: NodeId) {
        if let Some(&e) = self.enum_key_fields.get(&t) {
            self.edge(f, e);
        }
        if self.enum_lost_reads.contains_key(&t) {
            let num = self.atom(crate::model::NUM_KEY);
            self.enum_lost_gained(t, num);
        }
    }

    /// ENUM3: key `a` appeared on token `t`: the keyed stores `t`'s
    /// enumerated keys decide store under it too.
    pub(super) fn enum_key_gained(&mut self, t: Tok, a: Atom) {
        self.enum_lost_gained(t, a);
        if let Some(v) = self.forin_copies.get(&t).cloned() {
            for (o, site, c) in v {
                self.forin_copy_named(t, o, site, c, a);
            }
        }
        if let Some(v) = self.enum_key_stores.get(&t).cloned() {
            for (o, src, site) in v {
                self.enum_key_named(o, src, site, a);
            }
        }
        // ENUM-DEL: a for-in delete of the global object deletes it too.
        if let Some(v) = self.enum_key_deletes.get(&t).cloned() {
            for reason in v {
                self.delete_enum_named(t, a, reason);
            }
        }
    }

    fn enum_key_named(&mut self, o: NodeId, src: NodeId, site: SiteId, a: Atom) {
        if !self.enum_string_key(a) {
            return;
        }
        // The any-String store already carries the ordinary field value.
        // Decision 217 still requires a separately known setter key.
        if self.enum_any_stores.contains(&(o, src, site)) && !self.is_proto_key(Key::Named(a)) {
            return;
        }
        if self.atoms[a as usize] == crate::STAR_KEY {
            return self.enum_key_any(o, src, site);
        }
        // R-FNPROTO-NOENUM: no enumeration of a function born with
        // `prototype` yields that key, off a chain link either
        // (`enum_self_key`).
        if self.atoms[a as usize] == "prototype" {
            let fixed = match self.enum_pair_of.get(&o) {
                Some(&t) => self.born_proto_fn(t),
                None => self.fnproto_noenum_sabotage == 2,
            };
            if fixed {
                return;
            }
        }
        if !self.enum_named_stores.insert((o, src, site, a)) {
            return;
        }
        self.cons(
            o,
            Cons::Store {
                key: Key::Named(a),
                src,
                site,
                region: self.thrown,
            },
        );
    }

    /// The store of a for-in key no rule names: under any String key.
    pub(super) fn enum_key_any(&mut self, o: NodeId, src: NodeId, site: SiteId) {
        if self.enum_any_stores.insert((o, src, site)) {
            let key = self.enum_self_key(o);
            self.cons(
                o,
                Cons::Store {
                    key,
                    src,
                    site,
                    region: self.thrown,
                },
            );
        }
    }

    /// What the program wrote under `key` on link `t` of the chain of `of`:
    /// its fields, and on a built-in object what a store into ⊤ wrote there
    /// (under a named key that key, under any key every key such a store
    /// wrote, as for a computed read of the builtin chain, `any_written`).
    /// A built-in member the program made enumerable on `t` joins here too
    /// (R-FORIN-ENUM, `enum_member_defined`).
    pub(super) fn enum_fields(&mut self, of: Tok, t: Tok, key: Key, dst: NodeId) {
        if self.is_builtin_proto(t) {
            self.enum_member_file(of, t, key, dst);
        }
        if self.enum_keys_sabotage {
            return;
        }
        let f = match key {
            Key::Named(a) => self.field_r(t, a),
            Key::Any(_) => self.enum_key_fields(t),
        };
        self.edge(f, dst);
        if !self.is_builtin_proto(t) {
            return;
        }
        match key {
            Key::Named(a) => self.with_b(|m| builtins::enum_top_written(m, a, dst)),
            Key::Any(_) => self.with_b(|m| builtins::enum_top_written_any(m, of, dst)),
        }
    }

    /// A program object whose properties are its fields here: an own-only
    /// read of it is its fields. Not an
    /// array-like (its `length` and elements are the builtin model's), not
    /// a builtin object (its members are natives, a Proxy's are code).
    fn own_read_obj(&self, t: Tok) -> bool {
        if t == TOP || self.is_array_like(t) {
            return false;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        matches!(
            self.tmpls[tm as usize].kind,
            TmplKind::Lit { .. }
                | TmplKind::Class { .. }
                | TmplKind::FnInst { .. }
                | TmplKind::ObjCreate { .. }
        )
    }

    /// `Cons::IdxOwnLoad` for one object token `t`.
    pub(super) fn idx_own_load_tok(
        &mut self,
        idx: NodeId,
        t: Tok,
        dst: NodeId,
        shape: KeyShapeId,
        enumerable: bool,
    ) {
        if !self.own_read_obj(t) {
            return self.idx_load_tok(idx, t, dst, shape, enumerable, false);
        }
        self.add_prim(dst, prim::UNDEF);
        if let Some(&a) = self.key_nodes.get(&idx) {
            let f = self.field_r(t, a);
            self.edge(f, dst);
            self.accessor_walk(t, t, Key::Named(a), ChainAct::Load(dst, self.read_region()));
            return;
        }
        if self.idx_done.insert((idx, t, dst, IDX_OWN_KEY)) {
            self.cons(
                idx,
                Cons::IdxOwnKey {
                    obj: t,
                    dst,
                    shape,
                    region: self.read_region(),
                },
            );
        }
    }

    /// `Cons::IdxOwnKey` on key node `n` of the own-only read of `obj`.
    pub(super) fn idx_own_key(
        &mut self,
        n: NodeId,
        obj: Tok,
        dst: NodeId,
        shape: KeyShapeId,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        // An object key converts by running its own code, at the test and
        // again here: the two keys may differ. ⊤ may be such an object.
        if !toks.is_empty() && self.idx_done.insert((n, obj, dst, IDX_OWN_ANY)) {
            self.own_read_census[2] += 1;
            if self.shape_may_be_numeric(shape) {
                self.plain_key(obj, ChainAct::Load(dst, self.read_region()));
            }
            self.load_from(obj, obj, Key::Any(shape), dst);
        }
        let key = Key::Any(shape);
        if index_needs_general_key(Tokens::Slice(&[]), prim)
            && self.idx_done.insert((n, obj, dst, IDX_OWN_STR))
        {
            let f = self.key_fields(obj, key);
            self.edge(f, dst);
            self.accessor_walk(obj, obj, key, ChainAct::Load(dst, self.read_region()));
        }
        // ToPropertyKey of a Number or BigInt is a numeric string: the own
        // numeric fields, and an accessor under a numeric name.
        if index_has_numeric_key(prim) && self.idx_done.insert((n, obj, dst, IDX_OWN_NUM)) {
            let f = self.num_fields(obj);
            self.edge(f, dst);
            if self.numeric_accessor {
                let nk = Key::Any(self.number_key_shape());
                self.accessor_walk(obj, obj, nk, ChainAct::Load(dst, self.read_region()));
            }
        }
        // ToPropertyKey of `true`, `false`, `null`, `undefined` is a named key.
        for (i, (bit, keys)) in [
            (prim::BOOL, &["true", "false"][..]),
            (prim::NULL, &["null"][..]),
            (prim::UNDEF, &["undefined"][..]),
        ]
        .into_iter()
        .enumerate()
        {
            if prim & bit != 0 && self.idx_done.insert((n, obj, dst, IDX_OWN_PRIM + i as u16)) {
                for k in keys {
                    let a = self.atom(k);
                    let f = self.field_r(obj, a);
                    self.edge(f, dst);
                    self.accessor_walk(
                        obj,
                        obj,
                        Key::Named(a),
                        ChainAct::Load(dst, self.read_region()),
                    );
                }
            }
        }
    }

    /// The one own-test predicate. Every nonmatching value invalidates
    /// `dst`; passing builtins watch their replaceable fields, and passing
    /// helpers share their body evidence. Later writes invalidate already
    /// generated guards through the same monotone edges.
    pub(super) fn own_test(&mut self, dst: NodeId, at: OwnGateAt, toks: Tokens<'_>) {
        // Predicate markers are replayed independently of value deltas.
        if at == OwnGateAt::Refuted {
            return;
        }
        for &t in toks {
            let key = match (at, &self.toks[t as usize]) {
                (
                    OwnGateAt::OwnFn,
                    TokKind::Builtin(BuiltinNs::ObjectProtoOwn(
                        ProtoOwn::HasOwnProperty | ProtoOwn::PropertyIsEnumerable,
                    )),
                ) => "call",
                (OwnGateAt::ObjectCtor, TokKind::Builtin(BuiltinNs::Object)) => "hasOwn",
                (OwnGateAt::Helper, TokKind::Func(f, _)) => {
                    match self.funcs[*f as usize].own_test {
                        OwnTestBody::Pending(bad) | OwnTestBody::Checked(bad) => self.cons(
                            bad,
                            Cons::OwnTest {
                                dst,
                                at: OwnGateAt::Refuted,
                            },
                        ),
                        OwnTestBody::Unknown => self.refute_own_test(dst),
                    }
                    continue;
                }
                _ => {
                    self.refute_own_test(dst);
                    continue;
                }
            };
            let a = self.atom(key);
            let f = self.field_r(t, a);
            self.cons(
                f,
                Cons::OwnTest {
                    dst,
                    at: OwnGateAt::Value,
                },
            );
        }
    }

    /// Refutation is control evidence. It never enters points-to sets,
    /// primitive masks, ordinary copy edges or the unknown-value census.
    pub(crate) fn refute_own_test(&mut self, n: NodeId) {
        let mut pending = vec![n];
        while let Some(n) = pending.pop() {
            if self.nodes[n as usize].own_refuted() {
                continue;
            }
            self.nodes[n as usize].set_own_refuted(true);
            let cs: Vec<_> = self.nodes[n as usize].cons.iter().copied().collect();
            for c in cs {
                if self.sum_skip(n, &c) {
                    continue;
                }
                match c {
                    Cons::OwnTest {
                        dst,
                        at: OwnGateAt::Refuted,
                    } => pending.push(dst),
                    Cons::OwnGate {
                        obj,
                        idx,
                        dst,
                        shape,
                        enumerable,
                        region,
                    } => self.own_gate(obj, idx, dst, shape, enumerable, region),
                    _ => {}
                }
            }
        }
    }

    /// A constraint attached after its predicate was refuted sees that
    /// marker too, including constraints instantiated from summaries.
    pub(super) fn own_refuted_cons(&mut self, n: NodeId, c: Cons) {
        if !self.nodes[n as usize].own_refuted() || self.sum_skip(n, &c) {
            return;
        }
        match c {
            Cons::OwnTest {
                dst,
                at: OwnGateAt::Refuted,
            } => self.refute_own_test(dst),
            Cons::OwnGate {
                obj,
                idx,
                dst,
                shape,
                enumerable,
                region,
            } => self.own_gate(obj, idx, dst, shape, enumerable, region),
            _ => {}
        }
    }

    /// Refuted evidence restores the ordinary read, once.
    fn own_gate(
        &mut self,
        obj: NodeId,
        idx: NodeId,
        dst: NodeId,
        shape: KeyShapeId,
        enumerable: bool,
        region: NodeId,
    ) {
        if self.idx_done.insert((obj, TOP, dst, IDX_OWN_GATE)) {
            self.own_read_census[1] += 1;
            self.cons(
                obj,
                Cons::IdxLoad {
                    idx,
                    dst,
                    shape,
                    enumerable,
                    kept: false,
                    conv: false,
                    region,
                },
            );
        }
    }
}

/// `PERRY_WPF_ENUMDIAG=1`: one stderr line per ENUM3 key-store decision.
pub(super) fn enum_diag() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PERRY_WPF_ENUMDIAG").is_some())
}

impl Model {
    pub(super) fn enum_diag_any(&self, n: NodeId, site: SiteId, toks: crate::delta::Tokens<'_>) {
        let t = toks.into_iter().next().copied();
        eprintln!(
            "perry: wpfacts enumdiag-any site={site} via={} tok={}",
            self.labels[n as usize],
            t.map(|t| if t == TOP {
                "TOP".to_string()
            } else {
                self.tok_name(t)
            })
            .unwrap_or_else(|| "prim".into())
        );
    }
}
