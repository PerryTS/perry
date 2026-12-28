use super::*;

/// A write that may reach a builtin prototype ([`Model::native_writes`]):
/// why, and whether it may install an ACCESSOR. A plain store (`O[k] = v`,
/// [[Set]], ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor) creates or
/// updates a data property or calls an existing setter; it never installs
/// an accessor, so it answers no accessor descriptor query. Accessors come
/// from definitions (`Object.defineProperty`, `__defineGetter__`, accessor
/// syntax), a prototype change, or code the solver cannot see.
/// A definition installs exactly what its descriptor says (ECMA-262 6.2.6.5
/// ToPropertyDescriptor, 10.1.6.3 ValidateAndApplyPropertyDescriptor): a
/// known getter or setter installed through ⊤ is named here (`getters`,
/// `setters`) and answers an accessor query with itself; `accessor` is a
/// write that may install a function the record does not name (⊤).
/// What the writes stored (ECMA-262 10.1.9.2: a store makes or updates a
/// data property holding its value): a plain store's value is a program
/// node (`stored`, the union over the record's stores); a delete stores
/// nothing (`absent`: the key may now be missing); every other writer
/// (unknown code, a definition, an accessor, a prototype given) stores a
/// value the record does not name (`opaque`).
#[derive(Clone, Debug)]
pub struct NativeWrite {
    pub reason: u32,
    pub accessor: bool,
    pub getters: Vec<Tok>,
    pub setters: Vec<Tok>,
    pub opaque: bool,
    /// An unrepresented data value may have been stored. A known getter
    /// makes an ordinary Get opaque without adding a descriptor [[Value]].
    pub opaque_data: bool,
    /// The union of this write entry's data values, when a descriptor observes it.
    pub descriptor_value: Option<NodeId>,
    pub stored: Vec<NodeId>,
    /// Some write may expose this key to EnumerateObjectProperties.
    pub enumerable: bool,
    /// Values of this entry linked to an enumerable read, owned by that entry.
    pub enum_values: Option<NodeId>,
    pub absent: bool,
    /// Every write of this entry was a named program [[Set]]
    /// (`native_protocol::note_native_set_write`): none defined, deleted or
    /// handed the key to unknown code. A [[Set]] that meets an accessor runs
    /// its setter and keeps the accessor (ECMA-262 10.1.9.2 steps 3-7);
    /// every other writer may replace it (10.1.6.3, 10.1.10).
    pub sets_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DescriptorPart {
    Value,
    Getter,
    Setter,
}

/// A lookup that passed a native prototype not defining its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeMiss {
    /// A value read into this node.
    Load(NodeId),
    /// An accessor descriptor query (the getter, or the setter if true)
    /// answered into this node.
    Lookup(NodeId, bool),
    ShapedLookup(NodeId, bool, KeyShapeId),
    OwnField(NodeId, Key, DescriptorPart),
    Enumerable(NodeId),
    /// A method call with this receiver.
    Call(Tok, CallId),
    /// A program-owned global (`builtins::global_user_key`) read into the
    /// first node; the second is the global's field.
    Global(NodeId, NodeId),
    /// A method call on a primitive receiver of these kinds.
    PrimCall(u16, CallId),
    /// `new Name(...)` of a declared global constructor.
    New(CallId),
    /// A store of this node at this site that met a declared getter-only
    /// accessor (`builtins::getter_only`) and wrote nothing: once the key
    /// may be written natively (the accessor replaced), it is stored again.
    Store(NodeId, SiteId),
}

impl NativeMiss {
    /// Is the answer made only of the accessors the reaching writes
    /// installed (`NativeWrite::{accessor, getters, setters}`)?
    pub(crate) fn reads_accessors_only(self) -> bool {
        matches!(self, NativeMiss::Lookup(..) | NativeMiss::ShapedLookup(..))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChainAct {
    /// Return the installed accessor function, without invoking its body.
    Lookup { dst: NodeId, setter: bool },
    /// Load into the first node. The second is the throw region the access
    /// runs in (ECMA-262 10.1.8.1 step 7: a getter runs inside the [[Get]]):
    /// what a getter it runs throws reaches it.
    Load(NodeId, NodeId),
    /// A call runs in its call site's region (`CallSite::region`).
    Call(CallId),
    /// Store the first node; the second is the access's throw region
    /// (10.1.9.2 step 7: a setter runs inside the [[Set]]).
    Store(NodeId, NodeId),
}

/// HARD escape families (design section 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Hard {
    E5DefineProperty,
    E6SetPrototypeOf,
    E7Delete,
    E8Freeze,
    /// `Object.seal` (SetIntegrityLevel sealed, 7.3.15).
    E8Seal,
    /// `Object.preventExtensions` / `Reflect.preventExtensions`
    /// ([[PreventExtensions]] alone).
    E8PreventExtensions,
    E9Proxy,
    E10ObjectCreate,
    E11ReflectConstruct,
    E15With,
    E21NativeParent,
    B1Exposed,
    B2BufferResize,
    B3Transfer,
    B4Resizable,
}

impl Hard {
    pub fn code(self) -> &'static str {
        match self {
            Hard::E5DefineProperty => "E5",
            Hard::E6SetPrototypeOf => "E6",
            Hard::E7Delete => "E7",
            Hard::E8Freeze | Hard::E8Seal | Hard::E8PreventExtensions => "E8",
            Hard::E9Proxy => "E9",
            Hard::E10ObjectCreate => "E10",
            Hard::E11ReflectConstruct => "E11",
            Hard::E15With => "E15",
            Hard::E21NativeParent => "E21",
            Hard::B1Exposed => "B1",
            Hard::B2BufferResize => "B2",
            Hard::B3Transfer => "B3",
            Hard::B4Resizable => "B4",
        }
    }
}

/// What a builtin protocol touch reads on the touched value: the keys it
/// looks up (getters included) and calls with the value as `this`, and the
/// values it reads. The site that issues the touch knows its protocol (the
/// operator, the syntax or the runtime helper); ECMA-262 fixes each key set.
/// Where the runtime's formatter shows a value (perry-runtime
/// builtins/formatting.rs): its nesting `depth` (a console argument is 0)
/// and the inspect depth `limit` in effect (`INSPECT_DEPTH_LIMIT`, default
/// 2; `%o` 4, `console.dir(x, opts)` the options' depth). An ordinary object
/// past the limit prints as `[Object]` with no read and no hook lookup;
/// nothing is read past `INSPECT_HARD_CAP` (rule R2, `Model::implicit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InspectAt {
    pub depth: u8,
    pub limit: u8,
}

/// formatting.rs:592 / :1502 / :1169: `depth > 10` prints `[...]`.
pub const INSPECT_HARD_CAP: u8 = 10;
/// formatting.rs:226: Node's `util.inspect` default depth.
pub const INSPECT_DEFAULT_LIMIT: u8 = 2;
/// util_format.rs:415: `%o` formats with depth 4.
pub const INSPECT_PCT_O_LIMIT: u8 = 4;

impl InspectAt {
    /// A console argument under the default limit.
    pub const DEFAULT_ARG: InspectAt = InspectAt {
        depth: 0,
        limit: INSPECT_DEFAULT_LIMIT,
    };

    /// A console argument under `limit` (capped: a limit past the hard cap
    /// reads what the cap allows).
    pub const fn arg(limit: u8) -> InspectAt {
        InspectAt {
            depth: 0,
            limit: if limit > INSPECT_HARD_CAP {
                INSPECT_HARD_CAP
            } else {
                limit
            },
        }
    }

    /// The members of a value shown here.
    pub fn member(self) -> InspectAt {
        InspectAt {
            depth: self.depth + 1,
            limit: self.limit,
        }
    }

    /// A function's own properties (formatting.rs:338 `format_jsvalue(v, 1)`).
    pub fn fn_member(self) -> InspectAt {
        InspectAt {
            depth: 1,
            limit: self.limit,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Protocol {
    /// ToPrimitive (ECMA-262 7.1.1), and through it ToString, ToNumber,
    /// ToNumeric and ToPropertyKey: `@@toPrimitive`, else
    /// OrdinaryToPrimitive's `valueOf` and `toString`. What they return is a
    /// primitive or is discarded: nothing runs on it.
    ToPrimitive,
    /// GetIterator (7.4.3): `@@iterator`; it returns an iterator.
    Iterate,
    /// IteratorNext / IteratorClose: `next`, `return`, `throw`; they return
    /// iterator results.
    IterNext,
    /// IteratorComplete / IteratorValue: reads `done` and `value`, calls
    /// nothing.
    IterResult,
    /// Async iteration of a value (the async twin of `Iterate`; undici's
    /// `ReadableStreamFrom`, what a `Response` body that is no stream,
    /// buffer, Blob, FormData or URLSearchParams runs):
    /// `@@asyncIterator`; it returns an async iterator.
    AsyncIterate,
    /// The async iterator's `next()` and `return()`; what each returns is
    /// awaited (its `then` called with the runtime's resolvers, a promise's
    /// settled value adopted, `builtins::adopt`) and the settled value is
    /// an iterator result of byte chunks.
    AsyncIterNext,
    /// An awaited async iterator result: reads `done` and `value`; each is
    /// a byte chunk `Buffer.from` reads (`BufferFrom`).
    AsyncIterResult,
    /// Node's `Buffer.from(object)` (lib/buffer.js `from` / `fromObject` /
    /// `fromArrayLike`): `valueOf()` (what it returns is read the same way)
    /// and `@@toPrimitive("string")` with the value as `this`; `length`,
    /// `buffer`, `type`, `data` and the elements are read, each element
    /// ToNumber'd (here: every own value ToPrimitive'd, a superset).
    BufferFrom,
    /// SerializeJSONProperty (25.5.2.2): step 2 looks up `toJSON` and calls
    /// it; what it returns replaces the value and is serialized by the steps
    /// after it (`JsonValue`). The value itself is, once the lookup may give
    /// a value that is not callable (rule JSON-TOJSON, `Cons::JsonOwn`).
    Json,
    /// SerializeJSONProperty from step 3 on, of a value that is not asked for
    /// `toJSON` (again): its own values are read, each serialized in turn as
    /// a property of its own (`Json`).
    JsonValue,
    /// InstanceofOperator (13.10.2): `@@hasInstance`. OrdinaryHasInstance
    /// reads `prototype`, which no program can make an accessor of a
    /// function (it is non-configurable).
    HasInstance,
    /// [[OwnPropertyKeys]] and for-in enumeration: no lookup on an ordinary
    /// object (a Proxy is ⊤).
    OwnKeys,
    /// The runtime's value formatter on an argument a format specifier may
    /// consume (`console.*`, perry-runtime builtins/formatting.rs and
    /// formatting/util_format.rs): the `[util.inspect.custom]` hook (a
    /// class's under `INSPECT_CUSTOM_METHOD`; an object's symbol-keyed one
    /// is a computed store, which every named key sees), ToPrimitive for
    /// `%s`/`%d`/`%i`/`%f`, and `%j`'s JSON.stringify of the argument
    /// (`Json` on the argument, whose own reads serialize its values).
    /// Every value it shows (own properties, elements, entries) is
    /// formatted as `InspectShown`; what a hook or
    /// `toJSON` returns is formatted in turn. Getters run only under
    /// `console.dir(x, {getters})`; the reads here run them always.
    Inspect(InspectAt),
    /// The runtime's value formatter on a value it shows (`format_jsvalue`,
    /// perry-runtime builtins/formatting.rs; Node lib/internal/util/
    /// inspect.js `formatValue`): the `[util.inspect.custom]` hook only;
    /// no ToPrimitive, `toString` or `toJSON` runs on a shown value (the
    /// coercions belong to the format specifiers, which consume only
    /// arguments). Every value it shows and what a hook returns is
    /// formatted the same way.
    InspectShown(InspectAt),
    /// The formatter showing a Proxy's TARGET (`format_proxy_value`; Node
    /// `formatValue` after `getProxyDetails`): its own values, each
    /// `InspectShown`. No hook is looked up on it here: the Proxy's
    /// `[util.inspect.custom]` is read off the target and called with
    /// `this` = the Proxy (`Model::proxy_inspect_shown`).
    InspectTarget(InspectAt),
    /// Node's `util.inspect(v, { depth: -1 })`, what an argument-type
    /// error's message runs on an object without a named constructor
    /// (lib/internal/errors.js `determineSpecificType`; node 26
    /// lib/internal/util/inspect.js `formatValue` / `formatRaw`): the
    /// `[util.inspect.custom]` hook (what it returns is formatted the same
    /// way), `@@toStringTag`, and for the types it prints before the depth
    /// check an Error's `stack` / `message` / `name` / `errors` / `cause`,
    /// a typed array's `length`, an ArrayBuffer's `byteLength`, a URL's
    /// `href`. Each value read is
    /// formatted the same way and ToString'd. No other key is read: own
    /// values are not shown at depth -1. To name the value it runs
    /// `v instanceof C` for the `constructor` data values on its chain
    /// (`getConstructorName`; `instance_of_reads`) and prints their `name`
    /// (`determineSpecificType`: `'name' in value.constructor`, then its
    /// [[Get]] and ToString).
    ShallowInspect,
    /// StructuredSerialize (HTML 2.7.3), what `structuredClone` runs: a
    /// [[Get]] of every own value (own getters run), each serialized in
    /// turn; it calls nothing else (a function or a Proxy throws).
    Clone,
    /// R-BYTES-OPERAND: the data operand of `fs.writeFileSync` /
    /// `fs.appendFileSync`. The runtime (fs/stream/write_file_input.rs
    /// `write_file_sync_result`; node `validateStringAfterArrayBufferView`,
    /// then `binding.writeBuffer`) takes a String or an ArrayBufferView and
    /// copies its bytes natively: on a typed array, Buffer or DataView
    /// (`TmplKind::BObj`) it runs no [[Get]] (an integer-indexed exotic
    /// object has no index accessors, 10.4.5, and no named accessor is
    /// read), calls nothing, and never writes, detaches, transfers or
    /// wraps the buffer, so the buffer is not observed. It reads
    /// `byteLength` (node's [[Get]] of `data.byteLength`: an accessor there
    /// runs) and the elements (a DataView: none). Every other value (⊤, a marker, a
    /// Proxy, a subclass instance, any other object or function) is
    /// touched exactly as `Any`: the TypeError path may format it.
    BytesOperand,
    /// A runtime helper that reflects over the value or mixes protocols
    /// (a builtin method's argument, a typed-array source, a native
    /// parent constructor's argument): runtime code, which looks up by name
    /// only the keys some runtime protocol names (`runtime_keys`: the
    /// runtime spells every name it looks up, 11-24 decision), and a
    /// function handed to it may be called back with anything.
    Any,
    /// The value is handed to PROGRAM code the model does not run at this
    /// touch (the receiver of an accessor found on an unknown holder): that
    /// code may look up and call any key on it, and a function may be
    /// called back with anything. Where the model runs the code it is
    /// handed to, the touch is `Any`: a `Reflect.get` receiver (the getters
    /// and the Proxy get trap run with it as `this`/Receiver:
    /// `Cons::SuperFrom`), a `JSON.stringify` replacer or space (the runtime
    /// calls the replacer, which the touch itself models: a function is
    /// called back with anything, `json_replacer_calls`; a replacer list is
    /// read, its items ToString-ed).
    Callback,
}

impl Model {
    /// R-BYTES-OPERAND: the protocol a `BytesOperand` touch runs on token
    /// `t`: itself on a typed array, Buffer or DataView the program made
    /// (`TmplKind::BObj`), `Any` on every other value (the sabotage keeps
    /// it on every value).
    pub fn bytes_operand_on(&self, t: Tok, proto: Protocol) -> Protocol {
        if proto != Protocol::BytesOperand || self.bytes_operand_sabotage {
            return proto;
        }
        match self.toks[t as usize] {
            TokKind::Obj(tm, _)
                if t != TOP
                    && !self.is_marker(t)
                    && matches!(
                        self.tmpls[tm as usize].kind,
                        TmplKind::BObj {
                            what: "TypedArray" | "Buffer" | "DataView",
                            ..
                        }
                    ) =>
            {
                proto
            }
            _ => Protocol::Any,
        }
    }
}

impl Protocol {
    pub const ALL: [Protocol; 20] = [
        Protocol::ToPrimitive,
        Protocol::Iterate,
        Protocol::IterNext,
        Protocol::IterResult,
        Protocol::AsyncIterate,
        Protocol::AsyncIterNext,
        Protocol::AsyncIterResult,
        Protocol::BufferFrom,
        Protocol::Json,
        Protocol::JsonValue,
        Protocol::HasInstance,
        Protocol::OwnKeys,
        Protocol::Inspect(InspectAt::DEFAULT_ARG),
        Protocol::InspectShown(InspectAt::DEFAULT_ARG),
        Protocol::InspectTarget(InspectAt::DEFAULT_ARG),
        Protocol::ShallowInspect,
        Protocol::Clone,
        Protocol::BytesOperand,
        Protocol::Any,
        Protocol::Callback,
    ];

    /// Every key a protocol the runtime runs on a value looks up and calls,
    /// or reads and runs a protocol on, on its chain (`keys` and `reads` of
    /// every protocol; `Any` names none of its own). `instance_of_reads`
    /// values only meet InstanceofOperator (ECMA-262 13.10.2), which reads
    /// their `@@hasInstance` and `prototype` and hands them to no code.
    pub fn runtime_keys() -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for p in Protocol::ALL {
            let keys = p.keys().unwrap_or(&[]);
            for &k in keys.iter().chain(p.reads()) {
                if !out.contains(&k) {
                    out.push(k);
                }
            }
        }
        out
    }

    /// The keys looked up and called; `None`: any key.
    pub fn keys(self) -> Option<&'static [&'static str]> {
        Some(match self {
            Protocol::ToPrimitive => &[WK_TO_PRIMITIVE, "valueOf", "toString"],
            Protocol::Iterate => &[crate::builtins::WK_ITERATOR],
            Protocol::IterNext => &["next", "return", "throw"],
            Protocol::AsyncIterate => &[crate::builtins::WK_ASYNC_ITERATOR],
            Protocol::AsyncIterNext => &["next", "return"],
            Protocol::BufferFrom => &["valueOf", WK_TO_PRIMITIVE],
            Protocol::Json => &["toJSON"],
            Protocol::HasInstance => &[WK_HAS_INSTANCE],
            Protocol::Inspect(_) => &[
                INSPECT_CUSTOM_METHOD,
                WK_TO_PRIMITIVE,
                "valueOf",
                "toString",
                "toJSON",
            ],
            Protocol::ShallowInspect | Protocol::InspectShown(_) => &[INSPECT_CUSTOM_METHOD],
            Protocol::IterResult
            | Protocol::AsyncIterResult
            | Protocol::OwnKeys
            | Protocol::InspectTarget(_)
            | Protocol::Clone
            | Protocol::JsonValue
            | Protocol::BytesOperand => &[],
            Protocol::Any | Protocol::Callback => return None,
        })
    }

    /// The keys whose values are read (and touched again for JSON).
    pub fn reads(self) -> &'static [&'static str] {
        match self {
            Protocol::IterResult | Protocol::AsyncIterResult => &["done", "value"],
            Protocol::ShallowInspect => &[
                WK_TO_STRING_TAG,
                "stack",
                "message",
                "name",
                "errors",
                "cause",
                "byteLength",
                "href",
            ],
            _ => &[],
        }
    }

    /// The keys whose values on the touched value's chain the touch runs
    /// InstanceofOperator on, the touched value on the left (a user
    /// `@@hasInstance` gets it as its argument). Node's `getConstructorName`
    /// (lib/internal/util/inspect.js) does so for each own data
    /// `constructor` of the value and its prototypes that is a named
    /// function, until one holds; the read here is the `[[Get]]`'s values
    /// on the whole chain, a superset.
    pub fn instance_of_reads(self) -> &'static [&'static str] {
        match self {
            Protocol::ShallowInspect => &["constructor"],
            _ => &[],
        }
    }

    /// The protocols run on each value the touch reads (`reads`, or every
    /// own value under `reads_all`).
    pub fn read_touches(self) -> &'static [Protocol] {
        match self {
            Protocol::Json | Protocol::JsonValue => &[Protocol::Json],
            Protocol::Inspect(_) => &[Protocol::InspectShown(InspectAt::DEFAULT_ARG)],
            Protocol::InspectShown(_) | Protocol::InspectTarget(_) => {
                &[Protocol::InspectShown(InspectAt::DEFAULT_ARG)]
            }
            Protocol::Clone => &[Protocol::Clone],
            Protocol::AsyncIterResult => &[Protocol::BufferFrom],
            Protocol::BufferFrom => &[Protocol::ToPrimitive],
            Protocol::ShallowInspect => &[Protocol::ShallowInspect, Protocol::ToPrimitive],
            _ => &[],
        }
    }

    /// Every value read off the object is touched again by the same
    /// protocol (JSON serializes it, the formatter shows it).
    pub fn reads_all(self) -> bool {
        matches!(
            self,
            Protocol::Json
                | Protocol::JsonValue
                | Protocol::Inspect(_)
                | Protocol::InspectShown(_)
                | Protocol::InspectTarget(_)
                | Protocol::Clone
                | Protocol::BufferFrom
        )
    }

    /// The use bit of a touch by this protocol (`MARK_TOUCH*`).
    pub fn touch_bit(self) -> u8 {
        match self {
            Protocol::ToPrimitive => MARK_TOUCH_PRIMITIVE,
            Protocol::Iterate => MARK_TOUCH_ITERATE,
            Protocol::IterNext => MARK_TOUCH_ITER_NEXT,
            Protocol::IterResult => MARK_TOUCH_ITER_RESULT,
            Protocol::HasInstance => MARK_TOUCH_HAS_INSTANCE,
            Protocol::Json
            | Protocol::JsonValue
            | Protocol::Inspect(_)
            | Protocol::InspectShown(_)
            | Protocol::InspectTarget(_)
            | Protocol::ShallowInspect
            | Protocol::Clone
            | Protocol::OwnKeys
            | Protocol::AsyncIterate
            | Protocol::AsyncIterNext
            | Protocol::AsyncIterResult
            | Protocol::BufferFrom
            | Protocol::BytesOperand
            | Protocol::Any
            | Protocol::Callback => MARK_TOUCH,
        }
    }

    /// The protocols the touch bits of `uses` name, each once.
    pub fn of_touches(uses: u8) -> impl Iterator<Item = Protocol> {
        [
            Protocol::Any,
            Protocol::ToPrimitive,
            Protocol::Iterate,
            Protocol::IterNext,
            Protocol::IterResult,
            Protocol::HasInstance,
        ]
        .into_iter()
        .filter(move |p| uses & p.touch_bit() != 0)
    }

    /// The protocol run on what the called methods return.
    pub fn of_result(self) -> Option<Protocol> {
        match self {
            Protocol::Iterate => Some(Protocol::IterNext),
            Protocol::IterNext => Some(Protocol::IterResult),
            Protocol::AsyncIterate => Some(Protocol::AsyncIterNext),
            Protocol::AsyncIterNext => Some(Protocol::AsyncIterResult),
            Protocol::BufferFrom => Some(Protocol::BufferFrom),
            // What `toJSON` returns replaces the value (step 2.b): it is not
            // asked for `toJSON` again.
            Protocol::Json => Some(Protocol::JsonValue),
            Protocol::Inspect(at) => Some(Protocol::Inspect(at)),
            Protocol::InspectShown(at) => Some(Protocol::InspectShown(at)),
            Protocol::ShallowInspect => Some(Protocol::ShallowInspect),
            Protocol::Any => Some(Protocol::Any),
            Protocol::Callback => Some(Protocol::Callback),
            Protocol::ToPrimitive
            | Protocol::IterResult
            | Protocol::AsyncIterResult
            | Protocol::HasInstance
            | Protocol::OwnKeys
            | Protocol::InspectTarget(_)
            | Protocol::Clone
            | Protocol::JsonValue
            | Protocol::BytesOperand => None,
        }
    }

    /// What the called methods return is awaited before `of_result` runs
    /// on it (`builtins::adopt`).
    pub fn awaits_result(self) -> bool {
        matches!(self, Protocol::AsyncIterNext)
    }

    /// Where an inspection protocol shows the value (`None`: another protocol).
    pub fn inspect_at(self) -> Option<InspectAt> {
        match self {
            Protocol::Inspect(at) | Protocol::InspectShown(at) | Protocol::InspectTarget(at) => {
                Some(at)
            }
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Protocol::ToPrimitive => "toprimitive",
            Protocol::Iterate => "iterate",
            Protocol::IterNext => "iternext",
            Protocol::IterResult => "iterresult",
            Protocol::AsyncIterate => "asynciterate",
            Protocol::AsyncIterNext => "asynciternext",
            Protocol::AsyncIterResult => "asynciterresult",
            Protocol::BufferFrom => "bufferfrom",
            Protocol::Json => "json",
            Protocol::JsonValue => "jsonvalue",
            Protocol::HasInstance => "hasinstance",
            Protocol::OwnKeys => "ownkeys",
            Protocol::Inspect(_) => "inspect",
            Protocol::InspectShown(_) => "inspectshown",
            Protocol::InspectTarget(_) => "inspecttarget",
            Protocol::ShallowInspect => "shallowinspect",
            Protocol::Clone => "clone",
            Protocol::BytesOperand => "bytesoperand",
            Protocol::Any => "any",
            Protocol::Callback => "callback",
        }
    }
}

/// ToPropertyDescriptor (ECMA-262 6.2.6.5) reads each of these keys of the
/// descriptor with [[Get]], in this order: a getter on any of them runs,
/// with `this` = the descriptor, whichever keys the definition then uses.
pub const DESCRIPTOR_KEYS: [&str; 6] = [
    "enumerable",
    "configurable",
    "value",
    "writable",
    "get",
    "set",
];

/// `Symbol.toPrimitive` / `Symbol.hasInstance` as HIR folds them
/// (`Gen::read_key`).
pub const WK_TO_PRIMITIVE: &str = "@@__perry_wk_toPrimitive";
pub const WK_HAS_INSTANCE: &str = "@@__perry_wk_hasInstance";
pub const WK_TO_STRING_TAG: &str = "@@__perry_wk_toStringTag";
/// The ordered lookups of ToPrimitive followed by Object.prototype.toString.
/// ObjTagProbe uses each position to interpret its result.
/// Rule R-KEY-OBJECT: the bit of an `ObjTagProbe` position that says the
/// probe is ToPropertyKey's (`Model::key_objects`).
pub(crate) const OBJKEY_PROBE: u8 = 0x10;
pub(crate) const OBJECT_TAG_KEYS: [&str; 4] =
    [WK_TO_PRIMITIVE, "toString", "valueOf", WK_TO_STRING_TAG];
/// A class's `[util.inspect.custom]()` as HIR names it (perry-hir
/// lower_decl/class_members.rs); the formatter calls it by that name
/// (`class_method_slot_target`, perry-runtime builtins/formatting.rs).
pub const INSPECT_CUSTOM_METHOD: &str = "__perry_inspect_custom__";

/// Work waiting for a marker to stand for a value of its own.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GuardWake {
    Edge(NodeId, NodeId),
    Rule(NodeId, Cons),
}

/// DECISIONS 118: (function, parameter, into its reach, via, key).
pub type StoreFlowKey = (FnIdx, u32, bool, Option<Atom>, Key);

/// DECISIONS 118: one stored key of a contract function's parameter.
#[derive(Clone, Debug, Default)]
pub struct StoreFlow {
    pub from: Vec<u32>,
    /// DECISIONS 136: what parameter `j`'s argument holds under `via`
    /// (its keyed reach), or reaches (`None`), stored here.
    pub from_reach: Vec<(u32, Option<Atom>)>,
    pub top: bool,
    pub prim: u16,
    /// DECISIONS 176: this unit's values stored here (its own instances,
    /// other units' stand-ins), handed to the caller's unit as a result is
    /// (`Gen::publish_result`); `vals_top` once no contract describes them.
    pub vals: Option<NodeId>,
    pub vals_top: bool,
}

#[derive(Default, Clone, Debug)]
pub struct Node {
    #[cfg(test)]
    pub(crate) packet_owner: Option<crate::summary::packet::Identity>,
    #[cfg(test)]
    pub(crate) packet_interface: Option<(
        crate::summary::packet::Identity,
        crate::summary::packet::Binding,
    )>,
    #[cfg(test)]
    pub(crate) intrinsic_top: Option<String>,
    #[cfg(test)]
    pub(crate) field_origin: Option<crate::summary::packet::FieldOrigin>,
    #[cfg(test)]
    pub(crate) lexical_cell: Option<crate::summary::packet::Cell>,
    pub pts: Pts,
    pub prim: u16,
    pub delta: crate::delta::Pending,
    pub dprim: u16,
    /// The string constants the node may hold (`StrSet`): `STRS_NONE`
    /// without a string, `STRS_TOP` or `STRS_ALL` for any string, else an interned set of
    /// at most `STRS_K` atoms (`Model::str_sets`). Nonzero exactly when
    /// `prim` has `prim::STR`. It only grows. `STRS_RUN` marks a set that
    /// may hold a String a rule made.
    pub strs: StrSet,
    /// The strings last delivered along every out-edge (a pop whose
    /// delivery carried STR, `solve_fixpoint`): each successor holds them,
    /// so a later pop sends only the atoms gained since (`Model::strs_delta`).
    pub strs_sent: StrSet,
    /// `Model::strs_epoch` of the pop that delivered `strs_sent`.
    pub strs_sent_at: u32,
    /// `Model::strs_epoch` when the node's strings went from any string to
    /// a finite set (a reflective one, `strs_join`), dropping the atoms it
    /// held before; 0 when they never did. A finite node's atoms hold every
    /// set it joined since then (`Model::join_strs_delta`).
    pub strs_restart: u32,
    /// Rule SYM-ID (DECISIONS 243 (6)): the identities of the Symbols the
    /// node may hold (`StrSet` of symbol key atoms: `@@__perry_wk_<name>`,
    /// `@@__perry_sf_<s>`, `@@__perry_sy_<site>`): `STRS_NONE` without a
    /// Symbol, `STRS_TOP` for a Symbol of unknown identity. Nonzero exactly
    /// when `prim` has `prim::SYMBOL`. It only grows.
    pub syms: StrSet,
    pub succ: SuccList,
    pub cons: NodeConstraints,
    /// An observation node: a parameter-derived node of a summarized
    /// function's shared body. It holds the union over every call for the
    /// read sites; only read rules apply to it, it never feeds a node that
    /// is not an observation node, and its effects are skipped.
    pub obs: bool,
    /// The run this node belongs to (DECISIONS 44 (b)): an instance + 1, or
    /// `FN_RUN | f` for a function with one body for every call (another
    /// unit's function); 0: none. Its fresh slots, the field nodes of its
    /// argument markers' families, the temporaries of its calls. What it
    /// holds is one run's.
    pub frame: u32,
    /// No value leaves the node (no successor, its rules only use what it
    /// holds): a value entering it reaches no run (DECISIONS 44 (b)).
    pub sink: bool,
    /// The integer interval of the Numbers it holds (`range::Iv`).
    pub range: range::Iv,
    /// Growths of `range` so far (widening, `range::WIDEN_STEPS`).
    pub rsteps: u8,
    /// The code interval of the Strings it holds (`range::CHAR_ANY`: each
    /// is `""` or one code unit); ⊤ says nothing.
    pub crange: range::CodeIv,
    /// Growths of `crange` so far.
    pub csteps: u8,
    /// The node's one-bit fields (`node_flags!` below): read and written
    /// through their accessors.
    flags: u32,
}

// The node record stays at 144 bytes (it is the solve's largest array).
#[cfg(all(not(test), target_pointer_width = "64"))]
const _: () = assert!(std::mem::size_of::<Node>() == 144);

/// One-bit fields of a node, stored as bits of `Node::flags`: `f()` reads
/// one, `set_f(v)` writes it.
macro_rules! node_flags {
    ($($(#[$doc:meta])* $bit:literal $get:ident $set:ident;)*) => {
        impl Node {
            $(
                $(#[$doc])*
                #[inline]
                pub fn $get(&self) -> bool {
                    self.flags & (1 << $bit) != 0
                }
                #[inline]
                pub fn $set(&mut self, v: bool) {
                    if v {
                        self.flags |= 1 << $bit;
                    } else {
                        self.flags &= !(1 << $bit);
                    }
                }
            )*
        }
    };
}

node_flags! {
    /// Refuted own-test evidence, outside the value lattice. Only
    /// OwnTest(Refuted) propagates it; value-copy edges do not.
    0 own_refuted set_own_refuted;
    /// `strs` grew since the node was last popped.
    1 dstrs set_dstrs;
    /// `syms` grew since the node was last popped.
    2 dsyms set_dsyms;
    3 in_wl set_in_wl;
    /// A field node of a marker (its any-key, keyed and all-fields
    /// nodes): it holds the marker's reach markers as themselves.
    4 of_marker set_of_marker;
    /// NATIVE-SITE (widened): a node a builtin model made past the work
    /// bound, shared by every run of the model at its call
    /// (`Model::native_site`): it is of no run (`Model::set_native_frame`).
    5 native_shared set_native_shared;
    /// R-CONST-SRC: a constant source node (`Model::tok_src`,
    /// `Model::prim_src`). It holds its one value and takes no in-edge;
    /// the checked builds assert that. A call other callers join takes
    /// its own node in its place (`Model::own_call_operands`).
    6 const_src set_const_src;
    /// ENUM3: a field node whose key a store or a definition made an
    /// enumerable property of its object (`Model::field`); one only a read
    /// made (`Model::field_r`) is none until a write comes (ECMA-262
    /// 10.1.8.1 OrdinaryGet makes no property; 10.1.11 OrdinaryOwnPropertyKeys
    /// lists the properties there are). Not a class body's method, getter or
    /// setter, nor a class's `prototype` or `constructor` (15.7.14
    /// ClassDefinitionEvaluation, 10.2.8 MakeMethod with enumerable false).
    7 enum_key set_enum_key;
    /// DEADFN15: a rest array arriving here may be reached by another
    /// activation of its function (`Model::rest_front_watch`).
    8 front_watch set_front_watch;
    /// The interval grew since the node was last delivered.
    9 drange set_drange;
    /// The result node of a `Cons::Range` rule: its interval is the rule's.
    10 ruled set_ruled;
    /// The result node of a code-interval rule (`RangeOp::SClip`).
    11 cruled set_cruled;
    /// The node is an int consumer's operand: an element key, a bitwise
    /// operand (`demand`).
    12 int_use set_int_use;
    /// −0 tolerance (`zero_sign`): every use of the node's value is one the
    /// solve sees (an expression the generator classified, a copy, a rule, a
    /// field or element slot, a function's result). A node without it is
    /// used by code the solve does not see, so the sign of a zero it holds
    /// counts as observed.
    13 zs_known set_zs_known;
    /// −0 tolerance: a use observes the sign of a zero the node holds (a
    /// division, `Object.is`, a native argument, any unclassified use).
    14 zs_use set_zs_use;
    /// −0 tolerance: one of its values can reach a use that observes the
    /// sign of a zero (`zero_sign::solve`).
    15 zsign set_zsign;
    /// −0 tolerance: the node keeps its integer interval although it may
    /// hold `-0`, which no use observes (`zero_sign::solve`).
    16 zs_tol set_zs_tol;
    /// Rule INT-OR-NAN (ECMA-262 7.1.4 ToNumber): some Number it holds may
    /// be other than NaN, an infinity, `-0` or an integer in
    /// `[-2^53, 2^53]`. Beside `range`: a node whose interval is top because
    /// it may hold NaN (`++` of a function) keeps the fact that it holds no
    /// fraction. Grows like `range`: a value copy carries it (`Rg::frac`),
    /// any other Number arrival sets it, a rule's result takes it from the
    /// rule only.
    17 frac set_frac;
    /// One of its values can reach an int consumer (`demand::solve`).
    18 int_demand set_int_demand;
    /// A delivery left out a marker that reads as ⊤ here (DECISIONS 42):
    /// this node no longer holds every value of its sources, so it never
    /// takes a source's set by sharing (`copy_to`, `try_copy_delivery`).
    19 dropped set_dropped;
    /// A parameter node (an instance's, a function's): it holds its
    /// argument marker in place of the markers that arrive (DECISIONS 44).
    20 param set_param;
    /// A parameter slot only the instance's calls write: its argument
    /// marker is the caller's argument at each call's result
    /// (DECISIONS 44 (b)).
    21 rel set_rel;
    /// The result node of a run: what it returns of no parameter of the
    /// run leaves through it as one marker (MRK, `Model::crosses`).
    22 result set_result;
    /// Rule R-GATE-RANGE: a gate relay (DEADARM `live-read`, R2
    /// `guard-read`, `gen_expr/regions.rs`). Once its gate opens it holds
    /// its one source's values unchanged, so it holds its source's interval:
    /// a delivery grows it like a rule result (`solve::grow_rule_range`), with
    /// no widening of its own. The source widens where a cycle needs it.
    /// A shared relay (`Node::shared_relay`) too: it holds the join of its
    /// sources' intervals.
    23 relay set_relay;
    /// Rule R-THIS-CALLABLE: a method node whose `this` half runs
    /// (`Cons::ThisTo`): `Model::this_callable` lists the functions it holds.
    24 this_callee set_this_callee;
    /// Rule R-SHARED-RELAY: the node of a relay (`Model::relay_node`). It
    /// holds what its sources hold on the way to where they go.
    25 shared_relay set_shared_relay;
}

/// A store site: where, and whether it is a construction-phase writer for
/// instances of a class whose constructor chain contains it.
#[derive(Clone, Debug)]
pub struct StoreSite {
    pub module: u32,
    /// Rule 3 (`gen::proto_first`): `C.prototype.K = lit` in a static
    /// block of class `C` (the template) that runs before any instance of
    /// `C` or of a subclass can exist.
    pub proto_first: Option<TmplId>,
    pub func: FnIdx,
    pub desc: String,
    /// `this.f = v` in the constructor of this template, before `this`
    /// leaks (construction phase).
    pub ctor_phase_of: Option<TmplId>,
    /// A literal birth initializer (construction by definition).
    pub birth: bool,
    /// `this.f = v` in this function's body before `this` leaks: a
    /// construction-phase writer for `new f()` instances.
    pub ctor_fn: Option<FnIdx>,
    /// DECISIONS 149b: the object stored into is reached from `func`'s
    /// receiver by a chain of loads (`rooted.rs`).
    pub rooted: bool,
    /// DECISIONS 149d: rooted, and the object is a load (not `this`): it
    /// holds a reach marker of the receiver.
    pub deep: bool,
    /// The evaluated key of an indexed source store. Its solved scalar kind
    /// distinguishes element effects from arbitrary named-property writes.
    pub key_value: Option<NodeId>,
    /// SKINROOT11: a same-key copy `D[k] = S[k]` (or through one
    /// `const v = S[k]`), `k` a for-in key (a String) of one version: it
    /// sets D's prototype only under the key `"__proto__"` (B.2.2.1.2), and
    /// then its value is `S["__proto__"]` (10.1.8.1). Gen lowers that case
    /// as its own named store `D["__proto__"] = S["__proto__"]` (another
    /// site); this site's store gives no prototype.
    pub proto_named: bool,
    /// An `Object.assign` copy (20.1.2.1): each key is written by
    /// Set(to, key, v, true), so a source own key `"__proto__"` runs the
    /// Object.prototype setter; a spread / rest copy defines (13.2.5.5).
    pub assign: bool,
    /// An object spread or object rest copy (CopyDataProperties, ECMA-262
    /// 7.3.25): each key is written by CreateDataPropertyOrThrow, a
    /// [[DefineOwnProperty]] that calls no setter, the `__proto__` accessor
    /// included (10.1.6.3): `Model::own_define_site`.
    pub copy_define: bool,
    /// What `Reflect.set(target, key, value, receiver)` writes on its
    /// receiver: a definition (10.1.9.2 step 2, `Model::own_define_site`).
    pub reflect_receiver: bool,
    /// DECISIONS 217 (OPT2): the compiled program checks this [[Set]]
    /// site's key before the write: every site a [[Set]] node with a
    /// non-literal key makes (`perry_hir::proto_key::checked_set_key`, set in
    /// `Gen::expr` through `Gen::set_checked`), an `Object.assign` copy, a
    /// dynamic `Reflect.set`. Without
    /// `--allow-computed-proto-writes` such a site never stores under
    /// `"__proto__"` (`Model::store_into`): the program stops first. Every
    /// other site keeps the Node treatment.
    pub proto_checked: bool,
    /// SKINROOT12: on the named store `D["__proto__"] = S["__proto__"]` of
    /// a same-key copy, the copy's site. That store runs into a receiver
    /// only when the copy's key may be `"__proto__"` there: when the copy's
    /// store into that receiver reaches its `__proto__` case
    /// (`Model::proto_copy_hit`); before that it waits
    /// (`Model::proto_copy_wait`).
    pub proto_of: Option<SiteId>,
    /// RPG1b: where the store runs in its function, when the walk made it
    /// at a statement of a function body: `Some(true)` inside a loop
    /// (body, condition or update), `Some(false)` not. `None`: a site no
    /// body walk ordered (a birth definition, a replay, a parameter
    /// default, a synthetic store); it is never an ordered writer.
    pub in_loop: Option<bool>,
    /// Rule BD-A: the birth store of a constructor's literal-descriptor
    /// define (`CtorPhase::birth_defines`), with the key's attribute entry
    /// (`perry_abi::LAYOUT_KEY_*`): it creates the key, runs no setter, and
    /// a non-enumerable one makes no for-in key.
    pub define_attrs: Option<u8>,
}

#[derive(Default, Clone, Debug)]
pub struct FieldWriters {
    pub ctor: Vec<SiteId>,
    /// Post-birth store sites: a set (one probe per store), walked in
    /// site order (BOUND1 R-WORK).
    pub post: std::collections::BTreeSet<SiteId>,
}

/// The computed-key writers of a template (`Model::any_writers`): birth
/// sites, and post-birth sites with the key each stored under.
#[derive(Clone, Debug, Default)]
pub struct AnyWriters {
    pub ctor: Vec<SiteId>,
    /// Post-birth (site, key) stores: a set (one probe per store), walked
    /// in (site, key) order (BOUND1 R-WORK).
    pub post: std::collections::BTreeSet<(SiteId, Key)>,
}

/// Where the solve work went (PERRY_FACTS_PROFILE only): by the popped node
/// it was spent for (or the phase outside the worklist), by rule kind
/// (inclusive of what the rule triggers), by propagation step, and a growth
/// line every `WorkProfile::STEP` work.
#[derive(Default)]
pub struct WorkProfile {
    /// The work since `at.1` is charged to node `at.0` (`NO_NODE`: phase `at.2`).
    pub at: (NodeId, u64, &'static str),
    pub node: NodeVec<u64>,
    pub phase: FxHashMap<&'static str, u64>,
    /// Rule kind: (applications, work, attach replays, attach replay work).
    pub kind: FxHashMap<&'static str, (u64, u64, u64, u64)>,
    /// Pop charge (delta x constraints), fast copy deliveries, copy visits and
    /// checks, `copy_to` extra.
    pub step: [u64; 4],
    pub next_curve: u64,
    /// Per declared native (`builtins::effects`): the runs of its
    /// declaration and the source call sites they were for.
    pub natives: FxHashMap<&'static str, (u64, crate::pts::FxHashSet<CallId>)>,
}

impl WorkProfile {
    pub const STEP: u64 = 5_000_000;

    /// Work between two growth lines: `PERRY_FACTS_CURVE_STEP`, else `STEP`.
    /// A line counts the rules and edges of every node, so on a large solve
    /// a small step is most of the run's time.
    pub fn step() -> u64 {
        static S: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        *S.get_or_init(|| {
            std::env::var("PERRY_FACTS_CURVE_STEP")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|&v| v > 0)
                .unwrap_or(Self::STEP)
        })
    }
}

/// An object literal with spreads: the keys it defines itself, and per
/// spread site the keys every source so far surely holds (`None`: no source
/// yet). A key is sure when the literal defines it or one spread copies it
/// from every source.
#[derive(Default, Clone, Debug)]
pub struct LitSpread {
    pub named: Vec<Atom>,
    pub sites: Vec<(SiteId, Option<Vec<Atom>>)>,
}

/// DECISIONS 241: the join's values of one function's own properties
/// (`Model::fn_joined`).
#[derive(Default, Clone, Debug)]
pub struct FnJoined {
    pub keys: Vec<(Atom, NodeId)>,
    pub any: Option<NodeId>,
}

/// NATIVE-RUN (CASCADE3): which model a widened builtin run is, for its
/// shared nodes (`Model::native_site_key`): the builtin function or
/// namespace dispatched at the call (`NO_RUN` when the run names none),
/// and its receiver when that is a runtime object (`Object.prototype`, a
/// builtin prototype or namespace; `NO_RUN` for any other receiver). Two
/// models dispatched at one call never share a node: each attaches its
/// own rules to its own nodes. A runtime object's run shares none with a
/// program object's: an effect a model decides for one receiver (an exact
/// key on a runtime object, CASCADE F2) is never applied to the other's
/// values. Runtime objects are finitely many, so the nodes stay finite.
pub type NativeRun = (Tok, Tok);
pub const NO_RUN: Tok = u32::MAX;

/// Rule R-SHARED-RELAY: the relays of one store name (`Model::store_relays`).
#[derive(Default)]
pub struct StoreName {
    /// The name's first receiver node: it is applied directly.
    pub first: Option<NodeId>,
    pub relays: Vec<StoreRelay>,
    /// The relay that stores into an object (index into `relays`).
    pub of_tok: FxHashMap<Tok, u32>,
    /// The relay a receiver node grows: the first one it uses.
    pub home: FxHashMap<NodeId, u32>,
}

/// Node `x` is stored into each object of `covered`, and every receiver node
/// of `users` holds all of them.
pub struct StoreRelay {
    pub x: NodeId,
    pub users: Vec<NodeId>,
    pub is_user: crate::pts::FxHashSet<NodeId>,
    pub covered: Vec<Tok>,
    /// The store applications the relay's store into an object counted
    /// (kind, template, key).
    pub counts: FxHashMap<Tok, Box<[(u8, TmplId, Atom)]>>,
}

/// Rule KEY-REPLAY: the key objects of a key node's whole set (`len`
/// tokens, interned set `set`) that are not the side node's: one that is
/// surely any key (`general`), and those whose chain decides (`open`).
pub struct ObjKeyMemo {
    pub len: u32,
    pub set: Option<u64>,
    pub general: Option<Tok>,
    pub open: Vec<Tok>,
}

/// Rule R-SHARED-RELAY (reads): what a read name has (`Model::load_relays`).
pub enum LoadRelay {
    /// Applied once, directly.
    First,
    /// A reader of the whole set could not take the relay: always direct.
    Never,
    /// Node `x` holds the own fields of `n` different source nodes.
    Made { x: NodeId, n: u32 },
}

/// The relay scope of one application of a read rule
/// (`Model::load_relay_fire`): the receiver's interned set, the read node,
/// whether the application covers the whole set, and the keys it read.
pub struct LoadRelayFire {
    pub set: u64,
    pub dst: NodeId,
    pub whole: bool,
    pub hint: usize,
    pub keys: Vec<LoadRelayUse>,
}

/// One key of a relay scope: the relay `x` (`NO_NODE`: direct), whether
/// this application makes it (`n` counts its sources) or confirms it
/// (`n` is the relay's count, `seen` the sources confirmed).
pub struct LoadRelayUse {
    pub key: Key,
    pub x: NodeId,
    pub make: bool,
    pub n: u32,
    pub seen: Vec<NodeId>,
}
