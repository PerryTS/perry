use super::*;

impl Model {
    #[inline]
    pub(crate) fn top_beside(&self, t: Tok) -> bool {
        self.is_escaped(t)
    }

    /// The node has no tokens or primitive kinds and dropped no values. The
    /// code that reads it never runs in the solved program: a copy of a
    /// site with such a receiver (a summary instance never called, the
    /// original body of a function the transform inlined at every call)
    /// constrains nothing about the site's other copies. A site is a dead
    /// site only when every copy holds nothing (`dead_copies_dropped`).
    #[inline]
    pub(crate) fn holds_nothing(&self, n: NodeId) -> bool {
        let node = &self.nodes[n as usize];
        node.pts.is_empty() && node.prim == 0 && !node.dropped()
    }

    /// The receiver copies of one site (every HIR copy sharing its source
    /// offset, every summary instance's copy) that may run: those holding
    /// something. When none does, the site is dead and every copy is kept,
    /// so the per-copy test still refuses it (`receiver:empty`).
    pub(crate) fn dead_copies_dropped(&self, copies: Vec<NodeId>) -> Vec<NodeId> {
        if copies.iter().all(|&n| self.holds_nothing(n)) {
            return copies;
        }
        copies
            .into_iter()
            .filter(|&n| !self.holds_nothing(n))
            .collect()
    }

    /// The run of `call` (`Node::frame`): the run its result node belongs
    /// to (a call an instance made has its own result slot). A temporary
    /// the solver makes for one call is of that run.
    pub(crate) fn call_run(&self, call: CallId) -> u32 {
        let Some(c) = self.calls.get(call as usize) else {
            return 0;
        };
        // Its operands are nodes of the run that made it.
        let this = match c.this {
            ThisArg::Node(n) => Some(n),
            _ => None,
        };
        std::iter::once(c.ret)
            .chain(this)
            .chain(c.args.iter().copied())
            .filter(|&n| n != NO_NODE)
            .map(|n| self.nodes[n as usize].frame)
            .find(|&f| f != 0)
            .unwrap_or(0)
    }

    /// Per key of `process` the realm declares as a host array of strings
    /// (`value = dynamic, elements = string`) or as a host object whose own
    /// values are strings (`kind = exotic, values = string`: `env`): the
    /// property's node, holding the one object the runtime makes, its
    /// elements / own values strings.
    pub(crate) fn process_string_arrays(&mut self) -> Vec<(Atom, NodeId, Tok)> {
        let declared: Vec<(&'static str, &'static str, bool)> = self
            .declarations
            .namespace(BuiltinNs::Process, self)
            .map(|s| {
                self.declarations
                    .shape(s)
                    .properties
                    .iter()
                    .filter_map(|p| match (p.strings, p.record) {
                        (Some(d), _) => Some((p.key, d, false)),
                        (None, Some(d)) => Some((p.key, d, true)),
                        (None, None) => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        declared
            .into_iter()
            .map(|(key, display, record)| {
                let t = match record {
                    true => self.host_string_record(display),
                    false => self.host_string_array(display),
                };
                let n = self.node_l(display);
                self.add_tok(n, t);
                (self.atom(key), n, t)
            })
            .collect()
    }

    /// The property node of the host array of strings namespace `ns`
    /// declares under `key` (a `strings` row: `node:tls` `rootCertificates`
    /// = ref("node:tls.rootCertificates"), `elements = string`): it holds
    /// the one array the runtime makes, its elements strings. One per
    /// declaration, shared by every namespace object referencing it
    /// (`node:tls`, its `default`). `None`: no such row.
    pub(crate) fn namespace_string_array(&mut self, ns: BuiltinNs, key: &str) -> Option<NodeId> {
        let display = self.declarations.namespace(ns, self).and_then(|s| {
            self.declarations
                .shape(s)
                .properties
                .iter()
                .find(|p| p.key == key)
                .and_then(|p| p.strings)
        })?;
        Some(self.declared_string_array(display))
    }

    pub(crate) fn holds_string_array(&self, t: Tok, display: &str) -> bool {
        self.native_shape(t)
            .is_some_and(|shape| shape.properties.iter().any(|p| p.strings == Some(display)))
    }

    pub(crate) fn declared_string_array(&mut self, display: &'static str) -> NodeId {
        if let Some(&(_, n, _)) = self.ns_string_arrays.iter().find(|a| a.0 == display) {
            return n;
        }
        let t = self.host_string_array(display);
        let n = self.node_l(display);
        self.add_tok(n, t);
        self.ns_string_arrays.push((display, n, t));
        // A different alias may already have handed this array to unknown code.
        if let Some(reason) = self
            .escaped
            .iter()
            .find_map(|(&owner, &reason)| self.holds_string_array(owner, display).then_some(reason))
        {
            self.escape(t, reason);
        }
        n
    }

    pub(super) fn host_string_array(&mut self, display: &str) -> Tok {
        self.host_strings(display, "arraybox")
    }

    /// The one host object of a `values = string` declaration
    /// (`process.env`: perry-runtime process/env_misc.rs
    /// `js_process_env_impl`, one per agent): an ordinary object
    /// (`js_object_alloc`: [[Prototype]] %Object.prototype%) whose own
    /// values are strings; a [[Set]] on it stores ToString(v)
    /// (`Model::store_into`, `process_env_set_field` -> `js_setenv`).
    pub(super) fn host_string_record(&mut self, display: &str) -> Tok {
        self.host_strings(display, "stringrecord")
    }

    pub(super) fn host_strings(&mut self, display: &str, what: &'static str) -> Tok {
        let tm = self.tmpls.len() as TmplId;
        self.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: u32::MAX,
                site: u32::MAX - 1,
                what,
            },
            display: display.into(),
            birth_keys: Vec::new(),
            definite: Vec::new(),
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            named_writes: false,
            field_init: None,
            proto_members: Vec::new(),
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        let t = self.tok(TokKind::Obj(tm, NO_CTX));
        let fa = self.field_any(t);
        self.add_prim(fa, prim::STR);
        t
    }

    /// The object a failed runtime operation throws (`exception::throw_core`:
    /// TypeError, RangeError, SyntaxError, ReferenceError, URIError, the fs
    /// errors): a fresh realm `Error` (family Error, as `new Error()`), one
    /// for every kind. Its own `message`, `stack` and `name` are strings;
    /// an own key the runtime writes on it (`code`, `errno`, `syscall`,
    /// `path`, ...: `set_error_user_prop`) holds a primitive, but one a
    /// producer declares (`feed_core_error_own`): its own properties are
    /// those, so a copy of them reads its fields (`own_props_modelled`).
    ///
    /// One object stands for every such error of the program: their births
    /// are the same runtime code with the same own keys, so the one token
    /// is their join. A token per request made one per solve step that asks
    /// (a captured stack on an unknown target throws one, and a caught one
    /// can be that target again): no finite key, and the solve never ended.
    pub(crate) fn runtime_error(&mut self) -> Tok {
        if let Some(t) = self.runtime_err {
            return t;
        }
        let tm = self.tmpls.len() as TmplId;
        self.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: u32::MAX,
                site: u32::MAX - 2,
                what: "Error",
            },
            display: "runtime:Error".into(),
            birth_keys: Vec::new(),
            definite: Vec::new(),
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            named_writes: false,
            field_init: None,
            proto_members: Vec::new(),
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        let t = self.tok(TokKind::Obj(tm, NO_CTX));
        for k in ["message", "stack", "name"] {
            let a = self.atom(k);
            let f = self.error_birth_field(t, a);
            self.add_prim(f, prim::STR);
        }
        let fa = self.field_any(t);
        self.add_prim(fa, prim::ALL);
        self.runtime_err = Some(t);
        t
    }

    /// Field `a` of Error `t` as its birth makes it: under rule ENUM-ERROR
    /// (`builtins::enum_error`) a non-enumerable own property (`message`,
    /// `cause`, `errors`: CreateNonEnumerableDataPropertyOrThrow, ECMA-262
    /// 20.5.1.1, 20.5.8.1, 20.5.7.1.1; Node's `stack`), not an enumerable
    /// key a for-in visits (`Node::enum_key`).
    pub(crate) fn error_birth_field(&mut self, t: Tok, a: Atom) -> NodeId {
        match crate::builtins::enum_error() {
            true => self.field_r(t, a),
            false => self.field(t, a),
        }
    }

    /// R-CEOWN: the own properties a runtime producer gives a core error
    /// before it is thrown, beside the primitives of `runtime_error`: each
    /// row of the realm table `CORE_ERROR_OWN`, read from perry-runtime's
    /// source (error.rs `CoreError::with_own_string_array`: module_require.rs
    /// gives a failed `require` of a `createRequire` an enumerable own
    /// `requireStack`, a fresh Array of strings, as Node does). One token per
    /// key stands for that value of every such error, as `runtime_error`
    /// stands for the errors: one Array whose elements are strings (and
    /// what the program stores in it). Sabotage `ceown`: no row is fed.
    pub(crate) fn feed_core_error_own(&mut self, sabotage: bool) {
        let t = self.runtime_error();
        if sabotage {
            return;
        }
        let mut keys: Vec<&'static str> = Vec::new();
        for row in perry_realm_table::CORE_ERROR_OWN {
            if keys.contains(&row.key) {
                continue;
            }
            keys.push(row.key);
            let v = match row.value {
                perry_realm_table::CoreErrorOwnValue::StringArray => {
                    self.host_string_array(&format!("runtime:Error.{}", row.key))
                }
            };
            let a = self.atom(row.key);
            let f = self.field(t, a);
            self.add_tok(f, v);
        }
    }
}
