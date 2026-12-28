use super::*;

/// Rule R-B1-CONV: view `t`'s viewed buffer reached a converted read. The
/// operator runs ToPrimitive on it (7.1.1): GetMethod(@@toPrimitive), then
/// OrdinaryToPrimitive's `valueOf` and `toString` (7.1.1.1), each with
/// `this` = the buffer. %ArrayBuffer.prototype% defines none of them, and
/// the realm's %Object.prototype.valueOf% / `toString` (20.1.3.7, 20.1.3.6)
/// neither keep, transfer, detach nor wrap it, so the buffer is observed
/// exactly when the lookup finds anything else (`Cons::ConvBufferWatch`):
/// then `t` is B1, as on a plain `.buffer` read. Once per view; monotone:
/// a method or getter installed later marks it then.
fn conv_buffer_watch(m: &mut Model, t: Tok) {
    let vb = super::super::viewed_buffer(m, t);
    if !m.idx_done.insert((vb, t, vb, IDX_CONV_BUFFER_WATCH)) {
        return;
    }
    let r = m.node_l("conv-buffer");
    let w = m.node_l("conv-buffer-protocol");
    for k in [WK_TO_PRIMITIVE, "valueOf", "toString"] {
        let key = Key::Named(m.atom(k));
        let region = m.thrown;
        m.cons(
            r,
            Cons::Load {
                key,
                dst: w,
                region,
            },
        );
    }
    m.cons(
        w,
        Cons::ConvBufferWatch {
            ta: t,
            look: NO_NODE,
        },
    );
    m.cons(r, Cons::ConvBufferWatch { ta: t, look: w });
    m.edge(vb, r);
}

pub fn tok_load(m: &mut Model, t: Tok, key: Key, dst: NodeId) {
    crate::family_reach::tok(m, t, key);
    if let Some(n) = namespace_any_read(m, t, key) {
        m.edge(n, dst);
        return;
    }
    tok_read(m, t, key, dst);
}

/// MALL: a builtin namespace object's read under a computed key (a node
/// module object, `process`, `Math`, `Reflect`, `Intl`, ...: an unknown
/// String, an element read of a value that may be the namespace) is one set
/// for every site: the union of its declared members the key may spell, its
/// chain's, what a write there made, and what the program stored under
/// unknown keys of the global object (G2: a module export equal to a global
/// a native reads by name). The receiver is the namespace itself, so the set
/// depends on the namespace and the key only. It is one node of the
/// namespace per key (as `chain_any_node` is a chain's), filled once by the
/// rule (`tok_read`) and kept complete by the same replays (a write of a
/// member: `native_missing`; a global stored later under an unknown key:
/// `global_any_reads`); each such read is an edge from it. Per site, the
/// union took a named read of every declared member of the namespace and
/// its chain per receiver token (next.js: ~550 work per element read of a
/// value that may be a node module object, 78% of the widened load work).
/// The global object keeps its own rule (GALL, `global_shaped_read`).
fn namespace_any_read(m: &mut Model, t: Tok, key: Key) -> Option<NodeId> {
    let Key::Any(_) = key else {
        return None;
    };
    match m.toks[t as usize] {
        TokKind::Builtin(BuiltinNs::GlobalThis | BuiltinNs::Other) => return None,
        TokKind::Builtin(_) => {}
        _ => return None,
    }
    if let Some(&n) = m.namespace_any_reads.get(&(t, key)) {
        return Some(n);
    }
    let n = m.node_l("namespace-any-read");
    m.namespace_any_reads.insert((t, key), n);
    tok_read(m, t, key, n);
    Some(n)
}

/// `tok_load`'s rule for one destination.
pub(super) fn tok_read(m: &mut Model, t: Tok, key: Key, dst: NodeId) {
    // R-TA-VIEW (`Model::ta_buffer_seen`): a read that may name the buffer
    // or the offset of a view observes its memory.
    if let TokKind::Obj(tm, _) = m.toks[t as usize] {
        if matches!(
            m.tmpls[tm as usize].kind,
            TmplKind::BObj {
                what: "TypedArray" | "Buffer" | "DataView",
                ..
            }
        ) {
            // R-DV-READONLY (b): a DataView of a watch read under a key
            // other than its read-only members opens the watch.
            crate::dv_watch::key_read(m, t, key);
            // A named `byteOffset` (Buffer: `offset`) read is a Number from
            // an internal slot (23.2.3.4, 25.3.4.2; Node's `offset`): it keeps
            // no memory. `buffer` and Node's `parent` give the ArrayBuffer.
            if !m.ta_buffer_seen.contains(&tm)
                && ["buffer", "parent"]
                    .iter()
                    .any(|n| m.key_may_name_str(key, n))
                && !(m.key_may_name_str(key, "buffer")
                    && crate::dv_watch::buffer_read(m, tm, key, dst))
            {
                m.ta_buffer_seen.insert(tm);
            }
        }
    }
    // An internal slot (`effects::internal_atom`) is no property of a realm
    // object: no declaration has it, so its realm read is nothing; the slot is
    // an own field, read by `load_from` (as `family_load`).
    if let Key::Named(a) = key {
        if m.is_internal_atom(a) {
            return;
        }
    }
    // A computed key may name a host function's `prototype`.
    if matches!(key, Key::Any(_)) {
        namespace_members::own_loads::host_prototype_any(m, t, key, dst);
    }
    if let TokKind::Builtin(ns @ BuiltinNs::Module(module)) = m.toks[t as usize] {
        super::super::esm_exports::synced_read(m, t, ns, key, dst);
        let module = module.strip_prefix("node:").unwrap_or(module);
        for &(from, property, ctor_module, ctor_member, slot) in
            perry_realm_table::NAMESPACE_FORWARDS
        {
            if from == module && m.key_may_name_str(key, property) {
                let ns = node_module_ns(ctor_module).expect("forwarded constructor's module");
                let identity = m
                    .namespace_property(ns, ctor_member)
                    .and_then(|p| p.native)
                    .expect("forwarded constructor's realm identity");
                let ctor = m.tok(TokKind::BuiltinFn(Native::Member {
                    identity,
                    holder: None,
                }));
                let a = m.atom(slot);
                let value = m.member_value(ctor, Key::Named(a));
                m.edge(value, dst);
            }
        }
    }
    // G2: a node module's export equal to a global a native reads by name
    // (`require("url").URL`: perry-runtime static_exports.rs:209 and the
    // others `NATIVE_READ_GLOBALS` lists) is the live global.
    if matches!(m.toks[t as usize], TokKind::Builtin(BuiltinNs::Module(_)))
        && match key {
            Key::Named(a) => super::super::native_protocol::NATIVE_READ_GLOBALS
                .contains(&m.atoms[a as usize].as_str()),
            Key::Any(_) => true,
        }
    {
        super::super::native_protocol::global_any_read_key(m, key, dst);
    }
    let name = match key {
        Key::Named(a) => Some(m.atoms[a as usize].clone()),
        Key::Any(_) => None,
    };
    // PN150: the `[util.inspect.custom]` hook key on a node module object
    // or `process` reads as INSPECT-REALM reads it on an undescribed
    // namespace: absent (perry-runtime formatting.rs inspect_custom_hook: an
    // own Symbol entry, which only a program store makes, or the vtable slot
    // of a program class, which HIR lowering alone registers; no realm object
    // has either), what the program stored once written.
    if !m.unit_mode
        && name.as_deref() == Some(crate::model::INSPECT_CUSTOM_METHOD)
        && matches!(
            m.toks[t as usize],
            TokKind::Builtin(BuiltinNs::Module(_) | BuiltinNs::Process)
        )
    {
        let Key::Named(a) = key else { unreachable!() };
        if opaque_written(m, t, a, NativeMiss::Load(dst)) {
            return opaque_member(m, dst);
        }
        m.add_prim(dst, prim::UNDEF);
        return;
    }
    // HOSTSURF §2.1: a global a provider declares (or `replaces`) is the
    // provider's member of the global object; perry's by-name model of
    // the name does not apply.
    let global = matches!(
        m.toks[t as usize],
        TokKind::Builtin(BuiltinNs::Other | BuiltinNs::GlobalThis)
    );
    if let (true, Some(n)) = (global, name.as_deref()) {
        if crate::host::effects::global_load(m, n, dst) {
            return;
        }
    }
    match m.toks[t as usize].clone() {
        TokKind::Builtin(BuiltinNs::Other) => match name.as_deref() {
            Some(n) => {
                if let Some(ns) = ns_by_name(n) {
                    let birth = m.tok(TokKind::Builtin(ns));
                    declared_global_load(m, t, birth, n, dst);
                } else if realm_global_object(m, n) {
                    let birth = super::super::native_protocol::navigator_object(m);
                    declared_global_load(m, t, birth, n, dst);
                } else if let Some(e) = declared_global_getter(m, n) {
                    declared_global_getter_load(m, t, e, n, dst);
                } else if !m.unit_mode && global_function(m, n) {
                    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                    let key = Key::Named(m.atom(n));
                    m.load_from(g, g, key, dst);
                } else if matches!(n, "undefined" | "NaN" | "Infinity") {
                    m.add_prim(dst, prim::NUM | prim::UNDEF);
                } else if !m.unit_mode {
                    // S8: a name the realm declares neither on the global
                    // object nor on its chain: the read is [[Get]](globalThis,
                    // n) (ECMA-262 9.1.1.4.6 GetBindingValue of the global
                    // environment's object record; absent: the runtime's
                    // ReferenceError, 9.1.1.2.6), as the unresolved name's is
                    // (rule G). In a module a Worker may run, generation adds
                    // the Worker global's native (`gen_expr`, PropertyGet).
                    // REALMVAL: any other name too (a realm member the arms
                    // above do not route, a Console method name): the global
                    // object's [[Get]] reads its declared value.
                    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                    tok_load(m, g, key, dst);
                } else {
                    m.add_top(dst, |_| format!("global {n}"));
                    m.add_prim(dst, prim::ALL);
                }
            }
            // REALMVAL: a computed name on the sentinel is [[Get]] of the
            // global object under it (`global_shaped_read`).
            None if !m.unit_mode => {
                let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                tok_load(m, g, key, dst);
            }
            None => {
                m.add_top(dst, |_| "global[computed]".into());
                m.add_prim(dst, prim::ALL);
            }
        },
        TokKind::Builtin(BuiltinNs::GlobalThis) => {
            match name.as_deref() {
                Some(n) if global_user_key(m, n) || (!m.unit_mode && !global_own_declared(n)) => {
                    let Key::Named(a) = key else { unreachable!() };
                    if super::super::native_protocol::global_any_names(m, n) {
                        super::super::native_protocol::global_any_read(m, n, dst);
                    }
                    let f = global_field(m, t, a);
                    if super::super::native_protocol::global_value_stored(m, t, a) {
                        if m.explain {
                            let op = m.tok_index.get(&TokKind::ObjectProto).copied();
                            let hits: Vec<String> = m
                                .native_writes
                                .iter()
                                .filter(|((w, k), _)| {
                                    (*w == TOP || *w == t || Some(*w) == op)
                                        && (k.is_none() || *k == Some(a))
                                })
                                .map(|((w, k), r)| {
                                    format!(
                                        "{}/{:?}: {}",
                                        m.tok_name(*w),
                                        k.map(|x| m.atoms[x as usize].clone()),
                                        m.reasons[r.reason as usize]
                                    )
                                })
                                .collect();
                            eprintln!(
                                "perry: wpfacts explain: globalThis.{n} written (in_top {}): {hits:?}",
                                m.global_in_top
                            );
                        }
                        m.add_top(dst, |_| format!("globalThis.{n} written by unmodeled code"));
                        m.add_prim(dst, prim::ALL);
                    } else {
                        m.native_missing.push((t, a, NativeMiss::Global(dst, f)));
                    }
                    m.edge(f, dst);
                    m.add_prim(dst, prim::UNDEF);
                    // The global object's [[Prototype]] is `Object.prototype`:
                    // an own miss reads what was stored there under the key.
                    let op = m.tok(TokKind::ObjectProto);
                    tok_load(m, op, key, dst);
                }
                Some(n) if global_namespace_birth(m, n).is_some() => {
                    let birth = m.tok(TokKind::Builtin(global_namespace_birth(m, n).unwrap()));
                    declared_global_load(m, t, birth, n, dst);
                }
                Some(n) if realm_global_object(m, n) => {
                    let birth = super::super::native_protocol::navigator_object(m);
                    declared_global_load(m, t, birth, n, dst);
                }
                Some(n) if declared_global_getter(m, n).is_some() => {
                    let e = declared_global_getter(m, n).unwrap();
                    declared_global_getter_load(m, t, e, n, dst);
                }
                Some(n) if !m.unit_mode && global_function(m, n) => {
                    let Key::Named(a) = key else { unreachable!() };
                    super::super::native_protocol::global_any_read(m, n, dst);
                    // What the program stored over it (`program_global_fn`).
                    if super::super::native_protocol::program_global_fn(m, n) {
                        let f = global_field(m, t, a);
                        m.edge(f, dst);
                    }
                    ns_load(m, t, BuiltinNs::GlobalThis, a, dst);
                }
                // REALMVAL: a computed key, shaped or not, reads the union of
                // the declared members and program keys it may spell.
                None if !m.unit_mode => {
                    global_shaped_read(m, t, key, dst);
                }
                // PN151 what-if (env PERRY_PN151_GLOBVAL=1): the global
                // object's own value properties (ECMA-262 19.1). NaN and
                // Infinity are numbers, undefined is undefined; all three are
                // {writable:false, configurable:false} (perry-runtime
                // global_this/populate.rs:827), so no store changes them.
                // globalThis/global name the global object itself, plus what
                // was stored there (declared_global_load).
                Some("NaN" | "Infinity") if !m.unit_mode => m.add_prim(dst, prim::NUM),
                Some("undefined") if !m.unit_mode => m.add_prim(dst, prim::UNDEF),
                Some(n @ ("globalThis" | "global")) if !m.unit_mode => {
                    declared_global_load(m, t, t, n, dst)
                }
                Some(n) if hostval_global(m, t, key, n, dst) => {}
                // REALMVAL: every member %Global% owns has a value side
                // (RealmManifest::validate) that an arm above reads.
                Some(n) if !m.unit_mode => unmodelled_member(m, "%Global%", n, dst),
                _ => {
                    // A host global, or under a computed key any global: the
                    // Function constructor only under a key that may be
                    // "Function" (E14, DECISIONS 235). The program stores
                    // into the global object only through `__` keys or as
                    // an escape.
                    if name.is_none() {
                        let f = m.tok(TokKind::Builtin(BuiltinNs::Function));
                        m.add_tok(dst, f);
                    }
                    m.add_top(dst, |_| {
                        format!("globalThis.{}", name.as_deref().unwrap_or("[computed]"))
                    });
                    m.add_prim(dst, prim::ALL);
                }
            }
        }
        TokKind::Builtin(BuiltinNs::ReadlineStdinHandle) => {
            if m.key_may_name_str(key, "constructor") {
                let stub = super::super::native_protocol::unresolved_namespace(m);
                m.add_tok(dst, stub);
            }
            // The registered property dispatchers are function pointers.
            // Their successful results and own accessor results are boxed JS values.
            m.add_top(dst, |_| "registered native handle property result".into());
            m.add_prim(dst, prim::ALL);
        }
        TokKind::Builtin(BuiltinNs::Require) => match name.as_deref() {
            Some("cache") | Some("extensions") => {
                require_parts(m);
                let p = if name.as_deref() == Some("cache") {
                    m.cjs_cache
                } else {
                    m.cjs_ext
                };
                m.edge(p, dst);
            }
            Some("main") => {
                let u = m.cjs_union;
                m.edge(u, dst);
                m.add_prim(dst, prim::UNDEF | prim::NULL);
            }
            // The loader's resolver: the closure `make_require` installs,
            // declared at its body (`%RequireResolve%`, with its own
            // `paths`). A call of it runs that declaration, whatever `this`.
            Some("resolve") => {
                let identity = super::super::effects::native_value("%RequireResolve%")
                    .expect("perry-runtime declares require.resolve at its body")
                    .name;
                let f = m.tok(TokKind::BuiltinFn(Native::Member {
                    identity,
                    holder: None,
                }));
                m.add_tok(dst, f);
            }
            _ if hostval_load(m, t, "require", key, name.as_deref(), dst) => {}
            _ if require_coercion_member(m, t, key, dst) => {}
            _ if pn151_ruleb_load(m, t, key, name.as_deref(), dst) => {}
            // REALMVAL: every member the `require` declaration gives has a
            // value side (RealmManifest::validate) that an arm above reads.
            _ if require_function_member(m, t, key, name.as_deref(), dst) => {}
            _ if !m.unit_mode => {
                unmodelled_member(m, "require", name.as_deref().unwrap_or("[computed]"), dst)
            }
            _ => {
                let bf = builtin_fn(m, "require.<x>");
                m.add_tok(dst, bf);
                m.add_top(dst, |_| {
                    format!("require.{}", name.as_deref().unwrap_or("[computed]"))
                });
                m.add_prim(dst, prim::ALL);
            }
        },
        TokKind::Builtin(BuiltinNs::Process) => {
            // IPC bootstrap may supply a native closure. Keep the ordinary
            // lookup below too: a process without a channel lacks the key.
            if !m.unit_mode && !m.process_ipc_sabotage {
                process_ipc_load(m, key, dst);
            }
            // `process.mainModule` is the CommonJS main record the support
            // module installed (or `undefined`); a computed key may name it.
            if m.key_may_name_str(key, "mainModule") {
                let main = m.cjs_main;
                m.edge(main, dst);
            }
            // The namespace object of `node:process` is this token too
            // (`node_module_ns`): its `default` export is the process object
            // itself, which has no such key (`undefined`, below).
            if !m.unit_mode && m.key_may_name_str(key, "default") {
                m.add_tok(dst, t);
            }
            // A key the realm declares as a host array of strings (`argv`,
            // `execArgv`) holds the one array the runtime made (or what the
            // program stored there); a computed key may name it.
            let mut array_key = false;
            for i in 0..m.process_arrays.len() {
                let (k, a, _) = m.process_arrays[i];
                let k = m.atoms[k as usize].clone();
                if m.key_may_name_str(key, &k) {
                    m.edge(a, dst);
                }
                array_key |= name.as_deref() == Some(k.as_str());
            }
            match name.as_deref() {
                Some("mainModule") => {}
                _ if array_key => {}
                // A key the realm declares holding one primitive type
                // (`execPath = runtime(process.execPath, string)`): the
                // runtime's value has that type; a write of the
                // key (a program store, `Object.defineProperty`, unknown code),
                // now or later in the solve, makes the read opaque.
                Some(n)
                    if !m.unit_mode && m.native_property(t, n).and_then(|p| p.prim).is_some() =>
                {
                    let p = m
                        .native_property(t, n)
                        .and_then(|p| p.prim)
                        .expect("guarded");
                    let Key::Named(a) = key else { unreachable!() };
                    if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                        return opaque_member(m, dst);
                    }
                    m.add_prim(dst, p);
                }
                // A key the realm declares as a native function reads it.
                Some(n)
                    if !m.unit_mode && namespace_native(m, t, BuiltinNs::Process, n).is_some() =>
                {
                    let Key::Named(a) = key else { unreachable!() };
                    ns_load(m, t, BuiltinNs::Process, a, dst);
                }
                _ if hostval_load(m, t, "process", key, name.as_deref(), dst) => {}
                _ if pn151_ruleb_load(m, t, key, name.as_deref(), dst) => {}
                // REALMVAL: as `require` above, for the process declaration.
                _ if !m.unit_mode => {
                    unmodelled_member(m, "process", name.as_deref().unwrap_or("[computed]"), dst)
                }
                _ => {
                    m.add_top(dst, |_| {
                        format!("process.{}", name.as_deref().unwrap_or("[computed]"))
                    });
                    m.add_prim(dst, prim::ALL);
                }
            }
        }
        // A node module object: a key its realm declaration names as a
        // native function reads it, a key it declares holding another node
        // module object (`require("inspector")`'s `default`,
        // `node:inspector.default`) reads that object (or, either way, what
        // the program stored there); any other key is not described: ⊤,
        // named.
        TokKind::Builtin(BuiltinNs::Module(module)) => match name.as_deref() {
            Some(n)
                if !m.unit_mode
                    && namespace_native(m, t, BuiltinNs::Module(module), n).is_some() =>
            {
                let Key::Named(a) = key else { unreachable!() };
                ns_load(m, t, BuiltinNs::Module(module), a, dst);
            }
            Some(n) if !m.unit_mode && module_object(m, t, n).is_some() => {
                let Key::Named(a) = key else { unreachable!() };
                let ns = module_object(m, t, n).expect("guarded");
                if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                    return opaque_member(m, dst);
                }
                module_object_value(m, ns, dst);
            }
            // An accessor the object holds or inherits (`performance
            // .timeOrigin`, on `Performance.prototype`) with a declared
            // getter: its declared result on this object.
            Some(n) if !m.unit_mode && module_getter(m, t, n).is_some() => {
                let Key::Named(a) = key else { unreachable!() };
                let e = module_getter(m, t, n).expect("guarded");
                if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                    return opaque_member(m, dst);
                }
                super::super::effects::getter_load(m, e, t, a, dst);
            }
            // A key the realm declares as a host array of strings held by
            // reference (`tls.rootCertificates`): the one array the runtime
            // made, or what the program stored there.
            Some(n)
                if !m.unit_mode
                    && m.namespace_string_array(BuiltinNs::Module(module), n)
                        .is_some() =>
            {
                let Key::Named(a) = key else { unreachable!() };
                if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                    return opaque_member(m, dst);
                }
                let arr = m
                    .namespace_string_array(BuiltinNs::Module(module), n)
                    .expect("guarded");
                m.edge(arr, dst);
            }
            // Declared as a namespace, `assert.strict` is a host function.
            Some("prototype") if !m.unit_mode && module == "node:assert.strict" => {
                let Key::Named(a) = key else { unreachable!() };
                namespace_members::own_loads::host_prototype(m, t, a, dst, (true, true));
            }
            _ if hostval_load(m, t, module, key, name.as_deref(), dst) => {}
            _ if pn151_ruleb_load(m, t, key, name.as_deref(), dst) => {}
            // REALMVAL: as `require` above, for the module's namespace
            // declaration.
            _ if !m.unit_mode => {
                unmodelled_member(m, module, name.as_deref().unwrap_or("[computed]"), dst)
            }
            _ => {
                m.add_top(dst, |_| {
                    format!(
                        "native module ref {module}.{}",
                        name.as_deref().unwrap_or("[computed]")
                    )
                });
                m.add_prim(dst, prim::ALL);
            }
        },
        // A method has no `prototype`.
        TokKind::Builtin(BuiltinNs::ObjectProtoMethod | BuiltinNs::ObjectProtoOwn(_))
            if name.as_deref() == Some("prototype") =>
        {
            m.add_prim(dst, prim::UNDEF)
        }
        // `Object.prototype`'s methods are builtin functions (10.3, no
        // `prototype`): under a computed key, their own data (`name`,
        // `length`) and the members of `Function.prototype`'s chain the key
        // may spell, as for a builtin function value.
        TokKind::Builtin(BuiltinNs::ObjectProtoMethod | BuiltinNs::ObjectProtoOwn(_))
            if name.is_none() =>
        {
            m.add_prim(dst, prim::ALL);
            family_any(m, Some(t), Family::Function, None, key, dst);
        }
        TokKind::Builtin(ns) => match name.as_deref() {
            Some("@@__perry_wk_species")
                if matches!(
                    ns,
                    BuiltinNs::TypedArray
                        | BuiltinNs::TypedArrayKind(_)
                        | BuiltinNs::ArrayBuffer
                        | BuiltinNs::SharedArrayBuffer
                ) =>
            {
                m.add_tok(dst, t);
                let Key::Named(a) = key else { unreachable!() };
                if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                    opaque_member(m, dst);
                }
            }
            Some("prototype") => builtin_proto_value(m, Some(ns), dst),
            // Its `constructor` is its chain's (`Function` for a
            // constructor, E14; `Object` for a namespace object).
            Some(n)
                if members::ns_member(ns, n).is_some()
                    || members::is_host(ns)
                    || (!m.unit_mode
                        && (namespace_native(m, t, ns, n).is_some()
                            || namespace_receiver_getter(m, t, n))) =>
            {
                let Key::Named(a) = key else { unreachable!() };
                ns_load(m, t, ns, a, dst);
            }
            // A computed key on a described namespace: each own static (and
            // its parent constructors') under a name the key may spell, as
            // its named read finds it, then its chain's members. Not
            // `prototype` (`Model::proto_link`, DECISIONS 217).
            None if members::ns_static_names(ns).is_some() => {
                // Rule R-ISET (R-FAM's shape on a namespace): under a key with
                // no finite name set the static functions are one summary
                // value (`Native::Family`), not one token each; each name's
                // own write check stays, as its named read has it.
                let summary = !m.rfam_off && !m.iset_off && m.finite_key_names(key).is_none();
                let mut summarized: Vec<Native> = Vec::new();
                for n in members::ns_static_names(ns).unwrap() {
                    if !Model::proto_link(&n) && m.key_may_name_str(key, &n) {
                        let a = m.atom(&n);
                        if let Some(native) =
                            summary.then(|| ns_static_native(m, t, ns, &n)).flatten()
                        {
                            m.census_native_read(t, a, NativeMiss::Load(dst));
                            if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                                opaque_member(m, dst);
                            } else if !summarized.contains(&native) {
                                summarized.push(native);
                            }
                            continue;
                        }
                        ns_load(m, t, ns, a, dst);
                    }
                }
                if !summarized.is_empty() {
                    if m.explain {
                        *m.bf_mints.entry("namespace summary (R-ISET)").or_insert(0) += 1;
                    }
                    let f = super::super::proto_chain::family_any::family_summary(m, summarized);
                    m.add_tok(dst, f);
                }
                let star = m.atom(crate::STAR_KEY);
                if opaque_written(m, t, star, NativeMiss::Load(dst)) {
                    opaque_member(m, dst);
                } else {
                }
                family_any(m, Some(t), members::ns_chain(ns), None, key, dst);
            }
            // A computed key on a stdio stream: what its named read finds
            // under each key a layout of the stream holds
            // (`members::stdio_any_keys`), or `undefined`; a write of any key
            // onto it makes the read opaque. Each value is a member of the
            // stream or of a layout's chain (R-TOP-HOLDS: bounded by the
            // object's closure), never the generic built-in function.
            None if members::stdio_any_keys(ns).is_some() => {
                for n in members::stdio_any_keys(ns).unwrap() {
                    if m.key_may_name_str(key, &n) {
                        let a = m.atom(&n);
                        tok_read(m, t, Key::Named(a), dst);
                    }
                }
                m.add_prim(dst, prim::UNDEF);
                let star = m.atom(crate::STAR_KEY);
                if opaque_written(m, t, star, NativeMiss::Load(dst)) {
                    opaque_member(m, dst);
                }
            }
            _ => {
                let bf = builtin_fn(m, "builtin namespace static");
                m.add_tok(dst, bf);
                m.add_prim(dst, prim::ALL);
                // A computed key may name the chain's `constructor`.
                if name.is_none() && m.key_may_name_str(key, "constructor") {
                    family_ctor(m, members::ns_chain(ns), dst);
                }
            }
        },
        TokKind::Func(f, _) => match name.as_deref() {
            // An async, generator or async-generator function inherits its
            // kind's `constructor` (27.7.3.1, 27.3.3.1, 27.4.3.1).
            Some("constructor") if super::super::fn_kind_proto(m, f).is_none() => {
                let fc = m.tok(TokKind::Builtin(BuiltinNs::Function));
                m.add_tok(dst, fc);
            }
            // DECISIONS 210: another unit's constructor function: its
            // prototype is its owner's layout's once the owner published it
            // (a store there is this unit's census report); before that an
            // unknown value, never a prototype of this unit's own.
            Some("prototype") if m.foreign_ctor.contains_key(&f) => match m.foreign_ctor[&f] {
                Some((_, tm)) => {
                    let p = m.tok(TokKind::Proto(tm));
                    let a = m.atom("prototype");
                    let fl = m.field_r(t, a);
                    m.add_tok(fl, p);
                }
                None => {
                    // Beyond the contract: the owner's chain would take
                    // what is stored through it unseen. Reported, so the
                    // owner escapes the function (its chain is ⊤ there).
                    m.fn_touched.insert(t);
                    m.add_top(dst, |_| {
                        "prototype of another unit's constructor function (layout not published)"
                            .into()
                    });
                    m.add_prim(dst, prim::ALL);
                }
            },
            Some("prototype") => {
                m.fn_birth_prototype(t, f);
            }
            Some("name") => m.add_prim(dst, prim::STR),
            Some("length") => m.add_prim(dst, prim::NUM),
            // A generator object's inherited member (`gen_members`).
            Some(n) if gen_members::load(m, t, n, dst) => {}
            // Every other key: the chain the function is born on, as the
            // realm declares it.
            Some(_) => {
                let Key::Named(a) = key else { unreachable!() };
                function_chain_load(m, t, a, dst);
            }
            None => {
                m.add_prim(dst, prim::UNDEF);
                // R-FN-CTOR: a computed key of a known shape that may name
                // `prototype` (a key `Object.getOwnPropertyNames` lists)
                // reads the object F was made with, a field like any other.
                // An unknown String names none (premise P-PROTOKEY).
                if !matches!(key, Key::Any(0))
                    && m.makes_constructor(f)
                    && m.key_may_name_str(key, "prototype")
                {
                    m.fn_birth_prototype(t, f);
                }
            }
        },
        TokKind::ClassObj(_) => match name.as_deref() {
            Some("constructor") => {
                let fc = m.tok(TokKind::Builtin(BuiltinNs::Function));
                m.add_tok(dst, fc);
            }
            Some("name") => m.add_prim(dst, prim::STR),
            Some("length") => m.add_prim(dst, prim::NUM),
            // A class constructor is a function object (ECMA-262 15.7.14):
            // the [[Get]] of a key neither it nor a parent class holds ends
            // at `%Function.prototype%`.
            Some(_) => {
                let Key::Named(a) = key else { unreachable!() };
                function_chain_load(m, t, a, dst);
            }
            None => m.add_prim(dst, prim::UNDEF),
        },
        TokKind::Obj(tm, _) => match m.tmpls[tm as usize].kind.clone() {
            TmplKind::Arr { .. } => match (key, name.as_deref()) {
                (_, Some("length")) => m.add_prim(dst, prim::NUM),
                // A computed key: an element (`load_from`'s edge), `length`,
                // or a member of the chain under a name the key may spell.
                (_, None) => {
                    m.add_prim(dst, prim::UNDEF | prim::NUM);
                    family_any(m, Some(t), Family::Array, None, key, dst);
                }
                // An index names an element. Rule LIT-POS: an array with
                // the index slot (`named_index_slot`) holds there what the
                // index holds; a merged slot holds every element.
                (_, Some(n)) if members::is_index_name(n) => {
                    let slot = match key {
                        Key::Named(a) => m.named_index_slot(t, a),
                        Key::Any(_) => None,
                    };
                    let src = match slot {
                        Some(s) => s,
                        None => m.all_fields(t),
                    };
                    m.edge(src, dst);
                    m.add_prim(dst, prim::UNDEF);
                }
                (Key::Named(a), Some(_)) => family_load(m, t, Family::Array, None, a, dst),
                (Key::Any(_), Some(_)) => unreachable!(),
            },
            TmplKind::BObj { what, .. } => {
                let fam = members::bobj_family(what);
                match (key, name.as_deref()) {
                    // A typed array's template does not keep its kind: its
                    // `constructor` is any concrete typed-array constructor.
                    // A buffer's or a DataView's is its own.
                    (_, Some("constructor"))
                        if matches!(
                            what,
                            "TypedArray" | "DataView" | "ArrayBuffer" | "SharedArrayBuffer"
                        ) =>
                    {
                        if what == "TypedArray" {
                            for n in TYPED_ARRAYS {
                                let ctor = m.tok(TokKind::Builtin(BuiltinNs::TypedArrayKind(n)));
                                m.add_tok(dst, ctor);
                            }
                        } else if let Some(ns) = ns_by_name(what) {
                            let ctor = m.tok(TokKind::Builtin(ns));
                            m.add_tok(dst, ctor);
                        }
                        let Key::Named(a) = key else { unreachable!() };
                        if !super::super::intrinsic_miss_for(
                            m,
                            Some(t),
                            Some(what),
                            a,
                            NativeMiss::Load(dst),
                        ) {
                            opaque_member(m, dst);
                        }
                    }
                    (_, Some("buffer"))
                        if matches!(what, "TypedArray" | "Buffer" | "DataView")
                            && m.conv_reads.contains(&dst) =>
                    {
                        // Rule R-B1-CONV: the buffer meets only a numeric
                        // operator's ToPrimitive; the watch marks B1 if
                        // that runs code that may observe it.
                        let f = super::super::viewed_buffer(m, t);
                        m.edge(f, dst);
                        conv_buffer_watch(m, t);
                    }
                    (_, Some("buffer")) if matches!(what, "TypedArray" | "Buffer" | "DataView") => {
                        // B1: the backing buffer is observed (it can be
                        // transferred, detached or wrapped by another view).
                        let r = m.reason("B1 .buffer read");
                        if crate::derive::why_indexed() && !m.hard.contains_key(&t) {
                            let f = m.node_fn[dst as usize];
                            eprintln!(
                                "WHY_INDEXED B1 {} .buffer read into node {dst} label={} fn={}",
                                m.tok_name(t),
                                m.labels[dst as usize],
                                if f == crate::model::NO_FN {
                                    "-".to_string()
                                } else {
                                    m.funcs[f as usize].name.clone()
                                }
                            );
                        }
                        m.mark_hard(t, Hard::B1Exposed, r);
                        // 23.2.3.2 / 25.3.4.1: [[ViewedArrayBuffer]], an
                        // ArrayBuffer, never the view (a Buffer is a
                        // Uint8Array).
                        let f = super::super::viewed_buffer(m, t);
                        m.edge(f, dst);
                    }
                    // Node's `Buffer.prototype.parent` / `.offset` getters
                    // (lib/buffer.js; the runtime's `get_field_by_name_tail.rs`):
                    // on a Buffer, its `buffer` and its `byteOffset`.
                    (Key::Named(a), Some(n @ ("parent" | "offset"))) if what == "Buffer" => {
                        let r = m.reason("B1 .buffer read");
                        if crate::derive::why_indexed() && !m.hard.contains_key(&t) {
                            let f = m.node_fn[dst as usize];
                            eprintln!(
                                "WHY_INDEXED B1 {} .buffer read into node {dst} label={} fn={}",
                                m.tok_name(t),
                                m.labels[dst as usize],
                                if f == crate::model::NO_FN {
                                    "-".to_string()
                                } else {
                                    m.funcs[f as usize].name.clone()
                                }
                            );
                        }
                        // Rule R-B1-CONV: a converted read's `parent` is the
                        // buffer under the watch, its `offset` a Number.
                        let conv = m.conv_reads.contains(&dst);
                        if !conv {
                            m.mark_hard(t, Hard::B1Exposed, r);
                        }
                        if n == "parent" {
                            let f = super::super::viewed_buffer(m, t);
                            m.edge(f, dst);
                            if conv {
                                conv_buffer_watch(m, t);
                            }
                        } else {
                            m.add_prim(dst, prim::NUM);
                        }
                        if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                            opaque_member(m, dst);
                        }
                    }
                    // 23.2.3.38 get %TypedArray%.prototype[@@toStringTag]:
                    // a typed array's [[TypedArrayName]], a String.
                    (Key::Named(a), Some(n))
                        if matches!(what, "TypedArray" | "Buffer")
                            && n.strip_prefix(super::super::WK_PREFIX) == Some("toStringTag") =>
                    {
                        m.add_prim(dst, prim::STR);
                        if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                            opaque_member(m, dst);
                        }
                    }
                    (_, Some("byteOffset"))
                        if matches!(what, "TypedArray" | "Buffer" | "DataView") =>
                    {
                        // Rule R-B1-CONV: a converted read's Number observes
                        // nothing.
                        if !m.conv_reads.contains(&dst) {
                            let r = m.reason("B1 .byteOffset read");
                            m.mark_hard(t, Hard::B1Exposed, r);
                        }
                        m.add_prim(dst, prim::NUM)
                    }
                    (_, Some(n @ ("size" | "length" | "byteLength" | "byteOffset")))
                        if fam == Family::Opaque && !buffer_member_absent(m, Some(what), n) =>
                    {
                        m.add_prim(dst, prim::NUM);
                        let Key::Named(a) = key else { unreachable!() };
                        if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                            opaque_member(m, dst);
                        }
                    }
                    // `require.cache` / `require.extensions` are plain
                    // objects: their fields hold what was stored (by compiled
                    // code, or ⊤ from the loader, `call_builtin_ns`); an
                    // absent key reads `undefined`.
                    _ if what == "require.cache" || what == "require.extensions" => {
                        m.add_prim(dst, prim::UNDEF)
                    }
                    // A computed key on an ordinary object a builtin makes
                    // (`box_chain` Object: a `JSON.parse` object, a
                    // descriptor, an `Object.fromEntries` result): its own
                    // values, or what `Object.prototype` holds: `constructor`
                    // (`Object`), its methods and what a store into ⊤ wrote
                    // (`family_any`). A computed key of unknown string never
                    // names the `__proto__` accessor (DECISIONS 217,
                    // `Model::proto_link`): the prototype is a value only by
                    // the named read (`Model::load_from`, `proto_value`). A
                    // prototype the program gave it is read on the chain
                    // (`Model::load_from`, ordinary box).
                    (_, None) if ordinary_box(m, t) => {
                        // A host object of strings holds Strings only; an
                        // absent key is `undefined` or the chain's.
                        m.add_prim(
                            dst,
                            match what {
                                "stringrecord" => prim::STR | prim::UNDEF,
                                _ => prim::ALL,
                            },
                        );
                        family_any(m, Some(t), Family::Object, None, key, dst);
                    }
                    // A computed key on a null-prototype object a builtin makes
                    // (`members::box_chain` Null: a match's `groups`,
                    // RegExpBuiltinExec step 34 OrdinaryObjectCreate(null);
                    // the runtime's `perex_results.rs` `null_groups`): its own
                    // values (`load_from`'s edge), and for a key it does not
                    // own `undefined` (ECMA-262 10.1.8.1 OrdinaryGet step 3.b),
                    // never a builtin member. A prototype the program gave it
                    // is read on the chain (`Model::load_from`).
                    (_, None)
                        if fam == Family::Box
                            && members::box_chain(what) == members::BoxChain::Null =>
                    {
                        m.add_prim(dst, prim::ALL);
                    }
                    // A computed key: the container's own values (primitives,
                    // or an iterator result's `value`/`done`: all it has), and
                    // a member of its chain under a name the key may spell: an
                    // array a builtin makes reads the array chain; a family
                    // with no member table an undescribed builtin function.
                    (_, None) => {
                        if members::bobj_family(what) == Family::Iterator || what == "IterResult" {
                            m.add_prim(dst, prim::UNDEF);
                        } else if view_chain(Some(what)).is_some() {
                            // 10.4.5.4 [[Get]]: a numeric key reads
                            // TypedArrayGetElement (10.4.5.15: the element
                            // kind or `undefined`); any other key the own
                            // properties the program stored (`load_from`'s
                            // edge) and the chain (`realm_chain_any`).
                            let p = m.typed_array_elem_prim(t);
                            m.add_prim(dst, p | prim::UNDEF);
                        } else {
                            m.add_prim(dst, prim::ALL);
                        }
                        if array_chain(m, t) {
                            family_any(m, Some(t), Family::Array, None, key, dst);
                        } else if members::chain_names(fam).is_some() {
                            family_any(m, Some(t), fam, Some(what), key, dst);
                        } else if let Some(starts) = realm_chain_starts(fam, what) {
                            realm_chain_any(m, t, fam, what, &starts, key, dst);
                        } else {
                            let bf = builtin_fn(m, "builtin object computed key");
                            m.add_tok(dst, bf);
                        }
                    }
                    // A getter the realm declares on the prototype of an
                    // object a declaration made (`AbortController.prototype
                    // .signal`) or on a locked realm holder (a RegExp's
                    // `flags`: `bobj_declared_getter`): its declared result,
                    // never the getter function; a write of the key onto the
                    // chain (now, or later: the replay) reads what was
                    // stored.
                    (Key::Named(a), Some(_)) if bobj_declared_getter(m, t, what, a).is_some() => {
                        let e = bobj_declared_getter(m, t, what, a).expect("declared");
                        // Rule M8 on the getter that runs: `get RegExp
                        // .prototype.source` (22.2.6.13) returns
                        // EscapeRegExpPattern of the receiver's
                        // [[OriginalSource]], so on a literal whose pattern
                        // is its own escape that one String, the declared
                        // getter's String on any other receiver.
                        let name = m.atoms[a as usize].clone();
                        if let Some(s) = regexp_literal_source(m, t, &name) {
                            let s = m.run_born(s);
                            m.add_s(dst, &[], prim::STR, s);
                        } else {
                            super::super::effects::getter_load(m, e, t, a, dst);
                        }
                        if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                            opaque_member(m, dst);
                        }
                    }
                    (Key::Named(a), Some(_)) => {
                        // A container of primitives (split/match results,

                        // keys …) holds them under every key.
                        if what == "primbox" || what == "arraybox" {
                            m.add_prim(dst, prim::ALL);
                        }
                        // One that holds containers (`os.cpus()[0].times`,
                        // a template object's `raw`) holds them under a
                        // named key as under a computed one.
                        if what == "primbox" {
                            let held = m.field_any(t);
                            m.edge(held, dst);
                        }
                        // A host object of strings (`process.env`): an own
                        // value is a String, an absent key reads the chain
                        // (%Object.prototype%, `family_load`) or `undefined`.
                        if what == "stringrecord" {
                            m.add_prim(dst, prim::STR | prim::UNDEF);
                        }
                        family_load(m, t, fam, Some(what), a, dst);
                    }
                    (Key::Any(_), Some(_)) => unreachable!(),
                }
            }
            _ => {}
        },
        TokKind::ObjectProto if name.as_deref() == Some("constructor") || name.is_none() => {
            // `Object.prototype.constructor` is `Object` (ECMA-262
            // 20.1.3.1). A value that is another builtin's prototype also
            // holds that builtin's own token (`builtin_proto_value`,
            // `family_proto_value`, `prim_load`'s `__proto__`), whose read
            // gives its constructor (`Function.prototype`'s is `Function`,
            // E14); on a chain the object's kind says which one it is
            // (`chain_load`). A computed key whose shape excludes
            // `constructor` reads neither.
            if m.key_may_name_str(key, "constructor") {
                let b = m.tok(TokKind::Builtin(BuiltinNs::Object));
                m.add_tok(dst, b);
            }
            m.add_prim(dst, prim::UNDEF);
            if name.is_none() {
                // A computed key reads each of `Object.prototype`'s methods
                // its shape can spell (`t["__define" + s]`), as `family_any`
                // reads them under a key that may name any member.
                if members::object_proto_methods().any(|n| m.key_may_name_str(key, n)) {
                    let f = m.tok(TokKind::Builtin(BuiltinNs::ObjectProtoMethod));
                    m.add_tok(dst, f);
                }
                if m.key_may_name_str(key, "constructor") {
                    let ctor = m.atom("constructor");
                    if !intrinsic_miss(m, ctor, NativeMiss::Load(dst)) {
                        opaque_member(m, dst);
                    }
                }
            }
        }
        // A program object's lookup that reaches `Object.prototype`: a key
        // a store into ⊤ may have written there reads what was stored.
        TokKind::ObjectProto => {
            m.add_prim(dst, prim::UNDEF);
            let Key::Named(a) = key else { unreachable!() };
            object_proto_method_value(m, a, dst);
            if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            }
        }
        TokKind::ModNs(_) | TokKind::Proto(_) => m.add_prim(dst, prim::UNDEF),
        // A key the native prototype does not define: the chain goes on.
        TokKind::NativeProto(..) if native_skips(m, t, key, NativeMiss::Load(dst)) => {}
        // A realm constructor's prototype taken as a value
        // (`realm_proto_value`): what the realm declares on its chain, as an
        // object that declaration made reads it. A declared getter is no
        // shared value: it runs per receiver (`realm_proto_getter`).
        TokKind::NativeProto(..) if super::super::realm_proto_of(m, t).is_some() => {
            let born = super::super::realm_proto_of(m, t).unwrap();
            match key {
                Key::Named(a) if super::super::realm_proto_getter(m, t, a).is_some() => {}
                Key::Named(a) => family_load(m, t, Family::Opaque, Some(born.name), a, dst),
                Key::Any(_) => realm_proto_computed(m, t, born, key, dst),
            }
        }
        // A builtin's prototype object taken as a value (`builtin_proto_tok`):
        // its described members, as a receiver of its family reads them.
        TokKind::NativeProto(_, ns) if ns.and_then(proto_family).is_some() => {
            let (fam, what, _) = ns.and_then(proto_family).unwrap();
            match key {
                Key::Named(a) => family_load(m, t, fam, what, a, dst),
                Key::Any(_) => family_any(m, Some(t), fam, what, key, dst),
            }
        }
        // An intrinsic prototype the realm declares under its exact name
        // (`%AsyncGeneratorFunctionPrototype%`, `%GeneratorPrototype%`),
        // taken as a value: each key reads what that declaration gives it
        // (its `prototype` is `%AsyncGeneratorPrototype%`, an object, never
        // a builtin function). A write onto it stays booked as on any
        // native prototype, so the chains that pass it see it too.
        TokKind::NativeProto(..) if exact_realm_proto(m, t).is_some() => {
            let born = exact_realm_proto(m, t).unwrap();
            match key {
                Key::Named(a) => family_load(m, t, Family::Opaque, Some(born.name), a, dst),
                Key::Any(_) => realm_proto_computed(m, t, born, key, dst),
            }
        }
        // A builtin function value (or a bound function): the members of
        // `Function.prototype`; a computed key may name any of them.
        TokKind::BuiltinFn(_) | TokKind::Bound(_) if matches!(key, Key::Named(_)) => {
            if native_own_load(m, t, t, key, dst) {
                return;
            }
            let Key::Named(a) = key else { unreachable!() };
            family_load(m, t, Family::Function, None, a, dst);
        }
        // A builtin function value under a computed key: its own data
        // (`name`, `length`, what the program stored: `load_from`), or a
        // member of `Function.prototype`'s chain under a name the key may
        // spell.
        TokKind::BuiltinFn(_) | TokKind::Bound(_) => {
            m.add_prim(dst, prim::ALL);
            family_any(m, Some(t), Family::Function, None, key, dst);
            // A node module object its declaration gives as an own member
            // under a name the key may spell (the Module function's static
            // `_cache`: the program's require cache).
            for (k, ns, _) in declared_own_module_members(m, t) {
                if m.key_may_name_str(key, k) {
                    module_object_value(m, ns, dst);
                }
            }
        }
        TokKind::NativeProto(..) => {
            let bf = builtin_fn(m, "native proto / builtin fn computed key");
            m.add_tok(dst, bf);
            m.add_prim(dst, prim::ALL);
            // Rule OPROTO: a prototype the model does not describe answers
            // its own reads (no other token stands for it): any member, and
            // what a write onto a builtin prototype stored under the key.
            match key {
                Key::Named(a) => {
                    if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                        opaque_member(m, dst);
                    }
                }
                Key::Any(_) => any_written(m, dst),
            }
            // A function's `constructor` is the Function constructor (E14);
            // a native prototype's is its native class (the builtin
            // function above).
            if m.key_may_name_str(key, "constructor")
                && !matches!(m.toks[t as usize], TokKind::NativeProto(..))
            {
                let fc = m.tok(TokKind::Builtin(BuiltinNs::Function));
                m.add_tok(dst, fc);
            }
        }
        TokKind::Top => {}
        // A read of `key` off the Proxy itself: its [[Get]] (10.5.8, the
        // `get` trap and the forward), with the Proxy as the receiver.
        TokKind::Proxy(p) => m.proxy_get_into(p, key, NO_NODE, dst),
    }
}
