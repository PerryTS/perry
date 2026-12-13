//! Builtin namespaces by name: the NativeError and typed-array
//! constructor lists, namespace parents and the Node module lookup.

use super::*;

/// The NativeError constructors (ECMA-262 20.5.5.1-6), each its own
/// namespace ([`BuiltinNs::NativeError`]).
pub(crate) const NATIVE_ERRORS: [&str; 6] = [
    "EvalError",
    "RangeError",
    "ReferenceError",
    "SyntaxError",
    "TypeError",
    "URIError",
];

/// The concrete typed-array constructors (ECMA-262 23.2.7 Table 71, with
/// `Float16Array`), each its own namespace ([`BuiltinNs::TypedArrayKind`]).
pub(crate) const TYPED_ARRAYS: [&str; 12] = [
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "BigInt64Array",
    "BigUint64Array",
];

/// The builtin constructor that is `ns`'s [[Prototype]] (`Error` for
/// `TypeError`), as its statics describe it.
pub(crate) fn ns_parent(ns: BuiltinNs) -> Option<BuiltinNs> {
    match members::ns_statics(ns).prototype {
        members::NsProto::Constructor(parent) => Some(parent),
        _ => None,
    }
}

/// Global names the `GlobalGet(0)` sentinel resolves to.
pub(crate) fn ns_by_name(name: &str) -> Option<BuiltinNs> {
    Some(match name {
        "Object" => BuiltinNs::Object,
        "Reflect" => BuiltinNs::Reflect,
        "Array" => BuiltinNs::Array,
        "JSON" => BuiltinNs::Json,
        "Math" => BuiltinNs::Math,
        "Promise" => BuiltinNs::Promise,
        "console" => BuiltinNs::Console,
        "%Global%" | "globalThis" | "global" | "window" | "self" => BuiltinNs::GlobalThis,
        "process" => BuiltinNs::Process,
        "Error" => BuiltinNs::Error,
        _ if NATIVE_ERRORS.contains(&name) => {
            BuiltinNs::NativeError(NATIVE_ERRORS.into_iter().find(|n| *n == name)?)
        }
        "AggregateError" => BuiltinNs::AggregateError,
        "Date" => BuiltinNs::Date,
        "RegExp" => BuiltinNs::RegExp,
        "%TypedArray%" => BuiltinNs::TypedArray,
        _ if TYPED_ARRAYS.contains(&name) => {
            BuiltinNs::TypedArrayKind(TYPED_ARRAYS.into_iter().find(|n| *n == name)?)
        }
        "DataView" => BuiltinNs::DataView,
        "ArrayBuffer" => BuiltinNs::ArrayBuffer,
        "SharedArrayBuffer" => BuiltinNs::SharedArrayBuffer,
        "Symbol" => BuiltinNs::Symbol,
        "Number" => BuiltinNs::Number,
        "BigInt" => BuiltinNs::BigInt,
        "String" => BuiltinNs::String,
        "Boolean" => BuiltinNs::Boolean,
        "Function" => BuiltinNs::Function,
        "Map" => BuiltinNs::Map,
        "Set" => BuiltinNs::Set,
        "WeakMap" => BuiltinNs::WeakMap,
        "WeakSet" => BuiltinNs::WeakSet,
        "Iterator" => BuiltinNs::Iterator,
        _ => return node_module(name),
    })
}

/// The host object the realm declares as `name`: a realm namespace, a node
/// module object (`node:fs`) or a global host object (`Intl`,
/// `performance`). Its token is `BuiltinNs::Module(name)`; its keys read
/// what its declaration (and its chain's, flattened into the realm rows)
/// names. An object a declared object holds (`process.stdin`) is not a
/// global name: only a node module or an undotted global host object is.
pub(super) fn node_module(name: &str) -> Option<BuiltinNs> {
    if name == "process" {
        return Some(BuiltinNs::Process);
    }
    if !name.starts_with("node:") && name.contains('.') {
        return None;
    }
    crate::native_effects::realm()
        .iter()
        .find(|e| e.name == name && e.kind == perry_hir::realm_manifest::RealmKind::Namespace)
        .map(|e| BuiltinNs::Module(e.name))
}

/// The node module object `require(m)` or a namespace import of `m` names,
/// when the realm declares it (`fs` and `node:fs` alike). `process` is the
/// global process object (node: `require("process") === globalThis.process`,
/// and the export cell `k` of `node:process` holds `process[k]`): every form
/// that names the module (`require`, a namespace, default or named import)
/// reads the members that one object declares.
pub(crate) fn node_module_ns(m: &str) -> Option<BuiltinNs> {
    let bare = m.strip_prefix("node:").unwrap_or(m);
    if bare == "process" {
        return Some(BuiltinNs::Process);
    }
    node_module(&format!("node:{bare}"))
}

/// The builtin module object `require(name)` returns (`node_module_ns`).
pub(crate) fn builtin_module_tok(m: &mut Model, name: &str) -> Option<Tok> {
    let ns = node_module_ns(name)?;
    Some(m.tok(TokKind::Builtin(ns)))
}

/// Every builtin module `require` / `import()` can return, one spelling
/// each: the entries of the runtime's builtin inventory
/// (`MODULE_BUILTIN_MODULES` plus Perry's scheme-only extensions) that its
/// resolver `supported_builtin_module_name` accepts, the one function
/// `require`, `createRequire`, `import()` and `process.getBuiltinModule`
/// resolve a builtin specifier with. Any other specifier resolves as a path
/// or throws, so a realm namespace no accepted spelling names (a member
/// such as `node:crypto.webcrypto`, a global such as `Temporal`, an
/// `_`-internal) is never a module object.
pub(super) fn builtin_module_names() -> impl Iterator<Item = &'static str> {
    perry_realm_table::MODULE_BUILTIN_MODULES
        .iter()
        .chain(perry_realm_table::PERRY_BUILTIN_MODULE_EXTENSIONS)
        .copied()
        .filter(|s| perry_realm_table::supported_builtin_module_name(s).is_some())
}

/// The builtin modules a constant specifier resolves to: the inventory
/// spelling of the module the runtime resolver accepts `spec` as (`fs`,
/// `node:fs`), none when it accepts no builtin (`crypto.constants`, the
/// bare `sqlite`): those resolve as paths.
pub(super) fn builtin_module_names_of(spec: &str) -> Vec<&'static str> {
    let Some(name) = perry_realm_table::supported_builtin_module_name(spec) else {
        return Vec::new();
    };
    builtin_module_names()
        .filter(|n| perry_realm_table::supported_builtin_module_name(n) == Some(name))
        .collect()
}

/// `spec` names the builtin `name` (`fs`, `node:fs`).
pub(super) fn same_builtin(name: &str, spec: &str) -> bool {
    name.strip_prefix("node:").unwrap_or(name) == spec.strip_prefix("node:").unwrap_or(spec)
}

/// Does the realm declare `key` as an own member of the `node:vm` module
/// object (`Script`, `runInNewContext`, ...)?
pub(super) fn vm_member(m: &Model, key: &str) -> bool {
    m.declarations
        .named("node:vm", m)
        .and_then(|h| m.declarations.property(h, key, m))
        .is_some()
}
