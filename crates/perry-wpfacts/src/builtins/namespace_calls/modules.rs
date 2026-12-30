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
pub(crate) fn declaration_answers_keys(ns: BuiltinNs) -> bool {
    ns != BuiltinNs::Other && members::ns_statics(ns).members.is_none()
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

/// The realm identity of module member `module.method` whose call the
/// solve models by its token: `async_hooks.createHook` and
/// `async_hooks.executionAsyncResource` (`ns_method_inner`)
/// and `module.registerHooks` (`native_call`: the import fallback's
/// specifier becomes any string) and `module.syncBuiltinESMExports`
/// (`esm_exports.rs`). A direct HIR call of it (`import {
/// registerHooks } from "node:module"`) is a call of that token, as a call
/// through the namespace or the default export is.
pub(crate) fn solved_namespace_call(module: &str, method: &str) -> Option<&'static str> {
    let bare = module.strip_prefix("node:").unwrap_or(module);
    let identity = match (bare, method) {
        ("async_hooks", "createHook") => "node:async_hooks.createHook",
        ("async_hooks", "executionAsyncResource") => "node:async_hooks.executionAsyncResource",
        ("module", "registerHooks") => "node:module.registerHooks",
        ("module", "syncBuiltinESMExports") => SYNC_BUILTIN_ESM_EXPORTS,
        _ => return None,
    };
    crate::native_effects::realm()
        .iter()
        .find(|e| e.name == identity)
        .map(|e| e.name)
}

/// What `require(spec)` returns for one value of its specifier (R-SPEC):
/// `spec` a string constant, resolved as the loader resolves it (Node
/// resolves builtins first, then paths), or `None`, a value no constant
/// spells (any string, a token, ⊤), which may name anything. An entry with a
/// known part (`dir + '/' + x`) is such a value too, but it names only the
/// builtin modules it can spell: an absolute path names none, so it does not
/// put every module object into the program (#17772). A literal call
/// is the one-value case; `Cons::RequireSpec` runs it per value that reaches
/// a computed specifier.
pub(crate) fn require_by_spec(m: &mut Model, call: CallId, spec: Option<Atom>) {
    let part = spec.filter(|&a| m.atom_is_mark(a)).map(|a| m.str_set(&[a]));
    let spec = spec.filter(|_| part.is_none());
    let name = spec.map(|a| m.atoms[a as usize].clone());
    // require_thunk resolves a supported builtin before consulting the path
    // registry. The resolver returns its original callable even after the
    // program writes to the namespace's default export.
    let ret = m.calls[call as usize].ret;
    if name
        .as_deref()
        .is_some_and(|s| builtin_resolver_result(m, s, ret))
    {
        return;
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
                region: m.thrown,
            },
        );
        m.add_prim(ret, prim::UNDEF);
        return;
    }
    // The runtime loader never interprets code (`module_require.rs`
    // `require_thunk` / `require_path`): a specifier no compiled path
    // resolves names a builtin module, a `require.cache` record, a
    // registered record (its live exports or a raw publication), an
    // embedded text module, a JSON file, or a `.node` addon; a
    // `require.extensions` handler may run on the record; else it throws.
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
    {
        let reg = m.cjs_union;
        m.cons(reg, Cons::CjsPublish { dst: ret });
    }
    // The loader resolves builtins first: the result is also the builtin
    // module object of each name the value may be, a constant's own or,
    // for a value no constant spells, every one. A member read then
    // resolves per key.
    let names: Vec<&'static str> = match name.as_deref() {
        Some(s) => builtin_module_names_of(s),
        None => builtin_module_names()
            .filter(|n| {
                part.is_none_or(|p| {
                    m.strs_can_spell(p, n) || m.strs_can_spell(p, &format!("node:{n}"))
                })
            })
            .collect(),
    };
    // A constant that names a builtin resolves to it before any path
    // (`supported_require_builtin`).
    let builtin_only = name.is_some() && !names.is_empty();
    let mods = m.node_l("require: builtin module objects");
    for n in names {
        // A specifier no constant spells may also be one whose module the
        // runtime returns as its CommonJS default namespace (`os.default`).
        if name.is_none()
            && let Some(t) = cjs_default_module_tok(m, n)
        {
            m.add_tok(mods, t);
        }
        if builtin_resolver_result(m, n, mods) {
            continue;
        }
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
    let (cache, _) = require_parts(m);
    let fa = m.field_any(cache);
    let reg = m.cjs_union;
    m.edge(reg, fa);
    let Some(a0) = m.calls[call as usize].arg(0).copied() else {
        return;
    };
    if builtin_only {
        return;
    }
    // What `require_path` returns besides a registered record, each as
    // the runtime makes it:
    let loaded = m.node_l("require: loaded by path");
    // - a record the program's `require.cache` holds (`cached_record`):
    //   its `exports`, as the program stored it. Every computed require
    //   reads the same cache under any key: one program node
    //   (`cjs_cached`), not a copy per call.
    let (cached, cached_exports, handlers) = cjs_cached(m);
    m.cons(
        a0,
        Cons::TopIfAny {
            dst: ret,
            from: cached_exports,
            reason: None,
        },
    );
    let cache_node = m.cjs_cache;
    // - an embedded text module (`embedded::lookup_text_module`): its text;
    // - a `.json` file (`js_require_json_disk`): a parse of its text
    //   (ECMA-262 25.5.1 ParseJSON: objects, arrays, strings, numbers,
    //   booleans, null);
    let made = m.node_l("require: a value the runtime loads and caches");
    let (j, ja) = json_value(m, call, false, false);
    m.add_tok(made, j);
    m.add_tok(made, ja);
    m.add_prim(made, prim::JSON | prim::STR);
    m.edge(made, loaded);
    // - a `.node` addon (`node_api_host::hooks::load_addon`), only where
    //   perry installed the Node-API host, for a program with an approved
    //   addon (`Model::node_addons`). Rule R-ADDON-EXPORTS: its exports are
    //   values foreign code made, ⊤, as the exports of a native library
    //   without a manifest (`gen/import_values.rs`), and a call of ⊤ is a
    //   foreign call from now on (`native_value_escapes` replays the calls
    //   that already ran): the addon writes what it is handed (the
    //   arguments, `this`, what they reach, what a callback returns), as
    //   `napi_set_property`, `napi_define_properties` and
    //   `napi_call_function` do. PREMISE (owner 2026-11-29): like a missing
    //   import, it writes no intrinsic and nothing on the global object it
    //   was not handed.
    if m.node_addons {
        m.native_value_escapes();
        let exports = m.top_val("exports of a native addon");
        m.edge(exports, made);
    }
    // `cache_exports`: such a value the runtime caches in the program's
    // `require.cache` under the file name, in a fresh record `{ id,
    // filename, exports, loaded: true, children: [] }`.
    let fresh = fresh_cache_record(m, made);
    let fresh_n = m.node_l("require: a record the runtime caches");
    m.add_tok(fresh_n, fresh);
    let site = m.anon_store_site();
    // Rule CJS-FRESH-KEY: the names `require_path` never caches that record
    // under, read from the program text before any body is walked
    // (`cjs_fresh_key`): a static edge's read of its own slot
    // (`__perry_require_static_N`) does not see the record.
    let never = m.cjs_compiled.clone();
    let fresh_key = Key::Any(m.except_shape(never));
    m.cons(
        cache_node,
        Cons::Store {
            key: fresh_key,
            src: fresh_n,
            site,
            region: m.thrown,
        },
    );
    // `link_parent` links the record it returns the exports of: a cached
    // one, a registered one or the fresh one (`builtins::cjs_linked`; the
    // cached and registered ones are linked once, in `cjs_cached`).
    let linked = cjs_linked(m);
    m.edge(fresh_n, linked);
    m.cons(
        a0,
        Cons::TopIfAny {
            dst: ret,
            from: loaded,
            reason: None,
        },
    );
    // `run_custom_extension`: the program's `require.extensions` handler
    // for the file's extension is called with the record and the file
    // name (a call of whatever function the program stored there). The
    // handlers are the program node of `cjs_cached`; the record is a cached
    // one: the cache's any-key read holds the registered records (stored
    // under any key above) and every fresh record (stored under any key).
    let record = cached;
    let file = m.node_l("require: resolved file name");
    m.add_prim(file, prim::STR);
    let site = m.calls.len() as CallId;
    let region = m.calls[call as usize].region;
    let _ = m.chain_call(
        call,
        0,
        handlers,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args: vec![record, file],
            spread: vec![],
            ret: crate::model::NO_NODE,
            site,
            region,
            fwd_of: None,
            own_to: None,
        },
        |m, tg, c2| m.cons(tg, Cons::Call { call: c2 }),
    );
}

/// What every computed `require` reads of the program's loader state, once
/// per model: the program's `require.cache` under any key (the records
/// `cached_record` may return: the registered ones and every record the
/// runtime caches), those records' `exports`, and the program's
/// `require.extensions` handlers (`run_custom_extension`). The runtime reads
/// one cache and one extensions object for every call, so these are the
/// same sets at every call: one node each, not a copy per call. The cached
/// and registered records are what `link_parent` links (`cjs_linked`).
fn cjs_cached(m: &mut Model) -> (NodeId, NodeId, NodeId) {
    if let Some(p) = m.cjs_cached {
        return p;
    }
    let cached = m.node_l("require: require.cache value");
    let exports = m.node_l("require: require.cache value's exports");
    let handlers = m.node_l("require: require.extensions handler");
    m.cjs_cached = Some((cached, exports, handlers));
    let cache_node = m.cjs_cache;
    m.cons(
        cache_node,
        Cons::Load {
            key: Key::Any(0),
            dst: cached,
            region: m.thrown,
        },
    );
    let ea = m.atom("exports");
    m.cons(
        cached,
        Cons::Load {
            key: Key::Named(ea),
            dst: exports,
            region: m.thrown,
        },
    );
    let ext = m.cjs_ext;
    m.cons(
        ext,
        Cons::Load {
            key: Key::Any(0),
            dst: handlers,
            region: m.thrown,
        },
    );
    let linked = cjs_linked(m);
    m.edge(cached, linked);
    let reg = m.cjs_union;
    m.edge(reg, linked);
    (cached, exports, handlers)
}

/// The no-match fallback of an async `import(spec)` for one value of the
/// specifier (`spec`: a constant; `None`: a value no constant spells), as
/// perry-runtime `dynamic_import_fallback_promise` resolves it. It never
/// loads a compiled module, a CommonJS record or an addon, and never runs
/// program code (owner 2026-11-29: a missing import runs no unknown code):
/// - an import attribute `type` of `json`, `toml`, `text` or `file`
///   (`loaders`: the site passes options) on an absolute path or `file:`
///   URL (`data_import::load`): a fresh null-prototype namespace whose
///   `default` is the file's text, its path, or a parse of it (TOML is
///   converted through JSON: objects, arrays, strings, numbers, booleans,
///   null);
/// - a builtin specifier (`supported_require_builtin`): the builtin module
///   object `require` returns for it;
/// - with the interpreter linked, a `data:text/javascript,export const N =
///   expr` URL (`dynamic_import_javascript_data_url`): a fresh
///   null-prototype namespace whose `N` holds what the interpreter
///   evaluates, as an indirect eval does;
/// - else a promise rejected with a realm `Error` (the caller's reason).
///   The value is the promise's result (`calls[call].ret`).
pub(crate) fn import_by_spec(m: &mut Model, call: CallId, spec: Option<Atom>, loaders: bool) {
    let name = spec.map(|a| m.atoms[a as usize].clone());
    let ret = m.calls[call as usize].ret;
    let s = name.as_deref();
    if loaders && s.is_none_or(|s| s.starts_with("file://") || s.starts_with('/')) {
        let v = m.node_l("import: a value an import attribute loader makes");
        let (j, ja) = json_value(m, call, false, false);
        m.add_tok(v, j);
        m.add_tok(v, ja);
        m.add_prim(v, prim::JSON | prim::STR);
        let ns = null_proto_namespace(m, call);
        let a = m.atom("default");
        let f = m.field(ns, a);
        m.edge(v, f);
        m.add_tok(ret, ns);
    }
    let names: Vec<&'static str> = match s {
        Some(s) => builtin_module_names_of(s),
        None => builtin_module_names().collect(),
    };
    for n in names {
        // `import()` resolves a builtin with `require_builtin_value`, as
        // `require` does.
        if s.is_none()
            && let Some(t) = cjs_default_module_tok(m, n)
        {
            m.add_tok(ret, t);
        }
        if let Some(t) = builtin_module_tok(m, n) {
            m.add_tok(ret, t);
        }
    }
    if m.interp_linked {
        let key = match s {
            None => Some(None),
            Some(s) => data_url_export_name(s).map(Some),
        };
        if let Some(key) = key {
            set_dyn_eval(m, "E14 data: URL import");
            let ns = null_proto_namespace(m, call);
            let f = match key {
                Some(k) => {
                    let a = m.atom(&k);
                    m.field(ns, a)
                }
                None => m.field_any(ns),
            };
            let v = m.top_val("value interpreted code evaluates (data: URL import)");
            m.edge(v, f);
            m.add_tok(ret, ns);
        }
    }
}

/// The export name of a `data:text/javascript,export const N = expr` URL,
/// as `dynamic_import_javascript_data_url` decodes it; `None`: the runtime
/// loads nothing for it.
fn data_url_export_name(spec: &str) -> Option<String> {
    let encoded = spec.strip_prefix("data:text/javascript,")?;
    let bytes = encoded.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            decoded.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    let source = std::str::from_utf8(&decoded).ok()?.trim();
    let (name, _) = source.strip_prefix("export const ")?.split_once('=')?;
    let name = name.trim();
    let ok = !name.is_empty()
        && name.chars().enumerate().all(|(i, ch)| {
            ch == '_'
                || ch == '$'
                || (i == 0 && ch.is_ascii_alphabetic())
                || (i > 0 && ch.is_ascii_alphanumeric())
        });
    ok.then(|| name.to_string())
}

/// A namespace object the import fallback makes at the `import()` site
/// (`js_object_alloc_null_proto`: an ordinary object whose chain ends at
/// itself, one own key): the site's `nullrecord`, as a realm record born
/// with a null prototype is (`effects.rs`). Its `then` is absent, so the
/// promise fulfils with it (27.2.1.3.2).
fn null_proto_namespace(m: &mut Model, call: CallId) -> Tok {
    crate::builtins::call_effects::site_births::site_tmpl(m, call, "nullrecord")
}

/// The record `module_require.rs` `cache_exports` makes for a value
/// `exports` holds (one per model): `id` and `filename` the file name,
/// `exports` the value, `loaded` true, `children` a fresh Array.
///
/// Rule CJS-FRESH-ONE: the runtime makes this record at one site
/// (`module_require.rs` `cache_exports`), so the model has one token for
/// it: the first computed require births it, every later one adds its value
/// to the token's `exports`. Every read of such a record goes through the
/// program's cache (any key), `link_parent`'s linked records or a parent's
/// `children`, which hold all of them together: a token per call would
/// carry the same layout and no information.
fn fresh_cache_record(m: &mut Model, exports: NodeId) -> Tok {
    let ea = m.atom("exports");
    if let Some(t) = m.cjs_fresh {
        let f = m.field(t, ea);
        m.edge(exports, f);
        return t;
    }
    let t = crate::builtins::native_protocol::anon_tmpl(m, "CjsRecord");
    m.cjs_fresh = Some(t);
    for k in ["id", "filename"] {
        let a = m.atom(k);
        let f = m.field(t, a);
        m.add_prim(f, prim::STR);
    }
    let f = m.field(t, ea);
    m.edge(exports, f);
    let a = m.atom("loaded");
    let f = m.field(t, a);
    m.add_prim(f, prim::BOOL);
    let kids = crate::builtins::native_protocol::anon_arr_tmpl(m, "CjsChildren");
    let a = m.atom("children");
    let f = m.field(t, a);
    m.add_tok(f, kids);
    t
}
