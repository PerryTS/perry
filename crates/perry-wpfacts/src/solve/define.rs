//! Descriptor maps define their literal keys, named stores and numeric class.
//! A store that rules out this key set wakes existing uses immediately.
//! At the drain, settle_define also covers escapes, HARD and late names.

use crate::model::*;
use crate::pts::FxHashMap;

/// Keys stored into each template after birth (`settle_define`).
type Late = FxHashMap<TmplId, Vec<Atom>>;

/// The keys a descriptor map may hold (`Model::exact_keys`): names, and
/// `numeric` when a store under a Number key may have added numeric names.
struct MapKeys {
    keys: Vec<Atom>,
    numeric: bool,
}

/// The site of a define, and why it is one.
#[derive(Clone, Copy)]
pub(super) struct DefineAt {
    pub(super) site: SiteId,
    pub(super) reason: u32,
}

impl Model {
    /// dst ⊇ the value of `key` read on `t` (getters run with `this` = `t`).
    fn tok_load(&mut self, t: Tok, key: Key) -> NodeId {
        let dst = self.node_l("define-key");
        self.load_from(t, t, key, dst);
        dst
    }

    /// The own keys `t` may hold, when they are a literal's: not escaped,
    /// not HARD, not another unit's value, with no computed member and no
    /// `__proto__`; each birth key a key generation named
    /// (`Model::accessor_atoms`: lookups walk accessors only for those).
    /// `late`: the keys stored into each template (`settle_define`).
    ///
    /// Rule R-MAP-KEYS: a key added after birth by a named store is one of
    /// the `late` keys; one added by a store under a Number key (rule NUMAPP,
    /// `any_writer_objs` bit 8 clear) is a numeric name (`numeric`: ECMA-262
    /// 7.1.19, ToString of a Number). Any other add (an escape, a define, a
    /// computed key that may be a String) leaves the keys unknown: `None`.
    /// A copy (`spread_into`: a spread, a rest object, `Object.assign`)
    /// gives the names of its source to `late` as stores, and its unnamed
    /// keys (the map `Object.getOwnPropertyDescriptors` makes, a computed
    /// key, what a getter returned) as values of the any-key field alone, no
    /// writer of `t`: a held one leaves the keys unknown too, a held numeric
    /// field is a numeric name.
    /// The list may hold keys the object lacks when it is read (a key stored
    /// after the read, or never): a superset, which a definition reads as
    /// "may be absent" (`define_all`).
    fn exact_keys(&self, t: Tok, late: Option<&Late>) -> Option<MapKeys> {
        self.exact_keys_if(t, late, |m, a| m.accessor_atoms.contains(&a))
    }

    /// [`Self::exact_keys`], where a birth key counts when `named` holds of
    /// it. Only a map whose keys are defined on another object needs them in
    /// `Model::accessor_atoms`; the keys of a descriptor are read, never
    /// defined.
    fn exact_keys_if(
        &self,
        t: Tok,
        late: Option<&Late>,
        named: impl Fn(&Self, Atom) -> bool,
    ) -> Option<MapKeys> {
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return None;
        };
        let tpl = &self.tmpls[tm as usize];
        let literal = matches!(
            tpl.kind,
            TmplKind::Lit { .. }
                | TmplKind::Class {
                    literal_shape: true,
                    ..
                }
        );
        if !literal
            || tpl.has_computed_members
            || self.is_escaped(t)
            || self.hard.contains_key(&t)
            || self.any_key_written(t)
        {
            return None;
        }
        let adds = self.adds_keys.get(&tm).copied().unwrap_or(0);
        let numeric = match self.any_writers.get(&tm) {
            None => false,
            // Every computed-key store into it was under a Number key.
            Some(w) if !self.mapkeys_sabotage => {
                let num_only = |site: SiteId| {
                    self.any_writer_objs
                        .get(&(tm, site))
                        .is_some_and(|&b| b & 8 == 0)
                };
                if !w.ctor.iter().all(|&s| num_only(s)) || !w.post.iter().all(|&(s, _)| num_only(s))
                {
                    return None;
                }
                true
            }
            Some(_) => return None,
        };
        let known = match self.mapkeys_sabotage {
            false => self.adds_by_key.get(&tm).copied().unwrap_or(0),
            true => 0,
        };
        if adds > known {
            return None;
        }
        // `any_key_written` is false: what is left is the numeric range.
        let copied = self.enum_any_written(t);
        if copied && self.mapkeys_sabotage {
            return None;
        }
        let numeric = numeric || copied;
        let mut keys: Vec<Atom> = Vec::new();
        // The literal's methods are its own keys, not its prototype's
        // `constructor`.
        let methods = tpl
            .proto_members
            .iter()
            .filter(|&&a| self.atoms[a as usize] != "constructor");
        for &a in tpl
            .birth_keys
            .iter()
            .chain(&tpl.accessor_keys)
            .chain(methods)
        {
            if self.atoms[a as usize] == "__proto__" || !named(self, a) {
                return None;
            }
            if !keys.contains(&a) {
                keys.push(a);
            }
        }
        // A key a named store added: defining it installs its accessors
        // (`accessor_installed` makes it an accessor key).
        for &a in late.and_then(|l| l.get(&tm)).into_iter().flatten() {
            if keys.contains(&a) {
                continue;
            }
            if !self.map_store_name(a) {
                return None;
            }
            keys.push(a);
        }
        Some(MapKeys { keys, numeric })
    }

    pub(super) fn map_store_name(&self, a: Atom) -> bool {
        !self.mapkeys_sabotage
            && self.atoms[a as usize] != "__proto__"
            && !self.is_internal_atom(a)
            && !self.atom_is_mark(a)
            && !self.is_private_atom(a)
            && self.atoms[a as usize] != crate::STAR_KEY
            && self.atoms[a as usize] != NUM_KEY
    }

    /// Writers belong to the template, so the invalidating store and
    /// DefineAll can see different tokens. Replay only the matching uses.
    pub(super) fn recheck_map_store(&mut self, tm: TmplId, name: Option<Atom>) {
        if self.define_runs.is_empty() || name.is_some_and(|a| self.map_store_name(a)) {
            return;
        }
        let late = name.map(|a| Late::from_iter([(tm, vec![a])]));
        for i in 0..self.define_runs.len() {
            let (t, o, descs, value, site, reason) = self.define_runs[i];
            if self.tmpl_of(t) == Some(tm)
                && !self.define_any.contains(&(descs, t))
                && self.exact_keys(t, late.as_ref()).is_none()
            {
                self.define_any_key(t, o, descs, value, site, reason);
            }
        }
    }

    /// `d` is an accessor descriptor literal (FVA 4.3a): its exact keys are
    /// within get/set/enumerable/configurable and name a getter or a setter
    /// (no value, no writable), with no own getter.
    fn accessor_desc(&self, d: Tok, late: Option<&Late>) -> bool {
        let Some(MapKeys { keys, .. }) = self.exact_keys_if(d, late, |_, _| true) else {
            return false;
        };
        let TokKind::Obj(tm, _) = self.toks[d as usize] else {
            return false;
        };
        let names: Vec<&str> = keys
            .iter()
            .map(|&a| self.atoms[a as usize].as_str())
            .collect();
        self.tmpls[tm as usize].accessor_keys.is_empty()
            && names
                .iter()
                .all(|k| matches!(*k, "get" | "set" | "enumerable" | "configurable"))
            && names.iter().any(|k| matches!(*k, "get" | "set"))
    }

    /// Define `key` of `o` by accessor descriptor `d`.
    fn define_by_accessor(&mut self, d: Tok, o: NodeId, key: Atom, reason: u32) {
        let fresh = !self.define_en.contains_key(&(o, key));
        let en = self.define_enumerable(o, key);
        if self.define_on.insert((o, key, false)) || fresh {
            self.cons(
                o,
                Cons::DefineKey {
                    key,
                    data: false,
                    reason,
                    en,
                },
            );
        }
        let va = self.atom("value");
        self.tok_load(d, Key::Named(va));
        self.define_accessors(d, o, key);
        // The literal's own `get`, or none (`accessor_desc`: exact keys).
        let ga = self.atom("get");
        let born = matches!(self.toks[d as usize], TokKind::Obj(tm, _)
            if self.tmpls[tm as usize].birth_keys.contains(&ga));
        let get = match born {
            true => self.field_r(d, ga),
            false => self.prim_src(prim::UNDEF, "undef"),
        };
        self.cons(o, Cons::NoGetter { key, get });
    }

    /// Define `key` of `o` by descriptor `d` as data: its value stored under
    /// `key` (a descriptor of any other shape may still name get/set).
    fn define_by_data(&mut self, d: Tok, o: NodeId, key: Atom, site: SiteId, reason: u32) {
        if !self.desc_data.insert((o, key, d)) {
            return;
        }
        let fresh = !self.define_en.contains_key(&(o, key));
        let en = self.define_enumerable(o, key);
        if self.define_on.insert((o, key, true)) || fresh {
            self.cons(
                o,
                Cons::DefineKey {
                    key,
                    data: true,
                    reason,
                    en,
                },
            );
        }
        let va = self.atom("value");
        let v = self.tok_load(d, Key::Named(va));
        // The numeric class (`NUM_KEY`, rule R-MAP-KEYS) is a numeric name
        // of unknown value: the store of a Number key (`elem_key`).
        let k = match self.atoms[key as usize] == NUM_KEY {
            true => self.elem_key(),
            false => Key::Named(key),
        };
        self.cons(
            o,
            Cons::Store {
                key: k,
                src: v,
                site,
                region: self.thrown,
            },
        );
        self.define_accessors(d, o, key);
    }

    /// The node of what the descriptors defining `key` of `o` hold under
    /// `enumerable` (`Cons::DefineKey::en`): one definition stands for all.
    pub(super) fn define_enumerable(&mut self, o: NodeId, key: Atom) -> NodeId {
        if let Some(&n) = self.define_en.get(&(o, key)) {
            return n;
        }
        let n = self.node_l("define-enumerable");
        self.define_en.insert((o, key), n);
        n
    }

    fn define_accessors(&mut self, d: Tok, o: NodeId, key: Atom) {
        // DECISIONS 242(2): ToPropertyDescriptor reads all six descriptor
        // keys, which no descriptor owns at once (get and value exclude
        // each other): some read reaches its chain. Each read is a [[Get]]
        // (`DESCRIPTOR_KEYS`): `value` is read by the caller, get and set
        // below, the three flags here.
        for name in DESCRIPTOR_KEYS {
            let a = self.atom(name);
            self.note_chain_miss(d, Key::Named(a));
            if matches!(name, "enumerable" | "configurable" | "writable") {
                let v = self.tok_load(d, Key::Named(a));
                if name == "enumerable" {
                    let en = self.define_enumerable(o, key);
                    self.edge(v, en);
                }
            }
        }
        for (name, setter) in [("get", false), ("set", true)] {
            let a = self.atom(name);
            let f = self.tok_load(d, Key::Named(a));
            self.cons(
                f,
                Cons::Accessor {
                    holder: o,
                    key,
                    setter,
                },
            );
        }
    }

    /// GLOBK3 (`Cons::DefineAnyKey`): `Object.defineProperty(o, k, d)` under
    /// a computed key, decided again as `o`, `k` or the setter grows.
    /// On the global object (ECMA-262 20.1.2.4 -> 7.3.8 -> 10.1.6.3
    /// ValidateAndApplyPropertyDescriptor; 9.1.1.4: the global object is
    /// an ordinary object whose properties are the global bindings), with a
    /// key proven never a Symbol (ToPropertyKey 7.1.19 of a primitive other
    /// than a Symbol is a String; an object key keeps the old path) and no
    /// setter: the define creates or replaces one string-named own
    /// property of the global object and writes nothing else. Its `value`,
    /// and what a call of its `get` with `this` = the global object
    /// returns (a [[Get]] of an accessor, 10.1.8.1 OrdinaryGet step 7),
    /// join the global's define field (`global_def_field`), which every
    /// global binding read takes beside its original (a define that fails
    /// or comes later keeps the original). `undefined` / `NaN` / `Infinity`
    /// are non-configurable, non-writable (19.1): the define throws a
    /// TypeError (`global_any_names` leaves them out). `__proto__` is no
    /// exception: [[DefineOwnProperty]] never runs the `__proto__` setter.
    /// Rule KEY-SYM (defines): a key that may be a Symbol and is otherwise
    /// one of finitely many String spellings (`split_sym_key`: no object, no
    /// ⊤, no Number) stays that Symbol or is that String (7.1.19), so the
    /// define (direct or a value call) creates or replaces one own property
    /// under one of them (10.1.6.3). Its String spellings are defined by
    /// name. On the global object its Symbol part carries the data value
    /// under the any-Symbol shape. Accessors run on overlapping property
    /// accesses with their actual receiver (10.1.8.1, 10.1.9.2). Neither
    /// kind of definition names a String binding or seeds E5.
    pub(crate) fn define_computed_key(&mut self, d: DefineAny) {
        let kn = &self.nodes[d.key as usize];
        // A key node with no value yet: no define has run (the rule runs
        // again when it grows). Deciding now would take the computed path
        // before the first String constant arrives.
        if kn.prim == 0 && kn.pts.is_empty() {
            return;
        }
        // Rule KEY-SYM (defines): a key that may be a Symbol and is
        // otherwise finitely many String spellings (`split_sym_key`).
        let split = self.split_sym_key(d.key);
        let sym = split.is_some();
        // A value call (`desc`): a key of String constants defines each by
        // name, as the direct call does; any other key the computed-key path
        // on every receiver, as before (the named defines kept beside it).
        // A key that may be a Symbol: its String spellings by name, its
        // Symbol on the KEY-SYM path below, as the direct call takes it.
        if d.desc != NO_NODE {
            let named = match &split {
                Some(atoms) => Some(atoms.clone()),
                None => self.const_str_keys(d.key),
            };
            match named {
                Some(atoms) => {
                    for a in atoms {
                        if self.global_key_def_done.insert((d.id(), a)) {
                            let c = Cons::DefineDesc {
                                o: d.o,
                                key: a,
                                site: d.site,
                                reason: d.reason,
                            };
                            self.cons(d.desc, c);
                        }
                    }
                }
                None => {
                    let star = self.atom(crate::STAR_KEY);
                    self.define_on.insert((d.o, star, true));
                    for t in self.nodes[d.o as usize].pts.to_sorted() {
                        if !self.define_shaped_key(d, t) {
                            self.define_any_old(d, t);
                        }
                    }
                    return;
                }
            }
            if !sym {
                return;
            }
        }
        let kn = &self.nodes[d.key as usize];
        let str_key = !sym && kn.pts.is_empty() && kn.prim & prim::SYMBOL == 0;
        // A `set` that is not callable (nor undefined) makes the define
        // throw (ToPropertyDescriptor 6.2.6.5 step 15.b): no define.
        let no_set = !self.may_hold_callable(d.set);
        let ok = sym || (str_key && no_set && !self.global_any_off);
        // E5 exact key set: a key that is one of finitely many String
        // constants defines exactly those keys (each as a named define does).
        // A key that may be a Symbol: its String spellings (none for a value
        // call, which defined them above).
        let exact = match (&split, no_set) {
            (_, false) => None,
            (Some(_), true) if d.desc != NO_NODE => Some(Vec::new()),
            (Some(atoms), true) => Some(atoms.clone()),
            (None, true) => self.exact_global_keys(d.key),
        };
        // R-ANNEXB-ANY: the key may be any name.
        let unknown = d.annexb && !sym && self.const_str_keys(d.key).is_none();
        let mut unknown_on = false;
        // Per receiver: `o` may also hold what a read of `globalThis`
        // yields after such a define (`globalThis` is configurable).
        let mut glob = None;
        let syms = match sym && !self.symdef_off {
            true => self.known_syms(d.key),
            false => None,
        };
        for t in self.nodes[d.o as usize].pts.to_sorted() {
            match crate::builtins::global_object(self, t) && (ok || (!sym && exact.is_some())) {
                true => glob = Some(t),
                // Rule R-SYM-DEFINE: a key whose Symbols each have a known
                // identity (`known_syms`, rule SYM-ID) beside finitely many
                // String spellings defines each by name on an ordinary
                // receiver of the program (`exact_key_define_holder`) and on
                // a function of the program, as a store under that key does
                // (SYM-ID, `Cons::StoreIndexed`). ToPropertyKey keeps a
                // Symbol (ECMA-262 7.1.19), a Symbol is never a String key,
                // and a function's [[DefineOwnProperty]] is the ordinary one
                // (10.2, 10.1.6.3): the define creates or replaces that one
                // own property and writes no other key. (zod `$constructor`:
                // `Object.defineProperty(_, Symbol.hasInstance, ..)` on a
                // returned function took the any-key path, so a for-in over
                // `_.prototype` copied every value of `_`.)
                false if syms.is_some() && self.sym_define_holder(t) => {
                    for &a in syms.as_ref().unwrap() {
                        self.ordinary_define_part(d, t, Key::Named(a));
                    }
                    if d.desc == NO_NODE {
                        for &a in split.as_ref().unwrap() {
                            self.ordinary_define_part(d, t, Key::Named(a));
                        }
                    }
                }
                false if sym && self.ordinary_symbol_holder(t) => {
                    let shape = self.any_symbol_shape();
                    self.install_symbol_accessors(d, t);
                    self.ordinary_define_part(d, t, Key::Any(shape));
                    if d.desc == NO_NODE {
                        for &a in split.as_ref().unwrap() {
                            self.ordinary_define_part(d, t, Key::Named(a));
                        }
                    }
                }
                false
                    if d.desc == NO_NODE
                        && self.exact_key_define_holder(t)
                        && self.const_str_keys(d.key).is_some() =>
                {
                    for a in self.const_str_keys(d.key).unwrap() {
                        self.ordinary_define_part(d, t, Key::Named(a));
                    }
                }
                false if unknown => {
                    self.define_any_marks(d, t, true);
                    unknown_on = true;
                }
                false => {
                    if !self.define_shaped_key(d, t) {
                        self.define_any_old(d, t);
                    }
                }
            }
        }
        if unknown_on {
            self.unknown_annexb_accessor(d);
        }
        let Some(g) = glob else {
            return;
        };
        if sym {
            // The value-call path installed all finite String alternatives
            // above. A direct define with a possible setter installs its
            // descriptor under each such name.
            if d.desc == NO_NODE {
                let atoms = split.as_deref().unwrap();
                if !atoms.is_empty() {
                    if no_set {
                        self.define_global_keys(d, g, atoms);
                    } else {
                        self.define_global_named_descriptor(d, g, atoms);
                    }
                }
            }
            self.define_global_sym(d, g);
            return;
        }
        if let Some(atoms) = exact {
            self.define_global_keys(d, g, &atoms);
            return;
        }
        if !self.global_def_done.insert(d.id()) {
            return;
        }
        self.global_defs.push((d, g));
        let gd = crate::builtins::global_def_field(self);
        self.global_define_into(d, g, gd);
    }

    /// Rule KEY-SYM (defines): the keys of a define whose key node `k` may
    /// be a Symbol, holds no object and no ⊤, and is otherwise one of
    /// finitely many String constants (`const_str_keys`), `undefined`,
    /// `null` or a Boolean: ToPropertyKey (ECMA-262 7.1.19) keeps a Symbol
    /// and is ToString (7.1.17) of the rest. The String spellings (no
    /// solver mark, no `navigator`: its reads take the define field); `None`
    /// for any other key (a Number spells unknown digits) or one that is
    /// never a Symbol.
    fn split_sym_key(&mut self, k: NodeId) -> Option<Vec<Atom>> {
        let kn = &self.nodes[k as usize];
        let p = kn.prim;
        let rest = prim::STR | prim::UNDEF | prim::NULL | prim::BOOL;
        if !kn.pts.is_empty() || p & prim::SYMBOL == 0 || p & !(rest | prim::SYMBOL) != 0 {
            return None;
        }
        let strs = kn.strs;
        let mut atoms = Vec::new();
        if p & prim::STR != 0 {
            if strs & !crate::model::STRS_RUN < crate::model::STRS_SET0 {
                return None;
            }
            atoms = self.flat_atoms(strs);
            if atoms.iter().any(|&a| self.atom_is_mark(a)) {
                return None;
            }
        }
        for (bit, n) in [
            (prim::UNDEF, "undefined"),
            (prim::NULL, "null"),
            (prim::TRUE, "true"),
            (prim::FALSE, "false"),
        ] {
            if p & bit != 0 {
                let a = self.atom(n);
                if !atoms.contains(&a) {
                    atoms.push(a);
                }
            }
        }
        let named = |a: &Atom| {
            let n = &self.atoms[*a as usize];
            n != "navigator" && n != crate::STAR_KEY
        };
        atoms.iter().all(named).then_some(atoms)
    }

    fn ordinary_symbol_holder(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[tm as usize].kind,
                TmplKind::Class { .. } | TmplKind::Lit { .. } | TmplKind::ObjCreate { .. } | TmplKind::FnInst { .. }))
    }

    /// Rule DEFKEY-PROTO: a receiver on which a define whose key node holds
    /// finitely many String constants (`const_str_keys`) defines each of
    /// them by name, as a define under a literal key does: an ordinary
    /// object of the program (`ordinary_symbol_holder`) and a class
    /// prototype (an ordinary object, made by OrdinaryObjectCreate in
    /// ClassDefinitionEvaluation, ECMA-262 15.7.14). ToPropertyKey of a
    /// String is that String (7.1.19), so `Object.defineProperty(o, k, d)`
    /// creates or replaces the own property under one of the constants
    /// (20.1.2.4 -> 7.3.8 -> 10.1.6.3) and writes no other key. (A
    /// decorator helper's `__defProp(target, key, desc)`, its key a
    /// parameter that holds one member name per call, took the any-key
    /// path on a class prototype: every decorated member's value under
    /// every key of the prototype.) Rule DEFKEY-CLASS: a class constructor
    /// too, a function object (15.7.14 ClassDefinitionEvaluation, 10.2.3
    /// OrdinaryFunctionCreate) whose [[DefineOwnProperty]] is the ordinary
    /// one (10.2: only [[Call]] and [[Construct]] are its own), as rule
    /// CLASS-SHAPE splits it for a shaped key.
    /// Rule R-SYM-DEFINE: the receivers on which a define under Symbols of
    /// known identity defines each by name: the DEFKEY-PROTO receivers and
    /// a function of the program (an ordinary function object, 10.2).
    fn sym_define_holder(&self, t: Tok) -> bool {
        self.exact_key_define_holder(t) || (matches!(self.toks[t as usize], TokKind::Func(..)))
    }

    fn exact_key_define_holder(&self, t: Tok) -> bool {
        self.ordinary_symbol_holder(t)
            || (matches!(
                self.toks[t as usize],
                TokKind::Proto(_) | TokKind::ClassObj(_)
            ))
    }

    /// Rule DEF-SHAPE: `Object.defineProperty(o, k, d)` (direct or a value
    /// call) whose key node holds Strings of known shape only (`key_entry_shapes`:
    /// constants and solver prefix, suffix, infix and exclusion entries, rule
    /// M3), beside `undefined`, `null` and the Booleans (rule K8). ToPropertyKey
    /// of a String is that String and of the others their names (ECMA-262
    /// 7.1.19, 7.1.17), so the define creates or replaces the one own property
    /// under a name the key spells (20.1.2.4 -> 7.3.8 -> 10.1.6.3
    /// ValidateAndApplyPropertyDescriptor) and writes no other key: a
    /// constant defines by name, an entry of a shape under that shape (the
    /// store `o[k] = v` under the same key takes, `key_store_node`), never
    /// under any key. Taken for a data define (no `get` or `set` that may
    /// hold a function; the rule runs again as they grow and then adds the
    /// any-key path) on a receiver every shape splits (`shape_splits`);
    /// any other define keeps `define_any_old`. True when taken.
    fn define_shaped_key(&mut self, d: DefineAny, t: Tok) -> bool {
        if d.accessor || self.may_hold_callable(d.get) || self.may_hold_callable(d.set) {
            return false;
        }
        // A Number or BigInt key defines a numeric name, which this rule
        // does not write (`key_entry_shapes` leaves that part to its reader).
        if self.nodes[d.key as usize].prim & (prim::NUM | prim::BIGINT) != 0 {
            return false;
        }
        let Some(entries) = self.key_entry_shapes(d.key) else {
            return false;
        };
        let mut keys = Vec::with_capacity(entries.len() + 4);
        for (a, s) in entries {
            if !self.atom_is_mark(a) {
                keys.push(Key::Named(a));
                continue;
            }
            if self.shape_splits(t, Key::Any(s)).is_none() {
                return false;
            }
            keys.push(Key::Any(s));
        }
        let p = self.nodes[d.key as usize].prim;
        for (bit, n) in [
            (prim::UNDEF, "undefined"),
            (prim::NULL, "null"),
            (prim::TRUE, "true"),
            (prim::FALSE, "false"),
        ] {
            if p & bit != 0 {
                keys.push(Key::Named(self.atom(n)));
            }
        }
        // A named part on a receiver with no shaped part: the DEFKEY-PROTO
        // receivers only, as the define under String constants takes them.
        if !keys.iter().any(|k| matches!(k, Key::Any(_))) && !self.exact_key_define_holder(t) {
            return false;
        }
        for key in keys {
            self.ordinary_define_part(d, t, key);
        }
        true
    }

    fn ordinary_define_part(&mut self, d: DefineAny, t: Tok, key: Key) {
        if self.ordinary_def_holders.contains_key(&(d.id(), t, key)) {
            return;
        }
        let h = self.node_l("ordinary-define-holder");
        self.ordinary_def_holders.insert((d.id(), t, key), h);
        self.add_tok(h, t);
        match key {
            Key::Any(_) => self.cons(
                h,
                Cons::Hard {
                    kind: Hard::E5DefineProperty,
                    reason: d.reason,
                },
            ),
            Key::Named(a) => {
                self.cons(
                    h,
                    Cons::DefineKey {
                        key: a,
                        data: !d.accessor,
                        reason: d.reason,
                        en: d.en,
                    },
                );
                if d.accessor {
                    self.cons(h, Cons::NoGetter { key: a, get: d.get });
                }
                for (src, setter) in [(d.get, false), (d.set, true)] {
                    self.cons(
                        src,
                        Cons::Accessor {
                            holder: h,
                            key: a,
                            setter,
                        },
                    );
                }
            }
        }
        if !d.accessor {
            self.cons(
                h,
                Cons::Store {
                    key,
                    src: d.value,
                    site: d.site,
                    region: self.thrown,
                },
            );
        }
    }

    fn symbol_holder(&mut self, t: Tok) -> Tok {
        if crate::builtins::global_object(self, t) {
            self.tok(TokKind::Builtin(BuiltinNs::GlobalThis))
        } else {
            t
        }
    }

    /// The Symbol part of a global definition. The data value is a shaped
    /// store. Descriptor functions join the getter and setter for that shape.
    fn define_global_sym(&mut self, d: DefineAny, g: Tok) {
        // The key is stable on this arm, but its descriptor functions
        // grow independently. Revisit those even after installing the value.
        self.install_symbol_accessors(d, g);
        if !self.global_sym_def_done.insert(d.id()) {
            return;
        }
        // [[DefineOwnProperty]] updates the property directly. Sending the
        // definition through [[Set]] could call the setter being installed.
        let shape = self.any_symbol_shape();
        let v = crate::builtins::global_any_field(self, shape);
        if !d.accessor {
            self.edge(d.value, v);
        }
        // An accessor with no getter reads undefined (10.1.8.1).
        self.add_prim(v, prim::UNDEF);
    }

    fn define_global_named_descriptor(&mut self, d: DefineAny, g: Tok, atoms: &[Atom]) {
        for &a in atoms {
            // Accessors can arrive after the initial data/getter projection.
            // Their node-to-holder constraints must remain live in that case.
            if !crate::builtins::global_any_names(&self.atoms[a as usize]) {
                continue;
            }
            if !self.global_named_accessor_done.insert((d.id(), a)) {
                continue;
            }
            let h = self.node_l("named-define-holder");
            self.add_tok(h, g);
            self.cons(
                h,
                Cons::DefineKey {
                    key: a,
                    data: !d.accessor,
                    reason: d.reason,
                    en: d.en,
                },
            );
            if !d.accessor {
                let field = crate::builtins::global_field(self, g, a);
                self.edge(d.value, field);
            }
            for (f, setter) in [(d.get, false), (d.set, true)] {
                self.cons(
                    f,
                    Cons::Accessor {
                        holder: h,
                        key: a,
                        setter,
                    },
                );
            }
        }
    }

    fn install_symbol_accessors(&mut self, d: DefineAny, t: Tok) {
        if !self.may_hold_callable(d.get) && !self.may_hold_callable(d.set) {
            return;
        }
        let holder = self.symbol_holder(t);
        let (get, set) = match self.symbol_descriptors.get(&holder).copied() {
            Some(nodes) => nodes,
            None => {
                let nodes = (
                    self.node_l("global-symbol-getter"),
                    self.node_l("global-symbol-setter"),
                );
                self.symbol_descriptors.insert(holder, nodes);
                // Demand recorded before the descriptor appeared.
                for (origin, act) in self.symbol_uses.get(&holder).cloned().unwrap_or_default() {
                    self.call_symbol_accessor(origin, act, nodes);
                }
                // Named symbol walks may have been deferred on other
                // receivers before this holder acquired its descriptor.
                let shape = self.any_symbol_shape();
                let names: Vec<_> = (0..self.atoms.len() as Atom)
                    .filter(|&a| self.key_may_name(Key::Any(shape), a))
                    .collect();
                for a in names {
                    self.add_accessor_atom(a);
                }
                nodes
            }
        };
        let had_setter = !self.nodes[set as usize].pts.is_empty();
        for (src, dst) in [(d.get, get), (d.set, set)] {
            for t in self.nodes[src as usize].pts.to_sorted() {
                if crate::builtins::accessor_callable(self, t) {
                    self.add_tok(dst, t);
                }
            }
        }
        if !had_setter && !self.nodes[set as usize].pts.is_empty() {
            for (_, act) in self.symbol_uses.get(&holder).cloned().unwrap_or_default() {
                if let ChainAct::Store(src, _) = act {
                    self.store_live(src);
                }
            }
        }
    }

    pub(super) fn overlaps_global_symbol(&mut self, key: Key) -> bool {
        let shape = self.any_symbol_shape();
        match key {
            Key::Named(a) => self.key_may_name(Key::Any(shape), a),
            Key::Any(other) => self.shapes_meet(shape, other),
        }
    }

    /// The access reaches this holder. OrdinaryGet and OrdinarySet use
    /// the original receiver, and keep the exception in the access's region.
    pub(super) fn symbol_access(&mut self, origin: Tok, holder: Tok, key: Key, act: ChainAct) {
        if !(crate::builtins::global_object(self, holder) || self.ordinary_symbol_holder(holder))
            || !self.overlaps_global_symbol(key)
        {
            return;
        }
        let holder = self.symbol_holder(holder);
        if !self
            .symbol_uses
            .entry(holder)
            .or_default()
            .insert((origin, act))
        {
            return;
        }
        if let Some(nodes) = self.symbol_descriptors.get(&holder).copied() {
            self.call_symbol_accessor(origin, act, nodes);
        }
    }

    /// Access `act` on `origin` runs the holder's getter `get` or setter `set`.
    ///
    /// Rule R-ACC-RECV, as for a named accessor (`acc_sub`): one call per
    /// (holder, receiver layout), which each access joins with edges. A call
    /// per access has no end: a getter that is `Object.prototype.toString`
    /// reads `@@toStringTag` of its receiver, a new access of this holder.
    fn call_symbol_accessor(&mut self, origin: Tok, act: ChainAct, (get, set): (NodeId, NodeId)) {
        let (setter, region) = match act {
            ChainAct::Lookup { dst, setter } => {
                self.edge(if setter { set } else { get }, dst);
                return;
            }
            ChainAct::Load(_, region) => (false, region),
            ChainAct::Call(call) => (false, self.calls[call as usize].region),
            ChainAct::Store(src, region) => {
                if !self.nodes[set as usize].pts.is_empty() {
                    self.store_live(src);
                }
                (true, region)
            }
        };
        let callee = if setter { set } else { get };
        let key = (callee, self.recv_lay(origin));
        let (call, this, made) = match self.symbol_calls.get(&key) {
            Some(&(call, this)) => (call, this, false),
            None => {
                let this = self.node_l("symbol-accessor-this");
                let args = match setter {
                    true => vec![self.node_l("symbol-accessor-arg")],
                    false => vec![],
                };
                let ret = self.node_l("symbol-accessor-ret");
                let raise = self.node_l("symbol-accessor-raise");
                let call = self.acc_call(this, args, ret, raise);
                // Rule R-FRESH-ROOT: the birth call of the layout's first
                // origin is the call's program site.
                self.calls[call as usize].site = self.tok_call_site(call, origin);
                self.symbol_calls.insert(key, (call, this));
                (call, this, true)
            }
        };
        self.add_tok(this, origin);
        let c = &self.calls[call as usize];
        let (ret, raise, arg) = (c.ret, c.region, c.args.first().copied());
        self.edge(raise, region);
        match act {
            ChainAct::Load(dst, _) => self.edge(ret, dst),
            ChainAct::Call(call) => self.bind_via(ret, call, origin),
            ChainAct::Store(src, _) => self.edge(src, arg.expect("a setter's argument")),
            ChainAct::Lookup { .. } => unreachable!("a descriptor query runs no accessor"),
        }
        if made {
            self.cons(callee, Cons::Call { call });
        }
    }

    /// What a call of `get` with `this` = the objects of node `this` returns
    /// (a [[Get]] of an accessor, ECMA-262 10.1.8.1 OrdinaryGet step 7)
    /// flows into `ret`: a call site of its own, whose callee node `callee`
    /// takes `get` once `this` holds an object. The Get that runs the getter
    /// has a receiver (OrdinaryGet step 7: Call(getter, Receiver)): a getter
    /// no Get reaches never runs, nor do its effects.
    pub(crate) fn getter_ret(&mut self, get: NodeId, this: NodeId, ret: NodeId, callee: NodeId) {
        self.cons(
            this,
            Cons::Guard {
                test: crate::model::guard::TRUTHY,
                from: get,
                dst: callee,
            },
        );
        let call = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Node(this),
            args: vec![],
            spread: vec![],
            ret,
            site: call,
            region: self.thrown,
            fwd_of: None,
            own_to: None,
        });
        self.why_mint(call, None, u32::MAX);
        self.cons(callee, Cons::Call { call });
    }

    /// A computed-key define `d` taken onto the global object `g`: its
    /// `value` and what a call of its `get` with `this` = `g` returns join
    /// `gd`.
    fn global_define_into(&mut self, d: DefineAny, g: Tok, gd: NodeId) {
        if !d.accessor {
            self.edge(d.value, gd);
        }
        // An accessor without `get` reads `undefined` (10.1.8.1 step 6).
        self.add_prim(gd, prim::UNDEF);
        let ret = self.node_l("global-define-get-ret");
        self.edge(ret, gd);
        let call = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Tok(g),
            args: vec![],
            spread: vec![],
            ret,
            site: call,
            region: self.thrown,
            fwd_of: None,
            own_to: None,
        });
        self.why_mint(call, Some(g), u32::MAX);
        self.cons(d.get, Cons::Call { call });
    }

    /// E5 exact key set: the keys a define's key node `k` may be, when it
    /// holds only String constants, finitely many (`Node::strs`, exact). ToPropertyKey of a String is that String
    /// (ECMA-262 7.1.19), so the define names one of them (20.1.2.4 step 2).
    /// `navigator` keeps the computed path (its reads take the define field,
    /// `global_def_nav_read`); any other node: `None`, a computed key. The
    /// node only grows: a later non-constant makes the define computed
    /// (`define_computed_key` runs again), the named writes kept beside it.
    fn exact_global_keys(&mut self, k: NodeId) -> Option<Vec<Atom>> {
        let atoms = self.const_str_keys(k)?;
        let named = |a: &Atom| {
            let n = &self.atoms[*a as usize];
            n != "navigator" && n != crate::STAR_KEY
        };
        atoms.iter().all(named).then_some(atoms)
    }

    /// The keys key node `k` may be when it holds only String constants,
    /// finitely many (`Node::strs`, exact); else `None`.
    pub(super) fn const_str_keys(&mut self, k: NodeId) -> Option<Vec<Atom>> {
        let kn = &self.nodes[k as usize];
        if !kn.pts.is_empty() || kn.prim != prim::STR {
            return None;
        }
        if kn.strs & !crate::model::STRS_RUN < crate::model::STRS_SET0 {
            return None;
        }
        // A solver spelling (a prefix, suffix, infix or exclusion entry,
        // the any-String entry of a reflective key among them) is no
        // constant: it names the keys of its shape, not itself.
        // A span is its members, each a constant (listed, R-SUBSTR-SPAN).
        let strs = kn.strs;
        let atoms = self.flat_atoms(strs);
        if atoms.iter().any(|&a| self.atom_is_mark(a)) {
            return None;
        }
        Some(atoms)
    }

    /// E5 exact key set (`Cons::DefineAnyKey` whose key is one of finitely
    /// many String constants, no setter, whole program): on the global
    /// object (9.1.1.4) the define creates or replaces the own property
    /// under one of `atoms` and writes no other key (10.1.6.3
    /// ValidateAndApplyPropertyDescriptor). Each key's global field takes
    /// the descriptor's `value` and what a call of its `get` with `this` =
    /// the global object returns, as a named define does; no any-key write.
    /// `undefined` / `NaN` / `Infinity` are non-configurable (19.1): the
    /// define throws a TypeError and writes nothing there.
    fn define_global_keys(&mut self, d: DefineAny, g: Tok, atoms: &[Atom]) {
        let ret = match self.global_key_def_ret.get(&d.id()) {
            Some(&r) => r,
            None => {
                let ret = self.node_l("global-define-named-get-ret");
                self.global_key_def_ret.insert(d.id(), ret);
                let call = self.calls.len() as CallId;
                self.calls.push(CallSite {
                    arg_list: crate::model::ArgList::Complete,
                    ordered_spreads: Vec::new(),
                    first_arg_fixed: false,
                    spread_pos: None,
                    this: ThisArg::Tok(g),
                    args: vec![],
                    spread: vec![],
                    ret,
                    site: call,
                    region: self.thrown,
                    fwd_of: None,
                    own_to: None,
                });
                self.why_mint(call, Some(g), u32::MAX);
                self.cons(d.get, Cons::Call { call });
                ret
            }
        };
        for &a in atoms {
            if matches!(
                self.atoms[a as usize].as_str(),
                "undefined" | "NaN" | "Infinity"
            ) {
                continue;
            }
            if !self.global_key_def_done.insert((d.id(), a)) {
                continue;
            }
            let f = crate::builtins::global_field(self, g, a);
            if !d.accessor {
                self.edge(d.value, f);
            }
            // An accessor without `get` reads `undefined` (10.1.8.1 step 6).
            self.add_prim(f, prim::UNDEF);
            self.edge(ret, f);
        }
    }

    /// May node `n` (a descriptor's `get` or `set`) hold a function: ⊤, a
    /// program function, or a callable builtin (`accessor_callable`)?
    pub(super) fn may_hold_callable(&self, n: NodeId) -> bool {
        self.nodes[n as usize]
            .pts
            .to_sorted()
            .into_iter()
            .any(|t| crate::builtins::accessor_callable(self, t))
    }

    /// GLOBK3: the old path of a computed-key define for receiver `t`: the
    /// define's holder node (one per define) takes `t`; on it E5 HARD, the
    /// `value` under any key, the get / set installed under the
    /// computed-key star, as `o` had before.
    pub(crate) fn define_any_old(&mut self, d: DefineAny, t: Tok) {
        // PROCON4: a data descriptor (its `get` and `set` hold no function;
        // the rule runs again as either grows) under a computed key on a
        // host object whose own properties the realm declares
        // (`builtins::realm_declares_own_props`: `console`, next's
        // `Object.defineProperty(console, methodName, { value: wrapper })`)
        // creates or replaces one own data property of that object with the
        // descriptor's value (ECMA-262 20.1.2.4 -> 10.1.6.3
        // ValidateAndApplyPropertyDescriptor) and writes nothing else: the
        // store of `value` under any key, a write whose value the solver
        // names (a read of a declared key takes the declared value and it).
        // No accessor is installed, so no E5 HARD.
        let host = !d.accessor
            && !self.may_hold_callable(d.get)
            && !self.may_hold_callable(d.set)
            && matches!(self.toks[t as usize],
                TokKind::Builtin(ns) if crate::builtins::realm_declares_own_props(ns));
        if host {
            // ToPropertyKey (7.1.19) of a key that holds only finitely many
            // String constants is one of them (`const_str_keys`): the define
            // replaces the own property under that key alone, one store per
            // constant. Any other key stores under any key. The key node
            // only grows: a later non-constant adds the any-key store, the
            // named ones kept beside it.
            let keys: Vec<Option<Atom>> = match self.const_str_keys(d.key) {
                Some(atoms)
                    if atoms
                        .iter()
                        .all(|&a| self.atoms[a as usize] != crate::STAR_KEY) =>
                {
                    atoms.into_iter().map(Some).collect()
                }
                _ => vec![None],
            };
            for a in keys {
                if let Some(&h) = self.define_any_host.get(&(d.id(), a)) {
                    self.add_tok(h, t);
                    continue;
                }
                let h = self.node_l("define-any-host");
                self.define_any_host.insert((d.id(), a), h);
                self.add_tok(h, t);
                let key = a.map_or_else(Key::any, Key::Named);
                self.cons(
                    h,
                    Cons::Store {
                        key,
                        src: d.value,
                        site: d.site,
                        region: self.thrown,
                    },
                );
            }
            return;
        }
        self.define_any_marks(d, t, false);
    }

    /// Rule R-ANNEXB-ANY: `o.__defineGetter__(k, f)` / `__defineSetter__`
    /// under a key that may be any name. ECMA-262 B.2.2.2 / B.2.2.3 define
    /// an accessor under ToPropertyKey(k) when `f` is callable (step 2, else
    /// a TypeError and no define). Which key, and which of the functions
    /// `f` may be, is one unknown accessor per receiver: each receiver
    /// (`define_any_marks`) has an accessor of unknown function value under
    /// any key, and the functions escape, so that value may be any of them,
    /// run with any `this` and arguments. A call of any method of
    /// `Object.prototype` (a member read under an unknown key) reaches here
    /// with every function its second argument holds: naming each as the
    /// accessor of each key of each receiver made the result of every
    /// function a value of every field, and so again a receiver, a function
    /// and an argument of such a call.
    fn unknown_annexb_accessor(&mut self, d: DefineAny) {
        let (h, _) = self.define_any_old[&(d.id(), true)];
        let star = self.atom(crate::STAR_KEY);
        let reason = self.reason("E5 __defineGetter__ argument");
        for (from, setter) in [(d.get, false), (d.set, true)] {
            let fs: Vec<Tok> = self.nodes[from as usize]
                .pts
                .to_sorted()
                .into_iter()
                .filter(|&f| crate::builtins::accessor_callable(self, f))
                .collect();
            if fs.is_empty() {
                continue;
            }
            self.cons(
                h,
                Cons::AccessorInstall {
                    key: star,
                    f: TOP,
                    setter,
                    from,
                },
            );
            for f in fs {
                if f != TOP {
                    self.escape(f, reason);
                }
            }
        }
    }

    /// The holder node of computed-key define `d` takes receiver `t`, with
    /// the marks of a define under any key. `unknown`: no function of `d` is
    /// installed by name (`unknown_annexb_accessor`).
    fn define_any_marks(&mut self, d: DefineAny, t: Tok, unknown: bool) {
        // On an ordinary object of the program the define writes what the
        // descriptor names, under any key: the store and the accessors
        // below, and `undefined` for an accessor without `get` (10.1.8.1
        // step 6). The rule runs again as `get` and `set` grow.
        let named = self.ordinary_symbol_holder(t);
        if named {
            if self.any_define_marked.insert((d.id(), t)) {
                self.mark_hard_any_define(t, d.reason);
            }
            if self.nodes[d.get as usize].prim & prim::UNDEF != 0 || self.may_hold_callable(d.set) {
                let any = self.any_key_node(t);
                self.add_prim(any, prim::UNDEF);
            }
        }
        let (h, hard) = match self.define_any_old.get(&(d.id(), unknown)) {
            Some(&hs) => hs,
            None => {
                let h = self.node_l("define-any-holder");
                let hard = self.node_l("define-any-hard");
                self.define_any_old.insert((d.id(), unknown), (h, hard));
                self.cons(
                    hard,
                    Cons::Hard {
                        kind: Hard::E5DefineProperty,
                        reason: d.reason,
                    },
                );
                if !unknown {
                    self.define_any_installs(d, h);
                }
                (h, hard)
            }
        };
        if !named {
            self.add_tok(hard, t);
        }
        self.add_tok(h, t);
    }

    /// The writes of a computed-key define on its receivers `h`: the
    /// descriptor's value under any key, its get / set under the
    /// computed-key star.
    fn define_any_installs(&mut self, d: DefineAny, h: NodeId) {
        if !d.accessor {
            self.cons(
                h,
                Cons::Store {
                    key: Key::any(),
                    src: d.value,
                    site: d.site,
                    region: self.thrown,
                },
            );
        }
        let star = self.atom(crate::STAR_KEY);
        for (f, setter) in [(d.get, false), (d.set, true)] {
            self.cons(
                f,
                Cons::Accessor {
                    holder: h,
                    key: star,
                    setter,
                },
            );
        }
    }

    /// Map `t` defines its own values under a computed key: they join
    /// `descs` (whose get/set are installed under `*` and whose value is
    /// `value`, by generation), and `o` is E5 HARD with `value` stored under
    /// any key (once per `descs`).
    pub(super) fn define_any_key(
        &mut self,
        t: Tok,
        o: NodeId,
        descs: NodeId,
        value: NodeId,
        site: SiteId,
        reason: u32,
    ) {
        if !self.define_any.insert((descs, t)) {
            return;
        }
        self.own_values_of(t, descs);
        self.define_any_on(o, descs, value, site, reason);
    }

    pub(super) fn define_any_on(
        &mut self,
        o: NodeId,
        descs: NodeId,
        value: NodeId,
        site: SiteId,
        reason: u32,
    ) {
        if !self.define_any_on.insert(descs) {
            return;
        }
        self.cons(
            o,
            Cons::Hard {
                kind: Hard::E5DefineProperty,
                reason,
            },
        );
        self.cons(
            o,
            Cons::Store {
                key: Key::any(),
                src: value,
                site,
                region: self.thrown,
            },
        );
    }

    /// `Cons::DefineAll` on map `t`: each key by its descriptor, or every
    /// own value under a computed key.
    pub(super) fn define_all(
        &mut self,
        t: Tok,
        o: NodeId,
        descs: NodeId,
        value: NodeId,
        DefineAt { site, reason }: DefineAt,
        [got, this]: [NodeId; 2],
    ) {
        // Rule U8-OWN: each own computed key of the map defines that key of
        // `o` (20.1.2.3.1).
        self.own_copy(t, OwnCopy::Define { o, got, this });
        let Some(mk) = self.exact_keys(t, None) else {
            return self.define_any_key(t, o, descs, value, site, reason);
        };
        self.define_runs.push((t, o, descs, value, site, reason));
        self.define_map_keys(t, o, site, reason, mk);
    }

    /// Rule R-MAP-KEYS: ObjectDefineProperties (ECMA-262 20.1.2.3.1) defines
    /// each own enumerable key of map `t` at the call by the descriptor
    /// Get(map, key) gives: each key of `mk` by its descriptor, once, and,
    /// when a Number key may have added numeric names, the numeric class
    /// (`NUM_KEY`) by the descriptors under a numeric name
    /// (`Key::Any(number_key_shape)`). A key the map lacks at the call is
    /// defined too: a definition never ends a lookup (`stopping_members`)
    /// nor makes a key present, so such a key is one that may be absent.
    fn define_map_keys(
        &mut self,
        t: Tok,
        o: NodeId,
        site: SiteId,
        reason: u32,
        mk: MapKeys,
    ) -> bool {
        let num = self.atom(NUM_KEY);
        let numeric = mk.numeric.then_some(num);
        let mut made = false;
        for k in mk.keys.into_iter().chain(numeric) {
            if !self.define_map_done.insert((t, o, site, k)) {
                continue;
            }
            made = true;
            // The wrong-fact control: the map's named keys go undefined.
            if self.mapkeys_wrong && k != num {
                continue;
            }
            let d = match k == num {
                true => {
                    let nk = Key::Any(self.number_key_shape());
                    self.tok_load(t, nk)
                }
                false => self.tok_load(t, Key::Named(k)),
            };
            self.cons(
                d,
                Cons::DefineDesc {
                    o,
                    key: k,
                    site,
                    reason,
                },
            );
        }
        made
    }

    /// `Cons::DefineDesc`: define `key` of `o` by descriptor `d`.
    pub(super) fn define_desc(&mut self, d: Tok, o: NodeId, key: Atom, site: SiteId, reason: u32) {
        if self.accessor_desc(d, None) {
            self.define_by_accessor(d, o, key, reason);
            self.desc_runs.push((d, o, key, site, reason));
        } else {
            self.define_by_data(d, o, key, site, reason);
        }
    }

    /// Once the worklist is empty: a map defined key by key, or an accessor
    /// descriptor, that gained a key after birth (or escaped, or turned HARD)
    /// defines under a computed key, or as data, from now on too. True when
    /// one did.
    pub(crate) fn settle_define(&mut self) -> bool {
        if self.define_runs.is_empty() && self.desc_runs.is_empty() {
            return false;
        }
        let tms: crate::pts::FxHashSet<TmplId> = self
            .define_runs
            .iter()
            .map(|r| r.0)
            .chain(self.desc_runs.iter().map(|r| r.0))
            .filter_map(|t| self.tmpl_of(t))
            .collect();
        let mut late: Late = FxHashMap::default();
        for &(tm, a) in self.writers.keys().chain(self.proto_writers.keys()) {
            if tms.contains(&tm) {
                late.entry(tm).or_default().push(a);
            }
        }
        let mut more = false;
        for (t, o, descs, value, site, reason) in self.define_runs.clone() {
            if self.define_any.contains(&(descs, t)) {
                continue;
            }
            match self.exact_keys(t, Some(&late)) {
                None => {
                    self.define_any_key(t, o, descs, value, site, reason);
                    more = true;
                }
                // Rule R-MAP-KEYS: the keys stored into the map by name (and
                // the numeric class) that it did not define yet.
                Some(mk) => more |= self.define_map_keys(t, o, site, reason, mk),
            }
        }
        for (d, o, key, site, reason) in self.desc_runs.clone() {
            if !self.desc_data.contains(&(o, key, d)) && !self.accessor_desc(d, Some(&late)) {
                self.define_by_data(d, o, key, site, reason);
                more = true;
            }
        }
        more
    }
}
