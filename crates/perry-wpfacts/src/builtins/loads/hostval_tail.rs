use super::*;

/// A method `Object.prototype` holds under `a` (the three no builtin
/// prototype overrides are `ObjectProtoOwn`, `chain_load`), read as a value
/// through a chain: that method's native. A call of the value runs the
/// method on the call's receiver (`native_call`), as a named call does:
/// `box.m = plain.__defineGetter__; box.m(k, f)` installs on `box`.
pub(super) fn object_proto_method_value(m: &mut Model, a: Atom, dst: NodeId) {
    let name = m.atoms[a as usize].clone();
    if ProtoOwn::of_name(&name).is_some()
        || !matches!(members::member(Family::Object, &name), Some(Mem::Fn))
    {
        return;
    }
    let f = match member_native(m, Family::Object, None, &name) {
        Some(n) => m.tok(TokKind::BuiltinFn(n)),
        None => {
            anyfall("described member", &"Object", &name);
            builtin_fn(m, "described member")
        }
    };
    m.add_tok(dst, f);
}

/// Rule R-B1-CONV: `v`, found by ToPrimitive on an ArrayBuffer, keeps
/// nothing of it: the realm's `Object.prototype.valueOf` or `toString`
/// (what `object_proto_method_value` puts there), or a primitive's
/// marker (an absent `@@toPrimitive`). ⊤, markers and every other
/// callable may observe the buffer.
pub(crate) fn to_prim_native(m: &Model, v: Tok) -> bool {
    let TokKind::BuiltinFn(n) = m.toks[v as usize] else {
        return false;
    };
    ["valueOf", "toString"]
        .iter()
        .any(|k| member_native(m, Family::Object, None, k) == Some(n))
}

/// `tok_load` of prototype `q` on the chain of `of` (`Cons::ChainUnion`).
/// `ObjectProto` collapses the builtin prototypes; where `of`'s kind put it
/// there it is one of them (`seed_family`), and the members it reads under
/// `constructor` or a computed key are that family's chain's (`members`,
/// as on a builtin object itself): only a function's chain reaches
/// `Function.prototype`, whose `constructor` is the Function constructor
/// (DECISIONS 213). A site builtin object's chain (a typed array's ...)
/// under a computed key stays `tok_load`'s.
pub fn chain_load(m: &mut Model, of: Tok, q: Tok, key: Key, dst: NodeId) {
    let q = super::chain_link(m, of, q);
    crate::family_reach::chain(m, of, q, key);
    if let (TokKind::Builtin(ns), Key::Named(a)) = (m.toks[q as usize].clone(), key)
        && namespace_getter_load(m, of, q, ns, a, dst)
    {
        return;
    }
    // A member no intrinsic overrides has Object.prototype's identity on
    // every instance path too, including final reads of a plain object.
    if matches!(m.toks[q as usize], TokKind::ObjectProto)
        && let Key::Named(a) = key
        && ProtoOwn::of_name(&m.atoms[a as usize]).is_some()
    {
        if locked_chain_read(m, of, a) {
            let own = ProtoOwn::of_name(&m.atoms[a as usize]).unwrap();
            let f = m.tok(TokKind::Builtin(BuiltinNs::ObjectProtoOwn(own)));
            m.add_tok(dst, f);
        } else {
            intrinsic_proto_own(m, key, dst);
        }
        return;
    }
    // DEC 250: where `of`'s family makes the read final, no store (through
    // ⊤ or onto the collapsed token) wrote the key there: the unwritten
    // answer, with no replay.
    if let Key::Named(a) = key
        && matches!(m.toks[q as usize], TokKind::ObjectProto)
        && !m.is_constructor_key(key)
        && locked_chain_read(m, of, a)
    {
        // The chain ends in `undefined` only where no locked member
        // defines the key (`locked_chain_defines`: a RegExp's
        // `RegExp.prototype[@@split]`); that member reaches the read
        // through the receiver's builtin field (`builtin_field_use`).
        if !locked_chain_defines(m, of, a) {
            m.add_prim(dst, prim::UNDEF);
        }
        object_proto_method_value(m, a, dst);
        return;
    }
    // A computed lookup on the array's birth chain may also name a key
    // added to Array.prototype. Keep its holder even when every key
    // alternative excludes constructor.
    let array_key = key.is_any() && array_chain(m, of);
    if !matches!(m.toks[q as usize], TokKind::ObjectProto)
        || (!m.is_constructor_key(key) && !array_key)
    {
        return tok_load(m, q, key, dst);
    }
    if array_key {
        return family_any(m, Some(of), Family::Array, None, key, dst);
    }
    let Some(fam) = seed_family(m, of) else {
        // A parentless class's instance under a computed key: its chain's
        // `Object.prototype`, final but for `constructor` (DEC 250).
        let star = m.atom(crate::STAR_KEY);
        if key.is_any() && locked_chain_read(m, of, star) {
            return family_any(m, Some(of), Family::Object, None, key, dst);
        }
        return tok_load(m, q, key, dst);
    };
    let what = {
        match m.toks[of as usize] {
            TokKind::Obj(tm, _) => match m.tmpls[tm as usize].kind {
                TmplKind::BObj { what, .. } => Some(what),
                _ => None,
            },
            _ => None,
        }
    };
    match key {
        Key::Named(a) => family_load(m, of, fam, what, a, dst),
        Key::Any(_) if is_site_builtin(m, of) => tok_load(m, q, key, dst),
        Key::Any(_) => family_any(m, Some(of), fam, what, key, dst),
    }
}

/// A store of `src` under named key `key` on an object a declaration made
/// (`AbortSignal.prototype`'s token) whose prototype declares a setter for
/// the key that keeps its argument in a receiver slot (`onabort`: the
/// event handler): the slot holds `src`, as the setter's run does. The
/// ordinary store (`store_into`) stays beside it: a superset where the
/// chain's setter may have been replaced.
pub fn declared_setter_store(m: &mut Model, t: Tok, key: Key, src: NodeId) {
    let (TokKind::Obj(tm, _), Key::Named(a)) = (&m.toks[t as usize], key) else {
        return;
    };
    let TmplKind::BObj { what, .. } = m.tmpls[*tm as usize].kind else {
        return;
    };
    if !what.ends_with(".prototype") {
        return;
    }
    let name = m.atoms[a as usize].clone();
    if let Some(e) = super::effects::declared_setter(what, &name) {
        super::effects::setter_store(m, e, t, src);
    }
}

pub(crate) fn pn151_diag() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PERRY_PN151_DIAG").is_some_and(|v| v == "1"))
}

/// PN151 diagnostic: print each (arm, name) once.
pub(crate) fn pn151_note(arm: &str, n: &str) {
    if !pn151_diag() {
        return;
    }
    static SEEN: std::sync::Mutex<Option<std::collections::HashSet<String>>> =
        std::sync::Mutex::new(None);
    let k = format!("{arm} {n}");
    let mut g = SEEN.lock().unwrap();
    if g.get_or_insert_with(Default::default).insert(k.clone()) {
        eprintln!("PN151DIAG {k}");
    }
}

/// PN151 what-if Rule B (env PERRY_PN151_RULEB=1): a node module object or
/// `process` is described by its realm declaration (realm-v1.json, dumped
/// from the runtime; its shape lists own and inherited keys). A named key
/// the declaration lacks is absent: `undefined`, or what a write of the key
/// stored (`opaque_written`). A computed key reads each declared key it may
/// spell by name, plus any written key (`STAR_KEY`), plus `undefined`. A key
/// the declaration has but no arm models stays today's ⊤ (returns false).
/// A declaration that states no member (`members::members_unstated`) says
/// nothing of the keys it lacks: they are unknown (R-UNSTATED).
///
/// [[Get]] of a key the object lacks goes on to its [[Prototype]]
/// (ECMA-262 10.1.8.1 step 3): a key the program writes onto a declared
/// interface prototype (`Crypto.prototype.toJSON = f`, by name or under a
/// computed key) is read here too, now or later in the solve.
pub(super) fn pn151_ruleb_load(
    m: &mut Model,
    t: Tok,
    key: Key,
    name: Option<&str>,
    dst: NodeId,
) -> bool {
    let Some(owner) = m.native_shape(t).map(|s| s.name) else {
        return false;
    };
    let unstated = members::realm_entry(owner).is_some_and(members::members_unstated);
    match key {
        Key::Named(a) => {
            let name = name.expect("named");
            if m.native_property(t, name).is_some() {
                return false;
            }
            if unstated {
                crate::unstated_value(m, dst, &format!("{owner}.{name}"));
            }
            if opaque_written(m, t, a, NativeMiss::Load(dst)) || chain_written(m, owner, a, dst) {
                opaque_member(m, dst);
            } else {
                m.add_prim(dst, prim::UNDEF);
            }
            true
        }
        Key::Any(_) => {
            let names: Vec<String> = m
                .native_shape(t)
                .expect("checked")
                .properties
                .iter()
                .map(|p| match p.key.strip_prefix("@@") {
                    Some(wk) => format!("{WK_PREFIX}{wk}"),
                    None => p.key.to_string(),
                })
                .filter(|n| !Model::proto_link(n) && m.key_may_name_str(key, n))
                .collect();
            for n in names {
                let a = m.atom(&n);
                tok_load(m, t, Key::Named(a), dst);
            }
            if unstated {
                crate::unstated_value(m, dst, &format!("{owner}[computed]"));
            }
            let star = m.atom(crate::STAR_KEY);
            if opaque_written(m, t, star, NativeMiss::Load(dst))
                || chain_written(m, owner, star, dst)
            {
                opaque_member(m, dst);
            }
            m.add_prim(dst, prim::UNDEF);
            true
        }
    }
}

/// Rule R-HOLDER-WRITTEN (ECMA-262 10.1.8.1 OrdinaryGet step 3: a member
/// the object does not own is found on its [[Prototype]]; 10.1.6.3
/// ValidateAndApplyPropertyDescriptor: a configurable property there is
/// replaced). The declaration of a host object lists its own and its
/// inherited members alike, so a member it inherits lives on its interface
/// prototype: a read or a call the declaration answers asks the object
/// itself (`opaque_written`) and that prototype for a write of the key.
/// Values the records name reach `miss`, and a later write replays it.
/// True: a write of a value no record names may hold the key; the caller
/// gives the opaque answer.
pub fn holder_written(m: &mut Model, t: Tok, a: Atom, miss: NativeMiss) -> bool {
    let own = opaque_written(m, t, a, miss);
    if m.holder_written_sabotage {
        return own;
    }
    let proto = m
        .native_shape(t)
        .and_then(|s| members::realm_entry(s.name))
        .and_then(members::interface_proto);
    let chain = match proto {
        Some(p) => !intrinsic_miss_on(m, Some(p), a, miss),
        None => false,
    };
    own || chain
}

/// Did the program write key `a` onto an interface prototype on the declared
/// chain of host object `owner` with a value no record names? Values the
/// records name are read into `dst`, and a later write replays this load
/// (`intrinsic_miss_on`).
fn chain_written(m: &mut Model, owner: &str, a: Atom, dst: NodeId) -> bool {
    let Some(proto) = members::realm_entry(owner).and_then(members::interface_proto) else {
        return false;
    };
    !intrinsic_miss_on(m, Some(proto), a, NativeMiss::Load(dst))
}

/// make_require returns the named_closure allocated for require_thunk. Its
/// own String properties do not shadow the coercion and object-tag lookups. Resolve the
/// protocol against that closure's declared prototype chain, and keep both
/// own writes and prototype writes subscribed as the solve grows.
/// Any other member of the `require` function (no realm entry, no native
/// shape): the loader's require is a function object (perry-runtime
/// `js_require` closure), so [[Get]] (ECMA-262 10.1.8.1) of a key it does
/// not own reads its prototype %Function.prototype%: that chain's member,
/// `undefined` where none has the key, the opaque member once written. A
/// computed key reads the own members above it may spell and that chain.
pub(super) fn require_function_member(
    m: &mut Model,
    t: Tok,
    key: Key,
    name: Option<&str>,
    dst: NodeId,
) -> bool {
    let Some(proto) = members::realm_entry("Function.prototype") else {
        return false;
    };
    match key {
        Key::Named(a) => hostval_member(m, t, proto, a, name.expect("named"), true, dst),
        Key::Any(_) => {
            for n in ["cache", "extensions", "main", "resolve"] {
                if m.key_may_name_str(key, n) {
                    let a = m.atom(n);
                    tok_read(m, t, Key::Named(a), dst);
                }
            }
            hostval_load(m, t, "Function.prototype", key, None, dst)
        }
    }
}

pub(super) fn require_coercion_member(m: &mut Model, t: Tok, key: Key, dst: NodeId) -> bool {
    let Key::Named(a) = key else { return false };
    let name = m.atoms[a as usize].clone();
    if !crate::model::OBJECT_TAG_KEYS.contains(&name.as_str()) {
        return false;
    }
    let Some(proto) = members::realm_entry("Function.prototype") else {
        return false;
    };
    if !hostval_member(m, t, proto, a, &name, true, dst) {
        return false;
    }
    if !intrinsic_miss_on(m, Some(proto.name), a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    }
    true
}

/// HOSTVAL what-if: a member of a host object the
/// runtime makes reads the value the runtime's realm declaration gives it
/// (realm-v1.json, generated from the `realm_decl!` sites of the runtime
/// source: `process` at perry-runtime object/native_module.rs:860). A data
/// member is a primitive of its declared kind, another declared namespace
/// object (`process.stdout`), or a declared native function; a write of the
/// key (`opaque_written`) makes the read opaque. On a namespace the model has
/// no shape for (`process.stdout`, `Temporal.Now`), a key its declaration
/// chain lacks reads `undefined` (10.1.8.1) and a computed key reads every
/// declared key it may spell. An accessor without declared effects and a
/// runtime-computed value (`target(process.arch)`) stay unknown.
pub(super) fn hostval_load(
    m: &mut Model,
    t: Tok,
    owner: &str,
    key: Key,
    name: Option<&str>,
    dst: NodeId,
) -> bool {
    let Some(e) = members::realm_entry(owner) else {
        return false;
    };
    let shapeless = m.native_shape(t).is_none();
    match key {
        Key::Named(a) => hostval_member(m, t, e, a, name.expect("named"), shapeless, dst),
        Key::Any(_) if shapeless && members::states_layout(e) => {
            let mut keys = Vec::new();
            let mut at = Some(e);
            while let Some(d) = at {
                for o in d.own {
                    if !o.symbol && !Model::proto_link(o.key) && m.key_may_name_str(key, o.key) {
                        keys.push(o.key);
                    }
                }
                at = d.proto.and_then(members::realm_entry);
            }
            for k in keys {
                let a = m.atom(k);
                tok_load(m, t, Key::Named(a), dst);
            }
            let star = m.atom(crate::STAR_KEY);
            if opaque_written(m, t, star, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            }
            m.add_prim(dst, prim::UNDEF);
            true
        }
        Key::Any(_) => false,
    }
}

pub(super) fn hostval_member(
    m: &mut Model,
    t: Tok,
    e: &'static perry_hir::realm_manifest::RealmEntry,
    a: Atom,
    n: &str,
    absent_ok: bool,
    dst: NodeId,
) -> bool {
    use perry_hir::realm_manifest::{RealmKind as K, RealmOwnValue as V};
    let (o, holder) = match members::realm_chain_find(e, n) {
        members::RealmFind::Absent if absent_ok => (None, None),
        members::RealmFind::Absent | members::RealmFind::Unstated => return false,
        members::RealmFind::Own(o, at) => (Some(o), Some(at)),
    };
    // `__proto__` reached on the chain at `Object.prototype` is its
    // accessor (ECMA-262 B.2.2.1.1), whose getter returns the receiver's
    // [[Prototype]]: the prototype the realm declares for this object
    // (`RealmEntry::proto`), `null` where it declares none.
    if n == "__proto__"
        && holder.is_some_and(|h| h.name == "Object.prototype")
        && matches!(o.map(|o| &o.value), Some(V::Accessor { .. }))
    {
        if opaque_written(m, t, a, NativeMiss::Load(dst)) {
            opaque_member(m, dst);
        } else {
            realm_proto_value(m, e.proto, dst);
        }
        return true;
    }
    // An accessor the object holds or inherits whose getter the realm
    // declares with its effects (`process.allowedNodeEnvironmentFlags
    // .size`: `Set.prototype.size.<get>`, `returns(prim(num))`): the
    // declared result on this object.
    if let Some(perry_hir::realm_manifest::RealmOwn {
        value: V::Accessor { get: Some(g), .. },
        ..
    }) = o
    {
        let declared = g
            .strip_suffix(".<get>")
            .and_then(|g| g.rsplit_once('.'))
            .and_then(|(proto, k)| super::effects::declared_getter(proto, k));
        if let Some(getter) = declared {
            if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            } else {
                super::effects::getter_load(m, getter, t, a, dst);
            }
            return true;
        }
    }
    // A member the realm declares a runtime value of no one type
    // (`runtime(worker_threads.parentPort, any)`: the main thread's `null`,
    // a Worker's MessagePort): every value, under its own name, or what
    // the program stored there.
    if o.is_some_and(|o| matches!(o.value, V::Any | V::Function)) {
        if opaque_written(m, t, a, NativeMiss::Load(dst)) {
            opaque_member(m, dst);
        }
        if holder.is_some_and(|h| h.kind == K::Prototype) {
            // An instance's member (`socket._readableState`): what unknown
            // code that holds the instance reaches through it (R-TOP-HOLDS).
            let bound = crate::family_reach::tok_bound(m, t);
            m.add_top_bounded(dst, bound, |_| format!("runtime member {}.{n}", e.name));
            m.add_prim(dst, prim::ALL);
        } else {
            unmodelled_member(m, e.name, n, dst);
        }
        return true;
    }
    let model: Option<Tok> = match o {
        None => None,
        Some(o) if realm_prim(o).is_some() => None,
        Some(o) => match o.value {
            V::Reference(r) => match members::realm_entry(r).map(|d| (d.kind, d.name)) {
                Some((K::Namespace, name)) => {
                    Some(m.tok(TokKind::Builtin(BuiltinNs::Module(name))))
                }
                Some((K::Function | K::Method | K::Constructor, name)) => {
                    Some(m.tok(TokKind::BuiltinFn(Native::Member {
                        identity: name,
                        holder: None,
                    })))
                }
                _ => return false,
            },
            _ => return false,
        },
    };
    if opaque_written(m, t, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
        return true;
    }
    pn151_note("hostval", n);
    match (o, model) {
        (None, _) => m.add_prim(dst, prim::UNDEF),
        (Some(_), Some(tok)) => match m.toks[tok as usize] {
            TokKind::Builtin(ns @ BuiltinNs::Module(_)) => module_object_value(m, ns, dst),
            _ => m.add_tok(dst, tok),
        },
        (Some(o), None) => m.add_prim(dst, realm_prim(o).expect("prim")),
    }
    true
}

/// The conditional function values of process_ipc_property_impl. The
/// declaration on each closure owns the call effects, including detached calls.
pub(super) fn process_ipc_load(m: &mut Model, key: Key, dst: NodeId) {
    const PREFIX: &str = "%ProcessIPC%.";
    let realm = crate::native_effects::realm();
    let first = realm.partition_point(|entry| entry.name < PREFIX);
    for entry in &realm[first..] {
        let Some(name) = entry.name.strip_prefix(PREFIX) else {
            break;
        };
        if m.key_may_name_str(key, name) {
            let f = m.tok(TokKind::BuiltinFn(Native::Member {
                identity: entry.name,
                holder: None,
            }));
            m.add_tok(dst, f);
        }
    }
}

/// The realm's name of a member the Worker global holds beside the main
/// realm's global members (`%WorkerGlobal%.<name>`, perry-stdlib
/// worker_threads/worker_surface.rs `install_web_worker_globals`).
pub const WORKER_GLOBAL_PREFIX: &str = "%WorkerGlobal%.";

/// The Worker surface is emitted as individual realm entries at the
/// install_web_worker_globals birth. Reflecting an own key reads its
/// declared value, including the alias back to the Worker global.
pub(super) fn worker_descriptor_data(m: &mut Model, key: Key, dst: NodeId) {
    if let Key::Named(a) = key {
        let name = m.atoms[a as usize].clone();
        worker_global_member(m, &name, dst);
        return;
    }
    let realm = crate::native_effects::realm();
    let first = realm.partition_point(|entry| entry.name < WORKER_GLOBAL_PREFIX);
    for entry in &realm[first..] {
        let Some(name) = entry.name.strip_prefix(WORKER_GLOBAL_PREFIX) else {
            break;
        };
        if m.key_may_name_str(key, name) {
            worker_global_member(m, name, dst);
        }
    }
}

/// S8 in a module a Worker may run: what the Worker global's own member
/// `n` holds, beside [[Get]] on the main realm's global object (the caller's
/// load). The realm declares each member the runtime installs on the
/// Worker's global object, by its full name: a native (`postMessage`,
/// `addEventListener`, `removeEventListener`, `close`: that function
/// value, `Native::Member` of its realm name), `self` (an alias of the
/// global object itself) and the handlers' first value (`onmessage`:
/// `null`). A name it does not declare adds nothing: the Worker global is
/// the main realm's global object there. A write under the key by code
/// the model does not see (now, or later in the solve: the replay) is the
/// opaque member instead; a program store is read by the caller's load.
pub fn worker_global_member(m: &mut Model, n: &str, dst: NodeId) {
    use perry_hir::realm_manifest::RealmKind as K;
    let Some(e) = members::realm_entry(&format!("{WORKER_GLOBAL_PREFIX}{n}")) else {
        return;
    };
    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
    let a = m.atom(n);
    if opaque_written(m, g, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
        return;
    }
    match (e.kind, e.value) {
        (K::Function | K::Method, _) => {
            let t = m.tok(TokKind::BuiltinFn(Native::Member {
                identity: e.name,
                holder: None,
            }));
            m.add_tok(dst, t);
        }
        (K::Alias, _) if e.births == ["%Global%"] => m.add_tok(dst, g),
        (K::Constant, Some(v)) => match realm_value_prim(v) {
            Some(p) => m.add_prim(dst, p),
            None => unreachable!("REALMVAL: {} holds no primitive ({v:?})", e.name),
        },
        _ => unreachable!(
            "REALMVAL: Worker global member {} has no modelled value",
            e.name
        ),
    }
}

/// The value of a realm object's [[Prototype]] named `proto` (a realm
/// entry name: `Object.prototype`, `EventEmitter.prototype`): that
/// builtin's prototype object as the model holds it (the tokens of
/// `family_proto_value`), `null` for none.
pub(super) fn realm_proto_value(m: &mut Model, proto: Option<&str>, dst: NodeId) {
    let Some(p) = proto else {
        m.add_prim(dst, prim::NULL);
        return;
    };
    let tok = realm_proto_tok(m, p);
    m.add_tok(dst, tok);
}

/// Rule OPROTO: the token of the intrinsic prototype a realm entry name
/// (`Object.prototype`, `Array.prototype`, `EventEmitter.prototype`)
/// denotes: `ObjectProto` for %Object.prototype% only, a described
/// builtin's `builtin_proto_tok`, else the native prototype token of its
/// constructor's name (one object, one token).
pub(crate) fn realm_proto_tok(m: &mut Model, p: &str) -> Tok {
    let base = p.strip_suffix(".prototype").unwrap_or(p);
    match base {
        "Object" => m.tok(TokKind::ObjectProto),
        _ => match ns_by_name(base).and_then(|ns| builtin_proto_tok(m, ns)) {
            Some(t) => t,
            None => native_proto(m, base),
        },
    }
}

/// HOSTVAL on the global object: an own member the `%Global%` declaration
/// gives a modelled value (`hostval_member`), and `__proto__` (the
/// `Object.prototype.__proto__` getter, ECMA-262 B.2.2.1.1), which on the
/// global object reads its [[Prototype]]: `Object.prototype` (realm dump
/// `$global.prototype`, tests/fixtures/realm/full.jsonl), unless written.
pub(super) fn hostval_global(m: &mut Model, t: Tok, key: Key, n: &str, dst: NodeId) -> bool {
    let Key::Named(a) = key else { return false };
    if n == "__proto__" {
        if opaque_written(m, t, a, NativeMiss::Load(dst)) {
            opaque_member(m, dst);
        } else {
            family_proto_value(m, Family::Object, None, dst);
        }
        return true;
    }
    let Some(e) = members::realm_entry("%Global%") else {
        return false;
    };
    hostval_member(m, t, e, a, n, false, dst)
}

/// A member the realm declares on host object `owner` whose value no arm
/// models. The read is unknown (every value, as the read of a member that
/// holds a value of no declared type must be), under a name of its own, so
/// the facts' ⊤ sources list it; it never stops the compile. A member
/// declared `any` (`runtime(process.permission, any)`) reads here by
/// declaration; for any other, the compile reports the gap once, and
/// `realmval_every_host_member_has_a_value` fails.
pub(super) fn unmodelled_member(m: &mut Model, owner: &str, name: &str, dst: NodeId) {
    if !declared_any(owner, name) {
        static SEEN: std::sync::Mutex<std::collections::BTreeSet<String>> =
            std::sync::Mutex::new(std::collections::BTreeSet::new());
        let member = format!("{owner} member `{name}`");
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if !seen.contains(&member) {
            eprintln!(
                "perry: whole-program facts: {member} has no modelled value; its reads are unknown"
            );
            seen.insert(member);
        }
    }
    m.add_top(dst, |_| format!("undescribed realm member {owner}.{name}"));
    m.add_prim(dst, prim::ALL);
}

/// Does the realm declare `owner`'s member `name` a runtime value of no one
/// type (`runtime(path, any)`)?
pub(crate) fn declared_any(owner: &str, name: &str) -> bool {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    members::realm_entry(owner).is_some_and(|e| {
        e.own
            .iter()
            .any(|o| o.key == name && matches!(o.value, V::Any))
    })
}
