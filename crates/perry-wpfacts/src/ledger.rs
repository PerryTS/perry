//! The facts ledger's dump-only parts (`PERRY_FACTS_DUMP`): the closed list
//! of first-unknown causes, and the completeness census of HIR sites.
//! Nothing here adds a node, a constraint or a proof input.
use crate::pts::FxHashSet;
use perry_hir::{Expr, Module};
use std::collections::BTreeMap;

/// Why the first unknown value on a site's proof path is unknown. The list
/// is closed: a new origin gets a new named member here, never a catch-all.
/// `classify` maps every seed text of the crate to one member (the
/// `every_seed_text_has_a_cause` test scans the sources).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Unknown {
    /// A parameter of a function another unit calls (no contract for it).
    UnitEdgeParameter,
    /// The receiver of a function another unit calls.
    UnitEdgeThis,
    /// A value another unit returns, stores or publishes (result, field,
    /// shared object, broken layout of another unit).
    UnitEdgeValue,
    /// A parameter of a function unknown code calls.
    EscapedParameter,
    /// The receiver of a function unknown code calls.
    EscapedThis,
    /// The result of (or a value handed back by) an unknown callee.
    CalleeEscape,
    /// ⊤ stored into an intrinsic prototype or builtin function value: every
    /// builtin method read through it is unknown.
    IntrinsicPrototypeTopStore,
    /// A key the program itself writes (or may write) onto a builtin
    /// prototype: the builtin member it names may be replaced.
    IntrinsicPrototypeWrite,
    /// A member of a runtime-born host object (console, process.stdout/stderr/
    /// stdin) the compiler-internal description does not list, or a key the
    /// program writes onto that object.
    HostMemberOpen,
    /// A result of, or callback argument from, an opaque or unmodeled
    /// builtin.
    OpaqueBuiltin,
    /// A computed key or computed specifier.
    ComputedKey,
    /// A field of a program object unknown code can write.
    EscapedObjectField,
    /// A module namespace, re-export or live binding the analysis does not
    /// resolve.
    ModuleNamespace,
    /// A function value without a known body.
    FunctionWithoutIdentity,
    /// An installed accessor whose callable body is unknown.
    AccessorFunction,
    /// Host input: native modules, process, host globals.
    ExternalInput,
    /// A reflective operation took the object (defineProperty, delete,
    /// freeze, setPrototypeOf, Proxy, `with`).
    ReflectiveOperation,
    /// Interpreted code (eval / new Function / vm) can reach the value.
    DynamicCode,
    /// A HIR construct the analysis does not model.
    UnmodeledConstruct,
    /// A typed array or ArrayBuffer aliased or resized (B-codes).
    BufferAliasing,
    /// A unit's solve stopped at the work bound.
    WorkBound,
    /// ⊤ arrived with no recorded seed on its first-arrival path.
    UntracedTop,
    /// No value flows into the operand (an unexecuted or dead site).
    NoValues,
    /// The operand holds only another unit's parameter marker.
    UnitEdgeMarker,
    /// Known receivers whose layouts disagree (slots differ, class objects
    /// mixed with instances): polymorphic beyond the representable set.
    PolymorphicBeyondSet,
    /// The key is not a definite birth field of the receiver layout.
    KeyNotDefinite,
    /// An accessor holds the key (E25).
    AccessorKey,
    /// The receiver is a primitive.
    PrimitiveReceiver,
    /// The receiver is a builtin or function value, not a layout.
    BuiltinReceiver,
    /// The receiver is an object the facts do not describe as a layout.
    ReceiverNotALayout,
    /// The method value read through the receiver holds ⊤.
    TopCallee,
    /// The callee set holds a non-function, bound, class or runtime value.
    NonFunctionCallee,
    /// The receiver layout is hard (E5-E9) or its prototype chain is open.
    HardLayout,
    /// The static is not a constant of its class.
    NotAConstantStatic,
    /// The receiver is a class object, or the key a private brand, of a
    /// class expression evaluated more than once (DECISIONS 251 rule C):
    /// each evaluation is its own class object and private brand.
    PerClassEvaluation,
}

impl Unknown {
    pub(crate) fn name(self) -> &'static str {
        use Unknown::*;
        match self {
            UnitEdgeParameter => "unit-edge-parameter",
            UnitEdgeThis => "unit-edge-this",
            UnitEdgeValue => "unit-edge-value",
            EscapedParameter => "escaped-parameter",
            EscapedThis => "escaped-this",
            CalleeEscape => "unknown-callee-escape",
            IntrinsicPrototypeTopStore => "intrinsic-prototype-top-store",
            IntrinsicPrototypeWrite => "intrinsic-prototype-write",
            HostMemberOpen => "host-member-open",
            OpaqueBuiltin => "opaque-builtin",
            ComputedKey => "computed-key",
            EscapedObjectField => "escaped-object-field",
            ModuleNamespace => "module-namespace",
            FunctionWithoutIdentity => "function-without-identity",
            AccessorFunction => "unknown-accessor-function",
            ExternalInput => "external-input",
            ReflectiveOperation => "reflective-operation",
            DynamicCode => "dynamic-code",
            UnmodeledConstruct => "unmodeled-construct",
            BufferAliasing => "buffer-aliasing",
            WorkBound => "work-bound",
            UntracedTop => "untraced-top",
            NoValues => "no-values",
            UnitEdgeMarker => "unit-edge-marker",
            PolymorphicBeyondSet => "polymorphic-beyond-set",
            KeyNotDefinite => "key-not-definite",
            AccessorKey => "accessor-key",
            PrimitiveReceiver => "primitive-receiver",
            BuiltinReceiver => "builtin-receiver",
            ReceiverNotALayout => "receiver-not-a-layout",
            TopCallee => "top-callee",
            NonFunctionCallee => "non-function-callee",
            HardLayout => "hard-layout",
            NotAConstantStatic => "not-a-constant-static",
            PerClassEvaluation => "per-class-evaluation",
        }
    }
}

/// How an escaped value left the analysis: the text after `: ` of a
/// composite origin, an escape reason (`Model::reason`).
#[derive(Debug)]
pub(crate) enum Route {
    Unit,
    Unknown,
    Intrinsic,
    Builtin,
    Dynamic,
    Computed,
    Reflective,
    External,
    Buffer,
    Unmodeled,
}

/// `E<n> ...` / `B<n> ...`: a numbered hard-escape (design E-codes) or
/// buffer-aliasing (B-codes) reason.
fn code(w: &str, letter: char) -> bool {
    let mut c = w.chars();
    c.next() == Some(letter) && c.next().is_some_and(|d| d.is_ascii_digit())
}

pub(crate) fn route(why: &str) -> Option<Route> {
    let w = why;
    let starts = |p: &str| w.starts_with(p);
    Some(
        if w.contains("another unit")
            || w.contains("other units")
            || w.contains("unit boundary")
            || w.contains("published")
        {
            Route::Unit
        } else if w.contains("dynamic code") || w.contains("interpreted code") || starts("E14 ") {
            Route::Dynamic
        } else if starts("argument of a written ")
            || starts("stored into a builtin function value")
            || starts("store through an unknown prototype chain")
            || starts("native prototype may be written")
            || starts("keys of a replaced Object member")
            || starts("E21 native parent")
            || starts("argument of written constructor ")
        {
            Route::Intrinsic
        } else if starts("dynamic import specifier")
            || starts("module loaded by a computed specifier")
            || starts("accessor under a computed key")
        {
            Route::Computed
        } else if starts("[[IsExtensible]] / TestIntegrityLevel")
            // A Proxy's traps and invariant checks run on these operations
            // (`solve/proxy.rs`).
            || starts("Proxy ")
            || starts("new Proxy ")
            || w.contains(" of a Proxy")
            || w.contains(" from a Proxy")
            || w.contains(" is a Proxy")
            // `delete events[type]` on a Proxy events object runs its traps
            // while the runtime's internal splice runs none (`program_events.rs`).
            || starts("EventEmitter removeListener deletes")
        {
            // Rule PXINV: the meta operation runs a Proxy's traps.
            Route::Reflective
        } else if starts("E20 ") {
            // Stored on a builtin/global object: any code can read it.
            Route::Unknown
        } else if code(w, 'E') {
            Route::Reflective
        } else if code(w, 'B') {
            Route::Buffer
        } else if starts("node:module")
            || ((starts("globalThis.") || starts("globalThis[")) && w.ends_with("unmodeled code"))
            || starts("process event handler")
            || starts("FinalizationRegistry")
        {
            Route::External
        } else if starts("untransformed yield")
            || starts("super() outside a known class")
            || starts("method registered on an unresolved class")
            || starts("result of unmodeled HIR construct")
            || starts("result of a WebAssembly construct")
            || starts(crate::gen_expr::WASM_OPERAND)
        {
            Route::Unmodeled
        } else if w.contains("unknown function")
            || w.contains("unknown constructor")
            || w.contains("from unmodeled code")
            || w.contains("unknown code")
            || starts("passed to foreign code")
            || starts("unknown holder of the box")
            // Rule EE-STORE: a program store puts an owned runtime `_events`
            // map into another object's `_events`, so the map escapes.
            || starts("EE-STORE: an emitter's runtime map stored as an `_events`")
            || w.contains("hands its resource to async_hooks init")
            || starts("unregistered function id")
            || starts("bind with spread arguments")
            || w.contains("decorator")
        {
            Route::Unknown
        } else if starts("argument of native ")
            || starts("argument of builtin ")
            || starts("argument of a primitive method")
            // Rule ANY-METHOD: a member of a builtin object's declared chain
            // under a Symbol no description names.
            || starts("argument of a symbol method of ")
            // Class.prototype.method: the argument of a native method the realm declares.
            || w.strip_prefix("argument of ").is_some_and(|r| r.contains('.') && !r.contains(' '))
            || starts("argument of unmodeled runtime entry")
            || starts("argument of runtime glue")
            // A built-in that no description covers, called or with a method
            // the model does not name (`unknown_method`).
            || starts("call of builtin ")
            || starts("computed method of ")
            || starts("argument of a computed method of ")
            || starts("argument of an unnamed method of ")
            || starts("registered native handle method")
            || starts("spread stream write arguments")
            || starts("spread timer arguments")
            // A host stream's method (`process.stdout.write`, its TTY
            // layout's own and chain methods): beside foreign code or not.
            || starts("argument of host ")
            || starts("result of unmodeled runtime entry")
            || starts("result of runtime glue")
            || starts("Array.prototype method on an array-like")
            || starts("passed to an opaque builtin")
            || w.contains("of an opaque builtin function")
            || starts("RegExp operand")
            || starts("getOwnPropertyDescriptor")
            || starts("__lookupGetter__ result")
            || starts("accessor descriptor")
            || starts("unrepresented native accessor descriptor")
            || starts("accessor lookup without a receiver")
            || starts("To")
            || starts("replace")
            || starts("array join")
            || w.contains(" coerces its ")
            || starts("sort comparator")
            || starts("spread argument iteration")
            || starts("JSON.stringify")
            || starts("console argument")
            // An Error constructor's ToString of its message argument.
            || starts("Error message ToString")
            // A realm accessor's setter whose effects the realm does not
            // declare (`solve/accessors.rs`).
            || starts("store through realm accessor ")
            || starts("groupBy key")
            || starts("structuredClone source")
            // A posted message serialized by the host (HTML 2.7.3
            // StructuredSerialize at postMessage, `solve/json_rt.rs`
            // clone_value): the same Protocol::Clone reads as structuredClone.
            || starts("message clone source")
            || starts("typed-array source")
            || starts("Symbol.hasInstance")
            // A Worker's script name, its cloned options, argv/env values
            // and posted messages (HTML structured clone, ToString).
            || starts("Worker ")
            // A primitive's wrapper method or container builtin on its
            // operand (`gen_rest` primbox).
            || starts("primitive container builtin")
            || starts("primitive builtin operand")
            || starts("Error.captureStackTrace ")
            // The stack getter an Error subclass initializer installs reads
            // the same formatter hook (`stack_hook_escape`).
            || starts("Error subclass stack accessor ")
            || starts("DataView offset / value conversion")
            // RegExp builtins on the object a program species constructor
            // made (22.2.6.14 @@split).
            || starts("regexp a program species constructor made")
            || w.contains(" on ")
        {
            Route::Builtin
        } else {
            return None;
        },
    )
}

/// The value a composite origin text names (`<what>: <why>`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Head {
    Param,
    This,
    Field,
    Result,
}

pub(crate) fn head(what: &str) -> Option<Head> {
    Some(
        if what == "param of escaped function"
            || what.starts_with("constructor args from")
            // Unknown code calls a native function it holds with arguments
            // of its own (a once wrapper, rule EE-ONCE; a function that runs
            // the callbacks of a runtime pool, rule HELD-POOL): the cause is
            // the escape reason.
            || what == "native function args from unknown code"
            // The same code fills an internal slot a callback is handed
            // (rule CHAN: a stream's cancel reason).
            || what == "handed to a callback by unknown code holding its object"
            || what == "argument of another unit's method"
            // Unknown code that holds a Proxy calls its traps with operands
            // of its own (`solve/proxy.rs`): the cause is the escape reason.
            || what == "operand of an escaped Proxy's trap"
        {
            Head::Param
        } else if what == "this of escaped function"
            || what == "receiver of a method another unit calls"
        {
            Head::This
        } else if what == "result" {
            Head::Result
        } else if what.starts_with("field of escaped ")
            || what.starts_with("stored into an escaped ")
            || what.starts_with("property of an escaped function")
        {
            Head::Field
        } else {
            return None;
        },
    )
}

fn composite(origin: &str) -> Option<Unknown> {
    use Unknown::*;
    let (what, why) = origin.split_once(": ")?;
    let h = head(what)?;
    Some(match (route(why)?, h) {
        (Route::Unit, Head::Param) => UnitEdgeParameter,
        (Route::Unit, Head::This) => UnitEdgeThis,
        (Route::Unit, _) => UnitEdgeValue,
        (Route::Dynamic, _) => DynamicCode,
        (Route::Intrinsic, _) => IntrinsicPrototypeTopStore,
        (Route::Builtin, _) => OpaqueBuiltin,
        (Route::Computed, _) => ComputedKey,
        (Route::Reflective, _) => ReflectiveOperation,
        (Route::External, _) => ExternalInput,
        (Route::Buffer, _) => BufferAliasing,
        (Route::Unmodeled, _) => UnmodeledConstruct,
        (Route::Unknown, Head::Param) => EscapedParameter,
        (Route::Unknown, Head::This) => EscapedThis,
        (Route::Unknown, Head::Field) => EscapedObjectField,
        (Route::Unknown, Head::Result) => CalleeEscape,
    })
}

/// The cause named by one seed text (`Model::add_top` / `top_val`), or
/// `None` when no member names it (a capture gap the ledger reports).
pub(crate) fn classify(origin: &str) -> Option<Unknown> {
    use Unknown::*;
    if origin.is_empty() || origin == "cycle" || origin.starts_with("untraced: ") {
        return Some(UntracedTop);
    }
    if let Some(c) = composite(origin) {
        return Some(c);
    }
    let starts = |p: &str| origin.starts_with(p);
    Some(
        if starts("member of a builtin prototype written through")
            || starts("property of a written builtin function value")
            || starts("own descriptor value of a written intrinsic key")
        {
            IntrinsicPrototypeTopStore
        } else if starts("argument from another unit") || starts("argument of another unit's") {
            UnitEdgeParameter
        } else if starts("cell written by a unit over the bound") {
            WorkBound
        } else if starts("a computed require")
            || starts("module loaded by a computed specifier")
            || starts("computed-key accessor")
            || starts("accessor under a computed key")
            || origin.ends_with("[computed]")
        {
            ComputedKey
        } else if origin.contains("another unit")
            || origin.contains("other units")
            || starts("global named after the unit boundary")
            || starts("the requiring module's record")
        {
            UnitEdgeValue
        } else if starts("unresolved export * source")
            || starts("unresolved re-export source")
            || starts("unresolved scope name")
            || starts("namespace of ")
            || starts("export ")
            || starts("re-exported by ")
        {
            ModuleNamespace
        } else if starts("accessor of unknown function value") {
            AccessorFunction
        } else if starts("unregistered function id") || starts("unresolved class value") {
            FunctionWithoutIdentity
        } else if starts("result of an unknown function") {
            CalleeEscape
        } else if starts("`new` of an opaque builtin")
            || starts("result of an opaque builtin")
            // `ret_undescribed`: a builtin method the model gives no result.
            || starts("result of an undescribed builtin method")
            || starts("result: ")
            || starts("result of unmodeled runtime entry")
            || starts("result of runtime glue")
            || starts("__lookupGetter__ result")
            || starts("result of a getter the realm does not declare")
            || starts("accessor descriptor")
            || starts("unrepresented native accessor descriptor")
            || starts("accessor lookup without a receiver")
            || starts("structuredClone/transfer result")
            || starts("spread of an unmodeled object")
            || starts("own values of an unmodeled object")
            || starts("result of an unmodeled native accessor lookup")
            || starts("a closure native's captures")
        {
            OpaqueBuiltin
        } else if starts("global ")
            || starts("globalThis.")
            // A global under a shaped (computed) key (`loads.rs`).
            || starts("globalThis[")
            || starts("process")
            || starts("require.")
            || starts("extern value")
            || starts("runtime extern value")
            // An import of a native-library package's body-less export
            // (`Gen::declared_native_export`).
            || starts("native-library export")
            || starts("exports of a native addon")
            || starts("native module ref")
            // A declared member no arm models (`unmodelled_member`).
            || starts("undescribed realm member")
            // R-UNSTATED: an absence no self-checked realm declaration
            // confirms, a parameter past a model-made call's arguments.
            || starts("unstated absent key")
            || starts("parameter past a model-made call")
            || starts("result of native module")
            // What a registered native handle's property dispatcher returns.
            || starts("registered native handle property result")
            // A realm (host) accessor getter's result (`accessor_lookup.rs`).
            || starts("result of a realm accessor: a host value")
            || starts("own accessor of a provider global")
            || starts("spread of the global object written under some key by unmodeled code")
            || starts("import from native/unresolved module")
            || starts("thrown value")
        {
            ExternalInput
        } else if starts("a value is marked escaped") {
            // PERRY_FACTS_STOP_ON_TOP: an object handed to unknown code
            // (`escaped_beside_top`) is that ⊤ beside it.
            EscapedObjectField
        } else if starts("E9 Proxy") {
            ReflectiveOperation
        } else if starts("result of unmodeled HIR construct")
            || starts(crate::gen_expr::UNMODELED_OPERAND)
            || starts(crate::gen_expr::WASM_OPERAND)
            || starts("result of a WebAssembly construct")
            || starts("untransformed yield")
            || starts("async/generator")
            || starts("literal chunk object outside its birth")
            || starts("new.target")
            || starts("ClassEnvCurrent")
            || starts("EventEmitter bookkeeping field")
            || starts("broken native owner contract")
            || starts("conflicting native owner brands")
            || starts("unresolved `extends`")
            || starts("iteratorNextMethod")
            || starts("iteratorRestAppend")
            || starts("cjsRequireEdge")
            || starts("unknown result alternative")
            || starts("value a finally capability is resolved with")
            || starts("Promise static capability value")
            || starts("a native-born value under rule")
        {
            UnmodeledConstruct
        } else {
            // A seed named by its escape route alone (`sort comparator
            // result`, `argument of native ...`).
            return route(origin).map(|r| match r {
                Route::Unit => UnitEdgeValue,
                Route::Unknown => CalleeEscape,
                Route::Intrinsic => IntrinsicPrototypeTopStore,
                Route::Builtin => OpaqueBuiltin,
                Route::Dynamic => DynamicCode,
                Route::Computed => ComputedKey,
                Route::Reflective => ReflectiveOperation,
                Route::External => ExternalInput,
                Route::Buffer => BufferAliasing,
                Route::Unmodeled => UnmodeledConstruct,
            });
        },
    )
}

/// The cause a legacy verdict names by itself (its operands known): the
/// layout, key or callee obligation that failed. `None` for a proof, and
/// for the verdicts whose cause is the operand's first unknown value
/// (`receiver from unmodeled code`, the record's `causes`).
pub(crate) fn verdict_cause(v: &crate::Verdict) -> Option<Result<Unknown, String>> {
    use Unknown::*;
    let crate::Verdict::No(why) = v else {
        return None;
    };
    let w = why.as_str();
    let starts = |p: &str| w.starts_with(p);
    if starts("receiver from unmodeled code (TOP)") {
        return None;
    }
    // The store judge names the failed obligation of a store target after
    // `store: ` (`derive/store/judge.rs`: `known_object_store`,
    // `accessor_one`, its own receiver checks): the cause is that one's.
    if let Some(rest) = w.strip_prefix("store: ") {
        return verdict_cause(&crate::Verdict::No(rest.into()));
    }
    Some(Ok(if starts("receiver is another unit's value") {
        UnitEdgeMarker
    } else if starts("dead site") {
        NoValues
    } else if let Some(e) = w.strip_prefix("escape: ") {
        match route(e) {
            Some(Route::Unit) => UnitEdgeValue,
            Some(Route::Unknown) => EscapedObjectField,
            Some(Route::Intrinsic) => IntrinsicPrototypeTopStore,
            Some(Route::Builtin) => OpaqueBuiltin,
            Some(Route::Dynamic) => DynamicCode,
            Some(Route::Computed) => ComputedKey,
            Some(Route::Reflective) => ReflectiveOperation,
            Some(Route::External) => ExternalInput,
            Some(Route::Buffer) => BufferAliasing,
            Some(Route::Unmodeled) => UnmodeledConstruct,
            None => return Some(Err(why.clone())),
        }
    } else if starts("hard: ")
        || starts("chain: ")
        // A relinked JSON object's prototype chain is not closed
        // (`json_relink_closed`).
        || starts("relink: ")
        || starts("the chain may end at a null prototype")
        // A store target's or an accessor chain's prototype chain is not
        // closed (`known_object_store`, `literal_store`, `accessor_one`).
        || starts("a prototype from unmodeled code")
        || starts("an unknown prototype chain")
        || starts("a chain that may end at null")
        || starts("a chain that may not end at a builtin prototype")
        || starts("no %Object.prototype%")
        || starts("a prototype other than %Object.prototype%")
        || starts("a prototype on the chain may gain the key")
        || starts("a known object with a hard operation")
        // A JSON object's `__proto__` store not closed by the relink rule
        // (`own_data_or_absent_why`).
        || starts("__proto__ relink")
    {
        HardLayout
    } else if starts("slots differ")
        || starts("receivers mix")
        // Receivers that resolve the key to different accessors, or a chain
        // with the accessor on one path only (`accessor_one`,
        // `accessor_verdict`); a Proxy beside other receivers
        // (`derive/site/judge.rs`, the store judge).
        || starts("receivers resolve the key to different accessors")
        || starts("different accessors on the chains")
        || starts("a chain may end before the accessor")
        || starts("mixed: Proxy and other receivers")
        || starts("Proxy beside other receivers")
    {
        PolymorphicBeyondSet
    } else if starts("key not a definite")
        || starts("method not found on the chain")
        || starts("the key may be read before its store has run")
        || starts("the accessor may not be defined yet")
        // The chain or the primitive's family holds the key
        // (`own_data_or_absent_why`, `family_absent_why`, `accessor_one`,
        // `known_object_store`), or a private name is stored.
        || starts("the chain has the key")
        || starts("a data property on the chain")
        || starts("the family may hold the key")
        || starts("the family's chain holds the key")
        || starts("the key is a builtin prototype member")
        || starts("a private name")
    {
        KeyNotDefinite
    } else if starts("a computed key may hold it")
        // A computed store onto a literal (`literal_store`).
        || starts("a computed store onto the object")
    {
        ComputedKey
    } else if starts("accessor key")
        // An accessor holds the key on the receiver, its template or its
        // chain (`accessor_one`, `own_data_or_absent_why`,
        // `known_object_store`, `literal_store`).
        || starts("the receiver may own the key")
        || starts("data and accessor definitions of the key")
        || starts("not exactly one accessor function")
        || starts("the template has an accessor under the key")
        || starts("an accessor of the key on the known object")
    {
        AccessorKey
    } else if starts("native member: the program writes")
        // `object_proto_unwritten` failed (`own_data_or_absent_why`,
        // `family_absent_why`).
        || starts("a write of the key on Object.prototype")
        || starts("Object.prototype may be written under the key")
    {
        IntrinsicPrototypeWrite
    } else if starts("host member undescribed or written") {
        HostMemberOpen
    } else if starts("native member: a store into ⊤") {
        IntrinsicPrototypeTopStore
    } else if starts("native member: a builtin prototype may be redefined")
        // `Object.defineProperty` gave the key its attributes
        // (`own_data_or_absent_why`).
        || starts("the key was defined by a data descriptor")
    {
        ReflectiveOperation
    } else if starts("primitive receiver")
        // A primitive whose wrapper family is not described
        // (`derive/absence/own_data.rs`): a Symbol receiver.
        || starts("a primitive of no String/Number/Boolean/BigInt family")
        // A primitive beside objects whose family may hold the key
        // (`derive/site/judge.rs`).
        || starts("primitive beside an object")
    {
        PrimitiveReceiver
    } else if starts("receiver is a builtin/function value") {
        BuiltinReceiver
    } else if starts("receiver is not a fact unit")
        // A JSON.parse object under the optimistic JSON-key rule.
        || starts("optimistic JSON-key rule on")
        // A store target that is no literal or class object, a JSON object
        // without a template (`literal_store`, `known_object_store`,
        // `own_data_or_absent_why`).
        || starts("not an object literal")
        || starts("receiver is not a program class instance")
        || starts("no template")
    {
        ReceiverNotALayout
    } else if starts("callee set holds ⊤") {
        TopCallee
    } else if starts("callee set holds a builtin function value") {
        OpaqueBuiltin
    } else if starts("callee set holds") {
        NonFunctionCallee
    } else if starts("a known object unknown code may hold") {
        // `known_object_store` / `literal_store`: unknown code may write it.
        EscapedObjectField
    } else if starts("not a constant static") {
        NotAConstantStatic
    } else if starts("per class evaluation")
        // `known_object_store` onto a class evaluated more than once.
        || starts("a class evaluated more than once")
    {
        PerClassEvaluation
    } else {
        return Some(Err(why.clone()));
    }))
}

/// The site kinds of a HIR expression (the generic operations the facts
/// prove: member/element reads, calls, `new`, member/element writes).
pub(crate) fn hir_kind(e: &Expr) -> Option<&'static str> {
    Some(match e {
        Expr::PropertyGet { .. } => "property",
        Expr::IndexGet { .. } => "element",
        // A dead-zone check is its own kind of operation (not a call of the
        // program): it may share its start with the call around it.
        Expr::Call { .. } if perry_hir::tdz_check::is_dead_zone_op(e) => "tdz-check",
        Expr::Call { .. } | Expr::CallSpread { .. } => "value-call",
        Expr::New { .. } | Expr::NewDynamic { .. } | Expr::NewDynamicSpread { .. } => "new",
        Expr::PropertySet { .. } => "write",
        Expr::IndexSet { .. } => "element-write",
        Expr::PropertyUpdate { .. } => "update",
        Expr::IndexUpdate { .. } => "element-update",
        // The PutValue store (13.15.2): the analysis walks it as the member
        // or element write it performs, a copy of this one source operation
        // (named key: `write`; computed key: `element-write`), which pairs
        // with it here.
        Expr::PutValueSet { key, .. } => match key.as_ref() {
            Expr::String(_) => "write",
            _ => "element-write",
        },
        _ => return None,
    })
}

fn span(e: &Expr) -> (u32, u32) {
    match e {
        Expr::PropertyGet {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::IndexGet {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::Call {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::CallSpread {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::New {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::NewDynamic {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::NewDynamicSpread {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::PropertySet {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::IndexSet {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::PropertyUpdate {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::IndexUpdate {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::PutValueSet {
            byte_offset,
            byte_end,
            ..
        } => (*byte_offset, *byte_end),
        _ => (0, 0),
    }
}

/// Address, module, kind, span, callee position.
type HirSite<'a> = (usize, &'a str, &'static str, (u32, u32), bool);

/// The completeness census of one analysis mode (`<census>` unit): every
/// HIR site of `modules` (the HIR the analyses walked), compared with the
/// sites the analyses recorded (`recorded`, expression addresses). Each
/// site no analysis recorded gets a `site` line with its reason, and each
/// kind a `completeness` line: `hir` = `recorded` + `recordedThroughCopy`
/// + `calleeOfCall` + `unrecorded`; `recordedNotInHir` (a recorded site
///   with a source span that pairs with no HIR site) must be 0.
pub(crate) fn census(
    modules: &[(&str, &Module)],
    sites: &[(usize, String, &'static str, u32)],
) -> Vec<String> {
    use crate::diagnostics::quote;
    let recorded: FxHashSet<usize> = sites.iter().map(|s| s.0).collect();
    // Every HIR site: address, module, kind, span, callee position.
    let mut hir: Vec<HirSite<'_>> = Vec::new();
    let mut seen: FxHashSet<usize> = FxHashSet::default();
    for (path, m) in modules {
        // Member reads in callee position belong to their call's record.
        let mut callees: FxHashSet<usize> = FxHashSet::default();
        perry_hir::tdz_check::for_each_module_expr(m, &mut |e| {
            if let Expr::Call { callee, .. } | Expr::CallSpread { callee, .. } = e
                && matches!(**callee, Expr::PropertyGet { .. } | Expr::IndexGet { .. })
            {
                callees.insert(&**callee as *const Expr as usize);
            }
        });
        perry_hir::tdz_check::for_each_module_expr(m, &mut |e| {
            let Some(kind) = hir_kind(e) else {
                return;
            };
            let a = e as *const Expr as usize;
            if seen.insert(a) {
                hir.push((a, path, kind, span(e), callees.contains(&a)));
            }
        });
    }
    // A recorded expression no module holds: the analysis's own copy of a
    // HIR body (a CJS wrapper, a run-once body). A copy pairs with the
    // unrecorded HIR site of the same identity (module, kind, start); the
    // rest are strays.
    let mut copies: BTreeMap<(&str, &str, u32), FxHashSet<usize>> = BTreeMap::new();
    for s in sites.iter().filter(|s| !seen.contains(&s.0)) {
        copies
            .entry((s.1.as_str(), s.2, s.3))
            .or_default()
            .insert(s.0);
    }
    let mut paired: BTreeMap<(&str, &str, u32), usize> = BTreeMap::new();
    let mut out = Vec::new();
    // kind -> (hir, recorded, recorded through a copy, callee-of-call, unrecorded)
    let mut counts: BTreeMap<&'static str, [u64; 5]> = BTreeMap::new();
    for &(a, path, kind, (start, end), callee) in &hir {
        let c = counts.entry(kind).or_default();
        c[0] += 1;
        if recorded.contains(&a) {
            c[1] += 1;
            continue;
        }
        let k = (path, kind, start);
        let have = copies.get(&k).map_or(0, |s| s.len());
        let reason = if paired.get(&k).copied().unwrap_or(0) < have {
            *paired.entry(k).or_default() += 1;
            c[2] += 1;
            continue;
        } else if callee {
            c[3] += 1;
            "callee-of-call"
        } else {
            c[4] += 1;
            "not-walked"
        };
        out.push(format!(
            "{{\"record\":\"site\",\"file\":{},\"start\":{start},\"end\":{end},\"kind\":{},\"origin\":{},\"verdict\":\"not-a-site\",\"reason\":{}}}",
            quote(path),
            quote(kind),
            // No source position: a lowering gap, not a kind of site.
            quote(if start == 0 { "unlocated" } else { "source" }),
            quote(reason)
        ));
    }
    let mut stray = 0;
    for (k, s) in &copies {
        let left = s.len() - paired.get(k).copied().unwrap_or(0);
        if left > 0 {
            stray += left;
            out.push(format!(
                "{{\"record\":\"stray\",\"file\":{},\"kind\":{},\"start\":{},\"count\":{left}}}",
                quote(k.0),
                quote(k.1),
                k.2
            ));
        }
    }
    for (kind, [n, rec, copy, callee, unrec]) in counts {
        out.push(format!(
            "{{\"record\":\"completeness\",\"kind\":{},\"hir\":{n},\"recorded\":{rec},\"recordedThroughCopy\":{copy},\"calleeOfCall\":{callee},\"unrecorded\":{unrec}}}",
            quote(kind)
        ));
    }
    out.push(format!(
        "{{\"record\":\"completeness\",\"kind\":\"*\",\"recordedNotInHir\":{stray}}}"
    ));
    out
}
