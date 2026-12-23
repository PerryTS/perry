//! Own fields under a shaped computed key (`model/key_shape.rs`): a read
//! sees only the fields whose name the shape admits, plus every write under
//! a computed key whose shape may spell the same string (`shapes_meet`); a store writes only those fields, and computed-key
//! reads. Named fields made later join through `field_shaped`, as numeric
//! fields join `num_fields`.
//!
//! Only an ordinary object is split this way: a program object of the
//! plain kind, or one a builtin makes (`builtins::ordinary_box`: a
//! `JSON.parse` object, a descriptor, an `Object.fromEntries` result, all
//! `OrdinaryObjectCreate`, ECMA-262 25.5.1, 10.1.13). It has no element
//! storage and no symbol-keyed property of its own, so a String-keyed
//! [[Set]] (10.1.9) creates or updates a String-keyed property only.
//! An Array of the program or of `JSON.parse` (`TmplKind::Arr`) is split
//! too: its String-keyed [[DefineOwnProperty]] (10.4.2.1) writes an
//! element (the key may be an index: `numeric_field`, its elements),
//! `length`, or another String-keyed property, never a symbol-keyed one. A
//! marker's fields are its reach markers, an array-like's elements and
//! named keys have their own nodes, and other values keep `all_fields`. Per unit
//! (`unit_mode`) nothing is split: a literal leaving its unit key by key
//! (`fields_leave`) sinks its named fields and `field_any`, which a shaped
//! store under a name no field has yet would not reach.

use super::*;

impl Model {
    /// May a computed key of shape `s` name a number-named member? Its
    /// ToPropertyKey (ECMA-262 7.1.19) is a canonical numeric String
    /// (7.1.21) only when the shape may spell one (`may_be_numeric`; the
    /// any-key shape 0 may). A key that may not reads no number-named field
    /// and runs no accessor through the number-key path (`plain_key_from`):
    /// its own shaped walk names every member it may spell, the
    /// computed-name accessors among them (`accessor_hit`).
    pub(crate) fn shape_may_be_numeric(&self, s: KeyShapeId) -> bool {
        s == 0 || self.key_shapes[s as usize].may_be_numeric()
    }

    pub(crate) fn shape_splits(&self, t: Tok, key: Key) -> Option<KeyShapeId> {
        match key {
            // R-FNPROTO-NOENUM: a key of the shape "every String but
            // `prototype`" (`enum_self_key`: an enumerated key of the
            // function itself) writes no `prototype`: its store is kept
            // apart from the any-key field every named field reads.
            Key::Any(s)
                if s != 0
                    && !self.unit_mode
                    && self.born_proto_fn(t)
                    && self.key_shapes[s as usize]
                        .except
                        .iter()
                        .any(|n| n == "prototype") =>
            {
                Some(s)
            }
            Key::Any(s)
                if s != 0
                    && !self.unit_mode
                    && (matches!(self.toks[t as usize], TokKind::Obj(..))
                        || builtins::builtin_function(self, t))
                    && !self.is_marker(t)
                    && (!self.is_array_like(t)
                        || builtins::ordinary_box(self, t)
                        || builtins::declared_box(self, t)
                        || self.is_arr(t)) =>
            {
                Some(s)
            }
            // On a realm prototype the symbol-keyed own properties are
            // disjoint from all string data properties. Keep their stores
            // and reads in the same shaped fields as ordinary objects.
            Key::Any(s)
                if !self.unit_mode
                    && self.symbol_only_shape(s)
                    && matches!(self.toks[t as usize], TokKind::NativeProto(..)) =>
            {
                Some(s)
            }
            // A class prototype is an ordinary object (ECMA-262 15.7.14
            // ClassDefinitionEvaluation: OrdinaryObjectCreate) whose own
            // properties are String-keyed data members and accessors: a key
            // reads only the names it admits (10.1.8.1 [[Get]], 7.3.2).
            // A key that may be `__proto__` keeps every member.
            Key::Any(s)
                if s != 0
                    && !self.unit_mode
                    && matches!(self.toks[t as usize], TokKind::Proto(_))
                    && !self.key_may_name_str(key, "__proto__") =>
            {
                Some(s)
            }
            // A class prototype is an ordinary object (ECMA-262 15.7.14
            // ClassDefinitionEvaluation: OrdinaryObjectCreate) whose own
            // properties are String-keyed data members and accessors: a key
            // reads only the names it admits (10.1.8.1 [[Get]], 7.3.2).
            // A key that may be `__proto__` keeps every member.
            Key::Any(s)
                if s != 0
                    && !self.unit_mode
                    && matches!(self.toks[t as usize], TokKind::Proto(_))
                    && !self.key_may_name_str(key, "__proto__") =>
            {
                Some(s)
            }
            // Rule CLASS-SHAPE: a class constructor is a function object
            // (ECMA-262 15.7.14 ClassDefinitionEvaluation, 10.2.3
            // OrdinaryFunctionCreate) whose own properties are String-keyed
            // (`length`, `name`, `prototype` and its static members) or
            // symbol-keyed static members: a String key reads and writes
            // only the names it admits (10.1.8.1 [[Get]], 10.1.9.2
            // OrdinarySet, 10.1.6.3). Its unknown-key read takes the shaped
            // stores too (`class_any_read`). A key that may be `__proto__`
            // keeps every member.
            Key::Any(s)
                if s != 0
                    && !self.unit_mode
                    && matches!(self.toks[t as usize], TokKind::ClassObj(_))
                    && !self.key_may_name_str(key, "__proto__") =>
            {
                Some(s)
            }
            _ => None,
        }
    }

    /// GLOBS3: a read of the global object under a key of known shape. The
    /// global object is ordinary (ECMA-262 9.3, 19): `O[P]` is
    /// ToPropertyKey, then OrdinaryGet (13.3.2.1, 7.3.2, 10.1.8.1), so it
    /// yields the own property P names and the chain only. The key's shape
    /// picks every own field it can spell; the declared globals, the stores
    /// under unknown String keys, `Object.prototype` and `undefined` are the
    /// builtin read's (`builtins::loads` `global_shaped_read`). A shape that
    /// may spell `__proto__` keeps every field. Stores keep their own path
    /// (`store.rs`: the global's any-key field).
    fn global_read_split(&self, t: Tok, key: Key) -> Option<KeyShapeId> {
        match key {
            Key::Any(s)
                if s != 0
                    && !self.unit_mode
                    && builtins::global_object(self, t)
                    && !self.key_may_name_str(key, "__proto__") =>
            {
                Some(s)
            }
            _ => None,
        }
    }

    /// Premise P-PROTOKEY (owner 11-28, the shape of DECISIONS 217): a
    /// computed read `C[k]` of class constructor `C` whose key is an unknown
    /// String (shape 0) never reads `C`'s own `prototype`. That property is
    /// non-enumerable, non-writable and non-configurable from birth
    /// (ECMA-262 15.7.14 step 16, MakeConstructor 10.2.5 with
    /// writablePrototype false), so no enumeration-derived key (for-in,
    /// `Object.keys` / `entries`) names it and no store replaces it. It is
    /// still read by the named forms (`C.prototype`, `C["prototype"]`, a key
    /// holding the String constant "prototype": `Key::Named`) and by a key
    /// of reflective enumeration (`Object.getOwnPropertyNames`,
    /// `Reflect.ownKeys`, the keys of `Object.getOwnPropertyDescriptors`),
    /// which lists non-enumerable keys: such a key holds the any-String
    /// entry (`reflective_key_strs`) and reads under its shape, which admits
    /// `prototype`. The node: every other own field, a field made later
    /// too (`field_r`), and what stores under a computed key wrote.
    pub(crate) fn class_any_read(&mut self, t: Tok) -> NodeId {
        if let Some(&n) = self.class_any_reads.get(&t) {
            return n;
        }
        let n = self.node_named("classanyread", || format!("classanyread({t})"));
        self.nodes[n as usize].obs = self.obs_toks.contains(&t);
        self.nodes[n as usize].frame = self.fam_home(t);
        self.class_any_reads.insert(t, n);
        let any = self.field_any(t);
        self.edge(any, n);
        let num = self.numeric_field(t);
        self.edge(num, n);
        for a in self.field_keys.get(&t).cloned().unwrap_or_default() {
            if self.atoms[a as usize] == "prototype" {
                continue;
            }
            if let Some(&f) = self.fields.get(&(t, a)) {
                self.edge(f, n);
            }
        }
        if let Some(j) = self.joined_of(t) {
            for (_, v) in j.keys {
                self.edge(v, n);
            }
        }
        // CLASS-SHAPE: an unknown String key may spell any name a shaped
        // store wrote (`key_store_node` adds those made later).
        for (_, w, store) in self.shaped_of.get(&t).cloned().unwrap_or_default() {
            if store {
                self.edge(w, n);
            }
        }
        n
    }

    /// The own-field values a computed-key read of `t` sees.
    pub fn key_fields(&mut self, t: Tok, key: Key) -> NodeId {
        let split = match key {
            // A prototype lookup reaching this link has already found the
            // excluded names on a nearer holder. Read named fields separately.
            Key::Any(s) if s != 0 && !self.key_shapes[s as usize].except.is_empty() => Some(s),
            _ => self
                .shape_splits(t, key)
                .or_else(|| self.global_read_split(t, key)),
        };
        let Some(s) = split else {
            return match key {
                Key::Named(a) => self.field_r(t, a),
                Key::Any(0) if matches!(self.toks[t as usize], TokKind::ClassObj(_)) => {
                    self.class_any_read(t)
                }
                Key::Any(_) => self.all_fields(t),
            };
        };
        if let Some(&n) = self.shaped_reads.get(&(t, s)) {
            return n;
        }
        let n = self.node_named("shapedread", || format!("shapedread({t},{s})"));
        self.nodes[n as usize].obs = self.obs_toks.contains(&t);
        self.nodes[n as usize].frame = self.fam_home(t);
        self.shaped_reads.insert((t, s), n);
        let any = self.field_any(t);
        self.edge(any, n);
        // A shape that may spell a Number key reads what a Number key
        // stored (`numeric_field`; `key_store_node` writes it the same way).
        if self.key_shapes[s as usize].may_be_numeric() {
            let numeric = self.numeric_field(t);
            self.edge(numeric, n);
        }
        let names = self.field_keys.get(&t).cloned().unwrap_or_default();
        self.charge_step(names.len() as u64);
        for a in names {
            if self.key_may_name(key, a) {
                let f = self.field_r(t, a);
                self.edge(f, n);
            }
        }
        // Another shaped store may write a name this shape admits.
        let others = self.shaped_of.get(&t).cloned().unwrap_or_default();
        self.charge_step(others.len() as u64);
        for (s2, w, store) in others {
            if store && self.shapes_meet(s, s2) {
                self.edge(w, n);
            }
        }
        self.shaped_of.entry(t).or_default().push((s, n, false));
        n
    }

    /// Where a computed-key store into `t` writes.
    pub fn key_store_node(&mut self, t: Tok, key: Key) -> NodeId {
        let Some(s) = self.shape_splits(t, key) else {
            return self.any_key_node(t);
        };
        if let Some(&n) = self.shaped_stores.get(&(t, s)) {
            return n;
        }
        let n = self.node_named("shapedstore", || format!("shapedstore({t},{s})"));
        self.nodes[n as usize].obs = self.obs_toks.contains(&t);
        self.nodes[n as usize].frame = self.fam_home(t);
        self.shaped_stores.insert((t, s), n);
        let all = self.all_fields(t);
        self.edge(n, all);
        // Any String may be an index string: it writes the numeric
        // properties a Number key reads.
        if self.key_shapes[s as usize].may_be_numeric() {
            let numeric = self.numeric_field(t);
            self.edge(n, numeric);
        }
        // Rule PROTO-SET: a [[Set]] under `"__proto__"` runs the
        // `%Object.prototype%` setter and makes no own property (ECMA-262
        // B.2.2.1.2); where it may make one, the key is known to spell it
        // and `store_into` stores under the name (`realm_set_skip`).
        let names = self.field_keys.get(&t).cloned().unwrap_or_default();
        self.charge_step(names.len() as u64);
        for a in names {
            if self.key_may_name(key, a)
                && !self.final_class_proto(t, a)
                && !self.is_proto_key(Key::Named(a))
            {
                let f = self.field(t, a);
                self.edge(n, f);
            }
        }
        let others = self.shaped_of.get(&t).cloned().unwrap_or_default();
        self.charge_step(others.len() as u64);
        for (s2, r, store) in others {
            if !store && self.shapes_meet(s, s2) {
                self.edge(n, r);
            }
        }
        self.shaped_of.entry(t).or_default().push((s, n, true));
        // CLASS-SHAPE: the class constructor's unknown-key read.
        if let Some(&w) = self.class_any_reads.get(&t) {
            self.edge(n, w);
        }
        // ENUM3: a computed key a for-in over `t` may enumerate.
        if let Some(&w) = self.enum_key_watch.get(&t) {
            self.edge(n, w);
        }
        // Every copy of `t`'s own keys (`spread_into`) stores this one too.
        let copies = self.spread_to.get(&t).cloned().unwrap_or_default();
        self.charge_step(copies.len() as u64);
        for (d, site) in copies {
            self.store_into(d, Key::Any(s), n, site);
        }
        // And every JSON-RT copy of `t` (`json_rt_shaped`).
        self.json_rt_shaped(t, n);
        n
    }

    /// A field `n` of `t` named `a`, made after shaped reads or stores of
    /// `t`: it joins those whose shape admits `a`.
    pub(super) fn field_shaped(&mut self, t: Tok, a: Atom, n: NodeId) {
        let Some(v) = self.shaped_of.get(&t).cloned() else {
            return;
        };
        // Rule PROTO-SET (`key_store_node`): no shaped store writes `__proto__`.
        let fixed = self.final_class_proto(t, a) || self.is_proto_key(Key::Named(a));
        self.charge_step(v.len() as u64);
        for (s, w, store) in v {
            if self.key_may_name(Key::Any(s), a) {
                match store {
                    true if fixed => {}
                    true => self.edge(w, n),
                    false => self.edge(n, w),
                }
            }
        }
    }
}
