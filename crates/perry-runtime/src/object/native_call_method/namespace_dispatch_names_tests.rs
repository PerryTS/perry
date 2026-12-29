//! A call of a name that does not read as a member of a module's object, or of
//! an instance its dispatcher answers, throws a TypeError. So every
//! `(module, name)` arm of the dispatch tables must read as a member, or be
//! named in `DISPATCHED_BUT_UNLISTED` (#17631).
use super::*;

/// Names a dispatch table answers that are no members of its module, or members
/// of only some imports of it.
const DISPATCHED_BUT_UNLISTED: &[(&str, &[&str])] = &[
    ("bigint", &["asIntN", "asUintN"]),
    // The refusal of what Perry does not support, called by its own name.
    ("bun", &["unsupported"]),
    (
        "cluster",
        &[
            "addListener",
            "emit",
            "eventNames",
            "getMaxListeners",
            "listenerCount",
            "listeners",
            "off",
            "on",
            "once",
            "prependListener",
            "prependOnceListener",
            "rawListeners",
            "removeAllListeners",
            "removeListener",
            "setMaxListeners",
        ],
    ),
    // Node's internal classes: a hash has them as `constructor`.
    ("crypto", &["#Hash", "#Hmac"]),
    ("fs", &["isDirectory"]),
    ("os", &["eol"]),
    // `send` and `disconnect` exist only in a process with an IPC channel.
    ("process", &["disconnect", "hrtime.bigint", "send"]),
    // The `util.types` predicates, which `util` itself also answers.
    (
        "util",
        &[
            "isAnyArrayBuffer",
            "isArrayBuffer",
            "isArrayBufferView",
            "isFloat32Array",
            "isFloat64Array",
            "isInt16Array",
            "isInt32Array",
            "isInt8Array",
            "isMap",
            "isPromise",
            "isSet",
            "isSharedArrayBuffer",
            "isTypedArray",
            "isUint16Array",
            "isUint32Array",
            "isUint8Array",
            "isUint8ClampedArray",
        ],
    ),
];

const TABLES: &[&str] = &[
    include_str!("../native_module_dispatch/dispatch_a_c.rs"),
    include_str!("../native_module_dispatch/dispatch_d_i.rs"),
    include_str!("../native_module_dispatch/dispatch_m_p.rs"),
    include_str!("../native_module_dispatch/dispatch_q_u.rs"),
    include_str!("../native_module_dispatch/dispatch_util.rs"),
    include_str!("../native_module_dispatch/dispatch_v_z.rs"),
];

/// `"a" | "b"` at the start of `text`, and what follows it.
fn alternatives(text: &str) -> Option<(Vec<&str>, &str)> {
    let mut names = Vec::new();
    let mut rest = text.trim_start();
    loop {
        let (name, after) = rest.strip_prefix('"')?.split_once('"')?;
        names.push(name);
        rest = after.trim_start();
        match rest.strip_prefix('|') {
            Some(next) => rest = next.trim_start(),
            None => return Some((names, rest)),
        }
    }
}

/// Every `("module", "name")` pattern of the tables.
fn dispatched() -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    for table in TABLES {
        for (at, _) in table.match_indices('(') {
            let Some((modules, rest)) = alternatives(&table[at + 1..]) else {
                continue;
            };
            let Some((names, rest)) = rest.strip_prefix(',').and_then(alternatives) else {
                continue;
            };
            if rest.starts_with(')') {
                // `("node:http", "http")` maps a specifier, it calls nothing.
                for module in modules.iter().filter(|m| !m.starts_with("node:")) {
                    out.extend(names.iter().map(|name| (*module, *name)));
                }
            }
        }
    }
    out
}

/// Functions of the `performance` object. It shares a dispatch table with the
/// exports object of `node:perf_hooks`, which has none of them, as in Node.
const PERFORMANCE_ONLY: &[&str] = &[
    "clearMarks",
    "clearMeasures",
    "clearResourceTimings",
    "getEntries",
    "getEntriesByName",
    "getEntriesByType",
    "mark",
    "markResourceTiming",
    "measure",
    "now",
    "setResourceTimingBufferSize",
    "toJSON",
];

fn lacks(module: &str, name: &str) -> bool {
    // SAFETY: the module name outlives the call; the callers hold collection.
    unsafe {
        let namespace =
            crate::object::js_create_native_module_namespace(module.as_ptr(), module.len());
        namespace_lacks_method(namespace, name)
    }
}

#[test]
fn every_dispatched_name_reads_as_a_member_or_is_listed() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::gc::initialize_runtime_fixture();
    crate::object::js_get_global_this();
    crate::object::native_module_registry::js_nm_install_all();
    let pairs = dispatched();
    assert!(pairs.len() > 500, "the tables parse: {}", pairs.len());
    let mut unread = Vec::new();
    for (module, name) in pairs {
        let unlisted = DISPATCHED_BUT_UNLISTED
            .iter()
            .any(|(owner, names)| *owner == module && names.contains(&name));
        if unlisted {
            continue;
        }
        // A default import is an object of its own, dispatched the same way.
        let default = perry_dispatch::cjs_default_namespace_name(module);
        // Node leaves these undefined where the system has no such call.
        let undefined_here = module == "fs"
            && matches!(name, "lchmod" | "lchmodSync")
            && !crate::fs::lchmod_is_callable_on_this_platform()
            || module == "process" && crate::process::is_undefined_posix_identity(name);
        for module in std::iter::once(module).chain(default) {
            let undefined_here = undefined_here
                || (module == "perf_hooks.default" && PERFORMANCE_ONLY.contains(&name));
            if lacks(module, name) != undefined_here {
                unread.push(format!("{module}: {name}"));
            }
        }
    }
    assert!(
        unread.is_empty(),
        "these are undefined here and callable in Node, or the reverse: {unread:?}"
    );
}

#[test]
fn a_name_no_table_has_is_missing_from_a_module_and_a_default_import() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::gc::initialize_runtime_fixture();
    crate::object::js_get_global_this();
    crate::object::native_module_registry::js_nm_install_all();
    for module in ["fs", "path", "path.default", "process"] {
        assert!(lacks(module, "nope"), "{module}.nope");
    }
    assert!(!lacks("fs", "accessSync") && !lacks("path.default", "join"));
}

/// The marker is what asks `namespace_lacks_method`: a plain `undefined` for an
/// unknown name would hide the missing method.
#[test]
fn every_dispatch_table_tells_an_unknown_name_from_a_void_method() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::gc::initialize_runtime_fixture();
    crate::object::js_get_global_this();
    crate::object::native_module_registry::js_nm_install_all();
    let run = |module: &str, name: &str| {
        // SAFETY: the names outlive the call; nothing collects.
        unsafe {
            let object =
                crate::object::js_create_native_module_namespace(module.as_ptr(), module.len());
            let object = crate::value::js_nanbox_get_pointer(object) as *const ObjectHeader;
            crate::object::native_module_dispatch::run_native_module_method(
                object,
                name,
                std::ptr::null(),
                0,
            )
        }
    };
    let mut modules: Vec<_> = dispatched().into_iter().map(|(module, _)| module).collect();
    modules.sort_unstable();
    modules.dedup();
    for module in modules {
        assert_eq!(
            run(module, "nope").to_bits(),
            perry_abi::HANDLE_METHOD_NOT_RUN,
            "{module}.nope"
        );
    }
    let void = run("console", "profile");
    assert_eq!(void.to_bits(), crate::value::TAG_UNDEFINED);
}
