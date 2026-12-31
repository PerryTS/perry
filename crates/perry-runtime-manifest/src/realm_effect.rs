//! What a built-in function does to its inputs, declared at the runtime's own
//! definition of the function (`#[realm(Path, effects = { ... })]` on the
//! `fn_info!` that builds the body) and carried, typed, into the compiler's
//! realm table. Owned when read from the manifest, borrowed in the generated
//! static: one type, `Cow` fields.
//!
//! Anything a declaration does not state does not happen. A function with no
//! declaration (or with `open`) is unknown code.
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Where a slot starts: the receiver, a positional argument, the arguments
/// from an index on, the function's own result, the value the N-th
/// declared `calls` (0-based, in declaration order) returned, or the
/// function value called itself (`callee`): a closure the runtime made
/// keeps what it captured in internal slots of that value
/// (`islot(callee, self)`: the object whose declaration installed it),
/// which a closure body reads instead of `this`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RealmSlotRoot {
    This,
    Arg(u8),
    Rest(u8),
    /// Final actual argument after spread expansion.
    LastArg,
    Result,
    Returned(u8),
    /// Value of a preceding get_once in this invocation (zero-based).
    Local(u8),
    /// The value the N-th declared `calls` (0-based) threw (`thrown(N)`):
    /// a value only, as `returned(N)` is (`traceSync` keeps what `fn`
    /// threw as `context.error`, then rethrows it).
    Thrown(u8),
    Callee,
    /// A native callable from the realm that owns its declaration.
    Native(RealmName),
    /// A store of program-visible values the realm keeps program-wide: a
    /// provider's (`pool(feather-dom:nodes)`: the nodes of the program's
    /// documents), named by a host-surface manifest (HOSTSURF §1.4.1), or
    /// the runtime realm's own (`pool(node:diagnostics_channel:subscribers)`:
    /// every function subscribed to any channel), named `node:<module>:<what>`
    /// by the declarations that store into it and use it. It holds the union
    /// of everything stored into it and, for a provider's, the births that
    /// declare it.
    Pool(PoolName),
}

/// A static realm reference. A deserialized manifest owns its names for the
/// lifetime of the host table, so slot roots can be copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RealmName(pub &'static str);

/// The qualified name of a host or runtime pool.
pub use RealmName as PoolName;

impl Serialize for RealmName {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for RealmName {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Ok(PoolName(Box::leak(name.into_boxed_str())))
    }
}

/// One step from a slot into what it holds: its elements (array elements,
/// Map/Set entries, iterator values), one named field, or one internal
/// slot of a host object (`islot(s, reason)`: the abort reason of a signal),
/// which no program key names and no [[Get]] reads.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RealmSlotStep {
    /// The elements present: what a Get finds at an index HasProperty held
    /// for, or the elements as a store destination.
    Elems,
    /// What Get(O, k) finds at an index below the length the native read at
    /// its entry, with no HasProperty test before it (`got(s)`: ECMA-262
    /// 23.1.3.12.1 FindViaPredicate step 4.b): the elements, and
    /// `undefined` where the index is absent. A value only: no store goes
    /// there.
    Got,
    /// The values iterating the slot yields (`iterated(s)`): GetIterator,
    /// then each IteratorStepValue (ECMA-262 7.4.3, 7.4.10), as a WebIDL
    /// `sequence<T>` conversion reads them; the iteration protocol calls
    /// are this step's.
    Iterated,
    /// The values of the slot's own enumerable properties (`values(s)`):
    /// EnumerableOwnProperties (ECMA-262 7.3.23), as a WebIDL
    /// `record<K, V>` conversion reads them; an inherited member is never
    /// among them.
    OwnValues,
    /// Any String-keyed own data property of the slot's object that the
    /// native writes (`strkey(this)`): a Web Storage item, which perry
    /// mirrors as a named own property of the storage object
    /// (perry-runtime web_storage.rs `sync_named_property`) except under a
    /// member name of the object's prototype or `length`. A value stored
    /// there is read by every String key but those names.
    StrKey,
    Field(Cow<'static, str>),
    /// An ordinary property keyed by ToPropertyKey of this invocation's argument.
    FieldArg(u8),
    /// A runtime unique symbol identified by its declaring atom index.
    FieldSymbol(u32),
    Internal(Cow<'static, str>),
    /// The prototype of the slot's value (`proto(s)`): ToObject, then
    /// [[GetPrototypeOf]] (ECMA-262 7.1.18, 10.1.1; the `__proto__` getter,
    /// 20.1.3.8.1): an object or `null`. A value only: no store goes there.
    Proto,
}

/// `this`, `arg(0)`, `elems(this)`, `field(arg(0), key)`, ...
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RealmSlot {
    pub root: RealmSlotRoot,
    /// Outermost step last: `elems(field(this, k))` is `[field k, elems]`.
    #[serde(default)]
    pub steps: Cow<'static, [RealmSlotStep]>,
}

/// The coercion and iteration protocols a native may run on a slot: the
/// solver's own protocols minus "any key", which is never declarable.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RealmProtocol {
    ToPrimitive,
    Iterate,
    IterNext,
    IterResult,
    /// Async iteration (`@@asyncIterator`, then the iterator's awaited
    /// `next()` / `return()` results, their `done` and `value` read as
    /// byte chunks): undici's `ReadableStreamFrom`.
    AsyncIterate,
    Json,
    HasInstance,
    OwnKeys,
    /// Node's `util.inspect(v, { depth: -1 })` (an argument-type error's
    /// message on an object without a named constructor): the
    /// `[util.inspect.custom]` hook and the few labels printed before the
    /// depth check; no own value is read.
    ShallowInspect,
    /// Node's `util.inspect(v)` at its default depth (the received value in
    /// an `ERR_OUT_OF_RANGE` message that is no Number or BigInt): the
    /// `[util.inspect.custom]` hook of the value and of each value shown.
    Inspect,
    /// HTML 2.7.3 StructuredSerialize, the poster's side of a message
    /// (`postMessage(v)`, `structuredClone(v)`): a [[Get]] of every own
    /// enumerable String key, deep, so own getters run at the posting
    /// call; it calls nothing else. A function, a symbol or a platform
    /// object that is not serializable is a DataCloneError, which the
    /// declaration lists in its `throws`.
    Clone,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RealmPrim {
    Undefined,
    Null,
    Bool,
    True,
    False,
    Num,
    Str,
    Bigint,
    Symbol,
}

/// What a message clone (`RealmOperand::Clone`) copies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RealmCloneOf {
    /// The values of the slot (`{"clone": <slot>}`), serialized at the
    /// call: a [[Get]] of every own enumerable String key (own getters
    /// run), deep.
    Slot(RealmSlot),
    /// A serialization no program value made (`{"clone": "any"}`, or
    /// `{"clone": {"any": [P, ...]}}`): a message a sender outside the
    /// program posted (another window, worker or process). HTML 2.7.6
    /// StructuredDeserialize makes of it a graph of fresh ordinary objects
    /// and Arrays, Map, Set, Date, RegExp, Error, ArrayBuffer and views,
    /// and fresh platform objects of the listed `[Serializable]` interface
    /// prototypes `P`, holding each other and any primitive but a Symbol
    /// under any key, nested arbitrarily. No getter runs: there is no
    /// source in the program.
    Any(Cow<'static, [Cow<'static, str>]>),
}

impl Serialize for RealmCloneOf {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            Self::Slot(slot) => slot.serialize(s),
            Self::Any(ps) if ps.is_empty() => s.serialize_str("any"),
            Self::Any(ps) => {
                let mut m = s.serialize_map(Some(1))?;
                m.serialize_entry("any", ps)?;
                m.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for RealmCloneOf {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct AnyOf {
            any: Vec<String>,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Form {
            Word(String),
            Any(AnyOf),
            Slot(RealmSlot),
        }
        match Form::deserialize(d)? {
            Form::Word(w) if w == "any" => Ok(Self::Any(Cow::Borrowed(&[]))),
            Form::Word(w) => Err(serde::de::Error::custom(format!(
                "clone(`{w}`): a clone copies a slot or `any`"
            ))),
            Form::Any(a) => Ok(Self::Any(
                a.any.into_iter().map(Cow::Owned).collect::<Vec<_>>().into(),
            )),
            Form::Slot(slot) => Ok(Self::Slot(slot)),
        }
    }
}

/// A value a native passes or returns: primitives of the listed kinds, the
/// value held in a slot, an object born by the call (its prototype is a
/// realm node, or `null`: OrdinaryObjectCreate(null); its elements are the
/// listed slots), the object the species
/// constructor of a slot makes, or one of a few such values.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RealmOperand {
    Prim(Cow<'static, [RealmPrim]>),
    /// A specific JavaScript string passed by the native.
    Str(Cow<'static, str>),
    Integer(i32),
    Slot(RealmSlot),
    /// An array literal in the declaration, with its elements in order. `site`
    /// tells the literals of one declaration apart: the source offset in the
    /// runtime's `realm-v1.json`, a number from 0 in the compiler table.
    Array {
        site: usize,
        items: Cow<'static, [RealmOperand]>,
    },
    Fresh {
        proto: Cow<'static, str>,
        #[serde(default)]
        elems: Cow<'static, [RealmOperand]>,
        /// Own property descriptors in birth order.
        #[serde(default)]
        fields: Cow<'static, [RealmFreshField]>,
        /// Internal slots the call gives the object (`islot` steps read
        /// them), with their values.
        #[serde(default, skip_serializing_if = "no_slots")]
        slots: Cow<'static, [RealmField]>,
        /// Those of `fields` the birth may leave absent (a runtime layout's
        /// optional keys, `born(..)`): own keys, but not definite.
        #[serde(default, skip_serializing_if = "no_keys")]
        optional: Cow<'static, [Cow<'static, str>]>,
    },
    /// A promise born by the call: it fulfills with one of `value` (a
    /// thenable among them is adopted) or rejects with one of `reject`.
    Promise {
        value: Cow<'static, [RealmOperand]>,
        #[serde(default)]
        reject: Cow<'static, [RealmOperand]>,
    },
    /// The host function value the realm declares at this path (a closure
    /// the body makes); its own declaration says what calling it does.
    Native(Cow<'static, str>),
    /// The one host namespace object the realm declares at this path
    /// (`kind = namespace`), which the body returns on every call
    /// (`crypto.<get>`: the cached `node:crypto.webcrypto` namespace).
    Namespace(Cow<'static, str>),
    /// ArraySpeciesCreate on `of`: reads `of.constructor` and its
    /// `@@species`; a program constructor is run as `new C(...args)` and what
    /// it returns is the value, else a fresh Array. `elems` are defined into
    /// it (CreateDataPropertyOrThrow, which runs a Proxy's traps).
    Species {
        of: RealmSlot,
        #[serde(default)]
        args: Cow<'static, [RealmOperand]>,
        #[serde(default)]
        elems: Cow<'static, [RealmSlot]>,
        /// The builtin keeps `of`'s indices (`map`, ECMA-262 23.1.3.21):
        /// ArraySpeciesCreate(O, len) with `len` = LengthOfArrayLike(O)
        /// (ArrayCreate(len) on the default constructor), then an element
        /// defined at each index below `len` that O has (HasProperty, step
        /// 7.b). The default result is an Array of O's length when the call
        /// runs, a hole wherever O lacks the index.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        indices: bool,
    },
    /// BoundFunctionCreate(this, arg(0), rest(1)) (`Function.prototype.bind`):
    /// a bound function exotic object whose target is the receiver, whose
    /// bound `this` is the first argument and whose bound arguments are the
    /// rest. Calling it calls the target with those.
    Bound,
    /// The value `JSON.parse` makes of the text the call reads: ordinary
    /// objects and arrays of such values, and primitives.
    Json,
    /// HTML StructuredSerialize then StructuredDeserialize (a posted
    /// message's clone), born at the call: fresh ordinary objects and
    /// arrays, the built-in objects the algorithm copies, primitives but a
    /// Symbol; never a source object, a program prototype or a function.
    /// `clone(slot)` copies the slot's values, mirroring their own
    /// enumerable keys (a function, symbol or platform object other than a
    /// transferred MessagePort is a DataCloneError); `clone(any)` is what a
    /// sender outside the program posted (`RealmCloneOf::Any`).
    Clone(RealmCloneOf),
    /// A value code the program cannot see supplies: the native hands a
    /// value to unknown code (`escapes`) and gives back what that code
    /// produces (a user body stream that errors).
    Unknown,
    /// The Error object a failed runtime operation makes (the fs errors:
    /// `io_error` / `ebadf_error` / `fs_error`): a realm Error whose own
    /// `message`, `stack`, `name` are strings and whose other own keys
    /// (`errno`, `code`, `syscall`, `path`, `dest`) hold primitives. One
    /// value stands for every such error (wpfacts `Model::runtime_error`).
    RuntimeError,
    /// The one object the runtime keeps per key (`interned(family, prefix =
    /// "tracing:", suffix = ":start", fields = {..})`): the key is the
    /// call's first argument between `prefix` and `suffix`, and every call
    /// with an equal key, through any declaration of the same `family`,
    /// gives the same object (node:diagnostics_channel's `channel(name)`).
    /// It is an ordinary object whose own data `fields` (primitives and
    /// natives only) the runtime defines once, when it makes the object.
    Interned {
        family: Cow<'static, str>,
        #[serde(default)]
        prefix: Cow<'static, str>,
        #[serde(default)]
        suffix: Cow<'static, str>,
        #[serde(default)]
        fields: Cow<'static, [RealmField]>,
    },
    /// The values of `slot` that are instances of `interface` (a
    /// provider-qualified interface, `feather-dom:Element`): an Element of
    /// the nodes pool, not a Text node (HOSTSURF §1.4.2). Host-surface
    /// declarations only.
    Is {
        slot: RealmSlot,
        interface: Cow<'static, str>,
    },
    /// An object born by the call whose interface follows from the tag in
    /// argument `arg` through the provider's tag relation `relation`
    /// (`createElement(tag)`, HOSTSURF §1.4.4): for a constant tag the
    /// interface the relation maps it to, otherwise any interface of the
    /// relation's map or its default. Host-surface declarations only.
    FreshByTag {
        arg: u8,
        relation: Cow<'static, str>,
    },
    /// The realm's global object (one realm, R0; HOSTSURF §2.2): the
    /// `this` a provider calls a timer callback with. Host-surface
    /// declarations only.
    Global,
    /// The slot's elements spread positionally, legal only as the last
    /// argument of a `calls`: the callee's parameter at or past that
    /// position reads the elements, or `undefined` past their end
    /// (`setTimeout(f, t, ...args)`). Host-surface declarations only.
    Spread(RealmSlot),
    /// Any one of these values (at least two; no union inside a union).
    Union(Cow<'static, [RealmOperand]>),
    /// `or(a, b)`: ECMAScript `a || b` (13.13.1): the values of `a` but
    /// `null` and `undefined`, and `b` where `a` may be falsy; a slot of an
    /// argument the call does not pass is `undefined` (node's
    /// `options.X || Default`: http.Server's option classes). Exactly two
    /// members; `b` may be `never` (no value where `a` is falsy).
    Or(Cow<'static, [RealmOperand]>),
    /// No value: the call never returns normally (`returns(never)`, the
    /// whole result: %ThrowTypeError%, ECMA-262 10.2.4.1, throws a realm
    /// TypeError on every call).
    Never,
}

/// Native functions installed as the two halves of an own accessor.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RealmAccessor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub get: Option<Cow<'static, str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<Cow<'static, str>>,
}

/// A fresh object's own property. Internal slots always contain data.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(untagged, deny_unknown_fields)]
pub enum RealmFreshField {
    Data(RealmField),
    Accessor {
        key: Cow<'static, str>,
        accessor: RealmAccessor,
        enumerable: bool,
        configurable: bool,
    },
}

impl RealmFreshField {
    pub fn key(&self) -> &str {
        match self {
            Self::Data(f) => &f.key,
            Self::Accessor { key, .. } => key,
        }
    }

    pub fn data(&self) -> Option<&RealmField> {
        match self {
            Self::Data(f) => Some(f),
            Self::Accessor { .. } => None,
        }
    }
}

/// One own data field of a fresh object: its key and its value.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RealmField {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unique_symbol: Option<u32>,
    pub key: Cow<'static, str>,
    pub value: RealmOperand,
}

/// The position at which a host begins formatting. The tagged argument
/// requires the JSON object `{"rest": N}`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RealmFormatArgs {
    Rest(u8),
}

/// The disjoint alternatives of a bound value tested for undefined and IsCallable.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RealmArmKind {
    Undefined,
    Defined,
    Nullish,
    NonNullish,
    Truthy,
    Falsy,
    True,
    False,
    Array,
    Other,
    Callable,
    OtherDefined,
}

/// The verbs.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RealmEffect {
    /// Bind one property read, reused through local(N) in this invocation.
    GetOnce(RealmSlot),
    /// Compare object identity. A primitive operand cannot be the same object.
    SameObject {
        left: RealmSlot,
        right: RealmSlot,
    },
    /// JavaScript strict equality, also comparing primitive values.
    StrictEqual {
        left: RealmSlot,
        right: RealmSlot,
    },
    /// JavaScript relational comparison, including ToPrimitive of both operands.
    GreaterThan {
        left: RealmSlot,
        right: RealmSlot,
    },
    /// Compare a bound value with an integer literal, using strict equality.
    IsInteger {
        slot: RealmSlot,
        value: i32,
    },
    /// Evaluate an operand once and retain its result in this lexical block.
    Bind(RealmOperand),
    /// Bind the union of the yields of reachable paths in a lexical block.
    Choose(Cow<'static, [RealmEffect]>),
    Yield(RealmOperand),
    /// ToNumeric followed by a step of one in the same numeric type.
    NumericStep {
        slot: RealmSlot,
        increment: bool,
    },
    /// On a matching value of local(N), evaluate the nested effects with that binding narrowed.
    When {
        local: u8,
        kind: RealmArmKind,
        effects: Cow<'static, [RealmEffect]>,
    },
    /// Reads properties of the slots (ordinary [[Get]], [[HasProperty]]),
    /// which may run the program's getters and Proxy traps on them; retains
    /// nothing and calls no function-valued slot as a callback.
    Reads(Cow<'static, [RealmSlot]>),
    /// A host member formats its arguments from this position with `js_util_format`.
    UtilFormat(RealmFormatArgs),
    /// Runs exactly this protocol on the slot.
    Coerce {
        slot: RealmSlot,
        protocol: RealmProtocol,
    },
    /// Calls the function-valued slot with this receiver and arguments. A
    /// bare `rest(N)` as the last argument forwards the call's arguments
    /// from N on, each at its own position (`Function.prototype.call`'s
    /// forwarding: `run(store, fn, ...args)` calls `fn(...args)`).
    Calls {
        callee: RealmSlot,
        this: RealmOperand,
        args: Cow<'static, [RealmOperand]>,
        /// `throws = host`: the callee runs from the event loop (a later
        /// task) or under a catch the host reports (an EventTarget
        /// listener): its throw never reaches the caller.
        #[serde(default, skip_serializing_if = "not_host")]
        host: bool,
        /// For member registration, test this outgoing argument for callability
        /// before looking up the method, and pass only its callable values.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        if_callable: Option<u8>,
        /// `constructs(slot, args = [..])`: [[Construct]] of the slot's
        /// values (newTarget = the constructor) instead of [[Call]]: a realm
        /// constructor runs its declared construct, a program class its
        /// constructor chain (node's `new server[kIncomingMessage](socket)`).
        /// Its object is `returned(N)`, as a call's result is; `this` is
        /// `undefined`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        construct: bool,
    },
    /// Keeps `src` in `dst` (ordinary [[Set]] into elements or a field).
    /// `interface` (host-surface declarations only, a provider-qualified
    /// interface as `is(..)` names one): the argument is converted to that
    /// interface type (WebIDL: a platform object implementing it, else a
    /// TypeError, which the member's `throws` lists), so only the values of
    /// `src` that `is(src, interface)` keeps are stored: the platform
    /// objects of the interface or of an interface inheriting from it. A
    /// program object or primitive among them is not kept and does not
    /// escape through this effect. Without it every value of `src` is kept.
    /// A platform object is one a provider made: a birth, a `fresh(..)`
    /// result, or the object `new I(..)` / `super(..)` makes when the
    /// manifest declares the interface object's `construct`
    /// (`host_surface::HostConstruct`: a program `class X extends I`
    /// instance is then a platform object of `I` and of every interface `I`
    /// inherits from). Without `construct`, such an instance is a program
    /// object and is not kept.
    Stores {
        #[serde(with = "store_source")]
        src: RealmOperand,
        dst: RealmSlot,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interface: Option<Cow<'static, str>>,
    },
    /// `sets_proto(obj, proto)`: sets the [[Prototype]] of the objects in
    /// `obj` to the values of `proto` (`Object.setPrototypeOf(obj, proto)`:
    /// ECMA-262 20.1.2.23, [[SetPrototypeOf]] 10.1.2), which reads and
    /// calls nothing. A later lookup on such an object continues at
    /// `proto`.
    SetsProto {
        obj: RealmSlot,
        proto: RealmSlot,
    },
    /// Hands the slot's values to code no declaration describes
    /// (`performance.mark`'s `detail`): they escape, and what they reach.
    Escapes(RealmSlot),
    /// The body hands the slot's values to `init` of every enabled
    /// async_hooks hook as the resource (`async_hook_slots::init_resource`):
    /// code no declaration describes gets them while a hook may be enabled.
    AsyncResource(RealmSlot),
    /// `stores(fresh)`: the body stores only into objects it creates itself
    /// (a ToObject wrapper, a temporary, its fresh result); it keeps nothing
    /// in an object the program already holds.
    StoresFresh,
    /// `stores_bytes(slot)`: the body copies bytes into the backing store of
    /// the byte views in the slot (a Buffer, a TypedArray, a DataView, an
    /// ArrayBuffer) without a [[Set]]: no program value is kept, no setter
    /// or coercion runs, and a value of any other kind is left as it is. An
    /// element read of a typed array gives its element type whatever its
    /// bytes are (ECMA-262 10.4.5.15 TypedArrayGetElement).
    StoresBytes(RealmSlot),
    /// `detaches(slot)`: the body transfers the buffer of each byte view in
    /// the slot (a TypedArray, a DataView: its [[ViewedArrayBuffer]];
    /// WHATWG Streams TransferArrayBuffer, ECMA-262 25.1.3.5
    /// DetachArrayBuffer): from then on every view of that buffer, the
    /// slot's own and any other, has length 0, reads `undefined` at every
    /// index and drops every store. No program value is kept, nothing runs.
    Detaches(RealmSlot),
    /// `transfer_list(slot)`: the slot holds a transfer list (HTML
    /// StructuredSerializeWithTransfer): an iterable, or an options object
    /// whose `transfer` is the iterable. The body transfers each value the
    /// list yields when iterated (`iterated(slot) | iterated(field(slot,
    /// transfer))`): an ArrayBuffer is detached (every view of it then has
    /// length 0, reads `undefined` and drops every store), a MessagePort
    /// moves to the receiver. The values are marked as
    /// `Worker.prototype.postMessage` marks its own transfer list (wpfacts
    /// `worker_post_message`). No program value is kept; the iteration's
    /// calls are the ones `iterated` makes.
    TransferList(RealmSlot),
    /// What the call returns; several `returns` are a union.
    Returns(RealmOperand),
    /// A synchronous abrupt completion carrying this operand into the caller.
    Throws(RealmOperand),
    /// Compares the slot's values by identity (SameValue, SameValueZero,
    /// IsStrictlyEqual, a Map hash of an object): the program could tell a
    /// copy from the original there. Reads nothing,
    /// keeps nothing.
    Identity(RealmSlot),
    /// Unknown code: today's handling, named.
    Open,
}

// Preserve the existing manifest representation of a slot source.
mod store_source {
    use super::{RealmOperand, RealmSlot};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(value: &RealmOperand, s: S) -> Result<S::Ok, S::Error> {
        match value {
            RealmOperand::Slot(slot) => slot.serialize(s),
            other => other.serialize(s),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<RealmOperand, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Source {
            Slot(RealmSlot),
            Operand(RealmOperand),
        }
        Ok(match Source::deserialize(d)? {
            Source::Slot(s) => RealmOperand::Slot(s),
            Source::Operand(o) => o,
        })
    }
}

impl RealmSlot {
    fn validate(&self, at: &str) -> Result<(), String> {
        for step in self.steps.iter() {
            if let RealmSlotStep::Field(key) | RealmSlotStep::Internal(key) = step
                && key.is_empty()
            {
                return Err(format!("{at}: effect field key is empty"));
            }
        }
        Ok(())
    }
}

/// Spellings that the model can intern as ordinary program string keys.
/// Its private field and symbol sentinels occupy disjoint key spaces.
pub fn representable_string_literal(s: &str) -> bool {
    !s.starts_with('#') && !s.starts_with('\u{1}') && !s.starts_with("@@__perry_")
}

impl RealmOperand {
    fn validate(&self, at: &str, names: &dyn Fn(&str) -> bool) -> Result<(), String> {
        match self {
            Self::Prim(kinds) if kinds.is_empty() => {
                Err(format!("{at}: prim() names no primitive kind"))
            }
            Self::Str(s) if !representable_string_literal(s) => Err(format!(
                "{at}: str({s:?}) uses a reserved model key spelling"
            )),
            Self::Integer(_) | Self::Prim(_) | Self::Str(_) => Ok(()),
            Self::Slot(slot) => slot.validate(at),
            Self::Bound | Self::Json | Self::Unknown | Self::RuntimeError => Ok(()),
            Self::Clone(RealmCloneOf::Slot(slot)) => slot.validate(at),
            Self::Clone(RealmCloneOf::Any(protos)) => match protos.iter().find(|p| !names(p)) {
                Some(p) => Err(format!(
                    "{at}: clone(any) platform prototype {p} is not a realm node"
                )),
                None => Ok(()),
            },
            Self::Never => Err(format!(
                "{at}: `never` is a whole result only: `returns(never)`, alone"
            )),
            Self::Fresh {
                proto,
                elems,
                fields,
                slots,
                optional,
            } => {
                if let Some(k) = optional
                    .iter()
                    .find(|k| !fields.iter().any(|f| f.key() == k.as_ref()))
                {
                    return Err(format!(
                        "{at}: optional key {k} is no field of the fresh object"
                    ));
                }
                if proto != "null" && !names(proto) {
                    return Err(format!(
                        "{at}: fresh object prototype {proto} is not a realm node"
                    ));
                }
                if fields.iter().any(|f| f.key().is_empty())
                    || slots.iter().any(|f| f.key.is_empty())
                {
                    return Err(format!("{at}: fresh field key is empty"));
                }
                for f in fields.iter() {
                    if let RealmFreshField::Accessor { accessor, .. } = f {
                        if accessor.get.is_none() && accessor.set.is_none() {
                            return Err(format!("{at}: accessor needs a getter or setter"));
                        }
                        for path in accessor.get.iter().chain(&accessor.set) {
                            if !names(path) {
                                return Err(format!("{at}: unknown accessor function {path}"));
                            }
                        }
                    }
                }
                elems.iter().try_for_each(|e| e.validate(at, names))?;
                fields
                    .iter()
                    .filter_map(RealmFreshField::data)
                    .chain(slots.iter())
                    .try_for_each(|f| f.value.validate(at, names))
            }
            Self::Promise { value, reject } => {
                if value.is_empty() {
                    return Err(format!("{at}: promise() names no fulfillment value"));
                }
                value
                    .iter()
                    .chain(reject.iter())
                    .try_for_each(|v| v.validate(at, names))
            }
            Self::Namespace(path) => {
                if !names(path) {
                    return Err(format!("{at}: namespace {path} is not a realm node"));
                }
                Ok(())
            }
            Self::Native(path) => {
                if !names(path) {
                    return Err(format!("{at}: native {path} is not a realm node"));
                }
                Ok(())
            }
            Self::Species {
                of, args, elems, ..
            } => {
                of.validate(at)?;
                args.iter().try_for_each(|a| a.validate(at, names))?;
                elems.iter().try_for_each(|slot| slot.validate(at))
            }
            // Which pools, interfaces and relations exist is the
            // manifest's (`host_forms`).
            Self::Is { slot, interface } => {
                if interface.is_empty() {
                    return Err(format!("{at}: is() names no interface"));
                }
                slot.validate(at)
            }
            Self::FreshByTag { relation, .. } => {
                if relation.is_empty() {
                    return Err(format!("{at}: fresh_by_tag() names no relation"));
                }
                Ok(())
            }
            Self::Global => Ok(()),
            Self::Interned { family, fields, .. } => {
                if family.is_empty() {
                    return Err(format!("{at}: interned() names no family"));
                }
                for f in fields.iter() {
                    if f.key.is_empty() {
                        return Err(format!("{at}: interned field key is empty"));
                    }
                    let flat = match &f.value {
                        Self::Union(us) => us
                            .iter()
                            .all(|u| matches!(u, Self::Prim(_) | Self::Str(_) | Self::Native(_))),
                        v => matches!(v, Self::Prim(_) | Self::Str(_) | Self::Native(_)),
                    };
                    if !flat {
                        return Err(format!(
                            "{at}: interned field {} holds a value other than prim(..) or native(..)",
                            f.key
                        ));
                    }
                    f.value.validate(at, names)?;
                }
                Ok(())
            }
            Self::Spread(slot) => slot.validate(at),
            Self::Array { items, .. } => items.iter().try_for_each(|item| item.validate(at, names)),
            Self::Union(members) => {
                if members.len() < 2 {
                    return Err(format!("{at}: a union needs at least two values"));
                }
                if members.iter().any(|m| matches!(m, Self::Union(_))) {
                    return Err(format!("{at}: a union inside a union"));
                }
                members.iter().try_for_each(|m| m.validate(at, names))
            }
            // `or(a, never)`: `a` when truthy, and no value where `a` is
            // falsy (the native made `a` truthy before: a getter's lazily
            // stored object).
            Self::Or(members) => match &members[..] {
                [a, Self::Never] => a.validate(at, names),
                [a, b] => {
                    a.validate(at, names)?;
                    b.validate(at, names)
                }
                _ => Err(format!("{at}: or(a, b) takes exactly two operands")),
            },
        }
    }
}

/// Checks a declaration's effects against the realm graph: `open` stands
/// alone, `result` is only a store destination (or, as it is, a store
/// source), `returned(N)` names one of
/// the declared calls and is only a value (never a callee, read or
/// destination; it may be coerced: `sort` runs ToNumber on its comparator's
/// result), fresh prototypes exist.
pub fn validate_effects(
    at: &str,
    effects: &[RealmEffect],
    names: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    host_forms(at, effects, None)?;
    effect_shapes(at, effects, names)
}

/// What a host-surface manifest declares that its effects may name: its
/// pools, its interfaces and its relations (provider-qualified names).
pub trait HostScope {
    fn pool(&self, name: &str) -> bool;
    fn interface(&self, name: &str) -> bool;
    fn relation(&self, name: &str) -> bool;
}

/// `validate_effects` for a member of a host-surface manifest: the same
/// checks, plus `pool(..)` roots, `is(..)` filters and `fresh_by_tag(..)`
/// results, each naming something the manifest declares (HOSTSURF §1.4).
pub fn validate_host_effects(
    at: &str,
    effects: &[RealmEffect],
    names: &dyn Fn(&str) -> bool,
    host: &dyn HostScope,
) -> Result<(), String> {
    host_forms(at, effects, Some(host))?;
    effect_shapes(at, effects, names)
}

/// The host-surface forms in `effects`: refused without a manifest (the
/// runtime realm declares none), else checked against what it declares.
fn host_forms(
    at: &str,
    effects: &[RealmEffect],
    host: Option<&dyn HostScope>,
) -> Result<(), String> {
    fn form(
        at: &str,
        host: Option<&dyn HostScope>,
        what: &str,
        name: &str,
        declared: fn(&dyn HostScope, &str) -> bool,
    ) -> Result<(), String> {
        match host {
            None => Err(format!(
                "{at}: {what}({name}) is a host-surface form; a runtime realm declaration names none"
            )),
            Some(h) if !declared(h, name) => Err(format!(
                "{at}: {what}({name}) names nothing the host-surface manifest declares"
            )),
            Some(_) => Ok(()),
        }
    }
    let slot = |s: &RealmSlot| match s.root {
        // The runtime realm's own pools (`node:<module>:<what>`).
        RealmSlotRoot::Pool(PoolName(p)) if host.is_none() && runtime_pool(p) => {
            if s.steps.is_empty() {
                Ok(())
            } else {
                Err(format!("{at}: pool({p}) takes no step"))
            }
        }
        RealmSlotRoot::Pool(PoolName(p)) => form(at, host, "pool", p, |h, n| h.pool(n)),
        _ => Ok(()),
    };
    fn operand(
        at: &str,
        host: Option<&dyn HostScope>,
        o: &RealmOperand,
        slot: &dyn Fn(&RealmSlot) -> Result<(), String>,
    ) -> Result<(), String> {
        let each = |os: &[RealmOperand]| os.iter().try_for_each(|o| operand(at, host, o, slot));
        match o {
            RealmOperand::Integer(_)
            | RealmOperand::Prim(_)
            | RealmOperand::Str(_)
            | RealmOperand::Bound
            | RealmOperand::Json
            | RealmOperand::RuntimeError
            | RealmOperand::Unknown
            | RealmOperand::Never
            | RealmOperand::Native(_)
            | RealmOperand::Namespace(_)
            | RealmOperand::Clone(RealmCloneOf::Any(_)) => Ok(()),
            RealmOperand::Clone(RealmCloneOf::Slot(s)) => slot(s),
            RealmOperand::Interned { fields, .. } => fields
                .iter()
                .try_for_each(|f| operand(at, host, &f.value, slot)),
            RealmOperand::Slot(s) => slot(s),
            RealmOperand::Fresh {
                elems,
                fields,
                slots,
                ..
            } => {
                each(&elems[..])?;
                fields
                    .iter()
                    .filter_map(RealmFreshField::data)
                    .chain(slots.iter())
                    .try_for_each(|f| operand(at, host, &f.value, slot))
            }
            RealmOperand::Promise { value, reject } => {
                each(&value[..])?;
                each(&reject[..])
            }
            RealmOperand::Species {
                of, args, elems, ..
            } => {
                slot(of)?;
                each(&args[..])?;
                elems.iter().try_for_each(slot)
            }
            RealmOperand::Array { items: members, .. } | RealmOperand::Union(members) => {
                each(&members[..])
            }
            RealmOperand::Or(members) if members.len() == 2 => each(&members[..]),
            RealmOperand::Or(_) => Err(format!("{at}: or(a, b) takes exactly two operands")),
            RealmOperand::Is { slot: s, interface } => {
                form(at, host, "is", interface, |h, n| h.interface(n))?;
                slot(s)
            }
            RealmOperand::FreshByTag { relation, .. } => {
                form(at, host, "fresh_by_tag", relation, |h, n| h.relation(n))
            }
            RealmOperand::Global => match host {
                None => Err(format!(
                    "{at}: global is a host-surface form; a runtime realm declaration names none"
                )),
                Some(_) => Ok(()),
            },
            RealmOperand::Spread(_) => Err(format!(
                "{at}: spread(..) is legal only as the last argument of a calls"
            )),
        }
    }
    let operand = |o: &RealmOperand| operand(at, host, o, &slot);
    // `spread(..)` as a call's last argument: its slot, in a manifest only.
    let arg = |i: usize, n: usize, o: &RealmOperand| match o {
        RealmOperand::Spread(s) if i + 1 == n => match host {
            None => Err(format!(
                "{at}: spread(..) is a host-surface form; a runtime realm declaration names none"
            )),
            Some(_) => slot(s),
        },
        _ => operand(o),
    };
    effects.iter().try_for_each(|e| match e {
        // A host member, or a runtime console method (`console.log`:
        // `js_util_format` of its arguments).
        RealmEffect::UtilFormat(_) => Ok(()),
        RealmEffect::Bind(value) | RealmEffect::Yield(value) => operand(value),
        RealmEffect::Choose(block) => host_forms(at, block, host),
        RealmEffect::SameObject { left, right }
        | RealmEffect::StrictEqual { left, right }
        | RealmEffect::GreaterThan { left, right } => {
            slot(left)?;
            slot(right)
        }
        RealmEffect::IsInteger { slot: s, .. } | RealmEffect::NumericStep { slot: s, .. } => {
            slot(s)
        }
        RealmEffect::When { effects, .. } => host_forms(at, effects, host),
        RealmEffect::Reads(slots) => slots.iter().try_for_each(slot),
        RealmEffect::Coerce { slot: s, .. } | RealmEffect::GetOnce(s) => slot(s),
        RealmEffect::Calls {
            callee, this, args, ..
        } => {
            slot(callee)?;
            operand(this)?;
            args.iter()
                .enumerate()
                .try_for_each(|(i, o)| arg(i, args.len(), o))
        }
        RealmEffect::Stores {
            src,
            dst,
            interface,
        } => {
            if let Some(i) = interface {
                form(at, host, "stores(.., interface)", i, |h, n| h.interface(n))?;
            }
            operand(src)?;
            slot(dst)
        }
        RealmEffect::SetsProto { obj, proto } => {
            slot(obj)?;
            slot(proto)
        }
        RealmEffect::Escapes(s)
        | RealmEffect::AsyncResource(s)
        | RealmEffect::StoresBytes(s)
        | RealmEffect::Detaches(s)
        | RealmEffect::TransferList(s)
        | RealmEffect::Identity(s) => slot(s),
        RealmEffect::Returns(o) | RealmEffect::Throws(o) => operand(o),
        RealmEffect::StoresFresh | RealmEffect::Open => Ok(()),
    })
}

/// The checks that span the runtime realm's declarations: every pool of
/// its own (`node:<module>:<what>`) is stored into by one declaration and
/// used (called, read, a value) by one, so a misspelt name is no pool of
/// its own; every `interned(family, ..)` of one family defines the same
/// fields (one object per key, whichever declaration makes it).
pub fn validate_realm_wide<'a>(
    decls: impl Iterator<Item = (&'a str, &'a [RealmEffect])>,
) -> Result<(), String> {
    use std::collections::BTreeMap;
    fn operand<'a>(
        o: &'a RealmOperand,
        slots: &mut Vec<&'a RealmSlot>,
        ints: &mut Vec<&'a RealmOperand>,
    ) {
        match o {
            RealmOperand::Slot(s) | RealmOperand::Spread(s) => slots.push(s),
            RealmOperand::Is { slot, .. } => slots.push(slot),
            RealmOperand::Species {
                of, args, elems, ..
            } => {
                slots.push(of);
                slots.extend(elems.iter());
                args.iter().for_each(|a| operand(a, slots, ints));
            }
            RealmOperand::Fresh {
                elems,
                fields,
                slots: ss,
                ..
            } => {
                elems.iter().for_each(|e| operand(e, slots, ints));
                fields
                    .iter()
                    .filter_map(RealmFreshField::data)
                    .chain(ss.iter())
                    .for_each(|f| operand(&f.value, slots, ints));
            }
            RealmOperand::Promise { value, reject } => value
                .iter()
                .chain(reject.iter())
                .for_each(|v| operand(v, slots, ints)),
            RealmOperand::Array { items: us, .. }
            | RealmOperand::Union(us)
            | RealmOperand::Or(us) => us.iter().for_each(|u| operand(u, slots, ints)),
            RealmOperand::Interned { .. } => ints.push(o),
            _ => {}
        }
    }
    let mut stored: BTreeMap<&str, &str> = BTreeMap::new();
    let mut used: BTreeMap<&str, &str> = BTreeMap::new();
    let mut families: BTreeMap<&str, (&str, &[RealmField])> = BTreeMap::new();
    for (at, effects) in decls {
        let mut slots: Vec<&RealmSlot> = Vec::new();
        let mut ints: Vec<&RealmOperand> = Vec::new();
        let mut pending = effects.iter().collect::<Vec<_>>();
        while let Some(e) = pending.pop() {
            match e {
                RealmEffect::Bind(value) | RealmEffect::Yield(value) => {
                    operand(value, &mut slots, &mut ints)
                }
                RealmEffect::Choose(block) => pending.extend(block.iter()),
                RealmEffect::SameObject { left, right }
                | RealmEffect::StrictEqual { left, right }
                | RealmEffect::GreaterThan { left, right } => slots.extend([left, right]),
                RealmEffect::IsInteger { slot, .. } | RealmEffect::NumericStep { slot, .. } => {
                    slots.push(slot)
                }
                RealmEffect::When { effects, .. } => pending.extend(effects.iter()),
                RealmEffect::Stores { src, dst, .. } => {
                    operand(src, &mut slots, &mut ints);
                    if let RealmSlotRoot::Pool(PoolName(p)) = dst.root {
                        stored.insert(p, at);
                    }
                }
                RealmEffect::SetsProto { obj, proto } => slots.extend([obj, proto]),
                RealmEffect::Reads(ss) => slots.extend(ss.iter()),
                RealmEffect::GetOnce(slot)
                | RealmEffect::Coerce { slot, .. }
                | RealmEffect::Escapes(slot)
                | RealmEffect::AsyncResource(slot)
                | RealmEffect::StoresBytes(slot)
                | RealmEffect::Detaches(slot)
                | RealmEffect::TransferList(slot)
                | RealmEffect::Identity(slot) => slots.push(slot),
                RealmEffect::Calls {
                    callee, this, args, ..
                } => {
                    slots.push(callee);
                    operand(this, &mut slots, &mut ints);
                    args.iter().for_each(|a| operand(a, &mut slots, &mut ints));
                }
                RealmEffect::Returns(o) | RealmEffect::Throws(o) => {
                    operand(o, &mut slots, &mut ints)
                }
                RealmEffect::UtilFormat(_) | RealmEffect::StoresFresh | RealmEffect::Open => {}
            }
        }
        for s in slots {
            if let RealmSlotRoot::Pool(PoolName(p)) = s.root {
                used.insert(p, at);
            }
        }
        for i in ints {
            let RealmOperand::Interned { family, fields, .. } = i else {
                unreachable!()
            };
            match families.get(&family[..]) {
                Some((first, f)) if *f != &fields[..] => {
                    return Err(format!(
                        "{at}: interned({family}) defines other fields than at {first}"
                    ));
                }
                Some(_) => {}
                None => {
                    families.insert(family, (at, &fields[..]));
                }
            }
        }
    }
    for (p, at) in stored.iter().filter(|(p, _)| runtime_pool(p)) {
        if !used.contains_key(p) {
            return Err(format!(
                "{at}: pool({p}) is stored into but no declaration uses it"
            ));
        }
    }
    for (p, at) in used.iter().filter(|(p, _)| runtime_pool(p)) {
        if !stored.contains_key(p) {
            return Err(format!(
                "{at}: pool({p}) is used but no declaration stores into it"
            ));
        }
    }
    Ok(())
}

/// A key of runtime-held state (R-HELD): a pool, or an internal slot by
/// name whatever object holds it. The runtime keeps the values a
/// declaration stores there and may call them later from a dispatch helper
/// (`realm_decl! { dispatch = { .. } }` at the helper).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeldKey<'a> {
    Pool(&'a str),
    Internal(&'a str),
}

impl std::fmt::Display for HeldKey<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pool(p) => write!(f, "pool(\"{p}\")"),
            Self::Internal(k) => write!(f, "islot({k})"),
        }
    }
}

/// The held key a slot names: its pool root, else its innermost internal
/// slot step. `None`: ordinary program-visible state.
pub fn held_key(s: &RealmSlot) -> Option<HeldKey<'_>> {
    if let RealmSlotRoot::Pool(PoolName(p)) = s.root {
        return Some(HeldKey::Pool(p));
    }
    s.steps.iter().rev().find_map(|st| match st {
        RealmSlotStep::Internal(k) => Some(HeldKey::Internal(k)),
        _ => None,
    })
}

/// Every held key a slot names anywhere on its path (its pool root and
/// each internal step).
fn held_keys_on<'a>(s: &'a RealmSlot, out: &mut dyn FnMut(HeldKey<'a>)) {
    if let RealmSlotRoot::Pool(PoolName(p)) = s.root {
        out(HeldKey::Pool(p));
    }
    for st in s.steps.iter() {
        if let RealmSlotStep::Internal(k) = st {
            out(HeldKey::Internal(k));
        }
    }
}

/// The held keys `effects` name outside a store destination: a called
/// slot, an argument or receiver, a read, returned, thrown, compared or
/// coerced value, a store's source. R-HELD (i): a key some declaration
/// names this way is one whose runtime callers the model describes (the
/// `perry-gc-effects held` check makes every synchronous caller declare its
/// call); a key named only as a store destination is held for code no
/// declaration describes, so what is stored there escapes.
pub fn held_uses<'a>(effects: &'a [RealmEffect], out: &mut dyn FnMut(HeldKey<'a>)) {
    fn operand<'a>(o: &'a RealmOperand, out: &mut dyn FnMut(HeldKey<'a>)) {
        match o {
            RealmOperand::Slot(s) | RealmOperand::Spread(s) | RealmOperand::Is { slot: s, .. } => {
                held_keys_on(s, out)
            }
            RealmOperand::Clone(RealmCloneOf::Slot(s)) => held_keys_on(s, out),
            RealmOperand::Species {
                of, args, elems, ..
            } => {
                held_keys_on(of, out);
                elems.iter().for_each(|e| held_keys_on(e, out));
                args.iter().for_each(|a| operand(a, out));
            }
            RealmOperand::Fresh {
                elems,
                fields,
                slots,
                ..
            } => {
                elems.iter().for_each(|e| operand(e, out));
                fields
                    .iter()
                    .filter_map(RealmFreshField::data)
                    .chain(slots.iter())
                    .for_each(|f| operand(&f.value, out));
            }
            RealmOperand::Interned { fields, .. } => {
                fields.iter().for_each(|f| operand(&f.value, out))
            }
            RealmOperand::Promise { value, reject } => value
                .iter()
                .chain(reject.iter())
                .for_each(|v| operand(v, out)),
            RealmOperand::Array { items: us, .. }
            | RealmOperand::Union(us)
            | RealmOperand::Or(us) => us.iter().for_each(|u| operand(u, out)),
            RealmOperand::Prim(_)
            | RealmOperand::Str(_)
            | RealmOperand::Integer(_)
            | RealmOperand::Native(_)
            | RealmOperand::Namespace(_)
            | RealmOperand::Bound
            | RealmOperand::Json
            | RealmOperand::Clone(RealmCloneOf::Any(_))
            | RealmOperand::Unknown
            | RealmOperand::RuntimeError
            | RealmOperand::FreshByTag { .. }
            | RealmOperand::Global
            | RealmOperand::Never => {}
        }
    }
    for e in effects {
        match e {
            RealmEffect::Bind(o)
            | RealmEffect::Yield(o)
            | RealmEffect::Returns(o)
            | RealmEffect::Throws(o) => operand(o, out),
            RealmEffect::Choose(block) | RealmEffect::When { effects: block, .. } => {
                held_uses(block, out)
            }
            RealmEffect::SameObject { left, right }
            | RealmEffect::StrictEqual { left, right }
            | RealmEffect::GreaterThan { left, right }
            | RealmEffect::SetsProto {
                obj: left,
                proto: right,
            } => {
                held_keys_on(left, out);
                held_keys_on(right, out);
            }
            RealmEffect::IsInteger { slot, .. }
            | RealmEffect::NumericStep { slot, .. }
            | RealmEffect::GetOnce(slot)
            | RealmEffect::Coerce { slot, .. }
            | RealmEffect::Escapes(slot)
            | RealmEffect::AsyncResource(slot)
            | RealmEffect::StoresBytes(slot)
            | RealmEffect::Detaches(slot)
            | RealmEffect::TransferList(slot)
            | RealmEffect::Identity(slot) => held_keys_on(slot, out),
            RealmEffect::Reads(ss) => ss.iter().for_each(|s| held_keys_on(s, out)),
            RealmEffect::Calls {
                callee, this, args, ..
            } => {
                held_keys_on(callee, out);
                operand(this, out);
                args.iter().for_each(|a| operand(a, out));
            }
            RealmEffect::Stores { src, .. } => operand(src, out),
            RealmEffect::UtilFormat(_) | RealmEffect::StoresFresh | RealmEffect::Open => {}
        }
    }
}

/// The held keys whose values `effects` call: a `calls` whose callee slot
/// names the key (its pool root or an internal step).
pub fn held_calls<'a>(effects: &'a [RealmEffect], out: &mut dyn FnMut(HeldKey<'a>)) {
    for e in effects {
        match e {
            RealmEffect::Choose(block) | RealmEffect::When { effects: block, .. } => {
                held_calls(block, out)
            }
            RealmEffect::Calls { callee, .. } => held_keys_on(callee, out),
            _ => {}
        }
    }
}

/// The held keys `effects` store into (each destination's `held_key`).
pub fn held_stores<'a>(effects: &'a [RealmEffect], out: &mut dyn FnMut(HeldKey<'a>)) {
    for e in effects {
        match e {
            RealmEffect::Choose(block) | RealmEffect::When { effects: block, .. } => {
                held_stores(block, out)
            }
            RealmEffect::Stores { dst, .. } => {
                if let Some(k) = held_key(dst) {
                    out(k)
                }
            }
            _ => {}
        }
    }
}

/// `realm_decl! { dispatch = { .. } }` keys as realm-v1.json spells them
/// (`pool:<name>` / `islot:<name>`), parsed back.
pub fn parse_held_key(text: &str) -> Option<HeldKey<'_>> {
    match text.split_once(':')? {
        ("pool", p) if !p.is_empty() => Some(HeldKey::Pool(p)),
        ("islot", k) if !k.is_empty() => Some(HeldKey::Internal(k)),
        _ => None,
    }
}

/// A pool of the runtime realm itself: `node:<module>:<what>`.
pub fn runtime_pool(name: &str) -> bool {
    name.strip_prefix("node:")
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(module, what)| !module.is_empty() && !what.is_empty())
}

/// The checks `validate_effects` makes on every declaration's effects.
fn effect_shapes(
    at: &str,
    effects: &[RealmEffect],
    names: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let mut literals = Vec::new();
    effect_block(at, effects, names, 0, 0, false, &mut literals)?;
    literals.sort_unstable();
    if literals.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(format!(
            "{at}: two array literals have the same declaration site"
        ));
    }
    Ok(())
}

fn effect_block(
    at: &str,
    effects: &[RealmEffect],
    names: &dyn Fn(&str) -> bool,
    bound: usize,
    prior_calls: usize,
    in_choice: bool,
    literals: &mut Vec<usize>,
) -> Result<(), String> {
    if in_choice
        && effects
            .iter()
            .any(|e| matches!(e, RealmEffect::Open | RealmEffect::Returns(_)))
    {
        return Err(format!("{at}: choose takes executable effects and yields"));
    }
    if effects.len() > 1 && effects.iter().any(|e| matches!(e, RealmEffect::Open)) {
        return Err(format!(
            "{at}: `open` cannot be combined with other effects"
        ));
    }
    let calls = prior_calls
        + effects
            .iter()
            .filter(|e| matches!(e, RealmEffect::Calls { .. }))
            .count();
    let locals = std::cell::Cell::new(bound);
    let mut preceding_calls = prior_calls;
    let value = |slot: &RealmSlot| match slot.root {
        RealmSlotRoot::Local(i) if usize::from(i) >= locals.get() => {
            Err(format!("{at}: local({i}) has no preceding get_once"))
        }
        RealmSlotRoot::Native(RealmName(n)) if !names(n) => {
            Err(format!("{at}: native({n}) is not a declared realm node"))
        }
        RealmSlotRoot::Result => Err(format!(
            "{at}: `result` names the call's own result; only `stores(.. -> ..)` may target it"
        )),
        RealmSlotRoot::Returned(n) if usize::from(n) >= calls => Err(format!(
            "{at}: `returned({n})` names no declared call ({calls} declared)"
        )),
        RealmSlotRoot::Thrown(n) if usize::from(n) >= calls => Err(format!(
            "{at}: `thrown({n})` names no declared call ({calls} declared)"
        )),
        RealmSlotRoot::Thrown(n) if !slot.steps.is_empty() => {
            Err(format!("{at}: `thrown({n})` takes no step"))
        }
        _ => slot.validate(at),
    };
    let not_result = |slot: &RealmSlot| match slot.root {
        RealmSlotRoot::Returned(n) => Err(format!(
            "{at}: `returned({n})` is a value: a store source, a coerced value or an operand only"
        )),
        RealmSlotRoot::Thrown(n) => Err(format!(
            "{at}: `thrown({n})` is a value: a store source, a coerced value or an operand only"
        )),
        _ => value(slot),
    };
    fn inputs<'a>(o: &'a RealmOperand, out: &mut Vec<&'a RealmSlot>, literals: &mut Vec<usize>) {
        match o {
            RealmOperand::Integer(_)
            | RealmOperand::Prim(_)
            | RealmOperand::Str(_)
            | RealmOperand::Bound
            | RealmOperand::Json
            | RealmOperand::RuntimeError
            | RealmOperand::Unknown
            | RealmOperand::Never
            | RealmOperand::Native(_)
            | RealmOperand::Namespace(_)
            | RealmOperand::Interned { .. }
            | RealmOperand::Clone(RealmCloneOf::Any(_)) => {}
            RealmOperand::Slot(slot) | RealmOperand::Clone(RealmCloneOf::Slot(slot)) => {
                out.push(slot)
            }
            RealmOperand::Fresh {
                elems,
                fields,
                slots,
                ..
            } => {
                elems.iter().for_each(|e| inputs(e, out, literals));
                fields
                    .iter()
                    .filter_map(RealmFreshField::data)
                    .chain(slots.iter())
                    .for_each(|f| inputs(&f.value, out, literals));
            }
            RealmOperand::Promise { value, reject } => {
                value
                    .iter()
                    .chain(reject.iter())
                    .for_each(|v| inputs(v, out, literals));
            }
            RealmOperand::Species {
                of, args, elems, ..
            } => {
                out.push(of);
                args.iter().for_each(|a| inputs(a, out, literals));
                out.extend(elems.iter());
            }
            RealmOperand::Array { site, items } => {
                literals.push(*site);
                items.iter().for_each(|item| inputs(item, out, literals));
            }
            RealmOperand::Union(members) | RealmOperand::Or(members) => {
                members.iter().for_each(|m| inputs(m, out, literals))
            }
            RealmOperand::Is { slot, .. } => out.push(slot),
            // An argument: an input of the call, as `arg(i)` always is.
            RealmOperand::FreshByTag { .. } | RealmOperand::Global => {}
            RealmOperand::Spread(slot) => out.push(slot),
        }
    }
    let operand = |o: &RealmOperand, literals: &mut Vec<usize>| {
        o.validate(at, names)?;
        let mut slots = Vec::new();
        inputs(o, &mut slots, literals);
        slots.into_iter().try_for_each(value)
    };
    let mut previous_calls = 0usize;
    for effect in effects {
        // A protocol may Get or Call a property of the object returned by
        // an earlier callback (GetIteratorFromMethod captures its next).
        let read_or_call = |s: &RealmSlot| match s.root {
            RealmSlotRoot::Returned(n)
                if !s.steps.is_empty() && usize::from(n) < previous_calls =>
            {
                value(s)
            }
            _ => not_result(s),
        };
        match effect {
            RealmEffect::Choose(block) => {
                fn yields(e: &RealmEffect) -> bool {
                    match e {
                        RealmEffect::Yield(_) => true,
                        RealmEffect::When { effects, .. } => effects.iter().any(yields),
                        _ => false,
                    }
                }
                if !block.iter().any(yields) {
                    return Err(format!("{at}: choose requires a yield"));
                }
                effect_block(
                    at,
                    block,
                    names,
                    locals.get(),
                    preceding_calls,
                    true,
                    literals,
                )?;
                locals.set(locals.get() + 1);
            }
            RealmEffect::Yield(o) if in_choice => operand(o, literals)?,
            RealmEffect::Yield(_) => return Err(format!("{at}: yield requires a choose block")),
            RealmEffect::Bind(o) => {
                operand(o, literals)?;
                locals.set(locals.get() + 1);
            }
            RealmEffect::SameObject { left, right }
            | RealmEffect::StrictEqual { left, right }
            | RealmEffect::GreaterThan { left, right } => {
                value(left)?;
                value(right)?;
                locals.set(locals.get() + 1);
            }
            RealmEffect::IsInteger { slot, .. } | RealmEffect::NumericStep { slot, .. } => {
                value(slot)?;
                locals.set(locals.get() + 1);
            }
            RealmEffect::When {
                local,
                effects: arm,
                ..
            } => {
                if usize::from(*local) >= locals.get() {
                    return Err(format!(
                        "{at}: when requires a preceding get_once for local({local})"
                    ));
                }
                if arm.is_empty()
                    || arm
                        .iter()
                        .any(|e| matches!(e, RealmEffect::Open | RealmEffect::Returns(_)))
                {
                    return Err(format!("{at}: a when arm must declare executable effects"));
                }
                effect_block(
                    at,
                    arm,
                    names,
                    locals.get(),
                    preceding_calls,
                    in_choice,
                    literals,
                )?;
            }
            RealmEffect::GetOnce(s) => {
                if !matches!(
                    s.steps.last(),
                    Some(
                        RealmSlotStep::Field(_)
                            | RealmSlotStep::FieldArg(_)
                            | RealmSlotStep::FieldSymbol(_)
                    )
                ) {
                    return Err(format!("{at}: get_once requires a property read"));
                }
                value(s)?;
                locals.set(locals.get() + 1);
            }
            RealmEffect::Reads(slots) => {
                if slots.is_empty() {
                    return Err(format!("{at}: reads() names no slot"));
                }
                slots.iter().try_for_each(read_or_call)?;
            }
            // A call's result may be coerced (sort: ToNumber of the comparator's result).
            RealmEffect::Coerce { slot, .. } => value(slot)?,
            RealmEffect::Calls {
                callee,
                this,
                args,
                if_callable,
                construct,
                ..
            } => {
                preceding_calls += 1;
                if *construct
                    && (if_callable.is_some()
                        || !matches!(this, RealmOperand::Prim(p) if **p == [RealmPrim::Undefined]))
                {
                    return Err(format!(
                        "{at}: constructs(..) takes no receiver or if_callable"
                    ));
                }
                if let Some(i) = if_callable {
                    // A registration on the receiver, or on the object the
                    // call makes (`createServer(h)`: `result.on("request", h)`).
                    let receiver_method =
                        matches!(callee.root, RealmSlotRoot::This | RealmSlotRoot::Result)
                            && matches!(&*callee.steps, [RealmSlotStep::Field(_)]);
                    let plain_args = args.iter().all(|arg| match arg {
                        RealmOperand::Prim(_) | RealmOperand::Str(_) => true,
                        RealmOperand::Slot(s) => {
                            s.steps.is_empty()
                                && matches!(s.root, RealmSlotRoot::Arg(_) | RealmSlotRoot::LastArg)
                        }
                        _ => false,
                    });
                    if !receiver_method
                        || !plain_args
                        || !matches!(this, RealmOperand::Slot(s) if s.root == callee.root && s.steps.is_empty())
                        || !matches!(args.get(usize::from(*i)), Some(RealmOperand::Slot(s)) if s.steps.is_empty())
                    {
                        return Err(format!(
                            "{at}: if_callable requires a receiver method and a checked argument slot"
                        ));
                    }
                }
                // A function the result holds may be called later (a
                // signal's `onabort` when its timer fires), with the
                // result as `this`; the result itself is no function the
                // call makes and calls.
                let later = callee.root == RealmSlotRoot::Result && !callee.steps.is_empty();
                if later {
                    callee.validate(at)?;
                } else {
                    read_or_call(callee)?;
                }
                previous_calls += 1;
                match this {
                    RealmOperand::Slot(s) if later && s.root == RealmSlotRoot::Result => {
                        s.validate(at)?
                    }
                    _ => operand(this, literals)?,
                }

                // A callback may be handed the result or what it holds
                // (node's ReadableStream calls `start` with a controller
                // whose stream is the result, `cancel` with the reason the
                // result keeps): an argument may name `result`.
                // A bare `rest(N)` forwards the arguments from N on: the
                // last argument only.
                let forward = |a: &RealmOperand| match a {
                    RealmOperand::Slot(s) => {
                        matches!(s.root, RealmSlotRoot::Rest(_)) && s.steps.is_empty()
                    }
                    _ => false,
                };
                if args.iter().rev().skip(1).any(forward) {
                    return Err(format!(
                        "{at}: a bare `rest(N)` call argument forwards the arguments \
                         from N on: the last argument only"
                    ));
                }
                args.iter().try_for_each(|a| {
                    a.validate(at, names)?;
                    let mut slots = Vec::new();
                    inputs(a, &mut slots, literals);
                    slots.into_iter().try_for_each(|s| match s.root {
                        RealmSlotRoot::Result => s.validate(at),
                        _ => value(s),
                    })
                })?;
            }
            RealmEffect::Stores {
                src,
                dst,
                interface,
            } => {
                if interface.as_deref() == Some("") {
                    return Err(format!("{at}: stores(..) names an empty interface"));
                }
                // The call's own result may be kept as it is (`watchFile`
                // keeps the watcher it returns, which a later call on the
                // same path returns again).
                match src {
                    RealmOperand::Slot(s)
                        if s.root == RealmSlotRoot::Result && s.steps.is_empty() =>
                    {
                        s.validate(at)?
                    }
                    other => operand(other, literals)?,
                }
                // Into the object an earlier `constructs` (or call) made
                // (the parser's [[Set]]s on node's constructed request).
                let into_made = matches!(dst.root, RealmSlotRoot::Returned(n) if usize::from(n) < previous_calls)
                    && !dst.steps.is_empty();
                if let (RealmSlotRoot::Returned(n) | RealmSlotRoot::Thrown(n), false) =
                    (dst.root, into_made)
                {
                    return Err(format!(
                        "{at}: `returned({n})` / `thrown({n})` is a value, not a store destination"
                    ));
                }
                if let RealmSlotRoot::Local(i) = dst.root {
                    value(dst)?;
                    if dst.steps.is_empty() {
                        return Err(format!("{at}: stores requires a destination on local({i})"));
                    }
                }
                dst.validate(at)?;
                if dst.steps.contains(&RealmSlotStep::Proto) {
                    return Err(format!(
                        "{at}: `proto(..)` is a value, not a store destination"
                    ));
                }
                if dst.steps.contains(&RealmSlotStep::Got) {
                    return Err(format!(
                        "{at}: `got(..)` is a value, not a store destination"
                    ));
                }
            }
            // Both are inputs of the call: values, never its result.
            RealmEffect::SetsProto { obj, proto } => {
                value(obj)?;
                value(proto)?;
            }
            // `never` is the whole result: no other `returns` beside it.
            RealmEffect::Returns(RealmOperand::Never) => {
                let returns = effects
                    .iter()
                    .filter(|e| matches!(e, RealmEffect::Returns(_)))
                    .count();
                if returns > 1 {
                    return Err(format!(
                        "{at}: `returns(never)` cannot be combined with another `returns`"
                    ));
                }
            }
            RealmEffect::Returns(value) | RealmEffect::Throws(value) => operand(value, literals)?,
            RealmEffect::Escapes(slot) => not_result(slot)?,
            RealmEffect::StoresBytes(slot)
            | RealmEffect::Detaches(slot)
            | RealmEffect::TransferList(slot) => not_result(slot)?,
            // A constructor can compare a field of the object it is building.
            // The field's value is the identity operand, even for native super.
            RealmEffect::Identity(slot)
                if slot.root == RealmSlotRoot::Result
                    && !slot.steps.is_empty()
                    && slot
                        .steps
                        .iter()
                        .all(|s| matches!(s, RealmSlotStep::Field(_))) =>
            {
                slot.validate(at)?;
            }
            RealmEffect::Identity(slot) => read_or_call(slot)?,
            // The runtime hands over the object it made and returns.
            RealmEffect::AsyncResource(slot) if matches!(slot.root, RealmSlotRoot::Local(_)) => {
                value(slot)?
            }
            RealmEffect::AsyncResource(slot) => slot.validate(at)?,
            RealmEffect::UtilFormat(_) | RealmEffect::StoresFresh | RealmEffect::Open => {}
        }
    }
    Ok(())
}

/// Const Rust for the generated compiler static (no JSON at solve time).
pub mod emit {
    use super::*;

    fn list<T>(items: &[T], f: impl Fn(&T) -> String) -> String {
        format!(
            "::std::borrow::Cow::Borrowed(&[{}])",
            items.iter().map(f).collect::<Vec<_>>().join(", ")
        )
    }

    fn slot(p: &str, s: &RealmSlot) -> String {
        let root = match s.root {
            RealmSlotRoot::LastArg => format!("{p}RealmSlotRoot::LastArg"),
            RealmSlotRoot::This => format!("{p}RealmSlotRoot::This"),
            RealmSlotRoot::Arg(i) => format!("{p}RealmSlotRoot::Arg({i})"),
            RealmSlotRoot::Rest(i) => format!("{p}RealmSlotRoot::Rest({i})"),
            RealmSlotRoot::Result => format!("{p}RealmSlotRoot::Result"),
            RealmSlotRoot::Local(i) => format!("{p}RealmSlotRoot::Local({i})"),
            RealmSlotRoot::Returned(i) => format!("{p}RealmSlotRoot::Returned({i})"),
            RealmSlotRoot::Thrown(i) => format!("{p}RealmSlotRoot::Thrown({i})"),
            RealmSlotRoot::Callee => format!("{p}RealmSlotRoot::Callee"),
            RealmSlotRoot::Native(PoolName(name)) => {
                format!("{p}RealmSlotRoot::Native({p}PoolName({name:?}))")
            }
            RealmSlotRoot::Pool(PoolName(name)) => {
                format!("{p}RealmSlotRoot::Pool({p}PoolName({name:?}))")
            }
        };
        let steps = list(&s.steps, |step| match step {
            RealmSlotStep::Elems => format!("{p}RealmSlotStep::Elems"),
            RealmSlotStep::Got => format!("{p}RealmSlotStep::Got"),
            RealmSlotStep::Iterated => format!("{p}RealmSlotStep::Iterated"),
            RealmSlotStep::OwnValues => format!("{p}RealmSlotStep::OwnValues"),
            RealmSlotStep::StrKey => format!("{p}RealmSlotStep::StrKey"),
            RealmSlotStep::Proto => format!("{p}RealmSlotStep::Proto"),
            RealmSlotStep::FieldSymbol(i) => format!("{p}RealmSlotStep::FieldSymbol({i})"),
            RealmSlotStep::FieldArg(i) => format!("{p}RealmSlotStep::FieldArg({i})"),
            RealmSlotStep::Field(k) => {
                format!("{p}RealmSlotStep::Field(::std::borrow::Cow::Borrowed({k:?}))")
            }
            RealmSlotStep::Internal(k) => {
                format!("{p}RealmSlotStep::Internal(::std::borrow::Cow::Borrowed({k:?}))")
            }
        });
        format!("{p}RealmSlot {{ root: {root}, steps: {steps} }}")
    }

    fn operand(p: &str, o: &RealmOperand) -> String {
        match o {
            RealmOperand::Integer(n) => format!("{p}RealmOperand::Integer({n})"),
            RealmOperand::Prim(kinds) => format!(
                "{p}RealmOperand::Prim({})",
                list(kinds, |k| format!("{p}RealmPrim::{k:?}"))
            ),
            RealmOperand::Str(s) => {
                format!("{p}RealmOperand::Str(::std::borrow::Cow::Borrowed({s:?}))")
            }
            RealmOperand::Slot(s) => format!("{p}RealmOperand::Slot({})", slot(p, s)),
            RealmOperand::Bound => format!("{p}RealmOperand::Bound"),
            RealmOperand::Json => format!("{p}RealmOperand::Json"),
            RealmOperand::RuntimeError => format!("{p}RealmOperand::RuntimeError"),
            RealmOperand::Clone(RealmCloneOf::Slot(s)) => {
                format!(
                    "{p}RealmOperand::Clone({p}RealmCloneOf::Slot({}))",
                    slot(p, s)
                )
            }
            RealmOperand::Clone(RealmCloneOf::Any(protos)) => format!(
                "{p}RealmOperand::Clone({p}RealmCloneOf::Any({}))",
                list(protos, |x| format!("::std::borrow::Cow::Borrowed({x:?})"))
            ),
            RealmOperand::Unknown => format!("{p}RealmOperand::Unknown"),
            RealmOperand::Never => format!("{p}RealmOperand::Never"),
            RealmOperand::Fresh {
                proto,
                elems,
                fields,
                slots,
                optional,
            } => {
                let field = |f: &RealmField| {
                    format!(
                        "{p}RealmField {{ unique_symbol: {:?}, key: ::std::borrow::Cow::Borrowed({:?}), value: {} }}",
                        f.unique_symbol,
                        f.key,
                        operand(p, &f.value)
                    )
                };
                format!(
                    "{p}RealmOperand::Fresh {{ proto: ::std::borrow::Cow::Borrowed({proto:?}), elems: {}, fields: {}, slots: {}, optional: {} }}",
                    list(elems, |e| operand(p, e)),
                    list(fields, |f| match f {
                        RealmFreshField::Data(data) =>
                            format!("{p}RealmFreshField::Data({})", field(data)),
                        RealmFreshField::Accessor {
                            key,
                            accessor,
                            enumerable,
                            configurable,
                        } => {
                            let side = |path: &Option<Cow<'static, str>>| match path {
                                Some(path) => {
                                    format!("Some(::std::borrow::Cow::Borrowed({path:?}))")
                                }
                                None => "None".to_owned(),
                            };
                            format!(
                                "{p}RealmFreshField::Accessor {{ key: ::std::borrow::Cow::Borrowed({key:?}), accessor: {p}RealmAccessor {{ get: {}, set: {} }}, enumerable: {enumerable}, configurable: {configurable} }}",
                                side(&accessor.get),
                                side(&accessor.set)
                            )
                        }
                    }),
                    list(slots, field),
                    list(optional, |k| format!("::std::borrow::Cow::Borrowed({k:?})"))
                )
            }
            RealmOperand::Promise { value, reject } => format!(
                "{p}RealmOperand::Promise {{ value: {}, reject: {} }}",
                list(value, |v| operand(p, v)),
                list(reject, |v| operand(p, v))
            ),
            RealmOperand::Native(path) => {
                format!("{p}RealmOperand::Native(::std::borrow::Cow::Borrowed({path:?}))")
            }
            RealmOperand::Namespace(path) => {
                format!("{p}RealmOperand::Namespace(::std::borrow::Cow::Borrowed({path:?}))")
            }
            RealmOperand::Species {
                of,
                args,
                elems,
                indices,
            } => format!(
                "{p}RealmOperand::Species {{ of: {}, args: {}, elems: {}, indices: {indices} }}",
                slot(p, of),
                list(args, |a| operand(p, a)),
                list(elems, |s| slot(p, s))
            ),
            RealmOperand::Array { site, items } => format!(
                "{p}RealmOperand::Array {{ site: {site}, items: {} }}",
                list(items, |i| operand(p, i))
            ),
            RealmOperand::Union(members) => format!(
                "{p}RealmOperand::Union({})",
                list(members, |m| operand(p, m))
            ),
            RealmOperand::Or(members) => {
                format!("{p}RealmOperand::Or({})", list(members, |m| operand(p, m)))
            }
            RealmOperand::Is { slot: s, interface } => format!(
                "{p}RealmOperand::Is {{ slot: {}, interface: ::std::borrow::Cow::Borrowed({interface:?}) }}",
                slot(p, s)
            ),
            RealmOperand::FreshByTag { arg, relation } => format!(
                "{p}RealmOperand::FreshByTag {{ arg: {arg}, relation: ::std::borrow::Cow::Borrowed({relation:?}) }}"
            ),
            RealmOperand::Global => format!("{p}RealmOperand::Global"),
            RealmOperand::Spread(s) => format!("{p}RealmOperand::Spread({})", slot(p, s)),
            RealmOperand::Interned {
                family,
                prefix,
                suffix,
                fields,
            } => format!(
                "{p}RealmOperand::Interned {{ family: ::std::borrow::Cow::Borrowed({family:?}), prefix: ::std::borrow::Cow::Borrowed({prefix:?}), suffix: ::std::borrow::Cow::Borrowed({suffix:?}), fields: {} }}",
                list(fields, |f: &RealmField| format!(
                    "{p}RealmField {{ unique_symbol: {:?}, key: ::std::borrow::Cow::Borrowed({:?}), value: {} }}",
                    f.unique_symbol,
                    f.key,
                    operand(p, &f.value)
                ))
            ),
        }
    }

    /// `p` is the path prefix of the schema module, e.g. `crate::realm_manifest::`.
    pub fn effects(p: &str, effects: &[RealmEffect]) -> String {
        format!(
            "&[{}]",
            effects
                .iter()
                .map(|e| match e {
                    RealmEffect::Choose(block) => format!("{p}RealmEffect::Choose(std::borrow::Cow::Borrowed({}))", self::effects(p, block)),
                    RealmEffect::Yield(o) => format!("{p}RealmEffect::Yield({})", operand(p, o)),
                    RealmEffect::Bind(o) => format!("{p}RealmEffect::Bind({})", operand(p, o)),
                    RealmEffect::SameObject { left, right } => format!(
                        "{p}RealmEffect::SameObject {{ left: {}, right: {} }}", slot(p, left), slot(p, right)),
                    RealmEffect::StrictEqual { left, right } => format!(
                        "{p}RealmEffect::StrictEqual {{ left: {}, right: {} }}", slot(p, left), slot(p, right)),
                    RealmEffect::GreaterThan { left, right } => format!(
                        "{p}RealmEffect::GreaterThan {{ left: {}, right: {} }}", slot(p, left), slot(p, right)),
                    RealmEffect::IsInteger { slot: s, value } => format!(
                        "{p}RealmEffect::IsInteger {{ slot: {}, value: {value} }}", slot(p, s)),
                    RealmEffect::NumericStep { slot: s, increment } => format!(
                        "{p}RealmEffect::NumericStep {{ slot: {}, increment: {increment} }}", slot(p, s)
                    ),
                    RealmEffect::When { local, kind, effects: arm } => format!(
                        "{p}RealmEffect::When {{ local: {local}, kind: {p}RealmArmKind::{kind:?}, effects: std::borrow::Cow::Borrowed({}) }}",
                        self::effects(p, arm)
                    ),
                    RealmEffect::GetOnce(s) => format!("{p}RealmEffect::GetOnce({})", slot(p, s)),
                    RealmEffect::Reads(slots) =>
                        format!("{p}RealmEffect::Reads({})", list(slots, |s| slot(p, s))),
                    RealmEffect::Coerce { slot: s, protocol } => format!(
                        "{p}RealmEffect::Coerce {{ slot: {}, protocol: {p}RealmProtocol::{protocol:?} }}",
                        slot(p, s)
                    ),
                    RealmEffect::Calls { callee, this, args, host, if_callable, construct } => format!(
                        "{p}RealmEffect::Calls {{ callee: {}, this: {}, args: {}, host: {host}, if_callable: {if_callable:?}, construct: {construct} }}",
                        slot(p, callee),
                        operand(p, this),
                        list(args, |a| operand(p, a))
                    ),
                    RealmEffect::Stores { src, dst, interface } => format!(
                        "{p}RealmEffect::Stores {{ src: {}, dst: {}, interface: {} }}",
                        operand(p, src),
                        slot(p, dst),
                        match interface {
                            Some(i) => format!("Some(::std::borrow::Cow::Borrowed({i:?}))"),
                            None => "None".to_string(),
                        }
                    ),
                    RealmEffect::SetsProto { obj, proto } => format!(
                        "{p}RealmEffect::SetsProto {{ obj: {}, proto: {} }}",
                        slot(p, obj),
                        slot(p, proto)
                    ),
                    RealmEffect::Throws(o) => format!("{p}RealmEffect::Throws({})", operand(p, o)),
                    RealmEffect::Returns(o) => format!("{p}RealmEffect::Returns({})", operand(p, o)),
                    RealmEffect::Escapes(s) => format!("{p}RealmEffect::Escapes({})", slot(p, s)),
                    RealmEffect::AsyncResource(s) => {
                        format!("{p}RealmEffect::AsyncResource({})", slot(p, s))
                    }
                    RealmEffect::UtilFormat(RealmFormatArgs::Rest(rest)) =>
                        format!("{p}RealmEffect::UtilFormat({p}RealmFormatArgs::Rest({rest}))"),
                    RealmEffect::StoresFresh => format!("{p}RealmEffect::StoresFresh"),
                    RealmEffect::StoresBytes(s) => {
                        format!("{p}RealmEffect::StoresBytes({})", slot(p, s))
                    }
                    RealmEffect::Detaches(s) => format!("{p}RealmEffect::Detaches({})", slot(p, s)),
                    RealmEffect::TransferList(s) => {
                        format!("{p}RealmEffect::TransferList({})", slot(p, s))
                    }
                    RealmEffect::Identity(s) => format!("{p}RealmEffect::Identity({})", slot(p, s)),

                    RealmEffect::Open => format!("{p}RealmEffect::Open"),
                })
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

fn no_slots(slots: &[RealmField]) -> bool {
    slots.is_empty()
}

fn no_keys(keys: &[Cow<'static, str>]) -> bool {
    keys.is_empty()
}

fn not_host(host: &bool) -> bool {
    !*host
}

#[cfg(test)]
mod operand_tests {
    use super::*;

    #[test]
    fn bound_reads_must_precede_their_uses_and_array_sites_are_distinct() {
        let local = |i| RealmSlot {
            root: RealmSlotRoot::Local(i),
            steps: Cow::Borrowed(&[]),
        };
        let get = RealmEffect::GetOnce(RealmSlot {
            root: RealmSlotRoot::This,
            steps: vec![RealmSlotStep::Field("list".into())].into(),
        });
        let result = |i| RealmEffect::Returns(RealmOperand::Slot(local(i)));
        assert!(validate_effects("f", &[get.clone(), result(0)], &|_| true).is_ok());
        assert!(validate_effects("f", &[result(0), get.clone()], &|_| true).is_err());
        assert!(validate_effects("f", &[get, result(1)], &|_| true).is_err());
        let array = RealmOperand::Array {
            site: 2,
            items: Cow::Borrowed(&[]),
        };
        let nested = RealmOperand::Array {
            site: 2,
            items: vec![array].into(),
        };
        assert!(validate_effects("f", &[RealmEffect::Returns(nested)], &|_| true).is_err());
    }

    /// `got(s)` is what a Get found: `elems(s)` is the store destination.
    #[test]
    fn got_is_a_value_and_no_store_destination() {
        let store = |step| {
            [RealmEffect::Stores {
                src: RealmOperand::Slot(RealmSlot {
                    root: RealmSlotRoot::Arg(0),
                    steps: Cow::Borrowed(&[]),
                }),
                dst: RealmSlot {
                    root: RealmSlotRoot::This,
                    steps: vec![step].into(),
                },
                interface: None,
            }]
        };
        let names = |_: &str| true;
        assert_eq!(
            validate_effects("t", &store(RealmSlotStep::Elems), &names),
            Ok(())
        );
        let refused = validate_effects("t", &store(RealmSlotStep::Got), &names).unwrap_err();
        assert!(refused.contains("not a store destination"), "{refused}");
    }

    #[test]
    fn identity_names_an_input_of_the_call() {
        let slot = |root| RealmSlot {
            root,
            steps: Cow::Borrowed(&[]),
        };
        let names = |_: &str| true;
        for ok in [
            RealmSlotRoot::This,
            RealmSlotRoot::Arg(0),
            RealmSlotRoot::Rest(1),
        ] {
            validate_effects("t", &[RealmEffect::Identity(slot(ok))], &names).unwrap();
        }
        for bad in [RealmSlotRoot::Result, RealmSlotRoot::Returned(0)] {
            assert!(validate_effects("t", &[RealmEffect::Identity(slot(bad))], &names).is_err());
        }
        let field: RealmEffect = serde_json::from_str(
            r#"{"identity":{"root":"result","steps":[{"field":"state"},{"field":"value"}]}}"#,
        )
        .unwrap();
        validate_effects("t", &[field], &names).unwrap();
        let e: RealmEffect =
            serde_json::from_str(r#"{"identity":{"root":{"arg":0},"steps":["elems"]}}"#).unwrap();
        assert!(matches!(e, RealmEffect::Identity(ref s) if s.root == RealmSlotRoot::Arg(0)));
        assert!(super::emit::effects("p::", &[e]).contains("p::RealmEffect::Identity("));
    }

    #[test]
    fn json_and_unknown_operands_parse_and_round_trip() {
        for (text, want) in [
            ("\"json\"", RealmOperand::Json),
            ("\"unknown\"", RealmOperand::Unknown),
            ("\"runtime_error\"", RealmOperand::RuntimeError),
        ] {
            let got: RealmOperand = serde_json::from_str(text).unwrap();
            assert_eq!(got, want);
            assert_eq!(serde_json::to_string(&got).unwrap(), text);
        }
        let union: RealmOperand = serde_json::from_str(r#"{"union":["json","unknown"]}"#).unwrap();
        assert_eq!(
            union,
            RealmOperand::Union(vec![RealmOperand::Json, RealmOperand::Unknown].into())
        );
        assert!(serde_json::from_str::<RealmOperand>("\"jsonn\"").is_err());
    }

    /// `clone(slot)`, `clone(any)` and `clone({any: [P]})` round-trip;
    /// any other word is refused; `coerce(.., clone)` is the poster's side.
    #[test]
    fn clone_operands_parse_and_round_trip() {
        for text in [
            r#"{"clone":{"root":{"arg":0},"steps":[]}}"#,
            r#"{"clone":"any"}"#,
            r#"{"clone":{"any":["Blob.prototype"]}}"#,
        ] {
            let got: RealmOperand = serde_json::from_str(text).unwrap();
            assert_eq!(serde_json::to_string(&got).unwrap(), text);
        }
        let any: RealmOperand = serde_json::from_str(r#"{"clone":"any"}"#).unwrap();
        assert_eq!(
            any,
            RealmOperand::Clone(RealmCloneOf::Any(Cow::Borrowed(&[])))
        );
        assert!(
            super::emit::effects("p::", &[RealmEffect::Returns(any)])
                .contains("p::RealmOperand::Clone(p::RealmCloneOf::Any(")
        );
        assert!(serde_json::from_str::<RealmOperand>(r#"{"clone":"all"}"#).is_err());
        assert!(serde_json::from_str::<RealmOperand>(r#"{"clone":{"any":["A"],"x":1}}"#).is_err());
        let e: RealmEffect = serde_json::from_str(
            r#"{"coerce":{"slot":{"root":{"arg":0},"steps":[]},"protocol":"clone"}}"#,
        )
        .unwrap();
        assert!(matches!(
            e,
            RealmEffect::Coerce {
                protocol: RealmProtocol::Clone,
                ..
            }
        ));
    }

    /// `fresh(null)`: OrdinaryObjectCreate(null) (ECMA-262 10.1.12), an
    /// object with no prototype (node's `_events`); any other prototype
    /// must be a realm node.
    #[test]
    fn a_fresh_object_may_have_a_null_prototype() {
        let fresh = |proto: &'static str| {
            RealmEffect::Returns(RealmOperand::Fresh {
                proto: Cow::Borrowed(proto),
                elems: Cow::Borrowed(&[]),
                fields: Cow::Borrowed(&[]),
                slots: Cow::Borrowed(&[]),
                optional: Cow::Borrowed(&[]),
            })
        };
        let names = |_: &str| false;
        validate_effects("t", &[fresh("null")], &names).unwrap();
        assert!(validate_effects("t", &[fresh("Nope.prototype")], &names).is_err());
    }

    struct Scope;
    impl HostScope for Scope {
        fn pool(&self, name: &str) -> bool {
            name == "toy:nodes"
        }
        fn interface(&self, name: &str) -> bool {
            name == "toy:Element"
        }
        fn relation(&self, name: &str) -> bool {
            name == "toy:tags"
        }
    }

    /// HOSTSURF §1.4: `pool(..)` roots, `is(..)` filters and
    /// `fresh_by_tag(..)` results parse in their serde spelling, are refused
    /// in a runtime realm declaration, and in a host-surface declaration
    /// must name what the manifest declares.
    #[test]
    fn host_forms_are_host_surface_only() {
        let names = |_: &str| true;
        let parse = |text: &str| -> Vec<RealmEffect> { serde_json::from_str(text).unwrap() };
        let keeps = parse(
            r#"[{"stores":{"src":{"root":{"arg":0}},"dst":{"root":{"pool":"toy:nodes"}}}},
                {"returns":{"slot":{"root":{"arg":0}}}}]"#,
        );
        let finds = parse(
            r#"[{"coerce":{"slot":{"root":{"arg":0}},"protocol":"to_primitive"}},
                {"returns":{"union":[{"prim":["null"]},
                  {"is":{"slot":{"root":{"pool":"toy:nodes"}},"interface":"toy:Element"}}]}}]"#,
        );
        let makes = parse(r#"[{"returns":{"fresh_by_tag":{"arg":0,"relation":"toy:tags"}}}]"#);
        // STORESIS: a store of an interface-typed argument.
        let brands = parse(
            r#"[{"stores":{"src":{"root":{"arg":0}},"dst":{"root":{"pool":"toy:nodes"}},
                "interface":"toy:Element"}}]"#,
        );
        assert!(matches!(
            brands[0],
            RealmEffect::Stores { interface: Some(ref i), .. } if i == "toy:Element"
        ));
        assert!(matches!(
            keeps[0],
            RealmEffect::Stores {
                interface: None,
                ..
            }
        ));
        assert!(!serde_json::to_string(&keeps).unwrap().contains("interface"));
        assert!(matches!(
            keeps[0],
            RealmEffect::Stores { ref dst, .. } if dst.root == RealmSlotRoot::Pool(PoolName("toy:nodes"))
        ));
        for effects in [&keeps, &finds, &makes, &brands] {
            let err = validate_effects("t", effects, &names).unwrap_err();
            assert!(err.contains("host-surface form"), "{err}");
            validate_host_effects("t", effects, &names, &Scope).unwrap();
            let text = serde_json::to_string(effects).unwrap();
            assert_eq!(
                &serde_json::from_str::<Vec<RealmEffect>>(&text).unwrap(),
                effects
            );
        }
        let emitted = super::emit::effects("p::", &finds);
        assert!(
            emitted.contains("p::RealmSlotRoot::Pool(p::PoolName(\"toy:nodes\"))"),
            "{emitted}"
        );
        assert!(emitted.contains("p::RealmOperand::Is {"), "{emitted}");
        let emitted = super::emit::effects("p::", &brands);
        assert!(
            emitted.contains("interface: Some(::std::borrow::Cow::Borrowed(\"toy:Element\"))"),
            "{emitted}"
        );
        assert!(super::emit::effects("p::", &keeps).contains("interface: None"));
        assert!(
            super::emit::effects("p::", &makes).contains("p::RealmOperand::FreshByTag { arg: 0,")
        );
        for unknown in [
            r#"[{"returns":{"slot":{"root":{"pool":"toy:listeners"}}}}]"#,
            r#"[{"returns":{"is":{"slot":{"root":"this"},"interface":"toy:Text"}}}]"#,
            r#"[{"returns":{"fresh_by_tag":{"arg":0,"relation":"toy:svg"}}}]"#,
            r#"[{"stores":{"src":{"root":{"arg":0}},"dst":{"root":"this"},"interface":"toy:Text"}}]"#,
        ] {
            let err = validate_host_effects("t", &parse(unknown), &names, &Scope).unwrap_err();
            assert!(
                err.contains("names nothing the host-surface manifest declares"),
                "{err}"
            );
        }
    }
}
