//! Whole-program proof that a program can never schedule asynchronous work
//! (binary size).
//!
//! The entry module's `main` normally ends in the event loop: microtask
//! drains, timer phases, the stdlib pump, `beforeExit`, the park in
//! `js_wait_for_event`. Those calls are the only references to the microtask
//! runner and its satellites (~160 KB in every binary), so a program that
//! provably has nothing to run after its top level can end with the exit
//! sequence alone.
//!
//! The proof is an ALLOWLIST, never a denylist: every construct in every
//! module must be one this file knows to be synchronous, and every global
//! read by name must be a known-synchronous global. A construct this file has
//! never heard of — including every HIR variant added after it was written —
//! keeps the event loop. Getting it wrong in that direction costs bytes;
//! getting it wrong in the other would exit before callbacks ran, so every
//! doubt resolves to "keep the loop".
//!
//! The check reads the HIR's `Debug` rendering: string literals are pulled
//! out first (their contents are data, not constructs), then every remaining
//! capitalised identifier — a variant or struct name — must be allowlisted.
//!
//! One literal names a construct instead of data: the class of a
//! `New { class_name }`. An unresolved name there is a GLOBAL constructor
//! (`new Promise(executor)`, `new MessageChannel()`), read by name without a
//! `GlobalGet`, so it has to be a class the module declares or imports, or a
//! built-in constructor this file knows to be synchronous.

use std::collections::BTreeSet;

use super::CompilationContext;

/// HIR variant / struct / type names that can only run synchronous code.
///
/// Deliberately absent: `Await`, anything `Async*`, promises, timers,
/// `QueueMicrotask`, `Process{NextTick,On,Once,EmitWarning,Stdin*,Stdout*,
/// Stderr*}`, `FinalizationRegistry*`, `WebAssembly*`, `WebCrypto*`, `Fetch*`,
/// `Net*`, `ChildProcess*`, `Worker*`, `DynamicImport`, `Js*` (V8 interop),
/// `NativeModuleRef`, `WithGet`/`WithSet`, `GetAsyncIterator`,
/// `ForAwaitToArray`.
const SYNC_NAMES: &[&str] = &[
    // structure
    "Module",
    "Function",
    "Class",
    "ClassField",
    // Original class/export binding names are metadata only; the executable
    // imports, class bodies and expressions are still checked below.
    "ClassFamilySyntax",
    // Field origins are metadata. Initializers, computed keys, decorators
    // and constructor bodies remain in the Debug walk below.
    "Definition",
    "ConstructorStore",
    "Declared",
    "ClassMethod",
    "ClassAccessor",
    "ClassStaticBlock",
    "Param",
    "Some",
    "None",
    "Ok",
    "Err",
    "Box",
    "Vec",
    "CatchClause",
    "SwitchCase",
    "PropertyInfo",
    "Named",
    "ObjectType",
    "Generic",
    "Any",
    "Unknown",
    "Never",
    "Void",
    "Null",
    "Undefined",
    "Number",
    "String",
    "Boolean",
    "Bool",
    "Array",
    "Tuple",
    "Union",
    "Object",
    "Integer",
    "BigInt",
    "Symbol",
    "Float",
    "Int32",
    "Double",
    "Literal",
    "Import",
    "ImportSpecifier",
    "Export",
    "ExportSpecifier",
    "ModuleKind",
    "NativeCompiled",
    "Default",
    "Local",
    "Global",
    "Getter",
    "Setter",
    "Method",
    "Constructor",
    "Static",
    "Instance",
    "Private",
    "Public",
    "Protected",
    "Readonly",
    "Optional",
    "Required",
    "Rest",
    "Spread",
    "Eager",
    "FunctionSourceMetadata",
    "LocalSourceSpan",
    "Interface",
    "TypeAlias",
    "Enum",
    "EnumValue",
    "TypeParam",
    "TypeVar",
    "StringLiteral",
    "InterfaceProperty",
    "InterfaceMethod",
    // operator kinds (Binary / Compare / Unary / Logical / Update)
    "Add",
    "Sub",
    "Mul",
    "Div",
    "Mod",
    "Pow",
    "BitAnd",
    "BitOr",
    "BitXor",
    "Shl",
    "Shr",
    "UShr",
    "Eq",
    "Ne",
    "LooseEq",
    "LooseNe",
    "Lt",
    "Le",
    "Gt",
    "Ge",
    "Neg",
    "Not",
    "BitNot",
    "Pos",
    "And",
    "Or",
    "Coalesce",
    "Increment",
    "Decrement",
    // statements
    "Let",
    "Expr",
    "Return",
    "If",
    "While",
    "DoWhile",
    "For",
    "Labeled",
    "Break",
    "Continue",
    "LabeledBreak",
    "LabeledContinue",
    "Throw",
    "Try",
    "Switch",
    "PreallocateBoxes",
    "PreallocateTdzBoxes",
    "ReleaseBoxes",
    // core expressions
    "LocalGet",
    "LocalSet",
    "GlobalGet",
    "GlobalSet",
    "PropertyGet",
    "PropertySet",
    "PropertyUpdate",
    "IndexGet",
    "IndexSet",
    "IndexUpdate",
    "Binary",
    "Unary",
    "Compare",
    "Logical",
    "Conditional",
    "Call",
    "New",
    "Closure",
    "FuncRef",
    "ClassRef",
    "This",
    "SuperCall",
    "SuperMethodCall",
    "SuperPropertyGet",
    "Template",
    "TypeOf",
    "InstanceOf",
    "In",
    "Update",
    "Sequence",
    "ScopedTemp",
    "Assign",
    "Delete",
    "Void",
    "StringCoerce",
    "TemplateStringCoerce",
    // `NumberLit(NaN)` and `NumberLit(inf)`: the first is spelled as a name.
    "NaN",
    "NumberCoerce",
    "BooleanCoerce",
    "ObjectLiteral",
    "ArrayLiteral",
    "GetIterator",
    "ForOfToArray",
    "ForInKeys",
    "TaggedTemplateStrings",
    "Yield",
    "LinkGeneratorPrototype",
    "EnumMember",
    "StaticFieldGet",
    "StaticFieldSet",
    "StaticMethodCall",
    "PrivateBrandCheck",
    "PrivateGuard",
    "PutValueSet",
    "ModuleTopThis",
    "ImportMetaUrl",
    "WtfString",
    "I18nString",
    "RegisterClassParentDynamic",
    "RegisterClassCaptures",
    "RefreshClassExprCaptures",
    "RegisterClassStaticSymbol",
    "RegisterClassComputedMethod",
    "RegisterClassComputedAccessor",
    "RegisterPrototypeMethod",
    "RegisterFunctionPrototypeMethod",
    "GetFunctionPrototypeMethod",
    "ExternFuncRef",
    "NativeMethodCall",
    "ParseInt",
    "ParseFloat",
    "IsNaN",
    "IsFinite",
    "EncodeURI",
    "DecodeURI",
    "EncodeURIComponent",
    "DecodeURIComponent",
    "Atob",
    "Btoa",
    "BoxedPrimitiveNew",
    "ErrorNew",
    "TypeErrorNew",
    "RangeErrorNew",
    "ReferenceErrorNew",
    "SyntaxErrorNew",
    "AggregateErrorNew",
    "EnvGet",
    "EnvGetDynamic",
    "ProcessEnv",
    "ProcessArgv",
    "ProcessExit",
    "ProcessPid",
    "ProcessPpid",
    "ProcessVersion",
    "ProcessVersions",
    "ProcessCwd",
    "ProcessUptime",
    "ProcessHrtime",
    "ProcessHrtimeBigint",
    "ProcessMemoryUsage",
    "PerformanceNow",
];

/// Name prefixes of HIR families whose members are all synchronous
/// (built-in object methods lowered to dedicated variants).
const SYNC_PREFIXES: &[&str] = &[
    "Array",
    "String",
    "Str",
    "Math",
    "Json",
    "Number",
    "Date",
    "Map",
    "Set",
    "Object",
    "Error",
    "BigInt",
    "Symbol",
    "Regex",
    "RegExp",
    "Iterator",
    "Weak",
    "Os",
    "Path",
    "Uint8Array",
    "TypedArray",
    "Buffer",
    "TextEncoder",
    "TextDecoder",
    "Url",
    "Proxy",
    "Reflect",
    "Crypto",
];

/// Substrings that disqualify a name even when a prefix above matches
/// (`SetTimeout`, `ArrayFromAsync`, `CryptoSubtle…`, `MapAsync…`).
const ASYNC_MARKERS: &[&str] = &[
    "Async",
    "Await",
    "Promise",
    "Timeout",
    "Interval",
    "Immediate",
    "Microtask",
    "Tick",
    "Fetch",
    "Worker",
    "Stream",
    "Socket",
    "Server",
    "Subtle",
    "Watch",
    "Signal",
    "Abort",
    "Listener",
    "Callback",
    "Spawn",
    "Fork",
    "Exec",
    "Finalization",
    "WebCrypto",
    "WebAssembly",
];

/// Globals that may be read by name (`GlobalGet` receivers collapse to a
/// sentinel, so the property name is all the HIR keeps).
const SYNC_GLOBAL_PROPS: &[&str] = &[
    "log",
    "error",
    "warn",
    "info",
    "debug",
    "trace",
    "table",
    "dir",
    "assert",
    "count",
    "countReset",
    "group",
    "groupCollapsed",
    "groupEnd",
    "Math",
    "JSON",
    "Number",
    "String",
    "Boolean",
    "Array",
    "Object",
    "Symbol",
    "BigInt",
    "Map",
    "Set",
    "WeakMap",
    "WeakSet",
    "Date",
    "RegExp",
    "Error",
    "TypeError",
    "RangeError",
    "ReferenceError",
    "SyntaxError",
    "EvalError",
    "URIError",
    "AggregateError",
    "parseInt",
    "parseFloat",
    "isNaN",
    "isFinite",
    "Infinity",
    "NaN",
    "undefined",
    "encodeURIComponent",
    "decodeURIComponent",
    "encodeURI",
    "decodeURI",
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float32Array",
    "Float64Array",
    "BigInt64Array",
    "BigUint64Array",
    "ArrayBuffer",
    "DataView",
];

/// Built-in constructors `New { class_name }` may name beyond the globals
/// above: constructing one schedules nothing and hands out no promise. Most
/// built-ins have their own variant (`UrlNew`, `ProxyNew`, `TypedArrayNew`,
/// ...) or construct through `NewDynamic` over a `GlobalGet`; only a name
/// that really reaches `New` belongs here.
///
/// Deliberately absent: `Promise`, `MessageChannel`, `BroadcastChannel`,
/// `Worker`, `WebSocket`, `EventSource`, the stream and fetch classes,
/// `AbortController`, and every name nobody has vouched for.
const SYNC_CONSTRUCTORS: &[&str] = &["SharedArrayBuffer"];

/// Runtime externs the HIR names directly that are synchronous.
const SYNC_EXTERNS: &[&str] = &[
    "js_for_of_next",
    // This wraps the original visible Get(exec)/call, preserving all its
    // operands and user bodies in the census. It adds no scheduling of its
    // own; any override/coercion that can queue work still fails this proof.
    "js_regexp_exec_projected",
    "js_process_exit_code_get",
    "js_process_exit_code_set",
];

/// `NativeMethodCall` modules whose methods are all synchronous.
const SYNC_NATIVE_METHOD_MODULES: &[&str] = &[
    "array", "string", "map", "set", "math", "number", "object", "json", "date", "regexp",
    "symbol", "bigint", "error", "weakmap", "weakset",
];

/// Why a program is not proven synchronous, or `None` when it is.
pub(crate) fn why_not_synchronous(ctx: &CompilationContext) -> Option<String> {
    if ctx.needs_stdlib
        || ctx.needs_ui
        || ctx.needs_thread
        || ctx.needs_plugins
        || ctx.needs_geisterhand
        || ctx.needs_wasm_runtime
        || ctx.uses_fetch
    {
        return Some("stdlib/ui/thread/plugin/wasm/fetch in use".into());
    }
    if !ctx.native_addons.is_empty() || !ctx.native_module_imports.is_empty() {
        return Some("native modules imported".into());
    }
    if !ctx.js_modules.is_empty() {
        return Some("JavaScript modules in the graph".into());
    }
    if perry_hir::has_deferred_dynamic_code_sites() {
        return Some("dynamic code (eval / new Function)".into());
    }
    for (path, module) in &ctx.native_modules {
        let declared = declared_constructor_names(module);
        if let Some(reason) = why_module_not_synchronous_with(
            &format!("{module:?}"),
            ctx.uses_computed_member_keys,
            &|name| declared.contains(name),
        ) {
            return Some(format!("{}: {reason}", path.display()));
        }
    }
    None
}

pub(crate) fn program_is_synchronous(ctx: &CompilationContext) -> bool {
    let verdict = why_not_synchronous(ctx);
    if std::env::var_os("PERRY_SYNC_PROGRAM_DIAG").is_some() {
        match &verdict {
            None => eprintln!("[sync-program] proven synchronous: event loop omitted"),
            Some(reason) => eprintln!("[sync-program] keeps the event loop: {reason}"),
        }
    }
    verdict.is_none()
}

/// `constructor: Some(Function { id: 7, name: <here>` — a class constructor.
fn is_class_constructor_name(before: &str) -> bool {
    let Some(head) = before.strip_suffix(", name: ") else {
        return false;
    };
    let digits = head.trim_end_matches(|c: char| c.is_ascii_digit());
    digits.len() < head.len() && digits.ends_with("constructor: Some(Function { id: ")
}

/// Is the literal that follows `before` the property of a `GlobalGet(n)`
/// receiver (`PropertyGet { object: GlobalGet(3), property: <here>`)?
fn global_property_context(before: &str) -> bool {
    let Some(head) = before.strip_suffix("), property: ") else {
        return false;
    };
    let digits = head.trim_end_matches(|c: char| c.is_ascii_digit());
    digits.len() < head.len() && digits.ends_with("GlobalGet(")
}

fn is_sync_name(name: &str) -> bool {
    if ASYNC_MARKERS.iter().any(|marker| name.contains(marker)) {
        return false;
    }
    SYNC_NAMES.contains(&name) || SYNC_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// The names a `New { class_name }` of this module can resolve to inside the
/// program: its own classes (object-literal shapes included) and its imported
/// value bindings, which are exports of another checked module. Every other
/// name is a global constructor.
fn declared_constructor_names(module: &perry_hir::Module) -> BTreeSet<&str> {
    use perry_hir::ir::ImportSpecifier;

    let mut names: BTreeSet<&str> = module.classes.iter().map(|c| c.name.as_str()).collect();
    for import in &module.imports {
        if import.type_only || import.runtime_erased {
            continue;
        }
        for specifier in &import.specifiers {
            let (ImportSpecifier::Named { local, .. }
            | ImportSpecifier::Default { local }
            | ImportSpecifier::Namespace { local }) = specifier;
            names.insert(local.as_str());
        }
    }
    names
}

/// Is the literal that follows `before` the class of a `New { class_name }`?
/// (`JsNew` and the `…New` intrinsics are separate names: `New` must start
/// the identifier.)
fn new_class_name_context(before: &str) -> bool {
    let Some(head) = before.strip_suffix("New { class_name: ") else {
        return false;
    };
    !head
        .as_bytes()
        .last()
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// [`why_module_not_synchronous_with`] for a module that declares no class
/// and imports nothing.
#[cfg(test)]
pub(crate) fn why_module_not_synchronous(debug: &str) -> Option<String> {
    why_module_not_synchronous_with(debug, false, &|_| false)
}

/// The per-module half of the proof, over the HIR `Debug` text.
/// `declares_constructor` answers [`declared_constructor_names`].
pub(crate) fn why_module_not_synchronous_with(
    debug: &str,
    computed_keys: bool,
    declares_constructor: &dyn Fn(&str) -> bool,
) -> Option<String> {
    if debug.contains("is_async: true") {
        return Some("async function".into());
    }
    if debug.contains("references_global_this: true") {
        return Some("references globalThis".into());
    }
    // Quoted strings: record the ones that carry meaning, then drop them so
    // literal *data* is never mistaken for a construct.
    let mut rest = String::with_capacity(debug.len());
    let mut literals: Vec<(usize, String)> = Vec::new();
    let bytes = debug.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() && bytes[j] != b'"' {
                if bytes[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            literals.push((rest.len(), debug[start..j.min(bytes.len())].to_string()));
            rest.push_str("\"\"");
            i = j + 1;
        } else {
            let ch = debug[i..].chars().next().unwrap();
            rest.push(ch);
            i += ch.len_utf8();
        }
    }
    // The Function-constructor and eval escape hatches reach every global by
    // name at run time.
    for (pos, lit) in &literals {
        if matches!(
            lit.as_str(),
            "constructor" | "eval" | "Function" | "globalThis"
        ) {
            let before = &rest[..*pos];
            // A class's own constructor carries the name "constructor"; that
            // is structure, not a property read.
            if lit == "constructor" && is_class_constructor_name(before) {
                continue;
            }
            let context = &before[before.len().saturating_sub(80)..];
            return Some(format!("string {lit:?} after `{context}`"));
        }
    }
    // Context-sensitive literals: the text just before each literal says
    // which field it fills.
    for (pos, lit) in &literals {
        let before = &rest[..*pos];
        if before.ends_with("ExternFuncRef { name: ") && !SYNC_EXTERNS.contains(&lit.as_str()) {
            return Some(format!("extern {lit}"));
        }
        if before.ends_with("NativeMethodCall { module: ")
            && !SYNC_NATIVE_METHOD_MODULES.contains(&lit.as_str())
            && lit != "__perry_runtime"
        {
            return Some(format!("native method module {lit}"));
        }
        if global_property_context(before) && !SYNC_GLOBAL_PROPS.contains(&lit.as_str()) {
            return Some(format!("global {lit}"));
        }
        // `Array.fromAsync` is the one async member of a synchronous global,
        // and `Array[k]` can name it at run time.
        if lit == "fromAsync" || computed_keys && global_property_context(before) && lit == "Array"
        {
            return Some(format!("{lit} can reach Array.fromAsync"));
        }
        if new_class_name_context(before)
            && !declares_constructor(lit)
            && !SYNC_GLOBAL_PROPS.contains(&lit.as_str())
            && !SYNC_CONSTRUCTORS.contains(&lit.as_str())
        {
            return Some(format!("constructor {lit}"));
        }
    }
    // `__perry_runtime` native methods: only the synchronous iterator helpers.
    let marker = "NativeMethodCall { module: \"__perry_runtime\"";
    let mut from = 0;
    while let Some(at) = debug[from..].find(marker) {
        let after = from + at + marker.len();
        let method = debug[after..]
            .find("method: \"")
            .map(|m| after + m + "method: \"".len())
            .and_then(|m| debug[m..].find('"').map(|e| &debug[m..m + e]));
        match method {
            Some(name) if name.starts_with("iterator") => {}
            other => return Some(format!("runtime method {other:?}")),
        }
        from = after;
    }
    let mut unknown: BTreeSet<&str> = BTreeSet::new();
    let rb = rest.as_bytes();
    let mut k = 0;
    while k < rb.len() {
        let c = rb[k];
        if c.is_ascii_uppercase()
            && (k == 0 || !(rb[k - 1].is_ascii_alphanumeric() || rb[k - 1] == b'_'))
        {
            let start = k;
            while k < rb.len() && (rb[k].is_ascii_alphanumeric() || rb[k] == b'_') {
                k += 1;
            }
            let name = &rest[start..k];
            if !is_sync_name(name) {
                unknown.insert(name);
            }
        } else {
            k += 1;
        }
    }
    if !unknown.is_empty() {
        return Some(format!(
            "constructs not proven synchronous: {}",
            unknown.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_sync_constructs_pass() {
        let hir = r#"Module { init: [Expr(Call { callee: PropertyGet { object: GlobalGet(0), property: "log", byte_offset: 1 }, args: [ArrayMap { array: LocalGet(0), callback: Closure { func_id: 0, is_async: false } }] })] }"#;
        assert_eq!(why_module_not_synchronous(hir), None);
    }

    #[test]
    fn class_family_syntax_preserves_executable_scheduling_checks() {
        use perry_hir::ir::ClassFamilySyntax;
        use perry_hir::{Expr, Module, Stmt};

        let mut module = Module::new("family-syntax");
        assert_eq!(why_module_not_synchronous(&format!("{module:?}")), None);
        // Source preparation attaches this even to a program with no classes.
        module.class_family_syntax = Some(ClassFamilySyntax::default());
        assert_eq!(why_module_not_synchronous(&format!("{module:?}")), None);
        let syntax = module.class_family_syntax.as_mut().unwrap();
        syntax
            .parents
            .insert("Child".into(), ("./base.cjs".into(), "Base".into()));
        syntax.exports.insert("Base".into(), "Local".into());
        syntax.writes.push((None, "Base".into()));
        syntax
            .writes
            .push((Some("./other.cjs".into()), String::new()));
        assert_eq!(why_module_not_synchronous(&format!("{module:?}")), None);

        for expression in [
            Expr::Await(Box::new(Expr::LocalGet(0)), 0),
            Expr::QueueMicrotask(Box::new(Expr::LocalGet(0))),
            Expr::ProcessNextTick {
                callback: Box::new(Expr::LocalGet(0)),
                args: Vec::new(),
            },
        ] {
            module.init = vec![Stmt::Expr(expression)];
            assert!(why_module_not_synchronous(&format!("{module:?}")).is_some());
        }
    }

    #[test]
    fn scoped_temporaries_preserve_child_scheduling_requirements() {
        use perry_hir::Expr;

        let synchronous = Expr::ScopedTemp {
            id: 7,
            value: Box::new(Expr::LocalGet(0)),
            body: Box::new(Expr::LocalGet(7)),
        };
        assert_eq!(
            why_module_not_synchronous(&format!("{synchronous:?}")),
            None
        );
        for (value, body) in [
            (
                Expr::Await(Box::new(Expr::LocalGet(0)), 0),
                Expr::LocalGet(7),
            ),
            (
                Expr::LocalGet(0),
                Expr::Await(Box::new(Expr::LocalGet(7)), 0),
            ),
        ] {
            let asynchronous = Expr::ScopedTemp {
                id: 7,
                value: Box::new(value),
                body: Box::new(body),
            };
            assert!(why_module_not_synchronous(&format!("{asynchronous:?}")).is_some());
        }
    }

    #[test]
    fn async_constructs_keep_the_loop() {
        for hir in [
            r#"Module { init: [Expr(Await(LocalGet(0)))] }"#,
            r#"Module { init: [Expr(Closure { func_id: 0, is_async: true })] }"#,
            r#"Module { init: [Expr(QueueMicrotask(LocalGet(0)))] }"#,
            r#"Module { init: [Expr(ProcessNextTick { callback: LocalGet(0) })] }"#,
            r#"Module { init: [Expr(PropertyGet { object: GlobalGet(0), property: "setTimeout", byte_offset: 0 })] }"#,
            r#"Module { init: [Expr(PropertyGet { object: GlobalGet(0), property: "Promise", byte_offset: 0 })] }"#,
            r#"Module { init: [Expr(PropertyGet { object: LocalGet(0), property: "constructor", byte_offset: 0 })] }"#,
            r#"Module { init: [Expr(Call { callee: ExternFuncRef { name: "js_set_timeout" }, args: [] })] }"#,
            r#"Module { init: [Expr(NativeMethodCall { module: "fs", class_name: None, object: None, method: "readFile", args: [] })] }"#,
            r#"Module { init: [Expr(ArrayFromAsync(LocalGet(0)))] }"#,
            r#"Module { init: [Expr(SomeFutureVariant(LocalGet(0)))] }"#,
        ] {
            assert!(why_module_not_synchronous(hir).is_some(), "{hir}");
        }
    }

    #[test]
    fn array_from_async_reached_by_name_keeps_the_loop() {
        let named = r#"Module { init: [Expr(IndexGet { object: LocalGet(0), index: String("fromAsync") })] }"#;
        assert!(why_module_not_synchronous(named).is_some());
        let array = r#"Module { init: [Expr(PropertyGet { object: GlobalGet(0), property: "Array", byte_offset: 0 })] }"#;
        assert_eq!(why_module_not_synchronous(array), None);
        // `Array[k]` can spell the name at run time.
        assert!(why_module_not_synchronous_with(array, true, &|_| false).is_some());
    }

    #[test]
    fn a_class_constructor_name_is_structure() {
        let hir = r#"Module { classes: [Class { constructor: Some(Function { id: 3, name: "constructor", is_async: false }) }] }"#;
        assert_eq!(why_module_not_synchronous(hir), None);
        let read = r#"Module { init: [Expr(PropertyGet { object: LocalGet(0), property: "constructor", byte_offset: 0 })] }"#;
        assert!(why_module_not_synchronous(read).is_some());
    }

    #[test]
    fn class_field_origins_preserve_executable_expression_checks() {
        for origin in ["Definition", "ConstructorStore"] {
            let synchronous = format!(
                "Class {{ fields: [ClassField {{ origin: {origin}, init: Some(Number(0)) }}], constructor: Some(Function {{ id: 3, name: \"constructor\", body: [Expr(LocalGet(0))], is_async: false }}) }}"
            );
            assert_eq!(why_module_not_synchronous(&synchronous), None);
            for expression in [
                "init: Some(QueueMicrotask(LocalGet(0)))",
                "key_expr: Some(Await(LocalGet(0)))",
                "body: [Expr(ProcessNextTick { callback: LocalGet(0) })]",
            ] {
                let asynchronous = format!(
                    "Class {{ fields: [ClassField {{ origin: {origin}, {expression} }}] }}"
                );
                assert!(why_module_not_synchronous(&asynchronous).is_some());
            }
        }
    }

    #[test]
    fn projected_exec_preserves_the_original_scheduling_census() {
        let wrap = |operand: &str| {
            format!(
                r#"Module {{ init: [Expr(Call {{ callee: ExternFuncRef {{ name: "js_regexp_exec_projected" }}, args: [LocalGet(0), PropertyGet {{ object: LocalGet(0), property: "exec", byte_offset: 0 }}, {operand}, Number(1)] }})] }}"#
            )
        };
        assert_eq!(why_module_not_synchronous(&wrap("String(\"x\")")), None);
        for operand in [
            "Await(LocalGet(1))",
            "QueueMicrotask(LocalGet(2))",
            "Closure { is_async: true }",
        ] {
            assert!(why_module_not_synchronous(&wrap(operand)).is_some());
        }
    }

    /// `new Promise(executor)` lowers to `New { class_name: "Promise" }`: no
    /// `GlobalGet`, no variant with an async name. The program
    /// `new Promise(res => res(1)).then(v => console.log(v))` was proven
    /// synchronous and printed nothing.
    #[test]
    fn a_global_constructor_named_by_new_keeps_the_loop() {
        let new = |class: &str| {
            format!(
                r#"Module {{ init: [Expr(Call {{ callee: PropertyGet {{ object: New {{ class_name: "{class}", args: [Closure {{ func_id: 3, is_async: false }}], type_args: [], byte_offset: 39 }}, property: "then", byte_offset: 39 }}, args: [] }})] }}"#
            )
        };
        for class in [
            "Promise",
            "MessageChannel",
            "BroadcastChannel",
            "Worker",
            "AbortController",
            "SomeFutureGlobal",
        ] {
            assert_eq!(
                why_module_not_synchronous(&new(class)),
                Some(format!("constructor {class}")),
            );
        }
        for class in [
            "Array",
            "WeakMap",
            "Float64Array",
            "DataView",
            "SharedArrayBuffer",
        ] {
            assert_eq!(why_module_not_synchronous(&new(class)), None, "{class}");
        }
        // A class of the module, or an imported one, is checked as program code.
        let declares = |name: &str| name == "Stack" || name == "__AnonShape_1";
        for class in ["Stack", "__AnonShape_1"] {
            assert_eq!(
                why_module_not_synchronous_with(&new(class), false, &declares),
                None
            );
        }
        assert!(why_module_not_synchronous_with(&new("Promise"), false, &declares).is_some());
        // The class of another construct is not a constructor read.
        let brand = r#"Module { init: [Expr(PrivateBrandCheck { class_name: "Promise", object: LocalGet(0) })] }"#;
        assert_eq!(why_module_not_synchronous(brand), None);
    }

    #[test]
    fn declared_constructor_names_are_the_module_classes_and_imports() {
        use perry_hir::ir::{Import, ImportSpecifier};
        use perry_hir::{Expr, Module, Stmt};

        let mut module = Module::new("constructors");
        let new = |class_name: &str| {
            Stmt::Expr(Expr::New {
                class_name: class_name.to_string(),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                cap_args_appended: 0,
                byte_end: 0,
            })
        };
        module.init = vec![new("Imported"), new("Promise")];
        let verdict = |module: &Module| {
            let declared = declared_constructor_names(module);
            why_module_not_synchronous_with(&format!("{module:?}"), false, &|name| {
                declared.contains(name)
            })
        };
        assert_eq!(verdict(&module), Some("constructor Imported".into()));
        let import = |type_only: bool| Import {
            source: "./imported".into(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "Original".into(),
                local: "Imported".into(),
            }],
            is_native: false,
            module_kind: Default::default(),
            resolved_path: None,
            type_only,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_adopted_require: false,
            is_deferred_require: false,
            is_dynamic_target: false,
        };
        // A type-only import binds no value: the name stays a global read.
        module.imports.push(import(true));
        assert_eq!(verdict(&module), Some("constructor Imported".into()));
        module.imports.push(import(false));
        assert_eq!(verdict(&module), Some("constructor Promise".into()));
        module.init.pop();
        assert_eq!(verdict(&module), None);
    }

    #[test]
    fn string_data_is_not_a_construct() {
        let hir = r#"Module { init: [Expr(String("Promise Await SetTimeout"))] }"#;
        assert_eq!(why_module_not_synchronous(hir), None);
    }
}
