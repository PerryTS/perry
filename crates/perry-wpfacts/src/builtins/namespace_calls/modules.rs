//! Module calls: require, solved calls through a module object, and the
//! Worker global.

use crate::builtins::*;

/// A host object no namespace model describes (`ns_statics` lists no
/// members: the global object, `process`, `require`, a realm host namespace
/// or node module object such as `Atomics`, `Intl`, `node:fs`; not `Other`,
/// the HIR global sentinel): in whole-program mode the realm declaration
/// answers [[Get]] of every key on it, a well-known symbol key included
/// (`loads::tok_load`, REALMVAL: a key it lacks reads `undefined`, or what
/// a write stored).
pub(crate) fn declaration_answers_keys(m: &Model, ns: BuiltinNs) -> bool {
    !m.unit_mode && ns != BuiltinNs::Other && members::ns_statics(ns).members.is_none()
}

/// A call of the Worker global's own native `n` (`%WorkerGlobal%.<n>`,
/// perry-stdlib worker_threads/worker_surface.rs; S8 binds a bare call in a
/// module a Worker may run to it, `loads::worker_global_member`). Each
/// ignores `this`:
/// - `postMessage(v, transfer)` is Worker.postMessage's structured clone
///   (`js_worker_threads_post_message`): its model (`worker_post_message`).
/// - `removeEventListener(type, cb)` compares `cb` with the parent port's
///   listeners (message_port.rs `remove_event_listener`; a string `type`
///   only, no conversion): calls nothing, `undefined`.
/// - `close()` sets the thread's close flag: calls nothing, `undefined`.
/// - `addEventListener(type, cb)` registers `cb` on the parent port, which
///   calls it with a message event of what the parent posts: the
///   worker-side message input, which no model describes (as a handler
///   stored under `onmessage`, `members::global_runtime_reads`): `cb` is
///   handed to code the model does not see.
pub(crate) fn worker_global_call(m: &mut Model, n: &str, call: CallId) {
    match n {
        "postMessage" => collections::worker_post_message(m, call),
        "removeEventListener" | "close" => ret_prim(m, call, prim::UNDEF),
        "addEventListener" => unknown_method_at(
            m,
            call,
            "argument of Worker global addEventListener (worker-side message input)",
            None,
            Recv::Ignored,
        ),
        _ => unreachable!("REALMVAL: Worker global native {n} has no model"),
    }
}

/// The realm identity of module member `module.method` (`async_hooks`,
/// `createHook`) whose call `ns_method_inner` models by name in the solve:
/// a direct HIR call of it is a call of that token.
pub(crate) fn solved_namespace_call(module: &str, method: &str) -> Option<&'static str> {
    let bare = module.strip_prefix("node:").unwrap_or(module);
    if (bare, method) != ("async_hooks", "createHook") {
        return None;
    }
    crate::native_effects::realm()
        .iter()
        .find(|e| e.name == "node:async_hooks.createHook")
        .map(|e| e.name)
}

/// What `require(spec)` returns for one value of its specifier (R-SPEC):
/// `spec` a string constant, resolved as the loader resolves it (Node
/// resolves builtins first, then paths), or `None`, a value no constant
/// spells (any string, a token, ⊤), which may name anything. A literal call
/// is the one-value case; `Cons::RequireSpec` runs it per value that reaches
/// a computed specifier.
pub(crate) fn require_by_spec(m: &mut Model, call: CallId, spec: Option<Atom>) {
    let name = spec.map(|a| m.atoms[a as usize].clone());
    // `require('module')` is the node:module namespace, which hands out
    // `Module._cache`: the cache reaches code nothing models. A value no
    // constant spells may name it too.
    if name
        .as_deref()
        .is_none_or(|s| matches!(s, "module" | "node:module"))
    {
        let r = m.reason("node:module namespace hands out Module._cache");
        let cache = m.cjs_cache;
        m.sink_node(cache, r);
    }
    // A compiled module named by a constant path: its exports (the
    // registry record's `exports`, as `require.cache[path]` holds).
    let rec = spec.and_then(|a| m.cjs_paths.get(&a)).copied();
    if m.explain && rec.is_none() {
        let known: Vec<String> = m
            .cjs_paths
            .keys()
            .map(|a| m.atoms[*a as usize].clone())
            .collect();
        eprintln!("perry: wpfacts explain: require call spec {name:?} not in {known:?}");
    }
    if let Some(rec) = rec {
        let ret = m.calls[call as usize].ret;
        let ea = m.atom("exports");
        // As requirePathModule: the named path, or a record the
        // runtime published under a path it computed.
        let unknown = m.cjs_unknown;
        // The path node holds what `require` returns.
        m.edge(rec, ret);
        m.cons(
            unknown,
            Cons::Load {
                key: Key::Named(ea),
                dst: ret,
            },
        );
        m.add_prim(ret, prim::UNDEF);
        return;
    }
    // The runtime loader never interprets code: a specifier no compiled
    // path resolves names a registered record (its live exports or a raw
    // publication), a native module namespace, a manifest addon or parsed
    // JSON. Only the last three are opaque.
    // All of it only once a specifier reaches the call: a shared loader
    // body no computed specifier reaches yields nothing.
    implicit_args(m, call, "require specifier", Protocol::ToPrimitive);
    let ret = m.calls[call as usize].ret;
    // Besides the opaque ⊤, the result is a registered record's exports, as
    // `requirePathModule` reads them: a ⊤ callee runs only what escaped, and
    // registering a module's exports does not escape them. A relative
    // literal (`createRequire(import.meta.url)("./l.cjs")`) names no
    // registered path either. Per unit the registry is another unit's
    // value, ⊤, as in `requirePathModule`.
    if !m.unit_mode {
        let reg = m.cjs_union;
        m.cons(reg, Cons::CjsPublish { dst: ret });
    }
    // The loader resolves builtins first: the result is also the builtin
    // module object of each name the value may be, a constant's own or,
    // for a value no constant spells, every one. A member read then
    // resolves per key.
    let names: Vec<&'static str> = match name.as_deref() {
        Some(s) => builtin_module_names()
            .filter(|n| same_builtin(n, s))
            .collect(),
        None => builtin_module_names().collect(),
    };
    let mods = m.node_l("require: builtin module objects");
    for n in names {
        if let Some(t) = builtin_module_tok(m, n) {
            m.add_tok(mods, t);
        }
    }
    if let Some(a0) = m.calls[call as usize].arg(0).copied() {
        m.cons(
            a0,
            Cons::TopIfAny {
                dst: ret,
                from: mods,
                reason: None,
            },
        );
    }
    // It caches the registry records it loads.
    let r = m.reason("module loaded by a computed specifier");
    let (cache, _) = require_parts(m);
    let fa = m.field_any(cache);
    let reg = m.cjs_union;
    m.edge(reg, fa);
    if let Some(a0) = m.calls[call as usize].arg(0).copied() {
        m.cons(
            a0,
            Cons::TopIfAny {
                dst: ret,
                from: ret,
                reason: Some(r),
            },
        );
    }
}
