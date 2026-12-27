//! The abstract model: tokens (abstract values), templates (birth units),
//! functions, nodes, and the constraint vocabulary the solver understands.
//!
//! Every relation here has a one-line text form in the relations dump
//! (`dump::write_relations`), which `scripts/wpfacts_recompute.py` re-solves
//! independently from the same rules (design 6.6).

use crate::pts::{FxHashMap, Pts};

pub type NodeId = u32;
pub type Tok = u32;
pub type TmplId = u32;
pub type FnIdx = u32;
pub type Atom = u32;
pub type CallId = u32;
pub type SiteId = u32;

/// The atom of the element key (`Model::elem_key`).
/// [[ViewedArrayBuffer]] (ECMA-262 23.2.3.2, 25.3.4.1): the ArrayBuffer a
/// typed array, a Buffer or a DataView views, a field of the view object
/// itself. The view's birth writes it, `.buffer` reads it
/// (`builtins::viewed_buffer`); no store ever does.
pub(crate) const VIEWED_BUFFER: &str = "[[ViewedArrayBuffer]]";

pub const ELEM: &str = "#elem";
/// The key of a computed store whose key is a Number or a BigInt and
/// may be a BigInt (ECMA-262 7.1.19: its ToPropertyKey is
/// Number::toString or BigInt::toString, 6.1.6.2.23, an optional "-"
/// and decimal digits). On a typed array it writes the element and the
/// digit names (`Model::store_into`), on any other holder it is an
/// unknown key.
pub const DIGITS: &str = "#digits";
/// The key an element store (`push`, `set.add`) writes on a value that may
/// be a builtin prototype: an index, or no property at all (a collection's
/// entries). A write under it is a write of every key that may be ToString
/// of a Number (`builtins::native_written`, `solve::numeric_key`).
pub const NUM_KEY: &str = "#num";
/// The atom of the iteration key (`Model::iter_key`).
pub const ITER_ELEM: &str = "#iter";
/// The atom of the protocol value key (`Model::yield_key`) and of the
/// builtin `IterResult` field it reads.
pub const YIELD_VALUE: &str = "#yield";

/// `Model::idx_done` rules of DECISIONS 217 (`IdxKey` uses 0-18): a
/// prototype read as a value, a number key's chain (read, call), a
/// computed call's full lookup and numeric own fields, and (plus the primitive bit) a call under
/// ToPropertyKey of `true`/`null`/`undefined`.
pub const IDX_PROTO_VALUE: u16 = 32;
/// A primitive receiver's computed read (`Cons::IdxLoad`, plus the receiver's
/// primitive mask): its key rule attached (`Cons::IdxKey` with `obj` ⊤), a
/// general key's read, a number key's read.
pub const IDX_PRIM_KEY: u16 = 1 << 12;
pub const IDX_PRIM_GENERAL: u16 = 1 << 13;
pub const IDX_PRIM_NUM: u16 = 1 << 14;
pub const IDX_PLAIN_LOAD: u16 = 33;
pub const IDX_PLAIN_CALL: u16 = 34;
pub const IDX_NUM_OWN: u16 = 35;
pub const IDX_CALL_ANY: u16 = 36;
pub const IDX_CALL_NUM_OWN: u16 = 37;
/// A constant index read of an index-exact object (`Model::exact_index_slot`).
pub const IDX_NUM_EXACT: u16 = 39;
pub const IDX_CALL_NAMED: u16 = 64;
/// The `IdxMCall` guards: a token receiver's key rule attached
/// (`Cons::IdxKeyCall` on the key node), and (plus the primitive mask) a
/// primitive receiver's. Each guarded action has its own tag: the
/// `IdxKeyCall` run of a primitive receiver is `128 | mask` on the same
/// (key node, ⊤, call), and `IdxLoad` holds tag 0 with a load's dst in the
/// call's slot.
pub const IDX_MCALL_TOKEN: u16 = 38;
pub const IDX_MCALL_PRIM: u16 = 256;
/// `idx_done` tags of the own-only read (`Cons::IdxOwnLoad`): its key rule
/// attached, a token key's full lookup, a string/symbol key, a number key,
/// the gate fired; 46, 47, 48: a `true`/`false`, `null`, `undefined` key.
pub const IDX_OWN_KEY: u16 = 41;
pub const IDX_OWN_ANY: u16 = 42;
pub const IDX_OWN_STR: u16 = 43;
pub const IDX_OWN_NUM: u16 = 44;
pub const IDX_OWN_GATE: u16 = 45;
/// ENUM1: an enumerable-key read of a built-in object (`Cons::EnumChain`).
pub const IDX_ENUM_READ: u16 = 65;
pub const IDX_ENUM_CHAIN: u16 = 66;
/// An index store watched for the hole it may leave (`Cons::IndexHoleIn`).
pub const IDX_HOLE_IN: u16 = 67;
/// `Model::instanceof_walk`: the chain walk of one `instanceof` left side.
pub const IDX_INSTANCEOF_WALK: u16 = 68;
/// `Model::instanceof_prototype`: the Get of `prototype` of one right side.
pub const IDX_INSTANCEOF_PROTO: u16 = 75;
/// `builtins::concat_operand`: the Gets of one `concat` argument.
pub const IDX_CONCAT_OPERAND: u16 = 76;
/// R-B1-CONV: the watch of one view's buffer (`Model::conv_buffer_watch`).
pub const IDX_CONV_BUFFER_WATCH: u16 = 74;
pub const IDX_OWN_PRIM: u16 = 46;
/// `Cons::Spread` of a String source: the store of its characters (10.4.3).
pub const IDX_SPREAD_STR: u16 = 47;
/// P-PROTOKEY: an `IdxKey` read under a key that may be a reflective own key
/// (`Model::key_may_be_reflective`).
pub const IDX_REFL_KEY: u16 = 70;
/// KEY-SYM-READ: the general lookup of a computed read (`IdxKey`) or call
/// (`IdxKeyCall`) whose key is Symbols only there, under the any-Symbol
/// shape; `IDX_PRIM_SYM | mask` on a primitive receiver.
pub const IDX_SYM_KEY: u16 = 71;
pub const IDX_CALL_SYM: u16 = 72;
pub const IDX_PRIM_SYM: u16 = 1 << 15;
/// Method call at a known literal index with its own element node.
pub const IDX_CALL_NUM_EXACT: u16 = 73;

/// Token 0 is ⊤: a value produced or touched by code the analysis does not
/// model. Its presence in a node means "any escaped object or anything else".
pub const TOP: Tok = 0;

/// The context of a template's own token (`TokKind::Obj`).
pub const NO_CTX: CallId = u32::MAX;

/// Rule EE-ONCE: what a once wrapper captured (perry-runtime `once_wrap`:
/// target, type, listener) and the event key its registrations named.
#[derive(Clone, Debug)]
pub struct OnceWrap {
    /// The emitter of the first registration.
    pub origin: Tok,
    pub target: NodeId,
    pub ty: NodeId,
    pub listener: NodeId,
    pub key: Key,
    /// The call that removes the wrapper, and the key it removes it under
    /// (`builtins::once_removal`).
    pub removal: Option<(CallId, Key)>,
}

/// The parts `Cons::EventsPart` keeps (rule EE-ADD).
pub mod events_part {
    /// The `_events` maps of the program: objects and markers, no ⊤.
    pub const MAP: u8 = 0;
    /// Of `events[type]`: `typeof` "function"; ⊤ and markers.
    pub const FN: u8 = 1;
    /// Of `events[type]`: the other objects (a list); ⊤ and markers.
    pub const LIST: u8 = 2;
    /// Of `_events`: its primitives only, no token (rule EE-NEW).
    pub const PRIM: u8 = 3;
    /// Of an emitter: the objects of the program (a fact unit's template)
    /// and markers, whose `_events` the program may leave unset (rule EE-NEW);
    /// no ⊤, no realm-born object (the runtime always gave it a map).
    pub const OWNER: u8 = 4;
    /// Rule EE-STORE: of a value a program stores into an emitter's own
    /// runtime map (`[[EventsOwner]]`), the lists that are no mirror list
    /// (`[[EventsListOwner]]`); ⊤ and markers.
    pub const STORED_LIST: u8 = 5;
    /// Rule EE-STORE: the mirror lists alone.
    pub const MIRROR_LIST: u8 = 6;
    /// Rule EE-STORE: the runtime maps an emitter's birth made
    /// (`[[EventsOwner]]`) alone.
    pub const OWNED_MAP: u8 = 7;
}

/// Primitive kind bits carried next to the object tokens of a node.
/// What a test value must be able to hold for a [`Cons::Guard`] to let its
/// branch through. ⊤ and parameter or argument markers (another unit's or
/// an unseen caller's value) can hold anything; every other token is an
/// object or a function: truthy, neither `undefined` nor `null`, and no
/// String (its ToPrimitive may return one or a number).
pub mod guard;

pub mod prim {
    pub const NUM: u16 = 1 << 0;
    pub const STR: u16 = 1 << 1;
    /// A Boolean is one of two kinds, `true` and `false` (ECMA-262 6.1.2):
    /// a literal holds one, every other producer of a Boolean both (`BOOL`).
    /// Bit 7 is the contract section's object bit (`derive::KindFacts::mask`).
    pub const TRUE: u16 = 1 << 2;
    pub const FALSE: u16 = 1 << 8;
    pub const BOOL: u16 = TRUE | FALSE;
    pub const NULL: u16 = 1 << 3;
    pub const UNDEF: u16 = 1 << 4;
    pub const BIGINT: u16 = 1 << 5;
    pub const SYMBOL: u16 = 1 << 6;
    /// The decline sentinel of a settled resume (`AsyncStepResumeNow`): no
    /// language value, so no Number, String or Boolean. Only the binding the
    /// probe stores and the `AsyncStepDeclined` test of it see it; the
    /// not-declined branch reads the settled value through
    /// `AsyncStepAdmitted`. Not in `ALL`.
    pub const DECLINED: u16 = 1 << 9;
    /// An i32-ranged number (only a subset of NUM; slice 1 never proves it,
    /// the bit exists so the dump format is stable for slice 3).
    pub const ALL: u16 = NUM | STR | BOOL | NULL | UNDEF | BIGINT | SYMBOL;
    /// The primitives of JSON text (ECMA-262 25.5.1, 25.5.1 ParseJSON).
    pub const JSON: u16 = NUM | STR | BOOL | NULL;

    pub fn name(bits: u16) -> String {
        let mut v = Vec::new();
        let bn = match bits & BOOL {
            BOOL => "bool",
            TRUE => "true",
            _ => "false",
        };
        for (b, n) in [
            (NUM, "num"),
            (STR, "str"),
            (bits & BOOL, bn),
            (NULL, "null"),
            (UNDEF, "undef"),
            (BIGINT, "bigint"),
            (SYMBOL, "symbol"),
            (DECLINED, "declined"),
        ] {
            if bits & b != 0 {
                v.push(n);
            }
        }
        v.join("|")
    }
}

/// Global builtin namespaces and constructors the HIR can name as a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BuiltinNs {
    Object,
    Reflect,
    Array,
    Json,
    Math,
    Promise,
    Console,
    GlobalThis,
    Process,
    Error,
    /// A NativeError constructor (ECMA-262 20.5.6: `EvalError`, `RangeError`,
    /// `ReferenceError`, `SyntaxError`, `TypeError`, `URIError`), by its
    /// global name: its own prototype object, its [[Prototype]] `Error`.
    NativeError(&'static str),
    AggregateError,
    Date,
    RegExp,
    /// `%TypedArray%` (ECMA-262 23.2.1), the [[Prototype]] of every
    /// concrete typed-array constructor.
    TypedArray,
    /// A concrete typed-array constructor (`Uint8Array`, ECMA-262 23.2.6),
    /// by its global name: its own prototype object, its [[Prototype]]
    /// `%TypedArray%`.
    TypedArrayKind(&'static str),
    DataView,
    ArrayBuffer,
    SharedArrayBuffer,
    Symbol,
    Number,
    BigInt,
    String,
    Boolean,
    Function,
    /// `Map`: `new` builds a collection of the entries' contents.
    Map,
    /// `Set`: `new` builds a collection of the values.
    Set,
    /// `WeakMap`: as `Map`, with the members of `%WeakMap.prototype%`.
    WeakMap,
    /// `WeakSet`: as `Set`, with the members of `%WeakSet.prototype%`.
    WeakSet,
    /// `Iterator`: the ES2025 global constructor whose `prototype` is `%IteratorPrototype%`.
    Iterator,
    /// The program's `require` from `module.createRequire` (one per
    /// program: every CommonJS wrapper shares it). A call resolves its
    /// constant specifier ([`Model::call_lit`]): a compiled module's path
    /// gives that module's exports; anything else is the unknown loader.
    Require,
    /// A method of `Object.prototype` read as a value under a key that may
    /// name any of them (`o[k]` on an object whose chain ends there): one of
    /// `hasOwnProperty`, `valueOf`, `__defineGetter__` ... A call runs each
    /// one's effect on its receiver (`proto_method`); none is a constructor.
    ObjectProtoMethod,
    /// `Object.prototype`'s own method under its own key, read as a value
    /// (`Object.prototype.hasOwnProperty`): one no builtin prototype
    /// overrides ([`ProtoOwn`]), so every builtin prototype
    /// reads it there. A call is that method's call on its receiver
    /// (`object_proto_own_call`); `call`/`apply`/`bind` are
    /// `Function.prototype`'s. Not a constructor.
    ///
    /// The method is named by [`ProtoOwn`], not by an atom: builtin tokens
    /// are shared between the units' models, whose atom tables differ.
    ObjectProtoOwn(ProtoOwn),
    /// `process.stdout`, `process.stderr`, `process.stdin`: host objects
    /// perry's runtime creates once (`js_process_stdout` ...), each one
    /// token. Their described members (`members::ns_statics`) are the
    /// runtime's natives until a store reaches the key (`builtins::host_written`).
    Stdout,
    Stderr,
    Stdin,
    /// The boxed registry id returned by the stdin readline operations.
    /// The process namespace's stdin stream has a separate identity.
    ReadlineStdinHandle,
    /// A node module object (`require("fs")`, `import * as fs from "fs"`):
    /// the realm's namespace declaration of that name (`node:fs`), one object
    /// per program (node: `require("fs") === require("node:fs")`). Its
    /// members are the realm's declared natives until a store reaches the
    /// key; it describes no other key (an undeclared key reads ⊤).
    Module(&'static str),
    Other,
}

/// The `Object.prototype` methods no builtin prototype overrides
/// (`BuiltinNs::ObjectProtoOwn`): under their key every builtin prototype
/// chain reads `Object.prototype`'s own. Each only reads: `hasOwnProperty` /
/// `propertyIsEnumerable` convert their key (ToPropertyKey) and test an own
/// property of ToObject(this); `isPrototypeOf` walks its argument's chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProtoOwn {
    HasOwnProperty,
    PropertyIsEnumerable,
    IsPrototypeOf,
}

impl ProtoOwn {
    /// Its key on `Object.prototype` (the inverse of `of_name`).
    pub fn key(self) -> &'static str {
        match self {
            ProtoOwn::HasOwnProperty => "hasOwnProperty",
            ProtoOwn::PropertyIsEnumerable => "propertyIsEnumerable",
            ProtoOwn::IsPrototypeOf => "isPrototypeOf",
        }
    }

    pub fn of_name(name: &str) -> Option<ProtoOwn> {
        Some(match name {
            "hasOwnProperty" => ProtoOwn::HasOwnProperty,
            "propertyIsEnumerable" => ProtoOwn::PropertyIsEnumerable,
            "isPrototypeOf" => ProtoOwn::IsPrototypeOf,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TokKind {
    Top,
    /// An instance of a birth template, born at a context: `NO_CTX` for the
    /// template's own token (generation-time births, template-wide marks),
    /// else the `new` call that made it (one token per birth site; a call
    /// an instance made is that instance's own call).
    Obj(TmplId, CallId),
    /// A function value (closure, function declaration, method body), with
    /// its closure context: `NO_CTX`, or the context a closure created
    /// inside a summary instance carries (`Model::clo_ctx`: the instance's
    /// nodes for the closure's outer terms).
    Func(FnIdx, CallId),
    /// `f.bind(t, ...)` result: index into `Model::bound`.
    Bound(u32),
    /// A Proxy exotic object `new Proxy( t, h )` makes (ECMA-262 10.5.14):
    /// index into `Model::proxies`. Only `solve/proxy.rs` reads it.
    Proxy(u32),
    /// The class constructor value of a class template.
    ClassObj(TmplId),
    /// The prototype object of a class / constructor-function template.
    Proto(TmplId),
    /// `Object.prototype` (and every builtin prototype, collapsed).
    ObjectProto,
    /// A global builtin namespace / constructor.
    Builtin(BuiltinNs),
    /// A runtime function value (a builtin method read as a value): the
    /// native the read found, or `Native::Any`.
    BuiltinFn(Native),
    /// A module's namespace / `module.exports` object.
    ModNs(u32),
    /// The prototype of a native parent class (`extends EventEmitter`),
    /// whose methods have summaries in `builtins.rs`. The second field is
    /// the namespace the name declares (`builtins::ns_by_name`), a function
    /// of the name taken once when the token is minted
    /// ([`TokKind::native_proto`]).
    NativeProto(String, Option<BuiltinNs>),
}

impl TokKind {
    /// The [`TokKind::NativeProto`] of native `name`.
    pub(crate) fn native_proto(name: &str) -> TokKind {
        let name = crate::builtins::canonical_native_proto(name);
        TokKind::NativeProto(name.to_string(), crate::builtins::ns_by_name(name))
    }
}

pub use crate::builtins::Family;

/// A native function value, named by the realm's canonical object reference.
/// Reads retain their own keys; only the value uses this identity. `Any`
/// denotes every native function where a computed or written key cannot
/// identify the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Native {
    Any,
    /// The lazy getter closure allocated at a capture site.
    StackGetter(CallId),
    /// Permanent closure, indexed by its body in the derived frame table.
    StackFrameMethod(usize),
    /// Rule EE-ONCE: a once wrapper (node `_onceWrap`), index into
    /// `Model::once_wraps`.
    OnceWrapper(u32),
    /// `holder`: for a closure native whose declaration reads its own
    /// internal slots (`islot(callee, self)`), the object whose
    /// declaration installed this value (one value per holder, as the
    /// runtime makes one closure per object); `None`: the identity's one
    /// value.
    Member {
        identity: &'static str,
        holder: Option<Tok>,
    },
    /// Rule R-FAM (BOUND1 §2, owner 2026-12-07): a function member of a
    /// builtin chain read under a computed key with no finite name set
    /// (`family_any`): one of the natives `Model::family_sets[i]` lists
    /// (the members the key's shape admits on that chain). One value per
    /// member set, never one per member, and no singleton: its identity is
    /// "maybe" each of them. A call runs each member's own model
    /// (`call_tok`); a property read joins the members' (`native_holders`).
    Family(u32),
}

/// An object every unit shares (decision 151): the runtime's own objects
/// (`Object.prototype` and the builtin prototypes, the builtin namespaces and
/// the global object, builtin function values) are one object for the whole
/// program, and ⊤ may be any of them. A value contract names them
/// (`ValueContract::shared`); what one unit does to them is every unit's
/// ([`SharedWrite`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Shared {
    Top,
    UnresolvedNamespace,
    ObjectProto,
    Builtin(BuiltinNs),
    BuiltinFn,
    NativeProto(String),
}

/// What a unit does to a [`Shared`] object that other units' lookups can
/// see: published by every unit (`ProgramFacts::shared_out`) and replayed in
/// every unit's solve (`Model::replay_shared`), as whole-program facts see
/// every module's writes in one solve.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SharedWrite {
    /// A store under a key (`None`: computed) (`Model::store_into`).
    Store(Shared, Option<String>),
    /// An accessor installed under a key (`Cons::AccessorInstall`).
    Accessor(Shared, String),
    /// The object reached unmodeled code (`Model::escape`): any key of it
    /// may be written.
    Unmodeled(Shared),
    /// The object escaped (`Model::escape`): unknown code holds it, and per
    /// unit that includes the other units' code. It is ⊤ there, so every
    /// unit's store into ⊤ may be a store into it (`units::shared_closure`).
    Handed(Shared),
    /// A HARD mark (`Model::mark_hard`: `defineProperty`, `delete`,
    /// `setPrototypeOf` ...) on the object: on `Object.prototype` every
    /// chain through it is HARD, as the whole program derives it.
    Hard(Shared, Hard),
    /// DECISIONS 234: a delete, defineProperty or `with` under a key
    /// (`None`: computed) on an object ⊤ denotes: it may remove or redefine
    /// that key of any escaped object (`top_reshape`). A delete or define on
    /// a parameter marker travels as `Hard` (the callers pass the objects).
    Removed(Option<String>),
}

/// What gen knows of the Array a `new Array(...)` call births
/// (`Model::arr_len_at_site`, `builtins::site_new_array`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SiteBirth {
    /// The integer literal `k` of `new Array(k)` when the runtime backs it
    /// densely (`solve::arr_len`). Recorded only with array lengths on.
    pub len: Option<i64>,
    /// The birth is the receiver of a one-argument `fill`
    /// (`new Array(k).fill(v)`, DESIGN-p4l1 §2.6): it holds no hole.
    pub hole_free: bool,
    /// `new Array(x)` of an `x` that is never a Number (`Gen::new_builtin`,
    /// ECMA-262 23.1.1.1 step 5): born with its one element at index 0, so
    /// without a hole; its `len` is 1 with array lengths on.
    pub one_elem: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TmplKind {
    /// A HIR class (user class, `__AnonShape_*` literal class, class
    /// expression template). `literal_shape` = `Class::is_literal_shape()`.
    Class {
        module: u32,
        name: String,
        class_id: u32,
        literal_shape: bool,
    },
    /// An object literal site that stays an `Expr::Object` / `ObjectSpread`,
    /// or a TS enum's object (`enum_image`: its keys are the members, named
    /// by the enum, §18.2).
    Lit {
        module: u32,
        site: SiteId,
        enum_image: bool,
    },
    /// Instances of `new f()` on a constructor-function body.
    FnInst { func: FnIdx },
    /// `Object.create(p)` result at a site (a separate template; E10 makes
    /// the prototype's owners HARD as well).
    ObjCreate { module: u32, site: SiteId },
    /// An array literal / array-producing site (flow only). `hole_free`:
    /// the birth fills every index below its length (a program literal
    /// without an elision, a spread literal, an array record); every other
    /// birth may hold a hole (`Model::hole`).
    ///
    /// `plain` (DESIGN-p4l1 §2.3, PR-B): the birth is a fresh
    /// `GC_TYPE_ARRAY` (never a lazy JSON header), its element storage starts
    /// at the allocation's front (front offset 0), and its capacity is at
    /// least its recorded birth length. Set only at the audited program
    /// births: an array literal, a spread literal and `new Array`/`Array()`
    /// (`bindings::arr_rep` admits only such tokens). Every runtime-born
    /// array is not plain.
    Arr {
        module: u32,
        site: SiteId,
        hole_free: bool,
        plain: bool,
    },
    /// A function's `arguments` object (ECMA-262 10.4.4, flow only). It is
    /// no Array: its prototype is `%Object.prototype%`, and `length` and
    /// `callee` are ordinary own data properties (writable, configurable:
    /// a store or `defineProperty` gives them any value). Its indices are
    /// elements, as an array's are, and it iterates them.
    Args { module: u32, site: SiteId },
    /// A builtin object created at a site (Map, Set, Promise, Date, Error,
    /// RegExp, typed array, ArrayBuffer, iterator …). Flow only.
    BObj {
        module: u32,
        site: SiteId,
        what: &'static str,
    },
}

impl TmplKind {
    /// Buffer storage (the B1 buffer rules, sealed buffer fields): a
    /// `%TypedArray%` instance, a host `Buffer` (`fs.readFileSync(path)`, a
    /// `Uint8Array` whose prototype is `Buffer.prototype`), a `DataView`, an
    /// `ArrayBuffer` or a `SharedArrayBuffer`.
    pub fn typed_storage(&self) -> bool {
        matches!(
            self,
            TmplKind::BObj {
                what: "TypedArray" | "Buffer" | "DataView" | "ArrayBuffer" | "SharedArrayBuffer",
                ..
            }
        )
    }

    /// Birth templates the facts are about (design section 2).
    pub fn is_fact_unit(&self) -> bool {
        matches!(
            self,
            TmplKind::Class { .. } | TmplKind::Lit { .. } | TmplKind::FnInst { .. }
        )
    }
}

#[derive(Clone, Debug)]
pub struct Template {
    pub kind: TmplKind,
    pub display: String,
    /// Birth keys in birth order (root → leaf for classes).
    pub birth_keys: Vec<Atom>,
    /// Birth keys that are definitely present at birth.
    pub definite: Vec<Atom>,
    /// Birth keys the class declares (`ClassFieldOrigin::Declared`): known
    /// slots, absent until stored (each read pairs its load with the hole
    /// compare).
    pub declared: Vec<Atom>,
    /// Birth keys reserved for a constructor store
    /// (`ClassFieldOrigin::ConstructorStore`) that are not `definite`: code
    /// can observe the instance before the constructor stores them (a method
    /// call on `this`, ...), or a run skips the store (a branch, a loop body,
    /// in first-store order among the others). Known slots, holding the hole (absent) until
    /// stored; each read pairs its load with the hole compare.
    pub reserved: Vec<Atom>,
    /// R9READ2 rule I (`CtorPhase::inert_definite`): keys present from
    /// birth on while no key of `inert_reads` may name an accessor
    /// (`Model::inert_sure`); this class's and its parent chain's.
    pub inert_definite: Vec<Atom>,
    pub inert_reads: Vec<Atom>,
    /// Parent template (class `extends`), when statically known.
    pub parent: Option<TmplId>,
    /// The constructor function of a class template (None: implicit ctor).
    pub ctor: Option<FnIdx>,
    /// Native parent (`extends EventEmitter/Error/...`): `(module, class)`.
    pub native_parent: Option<(String, String)>,
    /// Accessor names declared on the class (getters/setters): never data
    /// fields (E25).
    pub accessor_keys: Vec<Atom>,
    /// The prototype carries a computed-key member (symbol methods, etc.).
    pub has_computed_members: bool,
    /// A program store wrote a named key (not an index) on an instance:
    /// `Model::writers` holds (this template, that key). It revokes the
    /// metadata contract (`owner_metadata_written`). Set by the solve; a
    /// template made as a copy of another starts without it.
    pub named_writes: bool,
    /// Synthetic function whose `this` runs the class field initializers.
    pub field_init: Option<FnIdx>,
    /// Keys the class defines on its prototype at class creation (methods,
    /// accessors, `constructor`): a lookup that finds one stops there.
    pub proto_members: Vec<Atom>,
    /// A parent that is not a class of the unit at gen time (§17.2): the
    /// value of the `extends` expression and the load of its `prototype`.
    /// The class object's and the prototype's proto nodes take their tokens
    /// from them; after the solve one class token there becomes `parent`.
    pub parent_value: Option<(NodeId, NodeId)>,
    /// Classes whose constructor chain `super()` ran on this class's
    /// instances during the solve (the parent value's class tokens).
    pub parent_links: Vec<TmplId>,
    /// A declared-keys record born with a null prototype
    /// (`Class::declared_keys_null_proto`: `require.cache`): its prototype
    /// stand-in has no members and no prototype, so a lookup through it ends
    /// there and never reaches `Object.prototype`.
    pub null_proto: bool,
    /// DECISIONS 242: a lookup on an object of this template may pass its
    /// own keys and reach the prototype chain: a [[Get]] or call of a key
    /// that is not a definite own data key (a computed key included), or a
    /// [[Set]] of one (which may add it). Set by the solve
    /// (`Model::note_chain_miss`). Without one, an accessor under any key on
    /// `Object.prototype` reaches the template only if its keys are made by
    /// [[Set]] (a constructor's `this.k =`), never a literal's birth keys.
    pub chain_miss: bool,
    /// DEC 250 (Q2) on DECISIONS 242(1): a miss whose key a program
    /// accessor on `Object.prototype` may stand under: a computed key, or
    /// `constructor` (the only key the runtime lets a program define there,
    /// `builtins::object_final_read`). On a chain where the collapsed
    /// prototype token is `Object.prototype` only (`derive::plain_chain`),
    /// an accessor under any key there reaches the template only through
    /// one of these.
    pub chain_miss_open: bool,
    /// An array a builtin made with ArraySpeciesCreate (ECMA-262 10.4.2.3:
    /// `slice`, `splice`, `concat`, `map`, `filter`, `flat`, `flatMap`): the
    /// node of the constructors the algorithm may take, each receiver's
    /// `constructor` and that value's `@@species`
    /// (`builtins::array_species`). It is an Array exotic only while no
    /// object but `%Array%` is among them (`derive::exact_array`). `None`:
    /// born by ArrayCreate, or no array.
    pub species: Option<NodeId>,
    /// DECISIONS 251 rule C: this is the template of a class expression the
    /// program may evaluate more than once (the HIR's `Expr::ClassExprFresh`,
    /// the node codegen gives per-evaluation class objects and private
    /// brands: `fresh_class_templates`). Each evaluation is its own class
    /// object, prototype and private brand, so no fact is keyed on them: a
    /// site on its class object (static, `prototype`, static method) and a
    /// private-key site on its instances are No("per class evaluation").
    /// Set where gen meets the node.
    pub per_evaluation: bool,
    /// The named static methods the class defines on its class object at class
    /// evaluation (own data properties, CreateMethodProperty). Read by `shadows`.
    pub static_methods: Vec<Atom>,
}

/// The function body's own-test evidence has an explicit walk lifecycle.
/// Pending evidence is invalidated before summaries run, including bodies
/// skipped by activation or abandoned by a generation bound.
#[derive(Clone, Copy, Debug)]
pub enum OwnTestBody {
    Unknown,
    Pending(NodeId),
    Checked(NodeId),
}

#[derive(Clone, Debug)]
pub struct FuncInfo {
    /// The function body's throw region (DESIGN SEEDE section 8): what a
    /// call of it may throw; `u32::MAX` until first used (`Model::raise_of`).
    pub raise: NodeId,
    #[cfg(test)]
    pub(crate) body_packet: std::rc::Rc<crate::summary::packet::BodyPacket>,
    pub module: u32,
    pub func_id: u32,
    pub name: String,
    pub params: Vec<NodeId>,
    /// The node of the rest array each call makes (its elements receive the
    /// extra arguments): the rest parameter's local, or, when the body
    /// assigns that local, a node of the array alone that feeds it (rule
    /// R-REST-OWN).
    pub rest: Option<NodeId>,
    pub this: NodeId,
    pub ret: NodeId,
    /// Holds every argument (the `arguments` object's elements + extra args).
    pub args_all: NodeId,
    /// The body has an `arguments` object, the only reader of `args_all`:
    /// calls feed `args_all` only then (nobody else reads it).
    pub has_arguments: bool,
    /// The `arguments` object: its node (the local, or as `rest` when
    /// sloppy code assigns `arguments`) and whether it is unmapped
    /// (strict code, 10.4.4.6 CreateUnmappedArgumentsObject).
    pub arguments: Option<(NodeId, bool)>,
    /// Body-derived own-test predicate: a marker refutes it. Synthetic
    /// functions have no body evidence. Shared across closure contexts, so
    /// an invalidating context conservatively invalidates every use.
    pub own_test: OwnTestBody,
    pub token: Tok,
    /// This function is the constructor of that class template.
    pub ctor_of: Option<TmplId>,
    /// Arrow function / `captures_this` closure: `this` is the enclosing one.
    pub lexical_this: bool,
    /// Something outside the call protocol writes the parameters (a
    /// computed accessor): never summarized.
    pub no_summary: bool,
    /// The same outside writes of the parameters, recorded apart from
    /// `no_summary` (which the activation pass sets on every function to
    /// keep one body per function): RULE RP needs the parameters bound by
    /// the call protocol only, not a summary.
    pub foreign_params: bool,
    /// The step closure of a transformed generator is the generator object
    /// (`LinkGeneratorPrototype`); `next`/`return`/`throw` and the
    /// iteration protocol on it run the closure. Its [[Prototype]] is what
    /// this node holds: the generator function's `prototype` field (its
    /// original object, what the program stored there instead, ⊤ once the
    /// function escaped), read by `proto_node`; the program's members sit
    /// there before the protocol.
    pub gen_proto: Option<NodeId>,
    /// A generator function: the node of every `prototype` value of its
    /// tokens (each closure context's own field, `Model::closure_tok`),
    /// which its generator objects inherit from (`gen_proto`).
    pub gen_fn_protos: Option<NodeId>,
    /// An async generator's step closure (its `next` settles a Promise).
    pub gen_async: bool,
    /// A sync step closure with a `yield*`: a step may hand back its
    /// delegate's inner result object as-is (step kind 2).
    pub gen_reyields: bool,
    /// The intrinsic prototype the function object is born with
    /// (`perry_hir::fn_proto`, the predicate codegen births it by): `None`
    /// where no lowered function says it (a constructor, which is its class
    /// value's; a stand-in, a virtual or builtin summary).
    pub proto: Option<perry_hir::fn_proto::FnProtoKind>,
    /// A class constructor of the shape `constructor(...a) { super(...a) }`
    /// (the spec default a derived class gets): the `new` call's own
    /// arguments construct the parent, position by position, not through
    /// one rest array whose elements reach every parameter of the parent
    /// (DECISIONS 49). Its body is not walked: `run_ctor_chain` runs the
    /// parent with the `new` call itself.
    pub forwards_super: bool,
    /// Rule ONCE (`gen/once.rs`): the body runs at most once, from its
    /// statement `n` on (`Some(0)`: the whole body), at any time: a module
    /// wrapper's callback, a guarded region (`if (g) return; g = 1; ..`), a
    /// once body. Unlike `Model::once_fns` it says nothing about order.
    pub at_most_once: Option<u32>,
    /// An environment-publishing constructor's hidden trailing parameters:
    /// the class environment slot each one is filled from. Instance-capture
    /// constructors keep their forwarded arguments instead. A construction
    /// from another module passes the class's own snapshot there, whatever
    /// arguments it was given (`construct_registered_class_resolved` fills
    /// only the user slots from them), so another unit never chooses these
    /// values (DECISIONS 117).
    pub captures: Vec<NodeId>,
    /// The function whose body creates this closure (`NO_FN` for
    /// declarations, methods and builtins).
    pub parent: FnIdx,
    /// Another unit's function seen through a contract that lets any unit
    /// use it (a stand-in's method, a function contract's stand-in; not a
    /// closed one, whose users its owner knows): published onward, it
    /// leaves with that contract (DECISIONS 120, `Model::escape`).
    pub forwarded: bool,
    /// RULE RP (`gen/ret_param.rs`): every completion of the body returns
    /// the unreassigned plain parameter at this position, so a direct call
    /// returns the argument it passes there (ECMA-262 10.2.1.3).
    pub ret_param: Option<u32>,
}

/// GLOBK3: one `Object.defineProperty(o, key, d)` under a computed key
/// (`Cons::DefineAnyKey`).
#[derive(Clone, Copy, Debug)]
pub struct DefineAny {
    pub o: NodeId,
    pub key: NodeId,
    pub value: NodeId,
    pub get: NodeId,
    pub set: NodeId,
    pub site: SiteId,
    pub reason: u32,
    pub accessor: bool,
    /// A define of `__defineGetter__` / `__defineSetter__` (rule
    /// R-ANNEXB-ANY, `Model::unknown_annexb_accessor`).
    pub annexb: bool,
    /// The descriptor node of a value call (`NO_NODE`: the direct call).
    pub desc: NodeId,
    /// The node of the direct call's descriptor's `enumerable` (`NO_NODE`:
    /// not known; a value call reads it from `desc`).
    pub en: NodeId,
}

impl Model {
    /// The rule of define `d` (`Model::define_any` reads it back).
    pub fn define_rule(&mut self, d: DefineAny) -> Cons {
        // A data define has a site of its own, an accessor define none.
        debug_assert_eq!(d.accessor, d.site == u32::MAX);
        if !d.accessor {
            let r = self.define_reasons.insert(d.site, d.reason);
            debug_assert!(r.is_none_or(|r| r == d.reason));
        }
        Cons::DefineAnyKey {
            o: d.o,
            key: d.key,
            value: d.value,
            get: d.get,
            set: d.set,
            at: if d.accessor { d.reason } else { d.site },
            accessor: d.accessor,
            annexb: d.annexb,
            by_value: d.desc != NO_NODE,
            desc: if d.desc != NO_NODE { d.desc } else { d.en },
        }
    }

    /// The define a `Cons::DefineAnyKey` stands for.
    pub fn define_any(&self, c: &Cons) -> Option<DefineAny> {
        let Cons::DefineAnyKey {
            o,
            key,
            value,
            get,
            set,
            at,
            accessor,
            annexb,
            by_value,
            desc,
        } = *c
        else {
            return None;
        };
        let (site, reason) = match accessor {
            true => (u32::MAX, at),
            false => (at, self.define_reasons[&at]),
        };
        Some(DefineAny {
            o,
            key,
            value,
            get,
            set,
            site,
            reason,
            accessor,
            annexb,
            desc: if by_value { desc } else { NO_NODE },
            en: if by_value { NO_NODE } else { desc },
        })
    }
}

impl DefineAny {
    /// One define: its key node and its own `get` node (each define site
    /// reads its descriptor's `get` into a node of its own).
    pub fn id(&self) -> (NodeId, NodeId) {
        (self.key, self.get)
    }
}

/// U8: the own computed keys of one object that may be `"__proto__"`
/// (`Model::own_computed`). For U8 such a key is one key, whatever its
/// key node: a copy Sets or defines `"__proto__"` with its values.
#[derive(Clone, Debug, Default)]
pub struct OwnKeys {
    /// The node of what a Get of such a key returns: every value it was
    /// defined or copied with (one node per object, whatever the number of
    /// keys and values).
    pub proto: Option<NodeId>,
    /// The receiver nodes of such keys' getters (`Cons::OwnComputedKey`): a
    /// copy of the object Gets its keys, so each takes the object.
    pub getters: crate::pts::FxHashSet<NodeId>,
}

/// Rule U8-OWN: one copy of an object's own computed keys
/// (`Model::own_copy_into`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum OwnCopy {
    /// A spread / rest copy into this object (CopyDataProperties, 7.3.25).
    Into(Tok),
    /// A `defineProperties` / `Object.create` props object defining onto
    /// the objects of node `o` (ObjectDefineProperties, 20.1.2.3.1): each own
    /// value is the descriptor of its key; a Get of the key returns `got`
    /// (the descriptors' values, and what their getters return called with
    /// `this` = the objects of node `this`).
    Define {
        o: NodeId,
        got: NodeId,
        this: NodeId,
    },
}

#[derive(Clone, Debug)]
pub enum ThisArg {
    Undef,
    Node(NodeId),
    Tok(Tok),
}

/// The inputs of a spread projection belong to the caller. A summary
/// binding can change the destinations without changing these inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum SpreadProjection {
    Builtin(NodeId),
    Elements(NodeId, NodeId),
    Foreign(NodeId, TmplId, NodeId),
    Suffix(CallId, usize),
    Argument(CallId, usize),
}

/// Rule SPREAD-POS (ECMA-262 13.3.8.1 ArgumentListEvaluation, 23.1.5.1):
/// a call whose one spread is its last argument, after `fixed` plain ones.
/// The call itself carries what it reads by position (`Gen::call_args`):
/// `src` holds the tokens of the spread value whose iteration is read by
/// index (`Cons::SpreadPosSrc`), `joined` what iterating every other value
/// yields (`Cons::SpreadOther`). Nodes of the caller's body, mapped like the
/// arguments: no heap location holds the spread value for the call, so a
/// rest array spread on stays the body's own per-run birth.
/// `tm`: the template of the call's own `spread-args` List; a token of any
/// other template on the spread node binds the join (`Cons::SpreadForeign`).
#[derive(Clone, Copy, Debug)]
pub struct SpreadPosArgs {
    pub fixed: u32,
    pub tm: TmplId,
    pub src: NodeId,
    pub joined: NodeId,
}

/// One spread in the source argument list. A dense array literal supplies its
/// ordered initializer nodes when its iterator is the intrinsic array iterator.
#[derive(Clone, Debug)]
pub struct SpreadOperand {
    pub before: usize,
    pub source: NodeId,
    pub literal: Option<Vec<NodeId>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum ArgumentPosition {
    At(usize),
    Rest(usize),
    Last,
}

/// What the maker knows about the arguments of this invocation. Independent
/// of the receiver, throw region and the root used to share made calls.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ArgList {
    /// All actual positions in order. Only this form proves an end.
    Complete,
    /// Spread operands or a positional projection, e.g. Function.apply.
    Projected,
    /// A model describes some operands without specifying the whole list.
    Unstated,
}

impl ArgList {
    /// Bound arguments precede the invocation arguments. Either part may
    /// leave the tail open, even when there is no explicit spread node.
    pub(crate) fn prepend(self, prefix: Self) -> Self {
        match (prefix, self) {
            (Self::Complete, list) | (list, Self::Complete) => list,
            (Self::Unstated, _) | (_, Self::Unstated) => Self::Unstated,
            _ => Self::Projected,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CallSite {
    pub arg_list: ArgList,
    pub ordered_spreads: Vec<SpreadOperand>,
    pub this: ThisArg,
    pub args: Vec<NodeId>,
    /// Spread argument arrays: their elements may land in any parameter.
    pub spread: Vec<NodeId>,
    /// Rule SPREAD-POS: the positional reads of the call's one last spread.
    pub spread_pos: Option<SpreadPosArgs>,
    /// No spread precedes `args[0]`: it is the call's first argument
    /// (`f(x, ...s)`). False where generation did not see the argument
    /// list; a call without a spread has its first argument fixed anyway.
    pub first_arg_fixed: bool,
    pub ret: NodeId,
    pub site: SiteId,
    /// The throw region the call runs in (DESIGN SEEDE section 8): what the
    /// callee throws reaches this node. A call made outside generation runs
    /// in `Model::thrown`, the shared cell every catch reads.
    pub region: NodeId,
    /// The call a Proxy forward was made for (`Model::proxy_fwd_call`): the
    /// root program call of a chain of forwards, so a forward that reaches a
    /// Proxy of the chain again joins that call's operation class.
    pub fwd_of: Option<CallId>,
}

impl CallSite {
    /// An explicit operand may move right when an earlier spread yields.
    /// Synthesized lists without provenance admit every such shift.
    pub fn has_shifted_args(&self) -> bool {
        !self.args.is_empty()
            && !self.spread.is_empty()
            && self.spread_pos.is_none()
            && (self.ordered_spreads.is_empty()
                || self
                    .ordered_spreads
                    .iter()
                    .any(|op| op.before < self.args.len()))
    }

    /// Argument position `i` as a builtin model reads it (ECMA-262 13.3.8.1
    /// ArgumentListEvaluation). Without a spread: `args[i]`. A call with a
    /// spread reaches a model only as its view (`Model::builtin_args_view`),
    /// whose last entry holds every spread element and every explicit
    /// argument no spread fixes: what every later position holds, since an
    /// array of unknown length can put any element anywhere and shift any
    /// later argument right. So a position past the entries is the last
    /// one, and no position is out of reach.
    pub fn arg(&self, i: usize) -> Option<&NodeId> {
        match self.args.get(i) {
            Some(n) => Some(n),
            None if !self.spread.is_empty() => self.args.last(),
            None => None,
        }
    }

    /// Positions `i..` (`arg`): in a spread view at least the last entry.
    pub fn args_from(&self, i: usize) -> &[NodeId] {
        if i < self.args.len() {
            &self.args[i..]
        } else if !self.spread.is_empty() && !self.args.is_empty() {
            &self.args[self.args.len() - 1..]
        } else {
            &[]
        }
    }
}

/// What a published class's method did to its receiver (`Model::recv_log`).
#[derive(Clone, Copy, Debug)]
pub enum RecvEffect {
    Store(Key, NodeId, SiteId),
    Hard(Hard, u32),
    Escape(u32),
}

/// What another unit's method does to its receiver (DECISIONS 57): its use
/// and reach marks (`MARK_*`) and the keys it stores (`None`: any key).
#[derive(Clone, Debug)]
pub struct ThisContract {
    pub uses: u8,
    pub reach: u8,
    pub stores: Option<Vec<String>>,
    /// What the method stores under each key of `stores`, in order
    /// (DECISIONS 179): the values its flow describes, ⊤ where none does.
    pub values: Vec<NodeId>,
}

/// What a settled window read on the way (`gen::settled::Win`): global
/// names, keys an inert construction stored through `[[Set]]` and the
/// classes it constructed (R9READ5).
#[derive(Clone, Debug, Default)]
pub struct SettledWin {
    pub globals: Vec<Atom>,
    pub keys: Vec<Atom>,
    pub classes: Vec<TmplId>,
}

/// A property key: a named atom, or a computed key (`Any`). A computed
/// key built from literal parts (`o[type + "s"]`, a template with literal
/// text) carries its shape (`KeyShapeId`, `Model::key_shapes`): it names
/// only members whose name matches (`Model::key_may_name`). Shape 0 is no
/// shape: any key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Named(Atom),
    Any(KeyShapeId),
}

/// The string constants a node holds (`Node::strs`): `STRS_NONE`,
/// `STRS_TOP`, `STRS_ALL` or `STRS_SET0 + i` for the interned atom set
/// `Model::str_sets[i]` (sorted, at most `STRS_K` atoms).
pub type StrSet = u32;
pub const STRS_NONE: StrSet = 0;
pub const STRS_TOP: StrSet = 1;
/// An unrestricted string result that may name a class's own prototype.
/// Its scalar transfers have the same input language as an unknown birth.
pub const STRS_ALL: StrSet = 2;
pub const STRS_SET0: StrSet = 3;

pub fn strs_unrestricted(s: StrSet) -> bool {
    matches!(s, STRS_TOP | STRS_ALL)
}

/// Provenance beside the atoms (rule LITSTR-RUN): a finite set with this
/// bit may hold a String a solver rule made (a concatenation, a case
/// mapping, a replace, a substring, a for-in key, a summary constant),
/// whatever its text; the folds that bound a set a rule made read it
/// (rule M5b). A join keeps the bit of either side, a copy hands the set
/// on with it, and none and any string never carry it.
/// `Model::str_atoms` reads the atoms without it.
pub const STRS_RUN: StrSet = 1 << 31;
/// Past this many constants a node holds any string. Constant sets are
/// exact (tsc-src holds ~200 option names in one key): interned sets keep
/// the join cheap, priced on tsc-src and three.js (SEED2).
pub const STRS_K: usize = usize::MAX;

/// An interned key shape (`Model::key_shapes`); 0: any string.
pub type KeyShapeId = u32;

/// B-del: an enumerable read of one token (`Model::enum_kept`), as the
/// ordinary read it becomes once a delete may have taken a key of the token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EnumFiled {
    /// `Cons::IdxLoad` / `Cons::IdxOwnLoad` (`Model::idx_load_from`).
    Idx {
        origin: Tok,
        idx: NodeId,
        dst: NodeId,
        shape: KeyShapeId,
        kept: bool,
    },
    /// `Cons::EnumChain` on a prototype link of subject `of`.
    Chain { of: Tok, key: Key, dst: NodeId },
    /// `Cons::EnumLoad`, a primitive subject's prototype (`enum_read_key`).
    Key { key: Key, dst: NodeId },
}

impl Key {
    /// Whether the key is one name, and its atom or shape.
    pub fn parts(self) -> (bool, u32) {
        match self {
            Key::Named(a) => (true, a),
            Key::Any(s) => (false, s),
        }
    }

    pub fn of_parts(named: bool, key: u32) -> Self {
        match named {
            true => Key::Named(key),
            false => Key::Any(key),
        }
    }

    /// A computed key of no known shape.
    pub const fn any() -> Key {
        Key::Any(0)
    }

    pub fn is_any(self) -> bool {
        matches!(self, Key::Any(_))
    }

    /// The key without its shape: where a computed key is looked up as one
    /// key (accessor groups, contracts), every shape is that key.
    pub fn unshaped(self) -> Key {
        match self {
            Key::Any(_) => Key::any(),
            k => k,
        }
    }
}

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

mod cons;
/// Work waiting for a marker to stand for a value of its own.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GuardWake {
    Edge(NodeId, NodeId),
    Rule(NodeId, Cons),
}

mod filed;
mod id_set;
mod labels;
mod node_constraints;
mod node_vec;
pub mod once;
mod succ_list;
pub use cons::*;
pub use filed::Filed;
pub use labels::Labels;
pub(crate) use node_constraints::GuardSeen;
pub use node_constraints::NodeConstraints;
pub use node_vec::NodeVec;
pub use succ_list::SuccList;
pub mod range;
pub use range::{Iv, RangeOp, Rg};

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

#[derive(Default)]
pub struct Model {
    #[cfg(test)]
    pub(crate) packet_protocol_depth: usize,
    #[cfg(test)]
    pub(crate) packets_enabled: bool,
    #[cfg(test)]
    pub(crate) packets_inert: bool,
    #[cfg(test)]
    pub(crate) packet_scope: Option<crate::summary::packet::Builder>,
    pub(crate) diagnostic: Option<crate::diagnostics::Trace>,
    pub toks: token_values::TokenValues,
    pub(crate) declarations: crate::builtins::realm_shapes::Declarations,
    pub tok_index: token_values::TokenIndex,
    /// Template -> its birth-site tokens (`Obj(tm, ctx)`, ctx != NO_CTX).
    pub site_toks: FxHashMap<TmplId, Vec<Tok>>,
    pub tmpls: Vec<Template>,
    pub funcs: Vec<FuncInfo>,
    pub nodes: NodeVec<Node>,
    /// The reason of each data define site (`Model::define_any`).
    pub define_reasons: FxHashMap<SiteId, u32>,
    pub node_names: Vec<String>,
    pub labels: Labels,
    /// Points-to entries ever inserted (work bound; see `max_pts`).
    pub pts_entries: u64,
    pub max_pts: u64,
    /// Solve work so far and its bound (0 = none); see `FactsConfig::max_work`.
    pub work: std::cell::Cell<u64>,
    /// The interval a Number arriving through `add_tokens` carries: the
    /// source's, while a value-copy edge delivers; `None` (⊤) otherwise.
    pub cur_range: Option<range::Rg>,
    /// Test-only negative control (`FactsConfig::sabotage` = `range`): the
    /// `+` interval rule drops its right operand, a wrong transfer the
    /// int32 witnesses must catch.
    pub range_sabotage: bool,
    /// R1: a `Cons::Range` result takes the join of its rule's evaluations
    /// without widening (`solve::grow_rule_range`); only copy targets widen.
    /// `PERRY_FACTS_EXACT_RULES=0` widens a result like any node.
    pub exact_rules: bool,
    /// OPTIMISTIC rule, default off, measurement only (owner 2026-11-12):
    /// `json_key_optimistic`. NOT Node semantics: an assumption on the
    /// program's input data.
    pub optimistic_json_key: bool,
    /// `FactsConfig::computed_proto_writes` (`--allow-computed-proto-writes`):
    /// a computed or copied key may be `"__proto__"` as in Node. Off (the
    /// default, DECISIONS 217): a `proto_checked` site never stores under
    /// `"__proto__"`; the program checks it.
    pub computed_proto_writes: bool,
    /// `!FactsConfig::no_json_positions`: `JSON.parse` results are position
    /// classes (`solve::json_pos`); off, one token per parse.
    pub json_positions: bool,
    /// `FactsConfig::node_addons`: a computed `require` may load a `.node`
    /// addon.
    pub node_addons: bool,
    /// Diagnostic of the optimistic JSON-key rule: the read results and
    /// store sources it applied to (`true`: a store), reported with the
    /// solve profile.
    pub json_key_fired: Vec<(bool, NodeId)>,
    /// `FactsConfig::native_externs` (ASSUMED, owner 2026-11-16).
    pub native_externs: crate::NativeExterns,
    /// The extern calls the native-extern assumption modeled: (module,
    /// the call's site; `None`: a spread call, which has none), reported as
    /// `ProgramFacts::native_extern_sites`.
    pub native_extern_fired: Vec<(u32, Option<u32>, crate::NativeSignature)>,
    /// −0 tolerance (`internals/representation.md` §3, PR D; `zero_sign`): the interval
    /// rules give `0 * negative`, `-x` and `%` their integer hull with the
    /// `-0` bit, and a node may keep an integer interval while it may hold
    /// `-0` when no use observes the sign. `PERRY_FACTS_ZERO_SIGN=0`: the
    /// strict rules (such a result is ⊤).
    pub zero_sign: bool,
    /// −0 tolerance: the builtin running in `with_native` declared its
    /// arguments absorbing (ToString'd / ToIntegerOrInfinity'd only).
    pub zs_absorbing: bool,
    /// −0 tolerance: calls a builtin declared absorbing (`with_native`).
    pub zs_absorbed: crate::pts::FxHashSet<CallId>,
    /// PR D: `"lit".indexOf(..)` / `"lit".lastIndexOf(..)` calls on a String
    /// literal receiver, with the literal's length in code units: the
    /// native's result is in `[-1, len]` (`string_methods`).
    pub str_index_len: FxHashMap<CallId, i64>,
    /// Rule CU: `a.charCodeAt(k)` calls whose text proves `k` an index below
    /// the length of the String `a` holds (`Gen::code_unit_read`): on a
    /// String receiver the native's result is a code unit, `[0, 65535]`.
    pub code_unit_calls: crate::pts::FxHashSet<CallId>,
    /// −0 tolerance: spread argument arrays of calls whose callee observes
    /// its arguments: every element of every token they hold is observed.
    pub zs_spread: Vec<NodeId>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=zerosign`): the
    /// operands of a division and of `Math.min`/`max` are no sign-observing uses, a wrong classification the
    /// sign witness must catch.
    pub zero_sign_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=zerosign-top`): an integer
    /// rule whose result is ⊤ absorbs its operand's zero-sign demand (the
    /// rule before NEGZERO1), a wrong classification the sign witness must
    /// catch.
    pub zero_sign_top_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=zerosign-nz`): a product's
    /// tolerant interval drops its `-0` bit, so a `-0` product is claimed
    /// never `-0`; the check-mode slot witnesses must catch it.
    pub zero_sign_nz_sabotage: bool,
    /// Check mode (`FactsConfig::verify_facts`): `zero_sign::solve` records
    /// its absorb claims (`zs_absorbs`) for `zero_absorbs::collect`.
    pub zs_record: bool,
    /// Check mode: the absorb claims of the zero-sign solve, `(operand,
    /// result)`: a pass-through integer rule whose operand becomes
    /// tolerated (it may be `-0`, no demand) and whose result the solve took
    /// to be never `-0` (`zero_sign::classify`, Range arm, `Absorb`).
    pub zs_absorbs: std::collections::HashSet<(NodeId, NodeId)>,
    /// Check mode: the absorb claims by operation, `[binary, step, other]`
    /// (`Add`/`Sub`/`Mul`; `Step`; any other pass-through rule).
    pub zs_absorb_kinds: [u32; 3],
    /// Negative control (`PERRY_FACTS_SABOTAGE=exactrule`): with the exact
    /// rule results, a sum is the hull of its operands instead of their
    /// sum, a claim too narrow that the witnesses must catch.
    pub exact_rule_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=sealname`): rule R-SEAL-NAME
    /// keeps the owner seal under every named key (`seal_name`), `length`,
    /// `__proto__` and a unit's stores included, and over HARD and escapes
    /// (`seal_setter_sabotage`): the seal kept although a setter exists.
    pub seal_name_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=protodef`): no object of the
    /// prototype chain takes a store (`chain_takes_set`), and a key a
    /// definition put on a program prototype while solving does not count
    /// as a key of the chain (`proto_defined_key`), so a store on an
    /// instance is taken to make an own data property (the claim before
    /// the 10.1.9.2 chain check).
    pub protodef_sabotage: bool,
    /// Rule R-SEAL-NAME (TASEAL1): the typed array templates a named store
    /// wrote under a kept name (`Model::seal_name`). Their owner entry says
    /// so (`IndexedOwner::named`): an inherited setter of that name may run.
    pub seal_named: crate::pts::FxHashSet<TmplId>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrlen`): every index store
    /// counts as one inside its array's birth length (`arr_len_index`).
    pub arr_len_sabotage: bool,
    /// PR-C1 (DESIGN-p4l1 §2.8): a computed-key read of a program Array
    /// adds its past-the-end `undefined` through `Cons::ElemUndef`, not
    /// unconditionally (`PERRY_FACTS_ELEM_UNDEF=0` turns it off).
    pub elem_undef: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrundef`): `ElemUndef`
    /// takes a key that reaches the length's lower bound as below it.
    pub elem_undef_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=numbercall`): every
    /// call is a Number call (`ModuleBindings::number_calls`), a wrong
    /// claim the call-result witness must catch.
    pub number_call_sabotage: bool,
    /// N6: bitwise operators over single int32 values and constant left
    /// shifts take their exact interval (`range::eval_exact`), and module
    /// bindings that hold one Number are exported (`const_numbers`;
    /// `PERRY_FACTS_CONST_NUMBERS=0` turns both off).
    pub const_numbers: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=constnum`): a module binding
    /// with any bounded Number interval is exported as the constant at its
    /// lower bound (`const_numbers`), a wrong claim the read's witness must
    /// catch.
    pub const_number_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrcap`, also `densebirth`):
    /// `new Array(k)` records its birth length past
    /// `MAX_FRESH_DENSE_ARRAY_LENGTH`, over a store the runtime does not
    /// back densely, a wrong claim the element read's capacity witness must
    /// catch.
    pub arr_cap_sabotage: bool,
    /// The length floor is off (`solve::arr_len`;
    /// `PERRY_FACTS_ARRAY_FLOOR=0`): growth makes an array's length ⊤
    /// instead of raising only its upper bound.
    pub arr_floor_off: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrfloor`): an event that
    /// may lower an array's length (`pop`, a `length` store, `splice`)
    /// keeps its interval (`arr_len_top`).
    pub arr_floor_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrappend`): an append
    /// raises the length's upper bound by one, once per token, not per
    /// runtime append (`arr_len_store`).
    pub arr_append_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrfwd`): an append keeps the
    /// length interval, so a token that is pushed to keeps `lo == hi`.
    pub arr_fwd_sabotage: bool,
    /// PR-B (DESIGN-p4l1 §2.2-2.6): plain Array births, the fused-fill
    /// birth and `Rep::Arr` (`PERRY_FACTS_ARRAY_REPS=0` turns them off).
    pub array_reps: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrdense`): every
    /// `new Array(...)` is born hole-free, a wrong claim the `Arr` witness
    /// must catch at an in-floor hole.
    pub arr_dense_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrelem`): an `Arr` value's
    /// element representation counts only its Numbers (`bindings::arr_rep`).
    pub arr_elem_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrlazy`): `JSON.parse`
    /// (`Gen::json_value`) returns a plain Array of Numbers, a wrong claim the witness must
    /// catch at a lazy JSON array header.
    pub arr_lazy_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrfront`): `shift` keeps
    /// the receiver's length interval, so an Array whose first slot was
    /// removed (its elements no longer start at the front of its
    /// allocation) keeps its floor, a wrong claim the element tier's
    /// front-offset witness must catch.
    pub arr_front_sabotage: bool,
    /// Immutable Arrays and constant contents (`const_arrays`;
    /// `PERRY_FACTS_CONST_ARRAYS=0` turns them off).
    pub const_arrays: bool,
    /// Value records (`PERRY_FACTS_VALUE_RECORDS=1`): identity
    /// observations are recorded (`Cons::Identity`). Off, the model is the
    /// one without the lever.
    pub value_records: bool,
    /// A record crosses a program call in a `Record` signature slot
    /// (VR-3b; `PERRY_FACTS_RECORD_SIGNATURES=0` turns it
    /// off: such a call slot then rejects the template, as in VR-3a).
    pub record_signatures: bool,
    /// The admitted value-record templates (`TemplateFacts::record` is
    /// `Ok`), set after the record derive; `bindings::rep_of` reads it.
    pub records: crate::pts::FxHashSet<TmplId>,
    /// The admitted record arrays (VR-4b): Arr template -> the record
    /// template of its elements. Set with `records`; such an Array is no
    /// plain program Array (`bindings::arr_rep`), it is a
    /// `GC_TYPE_RECORD_ARRAY` only the record-array intrinsics touch.
    pub record_arrays: FxHashMap<TmplId, TmplId>,
    /// S0 negative control `vrarrjoin`: a holder of a
    /// record array and of other Arrays is typed a record array (R6's join
    /// ignored), a wrong claim the receiver witness must catch.
    pub record_array_join_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrconst`): a write to an
    /// Array is not recorded (`Model::arr_written`), so a literal that is
    /// stored into keeps its constant contents, a wrong claim the constant
    /// array witness must catch.
    pub arr_const_sabotage: bool,
    /// PR-C3 (DESIGN-p4l1 §3): a field's `Rep::Arr` (`FieldFacts::rep`) and
    /// a field read call's floor (`FieldReadCall::in_floor`);
    /// `PERRY_FACTS_ARRAY_FIELDS=0` turns them off.
    pub array_fields: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=arrfield`): a field's
    /// representation ignores the `null` and `undefined` it also holds, a
    /// wrong claim the witness at the field read must catch.
    pub arr_field_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=restfield`): a Number
    /// field's representation is I32 whatever its interval (I32 at rest,
    /// PR A), a wrong claim the witness at the field read must catch.
    pub rest_field_sabotage: bool,
    /// I32 at rest, PR B (`rest_elems`; `PERRY_REST_ELEMS=0` turns it off).
    pub rest_elems: bool,
    /// The at-rest capacity reservation (`rest_elems::reserve`;
    /// `PERRY_REST_CAPACITY=0` turns it off).
    pub rest_capacity: bool,
    /// Fill births (`fill_births`; `PERRY_ARRAY_FILL_BIRTH=0` turns them off).
    pub fill_births: bool,
    /// I32 at rest, PR C (`rest_fields`; `PERRY_REST_FIELDS=0` turns it off).
    pub rest_fields: bool,
    /// The key signs (`element_keys::collect_signs`;
    /// `PERRY_FACTS_KEY_SIGN=0` turns them off).
    pub key_sign: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=keysign`): every int32 key
    /// is claimed non-negative, a wrong claim the witness at the element
    /// site must catch.
    pub key_sign_sabotage: bool,
    /// A `slice` of an Array bears a plain Array (`builtins::
    /// site_slice_arr`; `PERRY_FACTS_SLICE_BIRTHS=0` turns it off).
    pub slice_births: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=slicebirth`): a `slice`
    /// birth is claimed a plain Array whatever its species constructor (an
    /// `Object` species makes a Number object), a wrong claim the array rep
    /// witness must catch.
    pub slice_birth_sabotage: bool,
    /// The wide keys (`element_keys::collect_wide`;
    /// `PERRY_FACTS_WIDE_KEYS=0` turns them off).
    pub wide_keys: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=widekey`): a key past int32
    /// that may be negative is claimed non-negative, a wrong claim the
    /// witness at the element site must catch.
    pub wide_key_sabotage: bool,
    /// Booleans (`booleans`; `PERRY_FACTS_BOOLEANS=0` turns them off).
    pub booleans: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=bools`): every binding and
    /// field that may hold a Boolean is claimed to hold nothing else, a
    /// wrong claim the witness at the truthiness test must catch.
    pub booleans_sabotage: bool,
    /// Held lengths (`held_lengths`; `PERRY_FACTS_HELD_LENGTHS=0` turns
    /// them off): the solve records who changes an Array's length.
    pub held_lengths: bool,
    /// A binding's facts are read off its shared node and its summary
    /// instance copies (`bindings::BindingNodes`). Off with
    /// `PERRY_FACTS_INSTANCE_NODES=0` and under the negative control
    /// `PERRY_FACTS_SABOTAGE=instlit`: the shared node alone. With rule
    /// R-OBS-BIRTH that is sound (the copies are precision only); the
    /// negative control `sharedalone` turns both off, and the shared node
    /// then claims an instance-born literal's birth state for the Array a
    /// callee grew.
    pub instance_nodes: bool,
    /// Every node a per-binding fact reads through `BindingNodes::of`
    /// (`bindings::binding_reads`), set before the summaries are built. In
    /// a body with births `summary::compress` keeps their slots, so each
    /// has an instance copy that holds the instance's tokens.
    pub binding_reads: crate::pts::FxHashSet<NodeId>,
    /// Every event that may change Array token `.0`'s length or move its
    /// elements (`Model::len_event`): the store site `.1`, or with `.2` the
    /// call `.1` (a builtin method), or with `u32::MAX` nothing the solve
    /// can place. `.3`: the node the store's receiver was read from
    /// (`NO_NODE`: not known here; a call's is its `this`), for
    /// `named_lengths`.
    pub len_events: crate::pts::FxHashSet<(Tok, u32, bool, NodeId)>,
    /// Named lengths (`named_lengths`; `PERRY_FACTS_NAMED_LENGTHS=0` turns
    /// them off): the events are recorded for them too.
    pub named_lengths: bool,
    /// The node a narrowed read of a local sees (`gen::narrow`: a guard's
    /// or a loop test's start and end node) -> that local's node: a store
    /// through such a read is a store through the local's name
    /// (`named_lengths`).
    pub name_of: FxHashMap<NodeId, NodeId>,
    /// DEADARM (`Gen::arm_live`): the `live` node of each `if` arm. Its
    /// guards are control, not data: a guard it holds or fills adds only
    /// its `dst` to a summary slice (`summary::build::slice`).
    pub arm_live: crate::pts::FxHashSet<NodeId>,
    /// The gate copies of a name's read inside an `if` arm -> the node read
    /// (`Gen::live_gate`, `Gen::presence_read`). A copy is made after its
    /// source and nothing else writes it, so following the map ends at the
    /// ungated node (rule R-GATE-CALLEE).
    pub gate_src: FxHashMap<NodeId, GateSrc>,
    /// Receiver nodes of the index stores' `Cons::LenIndex` rules.
    pub len_index_stores: crate::pts::FxHashSet<NodeId>,
    /// Receiver node of a `pop` or a generic permutation (`Cons::LenIndex`
    /// with no store) -> a store site that names its function.
    pub len_index_sites: FxHashMap<NodeId, SiteId>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=restlane`): a field whose
    /// rep is F64 is admitted as an I32 lane too (`rest_fields`), a wrong
    /// claim the proven store's witness must catch.
    pub rest_lane_sabotage: bool,
    /// Object tokens a generic reader may touch (`Model::rest_obj_used`):
    /// their class gets no I32 lane.
    pub obj_used: crate::pts::FxHashSet<Tok>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=restelem`): a builtin
    /// method's use of an Array is not recorded (`Model::rest_used`), so an
    /// Array a native writes may be admitted at rest, a wrong claim the
    /// at-rest load witness must catch.
    pub rest_elem_sabotage: bool,
    /// Array tokens a generic reader may touch (`Model::rest_used`): never
    /// at rest.
    pub arr_used: crate::pts::FxHashSet<Tok>,
    /// The fused fill births `new Array(k).fill(v)` (`Gen::call_with`).
    pub(crate) rest_fills: Vec<crate::rest_elems::RestFill>,
    /// VR-4b: an array literal that is the whole value of a
    /// `let`, of a local assignment, of a named store or of a class field
    /// initializer: the holder codegen births it for
    /// (`records::ArrBirth`).
    pub(crate) arr_birth_holder: FxHashMap<TmplId, crate::records::ArrBirth>,
    /// VR-4b: the bindings of a for-of's source and of its iterator arm's
    /// temporaries (`perry_hir::lower::for_of_guard`), whose iteration
    /// protocol uses are the for-of intrinsic's.
    pub(crate) for_of_relays: crate::pts::FxHashSet<NodeId>,
    /// VR-4b: the receivers of a generic in-place permutation
    /// (`Gen::permuted_len`), whose `Cons::LenIndex` is not a `pop`'s.
    pub(crate) arr_permuted: crate::pts::FxHashSet<NodeId>,
    /// The receiver relays `array_method` makes for a fused fill's call.
    pub rest_fill_relays: Vec<NodeId>,
    /// Push-filled births (`push_fills`; `PERRY_REST_PUSH_FILL=0` turns them
    /// off), and the negative control `PERRY_FACTS_SABOTAGE=restpush`.
    pub push_fills: bool,
    pub push_fill_sabotage: bool,
    /// Each fill's final length, by its index (`push_fills::Fills::lens`).
    pub push_fill_lens: Vec<u32>,
    /// The templates a fill births (`push_fills::born`), with the fill.
    pub push_fill_tmpls: FxHashMap<TmplId, u32>,
    /// The store sites of fill pushes, with the fill: no append and no
    /// generic use for an Array of that fill.
    pub push_fill_sites: FxHashMap<SiteId, u32>,
    /// `new Array()` call sites that are a fill's birth, with the fill.
    pub push_fill_new_sites: FxHashMap<SiteId, u32>,
    /// The fill pushes the generator walked.
    pub(crate) push_fill_pushes: Vec<crate::push_fills::FillPush>,
    /// The templates admitted at rest (`rest_elems::admit`), and why each
    /// other candidate was not (`rest_elems::probe`).
    pub rest_tmpls: crate::pts::FxHashSet<TmplId>,
    pub rest_refused: FxHashMap<TmplId, String>,
    pub max_work: u64,
    /// The caller's stop flag (`FactsConfig::stop`), read with the bounds
    /// (`Model::stopped`).
    pub stop: Option<&'static std::sync::atomic::AtomicBool>,
    /// Work the compile's earlier passes over the same program already did
    /// (the activation pass, an earlier round, a restart): `max_work` is one
    /// budget for the whole facts phase (`Model::phase_work`).
    pub work_before: u64,
    /// Generation's steps (a constraint attached, an edge made), in
    /// generation and in the solve: part of the facts phase's budget
    /// (`Model::phase_work`) beside `work`, so a phase whose cost is in
    /// building the graph stops at the budget too. Not in `Stats::work`.
    pub gen_units: std::cell::Cell<u64>,
    /// `gen_units` count toward the budget: a model the compile's pipeline
    /// generated (`generate`); a model a unit test builds by hand measures
    /// the solver's `work` alone. `PERRY_FACTS_SABOTAGE=work` (the old
    /// accounting) leaves them out too.
    pub gen_budget: bool,
    pub max_nodes: usize,
    pub atoms: Vec<String>,
    pub atom_index: FxHashMap<String, Atom>,
    /// The atoms of class private names (`Model::private_atom`), by their
    /// storage key: a key apart from every public key of that spelling.
    pub private_atoms: FxHashMap<String, Atom>,
    pub runtime_symbol_atoms: FxHashMap<u32, Atom>,
    pub runtime_symbol_ids: FxHashMap<Atom, u32>,
    /// Internal slots and solver index slots inhabit a separate key space
    /// from JavaScript strings of the same spelling (ECMA-262 6.1.7.2).
    pub internal_atoms: FxHashMap<String, Atom>,
    /// `atom_internal[a]`: atom `a` is the one `internal_atom` minted for its
    /// label (the value of `internal_atoms` under it). Set when it is minted;
    /// atoms past the end are not internal.
    pub atom_internal: Vec<bool>,
    pub calls: Vec<CallSite>,
    pub stores: Vec<StoreSite>,
    /// (target fns node, bound this, bound args)
    pub bound: Vec<(NodeId, NodeId, Vec<NodeId>, ArgList)>,
    /// Per bound value, its root target: the one function value that is no
    /// bound function at the end of its target links (`bound_into_result`
    /// keys a bound value by it). BoundFunctionCreate (ECMA-262 10.4.1.3
    /// step 1) gives the bound value `target.[[GetPrototypeOf]]()`, and a
    /// bound target's is its own target's: every chain question on a bound
    /// value is its root's (`builtins::bound_root`).
    pub bound_root: Vec<Tok>,
    pub fields: FxHashMap<(Tok, Atom), NodeId>,
    /// R9BIRTH3 rule M: per class, the methods its constructor's followed
    /// `this.m()` calls name (`CtorPhase::m_calls`), checked against the
    /// solved prototypes (`derive::rule_m_problem`).
    /// RULEM1: with the class on the chain that declares the method
    /// (`None`: not resolved: a problem).
    pub rule_m: FxHashMap<TmplId, Vec<(Atom, Option<TmplId>)>>,
    /// R9STORE3 rule S (`CtorPhase::s_calls`): per class, the keys whose
    /// construction-phase store its constructor followed into a setter, with
    /// the class that declares that setter (`None`: not resolved: a problem);
    /// checked against the solved prototypes (`derive::rule_m_problem`).
    pub rule_s: FxHashMap<TmplId, Vec<(Atom, Option<TmplId>)>>,
    /// RULEM2: the classes `Q` with followed calls (`rule_m`) that a class
    /// below overrides (`Gen::settle_rule_m`): their birth is the birth with
    /// every followed call taken as a leak (`CtorPhase::same_birth`, or that
    /// phase itself), the same whichever method the call runs.
    pub rule_m_free: crate::pts::FxHashSet<TmplId>,
    /// Rule R-RECV-CHAIN: per class `Q`, the keys its constructor creates by
    /// a plain store and the method names it reads while `this` is
    /// unobserved (`CtorPhase::plain_adds`, `method_reads`): steps that run
    /// no code only while no prototype of the constructed object's chain
    /// holds an accessor under the key (`Model::birth_step_hit`).
    pub birth_steps: FxHashMap<TmplId, Vec<Atom>>,
    /// Negative controls `PERRY_FACTS_SABOTAGE=recvchain-gen` (1: the test
    /// against the accessors class bodies declare is skipped) and
    /// `recvchain-solved` (2: the test against the solved prototypes is).
    pub recv_chain_sabotage: u8,
    /// RULEM2: the classes whose own birth keys were taken with the parent
    /// chain leaking `this` (`Gen::compute_birth_keys`, `parent_chain_leaks`):
    /// none of them is definite or an inert key.
    pub birth_parent_leaks: crate::pts::FxHashSet<TmplId>,
    pub field_any: FxHashMap<Tok, NodeId>,
    /// JSON tree positions (`solve::json_pos`): the position class each
    /// JSON token stands for. A fact of the token, keyed by the token.
    pub json_pos: FxHashMap<Tok, JsonPos>,
    /// JSON position classes by key (`solve::json_pos` FOLD): (root object
    /// token, the last step) -> the class's object and array tokens.
    /// Compiler-internal: nothing of it reaches the binary.
    pub json_class: FxHashMap<(Tok, JsonStep), (Tok, Tok)>,
    /// Rule R-JSON-NAME-TEXT (`json_names`): the property names the program
    /// text names. Set once, before generation: the same set whatever the
    /// order of the solve.
    pub json_names: crate::pts::FxHashSet<Box<str>>,
    /// A parse's result pair (object, array) -> the one inner pair of that
    /// parse birth (`Model::json_inner`, FRESHSITE R2).
    pub json_inner_of: FxHashMap<(Tok, Tok), (Tok, Tok)>,
    /// JSON-RT parse sites (`solve::json_rt`): the site's `json` object
    /// token -> its any-JSON value, root and nested nodes (made on first
    /// use). Compiler-internal, as everything below.
    pub json_rt_loose: FxHashMap<Tok, (NodeId, NodeId)>,
    /// JSON-RT: (site, source token) -> the source's copy at that site.
    pub json_rt_copy: FxHashMap<(Tok, Tok), Tok>,
    /// JSON-RT: source token -> its copies (copy, site), for keys it gains
    /// later.
    /// (copy, site, site's Array token).
    pub json_rt_to: FxHashMap<Tok, Vec<(Tok, Tok, Tok)>>,
    /// RTOBJ33 message clone sites (`Model::clone_value`): the site's `json`
    /// object token -> the call that clones there. A JSON-RT site absent
    /// here is a `JSON.parse(JSON.stringify(x))` site.
    pub clone_sites: FxHashMap<Tok, CallId>,
    /// RTOBJ33: a JSON-RT or clone copy -> the token it copies first (never
    /// itself a copy). A clone of a copy is the clone of that token, which
    /// also takes the copy's values: copies stay finitely many when clones
    /// flow back into a clone (`port.postMessage(e.data)` in a handler).
    pub copy_root: FxHashMap<Tok, Tok>,
    /// What `toJSON` returns on a token (`Protocol::Json`'s result node).
    pub json_rt_ret: FxHashMap<Tok, NodeId>,
    /// An array's values under a key no store named (`Model::named_any`):
    /// what its named non-index keys read. Its elements are not among them.
    /// A module namespace's values every name reads (DECISIONS 215).
    pub named_any: FxHashMap<Tok, NodeId>,
    /// DECISIONS 215: a module namespace -> the namespaces of its `export *`
    /// sources (`TOP`: one outside the program), and the names the module
    /// exports itself (those shadow every `export *`).
    pub star_from: FxHashMap<Tok, Vec<Tok>>,
    pub ns_own: crate::pts::FxHashSet<(Tok, Atom)>,
    /// The names of `ns_own` a module exports to its other units only
    /// (`DeclUnitView::unit_exports`, §12.3): no namespace key, so no
    /// namespace read resolves them (`derive::callee::resolve_export`).
    pub ns_unit_only: crate::pts::FxHashSet<(Tok, Atom)>,
    pub all_fields: FxHashMap<Tok, NodeId>,
    /// `Model::hole`: what an Array's iteration reads at a hole.
    pub holes: FxHashMap<Tok, NodeId>,
    /// `Model::index_slots_merge`: tokens whose index slots hold every
    /// element (a slot born later is born merged).
    pub index_merged: crate::pts::FxHashSet<Tok>,
    /// Rest parameter arrays (`Model::is_rest_arr`): index-exact
    /// (`Model::index_slot`) from their birth.
    pub rest_param_tmpls: crate::pts::FxHashSet<TmplId>,
    /// Rule R-FROM-ARGS: `Array.from(arguments)` templates of a strict
    /// function's own (unmapped) `arguments` object, each with that
    /// object's template. ECMA-262 23.1.2.1 step 5 with 10.4.4.6 step 20
    /// (`@@iterator` = %Array.prototype.values%, 23.1.5.1): index `k` of the
    /// copy is what index `k` of the run's `arguments` object holds
    /// (CreateDataPropertyOrThrow(A, k, arguments[k])), so the copy is
    /// index-exact as a rest array is (`Model::is_rest_arr`).
    pub args_copies: FxHashMap<TmplId, TmplId>,
    /// Rule R-FROM-ARGS: each copy token with its run's `arguments` token
    /// (`Model::args_copy_source`), checked again once the worklist is
    /// empty (`Model::settle_args_copies`).
    pub args_copy_pairs: FxHashMap<Tok, Tok>,
    /// Rule ARGS-POS: `arguments` templates whose objects are index-exact
    /// (`Model::is_index_exact`) from their birth: an unmapped object
    /// (strict code, ECMA-262 10.4.4.6) or a mapped one of a function with no
    /// formal parameter (10.4.4.7 maps no index). A call without a spread
    /// argument stores argument `i` at index `i` only (CreateDataProperty).
    pub args_exact_tmpls: crate::pts::FxHashSet<TmplId>,
    /// Rule SPREAD-POS: (token, dst) of each `Cons::SpreadOther` that held a
    /// positional token back (`spread_positional`), looked at again in
    /// `settle_spread_other`.
    pub spread_other_held: Vec<(Tok, NodeId)>,
    /// Rule R-SPREAD-REST: per rest array token, the spread calls that bind
    /// it by position (`Cons::RestSpread` arrived with the token); every
    /// index slot of the token, born before or after, is bound to each
    /// (`Model::rest_spread_slot`).
    pub(crate) rest_spread_srcs: FxHashMap<Tok, Vec<crate::solve::RestSpreadSrc>>,
    /// Rule R-SPREAD-REST: the (call binding, index) pairs already bound.
    pub(crate) rest_spread_bound: crate::pts::FxHashSet<(crate::solve::RestSpreadSrc, u32)>,
    /// Rule R-SPREAD-REST: the binding stores that put every value a
    /// positional spread yields into the rest array's elements. Each value
    /// stands at the index its position gives (the slots take them one by
    /// one), so the store moves no element: the array stays index-exact.
    pub(crate) rest_spread_sites: crate::pts::FxHashSet<SiteId>,
    /// Rule R-REST-LEN: the store sites of call bindings into a rest array
    /// (`Model::rest_store`, the expanded call's): the arguments such a
    /// store writes are counted by the call's `Cons::RestLen`, so it is no
    /// length event of the rest array it fills.
    pub(crate) rest_bind_sites: crate::pts::FxHashSet<SiteId>,
    /// Rule R-REST-LEN: rest arrays whose length node was made before a
    /// call was bound to their run (`Model::settle_rest_len`).
    pub(crate) rest_len_watch: Vec<Tok>,
    /// The highest length an append or index store asked for while the
    /// Array's length interval was still empty (no birth bound yet): the
    /// first birth interval is raised to it (`Model::arr_len_first`).
    pub(crate) len_raised_empty: crate::pts::FxHashMap<Tok, i64>,
    /// Negative control (`FactsConfig::sabotage` = `restlen`): a rest array
    /// is one shorter than the arguments its call passes.
    pub rest_len_sabotage: bool,
    /// Rule R-IDX-SELF (`solve/idx_self.rs`).
    pub(crate) idx_self: crate::solve::idx_self::IdxSelf,
    /// Negative controls of rule R-SPREAD-REST (`PERRY_FACTS_SABOTAGE=`):
    /// `restspread`: the rule is off (a spread call stores every argument
    /// at an unknown index of the rest array). `restspread-other`: an index
    /// takes no value of a spread operand that has no positions (a Set, a
    /// generator). `restspread-any`: the rest array's elements do not take
    /// the spread's values. `restspread-swap`: index `j` reads the position
    /// after its own.
    pub rest_spread_sabotage: u8,
    /// Rules R-SLICE-POS, R-CONCAT-POS (`solve/index_copy.rs`): the arrays
    /// `slice` and `concat` made that keep the positions of their sources.
    pub(crate) index_copies: FxHashMap<Tok, Vec<crate::solve::IndexCopySrc>>,
    /// (copy, source, index) of each slot that waits for the source's
    /// start or lengths (`Model::settle_index_copies`).
    pub(crate) index_copy_open: Vec<(Tok, u32, u32)>,
    /// What the chain of an index copy's source holds under a number.
    pub(crate) index_copy_chain: FxHashMap<Tok, NodeId>,
    /// `concat`'s items (`crate::solve::ConcatItem`) by the node given.
    pub(crate) concat_items: FxHashMap<NodeId, crate::solve::ConcatItem>,
    /// The same of a receiver, by its token.
    pub(crate) concat_receivers: FxHashMap<Tok, crate::solve::ConcatItem>,
    /// `slicepos`: the rules are off. `slicepos-next`: slot `i` takes the
    /// position after its own. `slicepos-spreads`: an Array argument of
    /// `concat` is never an element itself.
    pub index_copy_sabotage: u8,
    /// DEADFN15: the function whose rest parameter makes template `tm`.
    pub rest_owner: std::collections::HashMap<TmplId, FnIdx>,
    /// DEADFN15: the function and loop depth of each source call site.
    pub call_place: std::collections::HashMap<CallId, (FnIdx, u32)>,
    /// DEADFN15: per rest array token, what was stored directly at its
    /// index 0 (`Model::rest_front`), the one site that shifts it, whether
    /// it lost its confinement (`rest_front_widen`), the shift results read
    /// from the front, and the nodes watched for it.
    pub rest_fronts: std::collections::HashMap<Tok, NodeId>,
    pub rest_front_site: std::collections::HashMap<Tok, SiteId>,
    pub rest_front_open: std::collections::HashSet<Tok>,
    pub rest_front_reads: std::collections::HashMap<Tok, Vec<NodeId>>,
    pub rest_front_watch_fn: std::collections::HashMap<NodeId, FnIdx>,
    /// Rule RT (`builtins::regex_tail`): the tails of the analysable regex
    /// literals, the tail of each literal's template (its
    /// [[OriginalSource]] and [[OriginalFlags]], 22.2.3.1; no program
    /// operation changes them), and the one tail each `exec` record
    /// derived captures for (a second one merges its index slots).
    pub(crate) regexp_tails: Vec<crate::builtins::regex_tail::Tail>,
    pub(crate) regexp_tail_of: crate::pts::FxHashMap<TmplId, u32>,
    pub(crate) regexp_exec_tail: crate::pts::FxHashMap<Tok, u32>,
    /// Rule M7: per `new RegExp(P)` object, P's one constant (`None`: any
    /// other pattern) and its tail; the `exec` records that took the tail.
    pub(crate) regexp_ctor_pat: crate::pts::FxHashMap<Tok, (Option<Atom>, Option<u32>)>,
    pub(crate) regexp_ctor_recs: crate::pts::FxHashMap<Tok, Vec<Tok>>,
    /// Rule M7: the `new RegExp(P)` objects of a pattern operand without
    /// flags; the `exec` records (and inputs) waiting for an undecided P,
    /// and those records.
    pub(crate) regexp_ctor_toks: crate::pts::FxHashSet<Tok>,
    /// Rule M9: the ASCII characters of a regex literal's one class when
    /// its flags are `g` (and `d`) only (`regex_tail::global_class`).
    pub(crate) regexp_class_of: crate::pts::FxHashMap<TmplId, u128>,
    /// Rule M9: the pattern and flags operands of `new RegExp(P, F)`.
    pub(crate) regexp_ctor_args: crate::pts::FxHashMap<Tok, (NodeId, NodeId)>,
    /// Nodes given a String form that holds only while no unknown code
    /// exists (`realm_held`): any string once it does
    /// (`Model::realm_widen_strs`).
    pub(crate) realm_str_dsts: Vec<NodeId>,
    /// Rule OBJECT-TO-STRING (ECMA-262 20.1.3.6): objects whose ToString
    /// may be other than "[object Object]" (`objtag_open`), the objects
    /// probed (`Cons::ObjTagProbe`), the String nodes that took
    /// "[object Object]" for each object of a chain (any string once one
    /// opens or escapes), and the Plus result the current `plus_strs` runs
    /// for (`None`: no object gives that text).
    pub(crate) objtag_open: crate::pts::FxHashSet<Tok>,
    pub(crate) objtag_probed: crate::pts::FxHashSet<Tok>,
    pub(crate) objtag_watch: crate::pts::FxHashMap<Tok, Vec<NodeId>>,
    pub(crate) objtag_sink: Option<NodeId>,
    /// Rule R-KEY-OBJECT (`Model::key_objects`): objects whose
    /// ToPropertyKey may be other than "[object Object]" (`objkey_open`),
    /// the objects probed, per object of a chain the (key side node,
    /// key object) pairs that took the name, the side node of each key
    /// node, and the (key node, object) pairs the side node answers for.
    pub(crate) objkey_open: crate::pts::FxHashSet<Tok>,
    pub(crate) objkey_probed: crate::pts::FxHashSet<Tok>,
    pub(crate) objkey_value_of: crate::pts::FxHashSet<Tok>,
    pub(crate) objkey_watch: crate::pts::FxHashMap<Tok, Vec<(NodeId, Tok)>>,
    pub(crate) objkey_node: crate::pts::FxHashMap<NodeId, NodeId>,
    pub(crate) objkey_done: crate::pts::FxHashSet<(NodeId, Tok)>,
    pub(crate) regexp_pending: crate::pts::FxHashMap<Tok, Vec<(Tok, NodeId)>>,
    pub(crate) regexp_pending_recs: crate::pts::FxHashSet<Tok>,
    /// Rule M8: each regex literal template whose `source` is its pattern
    /// text (`regex_tail::source_is_pattern`).
    pub(crate) regexp_source_of: crate::pts::FxHashMap<TmplId, String>,
    /// Each regex literal template without the `d` flag: its `exec` records
    /// have no `indices` (`Model::regexp_may_have_indices`).
    pub(crate) regexp_no_indices: crate::pts::FxHashSet<TmplId>,
    /// `Model::arr_len`: the node of an Array token's `length`.
    pub arr_len: FxHashMap<Tok, NodeId>,
    /// Rule R-LEN (`solve::arr_len`, `PERRY_FACTS_LEN_U32=0` turns it
    /// off): a length read is `[0, 2^32 - 1]` where nothing narrower is
    /// known.
    pub len_u32: bool,
    /// Rule R-LEN: the one source of a length below 2^32 (`len_u32_into`).
    pub(crate) len_u32_src: Option<NodeId>,
    /// Rule R-LEN: per Array token, its length as a read sees it
    /// (`arr_len_into`).
    pub(crate) arr_len_u32: FxHashMap<Tok, NodeId>,
    /// The birth length of an array literal template (`solve::arr_len`).
    pub arr_birth_len: FxHashMap<TmplId, i64>,
    /// Rule COPY-LEN (`solve::arr_len`, `Model::arr_copy_len`): an Array
    /// token born as a copy of other Arrays' indices, and the length
    /// interval it is born with.
    pub arr_copy_birth: FxHashMap<Tok, Iv>,
    /// Rule R-STR-FINITE (i) (`Model::str_at`): the (receiver, key, result)
    /// triples that carry `Cons::StrAt`, and the (key, result) pairs whose
    /// String receivers it answers for.
    pub(crate) str_at_done: crate::pts::FxHashSet<(NodeId, NodeId, NodeId)>,
    pub(crate) str_at_keys: crate::pts::FxHashSet<(NodeId, NodeId)>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=strfinite`): an index read
    /// of a String is any one-unit String, a `replace` is exact for one
    /// constant per operand only (rule R-STR-FINITE off).
    pub str_finite_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=splitconst`): rule
    /// R-SPLIT-CONST leaves out the last piece.
    pub(crate) split_const_sabotage: bool,
    /// The native method runs on what ToString (22.1.3 `String.prototype`
    /// methods) or unboxing makes of a receiver that is not that primitive
    /// (`builtins::converted_method`): the String entries of the call's
    /// `this` node are not the text the method works on.
    pub(crate) this_converted: bool,
    /// Negative controls of rule R-HTML-WRAP (`PERRY_FACTS_SABOTAGE`):
    /// `htmltag` gives `sub` the tag of `sup`, `htmlrun` wraps constants the
    /// solver made too, `textthis` reads the `this` node of a converted
    /// receiver, `normkeep` keeps the whole known prefix in `normalize`.
    pub(crate) text_sabotage: Option<&'static str>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=borniter`): an iterator a
    /// realm declaration makes is an opaque object of its prototype (rule
    /// R-BORN-ITER off).
    pub born_iter_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=copylen`): a copy is born
    /// one longer than its source (rule COPY-LEN).
    pub copy_len_sabotage: bool,
    /// Negative control of rule R-NUM-KEY (`PERRY_FACTS_SABOTAGE=numkey`): a
    /// Number key of `defineProperty`, `in` and `delete` is an unknown key and
    /// a digit-string store is an element store, as before the rule.
    pub numkey_sabotage: bool,
    /// Negative control of rule GLOBGET (`PERRY_FACTS_SABOTAGE=globget`,
    /// verify-facts must stop): an accessor lookup made on the global
    /// sentinel visits the sentinel's own token, as before the rule
    /// (`Model::global_holder`).
    pub globget_sabotage: bool,
    /// Negative control of rule NS-OWN-ACC (`PERRY_FACTS_SABOTAGE=nsownacc`,
    /// verify-facts must stop): a read of a builtin object's own declared
    /// property ends at the realm's value and asks no accessor the program
    /// defined over it, as before the rule (`Model::load_from`).
    pub ns_own_acc_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=nsinherit`, verify-facts must
    /// stop): a builtin constructor counts a key its parent constructor or
    /// its chain holds as its own, as before `builtins::namespace_inherits`.
    pub nsinherit_sabotage: bool,
    /// `PERRY_FACTS_SABOTAGE=lateaccessor`: R-LATE-SLOTS keeps the late keys
    /// of a literal an accessor is defined on (negative control).
    pub late_accessor_sabotage: bool,
    /// `PERRY_FACTS_SABOTAGE=latesymbol`: R-LATE-SLOTS takes a Symbol key as
    /// a late key (negative control).
    pub late_symbol_sabotage: bool,
    /// `PERRY_FACTS_SABOTAGE=latedefine`: R-LATE-SLOTS keeps the late keys of
    /// a literal a data definition names a key of (negative control).
    pub late_define_sabotage: bool,
    /// `PERRY_FACTS_SABOTAGE=delkeydefinite`: R-DEL-HOLE keeps a deleted
    /// layout key definite (negative control).
    pub del_definite_sabotage: bool,
    /// Wrong-fact control of rule R-NUM-KEY (`PERRY_FACTS_SABOTAGE=numkey-wrong`,
    /// verify-facts must stop): `defineProperty` under a Number names a
    /// non-numeric key.
    pub numkey_wrong: bool,
    /// Negative control of rule R-MAP-KEYS (`PERRY_FACTS_SABOTAGE=mapkeys`):
    /// a descriptor map that gained a key after birth defines under a
    /// computed key, as before the rule.
    pub mapkeys_sabotage: bool,
    /// Negative control of rule R-DESCS-KEYED (`PERRY_FACTS_SABOTAGE=desckey`):
    /// every value is described by the merged descriptor.
    pub desckey_sabotage: bool,
    /// Wrong-fact control of rule R-DESCS-KEYED
    /// (`PERRY_FACTS_SABOTAGE=desckey-wrong`, verify-facts must stop): a map
    /// lacks the accessor names of its object.
    pub desckey_wrong: bool,
    /// Negative control of rule R-DESC-OBJ (`PERRY_FACTS_SABOTAGE=descobj`):
    /// a declared own value that is a record has no representation, so the
    /// descriptor read of its holder is unknown.
    pub desc_obj_sabotage: bool,
    /// Negative control `PERRY_FACTS_SABOTAGE=accrecv` (`acc_result`).
    pub accrecv_sabotage: bool,
    /// Negative control `PERRY_FACTS_SABOTAGE=thiscallable`: the `this`
    /// half takes a function for a value it does nothing with
    /// (`Model::this_acts_on`) and the method node lists none
    /// (`Model::this_callable`): a method's `this` holds no receiver.
    pub thiscallable_sabotage: bool,
    /// Negative control `PERRY_FACTS_SABOTAGE=gencallee`: a call site's
    /// callee set takes a generator object for the body of its step
    /// closure (`derive::callee::callee_set`).
    pub gencallee_sabotage: bool,
    /// Negative control `PERRY_FACTS_SABOTAGE=gencall`: a generator object
    /// is called as the function its step closure is
    /// (`Model::generator_object`).
    pub gencall_sabotage: bool,
    /// Negative control `PERRY_FACTS_SABOTAGE=effectread`: a declared
    /// effect's read of one key on a node gets the read node of another.
    pub effectread_sabotage: bool,
    /// Wrong-fact control of rule R-MAP-KEYS (`PERRY_FACTS_SABOTAGE=mapkeys-wrong`,
    /// verify-facts must stop): a map's named keys are not defined.
    pub mapkeys_wrong: bool,
    /// Wrong-fact control of rule R-DV-KIND-READ (`PERRY_FACTS_SABOTAGE=dvkind`,
    /// verify-facts must stop): `getUint8` claims [0, 127].
    pub dv_kind_sabotage: bool,
    /// Wrong-fact control: a nested concatenation names a different key.
    pub concat_sabotage: bool,
    /// Negative control of rule R-PFX-COMMON-HEAD (`PERRY_FACTS_SABOTAGE=pfxhead`):
    /// a string product past the prefix limit keeps no head, as before the rule.
    pub pfx_head_sabotage: bool,
    /// Wrong-fact control of rule SUM-ONE-MASK (`PERRY_FACTS_SABOTAGE=onemask`):
    /// a joined entry excludes the characters of one of its products.
    pub one_mask_sabotage: bool,
    /// Wrong-fact control of rule R-KEY-CONCAT (`PERRY_FACTS_SABOTAGE=keyconcat`,
    /// verify-facts must stop): a key sum names only the key `"wrong-key"`.
    pub key_concat_sabotage: bool,
    /// Negative control of rule SYMFOR-CALL (`PERRY_FACTS_SABOTAGE=symfor`):
    /// a call of the native `Symbol.for` returns any String, `undefined` or a
    /// Symbol of unknown identity, as every Symbol static did before.
    pub symfor_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=fnkindproto`): an async,
    /// generator or async-generator function is claimed to be born with
    /// `%Function.prototype%` (rule FN-KIND-PROTO off, and wrong).
    pub fn_kind_sabotage: bool,
    /// Negative control of rule R-NS-PRIM-CALL
    /// (`PERRY_FACTS_SABOTAGE=nsprimcall`): a method call of a namespace member
    /// declared as a primitive is the generic unknown static again.
    pub ns_prim_call_sabotage: bool,
    /// Wrong-fact control of rule R-NS-PRIM-CALL
    /// (`PERRY_FACTS_SABOTAGE=nsprimcall-wrong`): a method call of a namespace
    /// member declared as a primitive binds no stored value either (a
    /// redefined `Object.name` function is never called): VF must trap.
    pub ns_prim_call_wrong: bool,
    /// Negative control of rule SPREAD-KEY (`PERRY_FACTS_SABOTAGE=spreadkey`):
    /// a computed member of an object literal with a spread stores under the
    /// Any key whatever its key names.
    pub spread_key_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=fam`, `PERRY_FACTS_RFAM=0`):
    /// a computed read of a builtin chain under a non-finite key mints
    /// every member's token again (rule R-FAM off).
    pub rfam_off: bool,
    /// Rule R-ISET off (`PERRY_FACTS_ISET=0`): a namespace's computed read
    /// yields one token per static function again.
    pub iset_off: bool,
    /// Negative control `PERRY_FACTS_SABOTAGE=isetread`: a member's own read
    /// skips the summaries that denote it (`native_holders`).
    pub iset_read_sabotage: bool,
    /// Rule R-FAM: the member sets `Native::Family(i)` denotes (sorted by
    /// identity, interned: one summary value per distinct set).
    pub family_sets: Vec<Vec<Native>>,
    pub family_set_ids: FxHashMap<Vec<Native>, u32>,
    /// Rule R-FAM: realm native identity -> the `family_sets` ids whose set
    /// lists it, filled where a set is interned, so a native's holders are
    /// the summaries listed here, not every summary.
    pub family_by_member: FxHashMap<&'static str, Vec<u32>>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=forinarr`): a loop over a
    /// primitive or an Array runs with every key (rule FORIN-KEYS off).
    pub forin_arr_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=freshroot`, or `births` for
    /// both birth rules): rule R-FRESH-ROOT off, a call the solver makes
    /// for a receiver token is its own birth site again.
    pub freshroot_off: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=runimage`, or `births`):
    /// rule R-RUN-IMAGE off, every birth of a per-site run is per site.
    pub runimage_off: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=birthtoks`): a summary
    /// instance's copy of a rule keeps the template token of a birth as
    /// its object operand (`summary::map_cons_toks` off).
    pub birth_toks_off: bool,
    /// Negative control (`PERRY_FACTS_ARGSBIRTH=0`, or
    /// `PERRY_FACTS_SABOTAGE=argsbirth`): rule R-ARGS-BIRTH off, a per-site
    /// run images its `arguments` object under R-RUN-IMAGE again (one object
    /// for every run of the birth site).
    pub argsbirth_off: bool,
    /// Negative control (`PERRY_FACTS_FROMARGS=0`, or
    /// `PERRY_FACTS_SABOTAGE=fromargs`): rule R-FROM-ARGS off,
    /// `Array.from(arguments)` is an array of every argument again.
    pub fromargs_off: bool,
    /// Negative control (`PERRY_FACTS_SPAWN=0`, or
    /// `PERRY_FACTS_SABOTAGE=spawn`): rule R-SPAWN off, a `child_process`
    /// call the HIR lowers to its own construct (`Expr::ChildProcessSpawn`
    /// ...) fails closed again (`Gen::fail_closed`).
    pub spawn_off: bool,
    /// Negative control (`PERRY_FACTS_FNBIRTH=0`, or
    /// `PERRY_FACTS_SABOTAGE=fnbirth`): rule R-FN-BIRTH off, a nested
    /// function value without outer terms is one template token
    /// `Func(g, NO_CTX)` for every run of its enclosing body again.
    pub fnbirth_off: bool,
    /// Test-only negative control (`FactsConfig::sabotage` = `envrun`): the
    /// captured variables only a closure writes are one for all runs of the
    /// closure's maker, as without rule R-ENV-RUN.
    pub env_run_off: bool,
    /// Test-only negative control (`FactsConfig::sabotage` = `armcopy`): a
    /// closure that reaches its maker's result only through a copy made in
    /// an arm of a conditional does not make the function a closure maker,
    /// as before.
    pub arm_copy_off: bool,
    /// The nodes of a body that hold its active function object (ECMA-262
    /// 9.4 execution contexts; `Expr::CurrentStepClosure`: the step an await
    /// resumes). A run of a closure is one of its own function object, with
    /// that object's environment, so its copy holds the run's token
    /// (`CAP_ACTIVE`), never the template's.
    pub active_fn: crate::pts::FxHashMap<FnIdx, Vec<NodeId>>,
    /// Negative control (`PERRY_FACTS_GATE_CALLEE=0`, or
    /// `PERRY_FACTS_SABOTAGE=gatecallee`): rule R-GATE-CALLEE off, a call
    /// through a DEADARM gate copy of a plain callee holder has one run
    /// per function token for every caller run again.
    pub gate_callee_off: bool,
    /// Negative control (`PERRY_FACTS_ARGSRUN=0`, or
    /// `PERRY_FACTS_SABOTAGE=argsrun`): rule R-ARGS-RUN off, the no-context
    /// run's rest array / `arguments` object is the template token again
    /// (an observation token: unsound).
    pub argsrun_off: bool,
    /// Negative control (`PERRY_FACTS_ARGSFN=0`, or
    /// `PERRY_FACTS_SABOTAGE=argsfn`): rule R-ARGS-FN off, the rest array /
    /// `arguments` object of a run a layout, site or value keys is born per
    /// (template, the run's birth context) again, shared by the runs of
    /// every function value there (a join: sound, less exact).
    pub argsfn_off: bool,
    /// Negative control (`PERRY_FACTS_ARGSKEY=0`, or
    /// `PERRY_FACTS_SABOTAGE=argskey`): rule R-ARGS-KEY off, a constant-index
    /// read `arguments[j]` keys no run (rule M3 sees parameters only).
    pub argskey_off: bool,
    /// Negative control (`PERRY_FACTS_CONSTSRC=0`, or
    /// `PERRY_FACTS_SABOTAGE=constsrc`): rule R-CONST-SRC off, a builtin
    /// model's constant operand is a new node at every run again.
    pub constsrc_off: bool,
    /// Negative control (`PERRY_FACTS_LAZYDST=0`, or
    /// `PERRY_FACTS_SABOTAGE=lazydst`): rule R-LAZY-DST off, a helper
    /// destination node (a run's unpassed `returned(N)`, a walk's raise
    /// relay, a holder set's stop node, a chain store's value and throw
    /// nodes) is made up front again, whether or not a value ever reaches
    /// it.
    pub lazydst_off: bool,
    /// Rule LIT-POS off (`PERRY_FACTS_LITPOS=0`,
    /// `PERRY_FACTS_SABOTAGE=litpos`): an array literal is born without
    /// its index slots, and a read under a canonical index name reads the
    /// object's elements (`field_any`), not its slot.
    pub litpos_off: bool,
    /// Rule R-SYM-DEFINE off (`PERRY_FACTS_SYMDEF=0`, or
    /// `PERRY_FACTS_SABOTAGE=symdef`): a define whose key holds Symbols of
    /// known identity takes the any-Symbol path again (a function receiver
    /// the any-key path), and a well-known Symbol key records an own
    /// computed key that may be `"__proto__"`.
    pub symdef_off: bool,
    /// Negative control (`PERRY_FACTS_OBS_BIRTH=0`, or
    /// `PERRY_FACTS_SABOTAGE=obsbirth`, also under `sharedalone`): rule
    /// R-OBS-BIRTH off, the shared
    /// node of a birth slot holds the template token alone, so a read in a
    /// closure's shared body sees the literal's birth state (unsound).
    pub obsbirth_off: bool,
    /// `PERRY_FACTS_SABOTAGE=obsall`, also under `obsbirth` and `sharedalone`): rule
    /// R-OBS-SUPERSET off, a shared node observes only the instance values
    /// of its read rules, call results and births (unsound).
    pub obsall_off: bool,
    /// R-LAZY-DST: the one program-wide constant source that holds no
    /// value (`Model::no_value`), made at first use.
    pub no_value: Option<NodeId>,
    /// R-CONST-SRC: one source node per primitive kind mask a builtin
    /// model's operand denotes (`Model::prim_src`), as `str_literals` is
    /// per string literal.
    pub prim_srcs: FxHashMap<u16, NodeId>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=mixedkey`): a computed key
    /// that may be a Number beside String constants reads under the site's
    /// shape (rule MIXED-KEY off).
    pub mixed_key_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=keyobject`): an object key
    /// is the general key (rule R-KEY-OBJECT off).
    pub key_object_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=accbfn`): `__defineGetter__`
    /// on a builtin function under a computed key installs an any-key
    /// accessor (rule ACC-KEY-BFN off).
    pub acc_bfn_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=groupsarg`): every `replace`
    /// callback is given a groups object, and every `exec` record of a
    /// literal without group names has one (rule GROUPS-ARG off).
    pub groups_arg_sabotage: bool,
    /// Sabotage `argsiterator`: `@@iterator` of an arguments object returns
    /// nothing.
    pub(crate) args_iterator_sabotage: bool,
    /// Sabotage `nomatchindices`: an `exec` record has no `indices`.
    pub(crate) match_indices_sabotage: bool,
    /// Sabotage `nonewtargetadder`: `Reflect.construct` of a collection with
    /// another new target calls no `set` / `add`.
    pub(crate) new_target_adder_sabotage: bool,
    /// Sabotage `nobirthproto`: every builtin object counts as having the
    /// prototype it was born with (`Model::birth_proto_kept`).
    pub(crate) birth_proto_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=copyholes`): a species
    /// result that keeps its receiver's indices takes none of its holes.
    pub copy_holes_sabotage: bool,
    pub literal_width: FxHashMap<TmplId, i64>,
    /// Array tokens written after their birth (`Model::arr_written`).
    pub arr_stored: crate::pts::FxHashSet<Tok>,
    /// The elements of an array literal template whose elements may all be
    /// constant Numbers (`const_arrays::literal_elems`).
    pub arr_const: FxHashMap<TmplId, Vec<crate::const_arrays::Elem>>,
    /// The element value nodes of an array literal `[e0, …, en-1]` by the
    /// node that holds its token: what a builtin that iterates that literal
    /// as its argument sees at each index (`Promise.all`, 27.2.4.1.2: the
    /// result's index `i` is item `i`).
    pub arr_lit_elems: FxHashMap<NodeId, Vec<NodeId>>,
    /// `new Array(...)` by its call's source site: what gen knows of the
    /// Array its builtin births there (`builtins::site_new_array`).
    pub arr_len_at_site: FxHashMap<SiteId, SiteBirth>,
    /// `Map.prototype.get` reads a Map's values, not its keys
    /// (`solve/map_vals.rs`; `PERRY_FACTS_MAP_VALUES=0` turns it off).
    pub map_values: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=mapvals`): `set`'s key is
    /// taken for its value, a wrong claim about what `get` returns.
    pub map_values_sabotage: bool,
    /// The value node of each Map `get` or `set` ran on (`Model::map_vals`).
    pub map_vals: FxHashMap<Tok, NodeId>,
    /// Maps the program's `new Map(...)` bore (`Model::map_born`).
    pub map_seen: crate::pts::FxHashSet<Tok>,
    /// Maps whose every content write is a modelled `set`
    /// (`Model::map_born`, `Model::map_open`).
    pub map_closed: crate::pts::FxHashSet<Tok>,
    /// Rule R-MAP-GET-KEY: the common value node of a closed Map: what a
    /// `set` under a key that is no String constant stored, and what its
    /// constructor stored (`Model::map_common`).
    pub map_common: FxHashMap<Tok, NodeId>,
    /// Rule R-MAP-GET-KEY: the value node of a closed Map per String
    /// constant key (`Model::map_key_vals`); the common node flows in.
    pub map_key_vals: FxHashMap<(Tok, Atom), NodeId>,
    /// The edges `Cons::MapKeyed` made: (key node, Map, value or result
    /// node, key atom or `Atom::MAX` for the any-key edge).
    pub map_keyed_done: crate::pts::FxHashSet<(NodeId, Tok, NodeId, Atom)>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=mapgetkey`): a key's value
    /// node misses the common node, so `get` under a constant key reads
    /// only the values `set` stored under that constant.
    pub map_get_key_sabotage: bool,
    /// Store sites of `a[i] = v` whose element stores `Cons::LenIndex`
    /// judges against the birth length (`Model::arr_len_store`).
    pub indexed_store_sites: crate::pts::FxHashSet<SiteId>,
    /// Store sites of `a[k] = v` whose key gen proved at most the length
    /// of the Array the local `a` holds there (`gen/in_bounds.rs`): the
    /// store overwrites an element or appends, so it leaves no hole in an
    /// Array whose length never shrinks (`Cons::IndexKept`).
    pub inbounds_sites: crate::pts::FxHashSet<SiteId>,
    /// Arrays whose length may shrink: every event that makes a length ⊤
    /// (`Model::arr_len_top`: a `length` store, `pop`, `shift`, `splice`,
    /// an escape, a HARD marker, ...). An Array of this unit that is not
    /// here only ever grows.
    pub arr_shrunk: crate::pts::FxHashSet<Tok>,
    /// Arrays an in-bounds store kept hole-free (`Cons::IndexKept`): a
    /// later shrink marks the hole it withheld (`Model::arr_len_top`).
    pub inbounds_kept: crate::pts::FxHashSet<Tok>,
    /// In-bounds index stores leave no hole (`gen/in_bounds.rs`;
    /// `PERRY_FACTS_INBOUNDS_STORE=0` turns it off).
    pub inbounds_store: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=inbounds`): every index
    /// store under a Number key counts as in bounds, a wrong claim the
    /// element read's witness must catch (a hole read as a Number).
    pub inbounds_sabotage: bool,
    /// In-bounds reads (`gen/in_bounds.rs`): a read whose key a length
    /// test bounds is not past the end of an Array that never shrinks
    /// (`Model::kept_read`; `PERRY_FACTS_INBOUNDS_READ=0` turns it off).
    pub inbounds_read: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=inread`): every computed
    /// read counts as text-proven and any Number key as an index, a wrong
    /// claim the read's witness must catch (a key at or past the length).
    pub inbounds_read_sabotage: bool,
    /// Per Array: the in-bounds reads `(key, dst)` whose past-the-end
    /// `undefined` the solve withheld; a shrink adds it
    /// (`Model::arr_len_top`).
    pub kept_reads: crate::pts::FxHashMap<Tok, Vec<(NodeId, NodeId)>>,
    /// Rule R-B1-CONV: the result nodes of converted reads
    /// (`Cons::IdxLoad::conv`), whose values meet only a numeric operator.
    /// A node, not a scoped flag: whatever reaches the read's node later
    /// (a chain visit, a Proxy forward) meets only that operator too.
    pub conv_reads: crate::pts::FxHashSet<NodeId>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=nohole`): no Array ever holds
    /// a hole (`hole`, `mark_hole`): its iteration never yields the
    /// `undefined` of one, a wrong claim the read's witness must catch.
    pub no_hole_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=noabsent`): a builtin's Get
    /// of an index yields the elements only (`index_get`), a wrong claim the
    /// callback's input witness must catch.
    pub no_absent_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=slicehole`): a `slice` birth
    /// is dense whatever its receiver holds (`bindings::tok_arr_rep`).
    pub slice_hole_sabotage: bool,
    /// Verify that every named delete on an intrinsic records absence.
    pub verify_named_delete: bool,
    /// Negative control: omit the named absence effect.
    pub named_delete_sabotage: bool,
    /// Negative control: omit the stores of a path copy.
    pub path_copy_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=forinownget`): the copy of a
    /// subject's own for-in key reads through the whole chain again.
    pub forin_own_get_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=assignindex`): a copy stores
    /// the elements of an Array source under any key of the target.
    pub assign_index_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=forinmeet`): the for-in path
    /// gate never sees the store's receiver meet a holder of the path.
    pub forin_meet_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=jsonwildparent`): the
    /// wildcard children of every JSON object of a parse are one class.
    pub json_wild_parent_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=jsonnametext`): a JSON
    /// object's field under a name the program text does not name holds no
    /// child of the parse.
    pub json_name_text_sabotage: bool,
    /// Negative control: skip the iterator protocol call.
    pub iter_record_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=jsonown`): an object whose
    /// `toJSON` may be not callable has no value read by JSON.
    pub json_own_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=usingdispose`): a `using`
    /// disposal calls only the method HIR names, not the symbol-keyed one.
    pub using_dispose_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=declined`): a settled
    /// resume's result is the settled value alone, without the decline
    /// sentinel (`prim::DECLINED`), the false rule before AWAITSENT1.
    pub declined_sabotage: bool,
    /// Negative control `PERRY_FACTS_SABOTAGE=nochan`: no rule CHAN.
    pub chan_sabotage: bool,
    /// Tests only (`sabotage: protorecv`): `builtins::methods::object_proto_holds`
    /// takes every declared key as `Object.prototype`'s, the prototype's own too.
    pub proto_recv_sabotage: bool,
    /// `(site, holder, lo, hi)` index intervals already judged.
    pub len_index_done: crate::pts::FxHashSet<(SiteId, NodeId, i64, i64)>,
    /// `(call, specifier value)` a computed `require` already resolved
    /// (`Cons::RequireSpec`; `None`: a value no constant spells).
    pub require_spec_done: crate::pts::FxHashSet<(CallId, Option<Atom>)>,
    /// `builtins::arr_iterated`: what iterating Array `t` yields.
    pub arr_iterated: FxHashMap<Tok, NodeId>,
    /// `Model::index_get`: what a builtin's Get of an index below its entry
    /// length reads from `t`, one node per token.
    pub index_gets: FxHashMap<Tok, NodeId>,
    /// `builtins::species_from`: the `constructor` ArraySpeciesCreate
    /// reads off receiver `t`.
    pub species_ctor: FxHashMap<Tok, NodeId>,
    /// `Model::private_field`: what a class private field holds on any
    /// object the class's code finds it on.
    pub private_fields: FxHashMap<Atom, NodeId>,
    /// `Model::num_fields`: the fields a number key may name.
    pub num_fields: FxHashMap<Tok, NodeId>,
    pub proto_node: FxHashMap<Tok, NodeId>,
    /// Rule OPROTO (M1): the intrinsic prototypes `Model::proto_node` seeded
    /// the chain of a token with at its birth (`Model::seed_chain`; for an
    /// intrinsic prototype, the [[Prototype]] the realm declares for it).
    pub birth_protos: FxHashMap<Tok, Vec<Tok>>,
    pub field_keys: FxHashMap<Tok, Vec<Atom>>,
    /// accessors[(proto-or-object tok, key)] = (getter fns, setter fns)
    pub accessors: FxHashMap<(Tok, Atom), (Vec<Tok>, Vec<Tok>)>,
    pub accessor_keys: FxHashMap<Tok, Vec<Atom>>,
    pub writers: FxHashMap<(TmplId, Atom), FieldWriters>,
    /// The same for the template's class object and its prototype: a static
    /// and an instance field of one name are different properties of
    /// different objects (FVA Q3), and a prototype member is neither.
    pub class_writers: FxHashMap<(TmplId, Atom), FieldWriters>,
    pub proto_writers: FxHashMap<(TmplId, Atom), FieldWriters>,
    /// Computed-key stores per template, each post-birth one with the key it
    /// stored under: a shaped key creates only the names its shape admits
    /// (`Model::key_may_name`).
    pub any_writers: FxHashMap<TmplId, AnyWriters>,
    /// Which objects of a template each computed-key store of `any_writers`
    /// stored into, from the store's own receiver set: bit 1 an instance,
    /// bit 2 the class object, bit 4 the prototype (different objects: a
    /// store into one writes no other); bit 8: an application stored under
    /// a key that may be non-numeric (rule NUMAPP: an application whose key
    /// names a number only, `num_only` in `store_into`, writes the numeric
    /// range only, never a non-numeric name).
    pub any_writer_objs: FxHashMap<(TmplId, SiteId), u8>,
    /// ONCHANGE1 rule U: per instance key, the instance tokens a named store
    /// of it reaches (`writers` counts the stores per template). A birth
    /// site no store of the key reaches holds no own property of it for
    /// life (ECMA-262 10.1.9: only [[Set]] / [[DefineOwnProperty]] add one).
    pub tok_writers: FxHashMap<(TmplId, Atom), crate::pts::FxHashSet<Tok>>,
    /// Property stores applied to builtin instances, separate from values
    /// in their internal slots (a Map's entries share its any-key node).
    /// The receiver, effective property key and site distinguish two
    /// allocations, a numeric store and an own definition.
    pub builtin_property_writes: FxHashMap<TmplId, crate::pts::FxHashSet<(CallId, Key, SiteId)>>,
    /// ONCHANGE3 rule A (`born_with.rs`): the runs generation saw, the
    /// store-only bodies with the keys they store, and (after the solve,
    /// before the sites) the birth tokens with each key they are born with.
    pub born_recs: Vec<crate::born_with::BornRec>,
    pub store_only: FxHashMap<FnIdx, Vec<Atom>>,
    pub born_with: crate::pts::FxHashSet<(Tok, Atom)>,
    /// R9BIRTH6: class prototype keys a top-level store adds before any
    /// code can read through the prototype (`gen::settled`), with the
    /// global names read between the class declaration and the store.
    /// R9BIRTH7: settled top-level static stores `X.k = v` (`gen::settled`),
    /// with the globals read in their window, as `settled_proto`.
    pub settled_static: FxHashMap<(TmplId, Atom), SettledWin>,
    pub settled_proto: FxHashMap<(TmplId, Atom), SettledWin>,
    /// RPG1b: the functions whose body runs at most once per evaluation of
    /// module `.0`, and only while it evaluates (`gen/once.rs`); `.1`: once
    /// with reload (the runtime's path registry may evaluate the module
    /// again after its `require.cache` entry was deleted).
    pub once_fns: FxHashMap<FnIdx, (u32, bool)>,
    /// RPG1b: each module's static evaluation dependencies (imports that
    /// are not dynamic, type-only, erased or a deferred require): their
    /// evaluation completes before the module's starts, unless they reach
    /// it back (`derive::evaluated_before`).
    pub eval_deps: Vec<Vec<u32>>,
    /// The modules each module reaches through `eval_deps`, as a bit set,
    /// computed when an ordered-writer check first asks (`derive`).
    pub eval_reach: FxHashMap<u32, Vec<u64>>,
    pub adds_keys: FxHashMap<TmplId, u32>,
    /// The part of `adds_keys` that came from a named store of a key the
    /// template did not list as a birth key when the store was seen
    /// (`(template, key) -> stores`). A class whose parent is the value of
    /// another unit has only its own keys in `birth_keys` until the parent
    /// settles (`settle_parent_layouts`); the layout facts count these stores
    /// against the settled birth keys (`derive`), where an inherited birth key
    /// is no add.
    pub adds_named: FxHashMap<(TmplId, Atom), u32>,
    /// The part of `adds_keys` that came from a store whose key is known:
    /// a named store (`adds_named`) or a store under a Number key (rule
    /// NUMAPP: a numeric name). Rule R-MAP-KEYS: a descriptor map whose
    /// every add is one of these holds the keys those stores name.
    pub adds_by_key: FxHashMap<TmplId, u32>,
    /// Rule R-SHARED-RELAY (`solve/store_relay.rs`): the relays of each store
    /// name (key, site, throw region).
    pub store_relays: FxHashMap<(Key, SiteId, NodeId), StoreName>,
    /// While a relay is stored into an object: the store applications
    /// `store_into` counted (kind, template, key).
    pub store_relay_rec: Option<Vec<(u8, TmplId, Atom)>>,
    /// Relays made and store applications that went through one
    /// (`Stats::store_relays`, `Stats::store_relay_uses`).
    pub store_relay_made: u64,
    pub store_relay_uses: u64,
    /// Negative controls of rule R-SHARED-RELAY (`PERRY_FACTS_SABOTAGE`):
    /// `storerelay` (1: off, every application is direct),
    /// `storerelay-nogrow` (2), `-nojoin` (3), `-early` (4), `-anyobj` (5),
    /// `-noregion` (6), `-nosite` (7): one condition of the rule is left
    /// out; `-held` (8): the relay is an ordinary node (`relay_node`).
    pub store_relay_sabotage: u8,
    /// Rule R-SHARED-RELAY for reads (`solve/load_relay.rs`): the relay of
    /// each read name (interned set of the receiver, key), the scope of the
    /// read rule being applied, relays made and uses
    /// (`Stats::load_relays`, `Stats::load_relay_uses`).
    pub load_relays: FxHashMap<(u64, Key), LoadRelay>,
    pub load_relay_fire: Option<LoadRelayFire>,
    pub load_relay_made: u64,
    pub load_relay_uses: u64,
    /// `PERRY_FACTS_SABOTAGE=loadrelay` (1: every read direct),
    /// `loadrelay-noconfirm` (2) .. `loadrelay-noclause` (5),
    /// `loadrelay-held` (6: the relay is an ordinary node, `relay_node`):
    /// negative controls (`solve/load_relay.rs`).
    pub load_relay_sabotage: u8,
    /// The sources of each relay node, sorted (`load_relay_end`), and the
    /// uses by an application that covered a part of its receiver's set
    /// (`Stats::load_relay_part_uses`).
    pub load_relay_srcs: FxHashMap<NodeId, Vec<NodeId>>,
    pub load_relay_part_uses: u64,
    /// Rule KEY-REPLAY (`Model::key_replay_memo`): per key node, what the
    /// last look at its whole set found, and the replays it answered
    /// (`Stats::key_replays`). `PERRY_FACTS_SABOTAGE=keyreplay` (1: off),
    /// `keyreplay-nogeneral` (2), `keyreplay-noroute` (3),
    /// `keyreplay-noopen` (4), `keyreplay-stale` (5): negative controls.
    pub objkey_memo: FxHashMap<NodeId, ObjKeyMemo>,
    pub key_replays: u64,
    pub key_replay_sabotage: u8,
    /// The keys a named data descriptor created after birth on a template's
    /// objects (rule D2, ECMA-262 10.1.6.3 step 2): data under the
    /// descriptor's attributes (absent = false: non-writable, non-enumerable,
    /// non-configurable), so no read or store of such a key is one of a
    /// plain own data slot (`derive::own_data_or_absent_why`, key-scoped;
    /// the template's other keys keep their facts).
    pub defined_keys: FxHashMap<TmplId, Vec<Atom>>,
    /// The named keys a definition names on a template's objects without
    /// the E5 mark (rules D2 / D3: a data, generic or accessor descriptor
    /// under a key that is no birth key). Such a definition creates the key
    /// only where it meets it absent (ECMA-262 10.1.6.3 step 2); where a
    /// program store writes the key too, the layout holds it and the
    /// definition may meet it present (step 5 on): the object leaves its
    /// layout (`derive::template::layout_exit`).
    pub late_defined: FxHashMap<TmplId, Vec<Atom>>,
    /// `PERRY_FACTS_SABOTAGE=defcls`: a data or generic definition of a key
    /// the layout holds keeps the layout claims (negative control of
    /// `layout_exit`; verify-facts must stop).
    pub defcls_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=noinstproto`): `instanceof`
    /// does not read the right side's `prototype` (`instanceof_prototype`).
    pub no_inst_proto_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=noconcatget`): `concat` reads
    /// nothing of an argument but its elements (`builtins::concat_operand`).
    pub no_concat_get_sabotage: bool,
    /// Rule BD-A: the attribute entry of each birth key a class's
    /// constructor defines with a literal data descriptor
    /// (`CtorPhase::birth_defines`), on the defining class's template.
    pub birth_attrs: FxHashMap<(TmplId, Atom), u8>,
    pub hard: FxHashMap<Tok, (Hard, u32)>,
    /// Tokens HARD only through named data definitions (rule D1) and
    /// deletes (DELSEED1: a delete stores no value): their any-key field has
    /// no "written by unknown code" seed yet; the first HARD mark of another
    /// kind gives it (`mark_hard_as`).
    pub hard_unseeded: crate::pts::FxHashSet<Tok>,
    /// Tokens HARD through a define under a computed key whose values the
    /// solver names (`Model::mark_hard_any_define`): no "written by unknown
    /// code" seed yet, as `hard_unseeded`, but any key may be an accessor or
    /// have other attributes, so no claim of `hard_unseeded` holds.
    pub hard_any_define: crate::pts::FxHashSet<Tok>,
    /// The (`DefineAny::id`, receiver) pairs marked so.
    pub any_define_marked: crate::pts::FxHashSet<((NodeId, NodeId), Tok)>,
    pub escaped: FxHashMap<Tok, u32>,
    /// `escaped` as a bitset by token (the hot membership test).
    pub esc_bits: Vec<u64>,
    /// Tokens whose escape bit was set since the last late-escape prune
    /// (`prune_late_escaped`, R-ESCLATE): that prune's work list, which it
    /// empties.
    pub late_esc: Vec<Tok>,
    /// The nodes whose set holds ⊤, a bit per node (`set_top_holder`): the
    /// late-escape prune's node list. ⊤ enters a set only in `add_tokens_s`
    /// and `adopt_delivery`, and no set loses it.
    pub top_holders: Vec<u64>,
    /// K3 census only (`PERRY_K3_CENSUS`): the function tokens each node
    /// lost beside ⊤ (`escaped_beside_top`), so the census still finds a
    /// method's home field after ⊤ covered it there. `None` otherwise.
    pub k3_held: Option<crate::pts::FxHashMap<NodeId, Vec<Tok>>>,
    /// The work counter when the last late-escape prune ended.
    pub late_esc_at: u64,
    /// The work the last late-escape prune took.
    pub late_esc_cost: u64,
    pub reasons: Vec<String>,
    pub reason_index: FxHashMap<String, u32>,
    pub top_node: NodeId,
    pub prim_nodes: [NodeId; 8],
    pub all_prim_node: NodeId,
    /// The new targets of the program's `Reflect.construct` calls.
    pub reflect_new_targets: NodeId,
    pub top_tok_node: NodeId,
    pub wl: std::collections::VecDeque<NodeId>,
    /// The worklist order (`WlOrder`, test-only) and its shuffle state.
    pub wl_order: crate::model::WlOrder,
    pub wl_rng: u64,
    /// Negative control (`FactsConfig::sabotage` = `rerunlists`): a pop
    /// where only a node's constants or interval grew skips the rules
    /// ORDERFIX1 added to the re-run lists (`Cons::rerun_added`).
    pub rerun_sabotage: bool,
    /// Rule GUARD-ONCE (`solve/guard_once.rs`): the last application of a
    /// `Cons::Guard` admitted and made its edge for every run
    /// (`Model::guard_every_run`). Read by the pop right after it applies
    /// an open guard.
    pub guard_fired: bool,
    /// The verdict of that application on all it was given: `Some(None)`
    /// nothing admitted the test. `None`: the guard's arm was not reached.
    /// Read by the attach replay, which keeps it (`Model::guard_learn`).
    pub guard_by: Option<Option<guard::Admit>>,
    /// Test only: the solve without rule GUARD-ONCE (every guard of a node
    /// applied to every delta, and replayed on the whole set at attach).
    /// The rule changes cost alone (`tests::guard_once`).
    pub guard_once_off: bool,
    /// Negative controls of rule GUARD-ONCE (`FactsConfig::sabotage`).
    pub guard_once_sabotage: guard::GuardOnceSabotage,
    /// Negative control (`FactsConfig::sabotage` = `primeq`): rule
    /// R-PRIM-EQ never finds a String equal to a String literal
    /// (`prim_equal`), so an arm such a compare opens is declared dead.
    pub prim_eq_sabotage: bool,
    /// Negative control (`FactsConfig::sabotage` = `primeqsym`): rule
    /// R-PRIM-EQ-SYM never finds a Symbol equal to a well-known Symbol
    /// literal (`prim_equal`), so an arm such a compare opens is declared
    /// dead.
    pub prim_eq_sym_sabotage: bool,
    /// Negative control (`FactsConfig::sabotage` = `switchtotal`): rule
    /// R-SWITCH-TOTAL never opens (`prim_none_of`), so a body that leaves
    /// its total `switch` unmatched is said never to return `undefined`.
    pub switch_total_sabotage: bool,
    /// `PERRY_FACTS_SWITCH_TOTAL=0`: rule R-SWITCH-TOTAL is off; a body
    /// that may complete returns `undefined` whatever its `switch` holds.
    pub switch_total_off: bool,
    /// Rule R-SWITCH-TOTAL: the bodies whose normal completion the rule
    /// decides (module, function, result node), for the dump.
    pub switch_totals: Vec<(u32, FnIdx, NodeId)>,
    /// Negative control for the paired strict comparison gates.
    pub eq_presence_sabotage: bool,
    /// The negative control `absentkey`: a key only stores after birth add
    /// is claimed absent (`FieldFacts::absent`).
    pub absent_key_sabotage: bool,
    /// Negative control (`FactsConfig::sabotage` = `typeofstr`): rule
    /// R-TYPEOF-STR never gives "function" (`typeof_value`).
    pub typeof_str_sabotage: bool,
    /// Negative control: omit the conditional process IPC function values.
    pub process_ipc_sabotage: bool,
    pub(crate) pending: crate::delta::EventQueue,
    // dedup of bindings / chain walks
    pub bind_done: crate::pts::ProbeSet<(CallId, Tok, Tok)>,
    /// Namespace-pair calls whose result waits for interpreted code to run.
    pub ns_pair_replay: Vec<CallId>,
    /// Runs of a realm accessor's loop-prone steps (`realm_accessor_run`):
    /// (lone setter argument, `this` node, receiver token).
    pub realm_accessor_done: crate::pts::FxHashSet<(Option<NodeId>, Option<NodeId>, Option<Tok>)>,
    pub chain_done: crate::pts::FxHashSet<(NodeId, Tok, Key, ChainAct)>,
    /// (value node, `ProtoNode`) pairs a `ProtoGiven` watches.
    pub given_proto: crate::pts::FxHashSet<(NodeId, NodeId)>,
    /// `proto_objects`: the filtered node of each given node, one per
    /// `given` (a prototype change re-run per receiver token reuses it).
    pub proto_objects_of: FxHashMap<NodeId, NodeId>,
    pub implicit_done: crate::pts::FxHashMap<(Tok, Protocol), NodeId>,
    /// Rule R2: the inspect depth limit a console call with default options
    /// may run under (0: the default, 2). It is the join of the raised limits
    /// whose touches may run program code (`Model::raise_inspect_limit`), an
    /// over-approximation: the runtime starts a hook or getter from the
    /// default limit.
    pub inspect_raised: u8,
    /// Every console request (node, reason, shown, region, own floor),
    /// re-issued when `inspect_raised` rises (`Model::console_inspect`).
    pub inspect_reqs: Vec<(NodeId, u32, bool, NodeId, u8)>,
    /// The one argument node of the `@@hasInstance` touch on a token: every
    /// `instanceof` whose right-hand side holds the token adds its
    /// left-hand side (`Solver::has_instance`).
    pub has_instance_arg: crate::pts::FxHashMap<Tok, NodeId>,
    pub construct_done: crate::pts::FxHashSet<(CallId, Tok)>,
    /// Rule PXNEWT: the object `Reflect.construct( T, args, P )` with a Proxy
    /// new target P makes, per (birth context, Proxy, T) (`proxy_nt_inst`).
    pub proxy_nt_inst: crate::pts::FxHashMap<(CallId, u32, Tok), Tok>,
    /// Rule PXNEWT: those objects. Their prototype is what
    /// Get(P, "prototype") returns alone (10.1.14), so `proto_node` seeds
    /// no static prototype for them.
    pub proxy_nt_toks: crate::pts::FxHashSet<Tok>,
    /// (`new` call, summarized constructor) -> the node its runs' body
    /// result reaches instead of the call's result: the `new` result takes
    /// only its objects, and the this-object while it holds a non-object
    /// (`Model::ctor_this_result`, ECMA-262 10.2.2 steps 10-12).
    pub ctor_body: crate::pts::FxHashMap<(CallId, FnIdx), NodeId>,
    /// (key or prototype node, object, dst or call, rule): `IdxLoad` /
    /// `IdxKey` use 0-18; the `IDX_*` rules of DECISIONS 217 the rest.
    pub idx_done: crate::pts::FxHashSet<(NodeId, Tok, NodeId, u16)>,
    /// OWN1 census (PERRY_FACTS_PROFILE): own-only reads generated, gates
    /// that made one ordinary, object/⊤ keys that ran the full lookup.
    pub own_read_census: [u64; 3],
    pub callthis_done: once::CallThisDone,
    /// (prototype node, receiver, stored value node) of a `StoreTopProto`:
    /// one rule per store, not per receiver. An unknown prototype on the
    /// chain may hold a setter that gets the value of every store through
    /// it (ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor step 2.b).
    pub store_top_done: crate::pts::FxHashSet<(NodeId, Tok, NodeId)>,
    /// Rule PXCHAIN: (object, key, key node) whose `in` runs on its
    /// prototype closure, and those closure nodes (`Cons::HasProp`).
    pub chain_has_done: crate::pts::FxHashSet<(Tok, Key, NodeId)>,
    pub chain_has_nodes: crate::pts::FxHashSet<NodeId>,
    /// Rule R-IN: (object, named key, result node) whose `true` waits for
    /// the object or its chain to have the key (`Model::settle_has_prop`).
    pub has_pending: Vec<(Tok, Atom, NodeId)>,
    pub has_seen: crate::pts::FxHashSet<(Tok, Atom, NodeId)>,
    /// Rule PXCHAIN: receivers with a `Cons::ChainRecv` on their closure.
    /// (holder, receiver): `holder`'s closure has `Cons::ChainRecv { origin: receiver }`.
    pub chain_recv_done: crate::pts::FxHashSet<(Tok, Tok)>,
    /// Rule PXCHAIN: (receiver, object, key) of an ordinary [[Set]]: its value and
    /// throw nodes (`Model::chain_set_rule`; `NO_NODE` until a Proxy is met,
    /// rule R-LAZY-DST); the stores (source, region) that wait for a Proxy
    /// on the chain, by (receiver, object, key).
    pub chain_set_nodes: crate::pts::FxHashMap<(Tok, Tok, Key), (NodeId, NodeId)>,
    pub chain_set_pending: crate::pts::FxHashMap<(Tok, Tok, Key), Vec<(NodeId, NodeId)>>,
    /// `CallThis` split (see `Model::bind_via`): `ThisTo` per (method node,
    /// receiver), the callee relay per call, the edges into it, and the
    /// (call, receiver) pairs bound through each method node.
    pub this_done: crate::pts::FxHashSet<(NodeId, Tok)>,
    pub relays: FxHashMap<CallId, NodeId>,
    /// F5: the target node of the call `Function.prototype.call`/`apply`
    /// makes for a call, per (call, maker, argument-list form)
    /// (`function_proto::fp_made_call`): it holds the call's receiver
    /// functions, each a callee of the one made call.
    pub fp_targets: FxHashMap<(CallId, u8, u32), NodeId>,
    /// `Cons::ProtoKey`: per `dst`, the node holding the prototypes read
    /// through a receiver that names no native (it loads the key into `dst`).
    pub proto_key_relays: FxHashMap<NodeId, NodeId>,
    pub callee_sites: FxHashMap<NodeId, Vec<(CallId, Tok)>>,
    /// The calls bound through each (method node, receiver): a summarized
    /// target's instance for the call takes exactly the receivers whose
    /// lookup found it.
    pub via_calls: FxHashMap<(NodeId, Tok), Vec<CallId>>,
    /// Rule R-THIS-CALLABLE: per method node whose `this` half runs
    /// (`Node::this_callee`), the functions its set has held, ascending.
    /// The replay for a new call binds those still in the set, the only
    /// values the instance half acts on (`Model::this_calls`).
    pub this_callable: FxHashMap<NodeId, Vec<Tok>>,
    /// Rule R-EFFECT-READ: the read node of a declared effect's [[Get]] per
    /// (operand node, key, region) (`builtins::effects::effect_read`).
    pub effect_reads: FxHashMap<(NodeId, Option<Key>, NodeId), NodeId>,
    /// FB-RECV-BIND: the receivers the method lookups found each function
    /// value on (`Model::fb_bind`).
    pub fb_lookup_this: FxHashMap<Tok, NodeId>,
    /// FB-RECV-BIND: the lookup node that feeds the `this` term of the run
    /// `bind_instance` binds now (`Model::fb_bind_run`).
    pub fb_run_this: Option<NodeId>,
    pub builtin_callee: crate::pts::FxHashSet<NodeId>,
    /// Shared accessor walks: (receiver, start, key, load/store/call) → the
    /// node the walk's accessors feed (load/call) or read from (store).
    pub walk_nodes: FxHashMap<(Tok, Tok, Key, u8), (NodeId, NodeId)>,
    /// Store walks that have found no setter (and no unknown prototype) yet:
    /// the sites' source nodes wait here instead of flowing into the walk
    /// node, which nothing reads until then.
    pub walk_store_pending: FxHashMap<NodeId, Vec<NodeId>>,
    /// Named-key lookup chains: (start, key) → (pass holders, stop holders).
    pub holder_nodes: FxHashMap<(Tok, Key), (NodeId, NodeId)>,
    /// Holder chains that stopped at a declared member of this prototype:
    /// resumed when it becomes HARD or escapes.
    pub stopped_holders: FxHashMap<Tok, Vec<(Key, NodeId, NodeId)>>,
    /// Accessor groups: (holder, key or Any) → the shared nodes every
    /// lookup that reaches the holder's accessors uses (`AccGroup`).
    pub acc_groups: FxHashMap<(Tok, Key), AccGroup>,
    /// Finite fallback: the one call of a non-function accessor value per
    /// (value, setter), joined by every group it hangs off
    /// (`fallback_group_call`): receiver, stored value, result and throw region.
    pub fallback_group_calls: FxHashMap<(Tok, bool), (NodeId, NodeId, NodeId, NodeId)>,
    /// The nodes the escape walks of `escaped_accessor_runs` store from or
    /// load into: an accessor group hit by an act on one of them is an
    /// access by unknown code (`group_hit`, `LAY_ESC`).
    pub esc_walk_nodes: crate::pts::FxHashSet<NodeId>,
    /// Reused token buffers (no allocation per rule application).
    pub bufs: Vec<Vec<Tok>>,
    /// Scratch of a pop (`solve_fixpoint`): the string atoms the node gained
    /// since its last delivery (`Model::strs_delta`).
    pub(crate) strs_scratch: Vec<Atom>,
    /// Counts the pops that delivered strings (`solve_fixpoint`), stopping
    /// at `u32::MAX` (then two events of one count are never ordered, and a
    /// delivery takes the whole set): orders a node's restart
    /// (`Node::strs_restart`) against a source's last delivery.
    pub(crate) strs_epoch: u32,
    /// The delivering source's `Node::strs_sent_at` during its pop.
    pub(crate) strs_src_at: u32,
    /// The solve's interned points-to sets (`crate::pts::SetTable`).
    pub sets: crate::pts::SetTable,
    /// Set by `add_tokens` when it leaves a delivered token out of the node
    /// (a marker that crossed into the node's own marker, a member that is
    /// the node's ⊤). A caller that learns a subset pair (rule SUBSET-EDGE)
    /// clears it before its delivery.
    pub(crate) left_out: bool,
    /// Negative control (`FactsConfig::sabotage` = `submemo-marker`): rule
    /// SUBSET-MEMO skips a delivery also while a parameter marker is live.
    pub submemo_marker_sabotage: bool,
    /// Rule OFFERED's epoch (`Model::later_changed`): the number of events
    /// so far that change what an arrival does at a node that holds ⊤.
    pub(crate) later_epoch: u64,
    /// Negative controls of rule OFFERED (`FactsConfig::sabotage`):
    /// `offered-marker` answers while a parameter marker is live,
    /// `offered-other-node` keys a record by the target's set instead of the
    /// target node, `offered-epoch` answers at a node that holds ⊤ and left
    /// nothing out yet whatever happened since the record,
    /// `offered-pop-late` asks and learns at a pop also when the node's set
    /// changed after the pop took its delta.
    pub offered_marker_sabotage: bool,
    pub offered_node_sabotage: bool,
    pub offered_epoch_sabotage: bool,
    pub offered_pop_sabotage: bool,
    /// Negative controls of the copy edges' invariant (`tests::copy_edge`).
    pub copy_edge_sabotage: CopyEdgeSabotage,
    /// Pops of a node whose body waits in `Act::woken` (its edges are not
    /// registered): none, but under `copyedge-woken`.
    pub unwoken_pops: u64,
    /// Test only: runs once after the solve's first instance fill, in the
    /// place of a fill that activates a body.
    #[cfg(test)]
    pub after_fill: Option<Box<dyn FnOnce(&mut Model)>>,
    /// Scratch of `add_tokens`: the members new to the node, in arrival
    /// order, and their lookup set once the list is long.
    pub(crate) fresh: Vec<Tok>,
    pub(crate) fresh_seen: crate::pts::FxHashSet<Tok>,
    pub sunk_nodes: crate::pts::FxHashSet<NodeId>,
    /// The nodes sunk with a writer reason (`Model::writes_any`): a node
    /// sunk with a contract reason first is sunk again at that level.
    pub sunk_writer_nodes: crate::pts::FxHashSet<NodeId>,
    /// (node, region) -> how many live `Cons::HandRaise { region }` rules
    /// the node holds: the attached ones minus those D2 detached
    /// (`detach_foreign`). `sink_node` asks it instead of scanning the
    /// node's rules, which on a node many native calls sink is one scan
    /// per sink over a list as long as those calls.
    pub(crate) hand_raise: FxHashMap<(NodeId, NodeId), u32>,
    /// The escape reasons a builtin contract states (`Model::contract_reason`):
    /// their holder writes a handed value only as that contract says.
    pub contract_reasons: crate::pts::FxHashSet<u32>,
    /// The escape reasons of a hand-off that reaches code only when foreign
    /// code runs (`Model::foreign_only_reason`): unknown code holding the
    /// realm may have replaced the member called. Without foreign code such
    /// an escape hands the value to no one.
    pub foreign_only_reasons: crate::pts::FxHashSet<u32>,
    /// The escaped tokens such code holds (`escaped_beside_top`): unknown
    /// code may write any key of them, so beside ⊤ they are that ⊤.
    pub esc_writer_bits: Vec<u64>,
    /// How many distinct intrinsics have reached unknown code
    /// (`Model::escape_writes`).
    pub handed_intrinsics: u32,
    /// The reason each token of `esc_writer_bits` was first held with:
    /// what derive names where such code may change the layout.
    pub esc_writer_why: crate::pts::FxHashMap<Tok, u32>,
    /// The return nodes of escaped functions no summary instances
    /// (`Model::sink_own_return`): the function and the escape reason. An
    /// edge into one is judged as it is made (`edge_impl`).
    pub(crate) open_rets: crate::pts::FxHashMap<NodeId, (FnIdx, u32)>,
    /// The sources (copy predecessors) of every function's return, `this`
    /// and parameter nodes, indexed at the first such escape and kept by
    /// `edge_impl` from then on.
    pub(crate) term_preds: Option<crate::pts::FxHashMap<NodeId, Vec<NodeId>>>,
    /// Classes linked to a parent at gen time whose `extends` expression is
    /// still evaluated (a class in a CommonJS factory, §17.4): the node the
    /// evaluated value reaches. After the solve it must be that parent.
    pub parent_checks: Vec<(TmplId, NodeId)>,
    /// Classes whose `extends` binding statically names a realm constructor
    /// that declares its construct and prototype (`import { Readable } from
    /// "stream"`, `extends EventTarget`), linked at gen time: the declared
    /// construct's fields are the instance's layout prefix. The evaluated
    /// value (`parent_value`) must be that constructor after the solve
    /// (`settle_parent_values`), else E11.
    pub realm_parent: crate::pts::FxHashMap<TmplId, &'static str>,
    /// DEC 251 B: classes whose evaluated `extends` value settle could not
    /// link to one class (`settle_parent_values`): no static construction
    /// through a parent is published for them (`super_unrelinked`).
    pub parent_unsettled: crate::pts::FxHashSet<TmplId>,
    pub any_walk_done: crate::pts::FxHashSet<(NodeId, Tok, ChainAct)>,
    pub any_walks: Vec<(NodeId, Tok, Tok, ChainAct)>,
    /// Computed-key walks by holder: every (receiver, key, act) whose walk
    /// reached that holder (the receiver itself or a prototype in its
    /// closure), so installing an accessor replays only those.
    pub any_walk_holders: FxHashMap<Tok, Vec<(Tok, Key, ChainAct)>>,
    /// Published literals whose own accessors leave to other units
    /// (`leave_walk`): the node what they return loads into.
    pub leave_loads: FxHashMap<Tok, NodeId>,
    /// This unit's literals whose own getters became contract functions
    /// (`Gen::note_own_getters`): only theirs are contract getters.
    pub getter_owners: crate::pts::FxHashSet<Tok>,
    /// Source token of a spread -> its targets (and the spread site): a key
    /// the source gains later is copied too (`Model::field`).
    pub spread_to: FxHashMap<Tok, Vec<(Tok, SiteId)>>,
    /// ENUM3: a for-in subject (or chain link) token -> the keyed stores
    /// (`o`, `src`, site) its enumerated keys decide: a key it gains later
    /// is stored too (`Model::field`, `Cons::EnumKeyStore`).
    pub enum_key_stores: FxHashMap<Tok, Vec<(NodeId, NodeId, SiteId)>>,
    /// ENUM-DEL: a global object token -> the reasons of the for-in deletes
    /// of it (`Model::delete_global_enum`): a key it gains later is deleted
    /// too (`Model::enum_key_gained`).
    pub enum_key_deletes: FxHashMap<Tok, Vec<u32>>,
    /// ENUM-DEL: (global object, key, reason) whose field the for-in delete
    /// watches (`Model::delete_enum_named`).
    pub enum_delete_watched: crate::pts::FxHashSet<(Tok, Atom, u32)>,
    pub enum_key_done: crate::pts::FxHashSet<(Tok, NodeId, NodeId, SiteId)>,
    /// FORIN-SAMEKEY: a for-in subject (or chain link) token -> the
    /// same-key copies (`o`, site, copy) its enumerated keys decide: a key
    /// it gains later is copied too (`Model::forin_copy_store`).
    pub forin_copies: FxHashMap<Tok, Vec<(NodeId, SiteId, SameCopy)>>,
    /// FORIN-SAMEKEY: (origin, link, `o`, site) done; (subject, key) ->
    /// its [[Get]] node; (subject, link, key node) -> the read `S[k]` of
    /// that link alone.
    pub forin_copy_done: crate::pts::FxHashSet<(Tok, Tok, NodeId, SiteId)>,
    pub forin_copy_get: FxHashMap<(Tok, Atom), NodeId>,
    /// R-FORIN-OWN-GET: (subject, own enumerable key) -> the enumerable
    /// read of that key on the subject (`Model::forin_copy_named`).
    pub forin_copy_own_get: FxHashMap<(Tok, Atom), NodeId>,
    pub forin_copy_read: FxHashMap<(Tok, Tok, NodeId), NodeId>,
    pub enum_named_stores: crate::pts::FxHashSet<(NodeId, NodeId, SiteId, Atom)>,
    pub enum_any_stores: crate::pts::FxHashSet<(NodeId, NodeId, SiteId)>,
    /// R-FNPROTO-NOENUM: the functions born with an own `prototype`
    /// (`Model::born_proto_fn`), by the syntactic kind gen registers.
    pub born_proto_fns: crate::pts::FxHashSet<FnIdx>,
    /// R-FN-CTOR: the methods and accessors of the program's classes and
    /// object literals (`Module::non_constructor_funcs`): made without
    /// MakeConstructor (ECMA-262 15.4.4).
    pub method_fns: crate::pts::FxHashSet<FnIdx>,
    /// R-FNPROTO-NOENUM (b): the store sites `X[k] = v` in `for (k in X)`,
    /// `X` the one binding the loop enumerates (`Gen::enum_delete_subject`):
    /// the object stored into is the object enumerated
    /// (`Model::enum_pair_store`).
    pub enum_self_sites: crate::pts::FxHashSet<SiteId>,
    /// R-FNPROTO-NOENUM (b): a subject token of such a site -> the node
    /// that holds it alone, the receiver of the stores its own keys decide;
    /// and back.
    pub enum_pair_recv: FxHashMap<Tok, NodeId>,
    pub enum_pair_of: FxHashMap<NodeId, Tok>,
    /// The receiver node of the primitive subjects of such sites.
    pub enum_pair_prim: Option<NodeId>,
    /// Test-only negative controls of R-FNPROTO-NOENUM
    /// (`FactsConfig::sabotage`): 1 `fnprotoarrow` (an arrow function
    /// counts as born with `prototype`), 2 `fnprotorecv` (the rule applied
    /// by the receiver of the store, not by the enumerated subject).
    pub fnproto_noenum_sabotage: u8,
    /// ENUM3: a for-in subject (or chain link) token -> the node its
    /// unknown-key writes reach (`Model::enum_key_watch`).
    pub enum_key_watch: FxHashMap<Tok, NodeId>,
    /// ENUM2: a chain link token -> what it holds under its enumerable
    /// String keys (`Model::enum_key_fields`), for an enumerable-key read.
    pub enum_key_fields: FxHashMap<Tok, NodeId>,
    pub spread_done: crate::pts::ProbeSet<(Tok, Tok)>,
    /// Object literals with spreads (`{ a, ...s }`): which keys they surely
    /// hold (`LitSpread`), by template, and their spread sites.
    pub lit_spread: FxHashMap<TmplId, LitSpread>,
    pub lit_spread_site: FxHashMap<SiteId, TmplId>,
    /// Reads of a key a fact unit surely holds (they read no `undefined`),
    /// by template: when the key stops being sure (a spread source that
    /// lacks it, a `delete`), each gets `undefined` after all.
    pub present_reads: FxHashMap<TmplId, Vec<(Atom, NodeId, bool)>>,
    /// Rule 3: reads that took no `undefined` because the key's holder is
    /// a prototype the program fills before any receiver exists
    /// (`proto_first_holds`); checked again whenever the worklist empties.
    pub proto_first_reads: Vec<(Tok, Atom, NodeId)>,
    pub proto_first_seen: crate::pts::FxHashSet<(Tok, Atom, NodeId)>,
    /// Named stores that wrote no own property: the lookup of the key on
    /// the receiver finds a realm accessor (`realm_accessor_sure`), whose
    /// setter runs instead (10.1.9.2 step 7). Checked again whenever the
    /// worklist empties (`settle_realm_set`).
    pub realm_set_skips: Vec<(Tok, Atom, NodeId, SiteId)>,
    /// (receiver, key) pairs whose lookup no longer surely finds the realm
    /// accessor: their stores write the own property.
    pub realm_set_open: crate::pts::FxHashSet<(Tok, Atom)>,
    /// Gen: the statements (by address) of rule 3 stores, and the class
    /// whose store statement is being walked.
    pub proto_first_stmts: FxHashMap<usize, TmplId>,
    pub proto_first_cur: Option<TmplId>,
    /// Gen: (class, key) of each rule 3 store statement.
    pub proto_first_keys: crate::pts::FxHashSet<(TmplId, Atom)>,
    pub present_seen: crate::pts::FxHashSet<(TmplId, Atom, NodeId)>,
    /// Rule R-EXPORTS-KEY: the exports literal templates of the bundler
    /// CommonJS wrapper helpers (`gen/exports_key.rs`).
    pub exports_tmpls: crate::pts::FxHashSet<TmplId>,
    /// The `Cons::ExportsLoad` being applied: its key and destination.
    pub exports_load: Option<(Key, NodeId)>,
    /// Exports literals reached by a define, freeze, seal or preventExtensions
    /// (a later store may create no key).
    pub exports_blocked: crate::pts::FxHashSet<TmplId>,
    /// A freeze, seal or preventExtensions of a value ⊤ denotes (an escaped
    /// object may be one).
    pub top_frozen: bool,
    /// Rule CHAN sabotage: channel reads routed through ordinary property lookup.
    pub ordinary_channel_reads: crate::pts::FxHashSet<NodeId>,
    /// The `Cons::Defined` node a present read's chain flows through, by
    /// the read's destination.
    pub defined_via: FxHashMap<NodeId, NodeId>,
    /// (chain node, read destination) pairs with their `Cons::Defined`.
    pub defined_done: crate::pts::FxHashSet<(NodeId, NodeId)>,
    /// Fact units whose keys can disappear (delete, defineProperty, with):
    /// no key of theirs is sure.
    pub keys_unsure: crate::pts::FxHashSet<TmplId>,
    /// R-DEL-HOLE: the keys a named `delete` removes from objects of a
    /// literal template (`Model::laid_out_delete`). A set: derive lists it
    /// by key text, so no fact depends on the order the solve met the
    /// deletes in.
    pub deleted_keys: crate::pts::FxHashMap<TmplId, std::collections::BTreeSet<Atom>>,
    /// R-DEL-HOLE: the named deletes `laid_out_delete` took (receiver, key,
    /// reason) that are not yet known to be of a key outside the layout.
    /// `settle_deleted_keys` gives each one whose key the layout does not
    /// hold the HARD mark and removes it here.
    pub deleted_at: std::collections::BTreeSet<(Tok, Atom, u32)>,
    /// Built-in object templates of a realm prototype that a declared birth
    /// makes (`effects::Run::fresh`, `fresh(PerformanceMark.prototype,
    /// fields = {..})`): their `definite` keys are the own data fields every
    /// declared birth of the template defines (the intersection).
    pub realm_born: crate::pts::FxHashSet<TmplId>,
    /// Templates of the `_events` records `super()` into EventEmitter gives
    /// a subclass instance (rule EE-INIT, `native_parent_ctor_named`). Rule
    /// EE-CELL: no program `_events` map (`events_part::MAP`); the
    /// instance's listeners are the summary's internal cell, which the
    /// record mirrors.
    pub ee_init_maps: crate::pts::FxHashSet<TmplId>,
    /// DECISIONS 234: keys a `delete`, a `defineProperty` or an accessor
    /// through ⊤ or on a builtin prototype may have removed or redefined
    /// (`reshaped_any`: every key). A builtin prototype redefined under a
    /// key may intercept the store that makes an object's own key (a
    /// setter, a read-only value), so the own key no longer shadows it.
    pub reshaped_keys: crate::pts::FxHashSet<Atom>,
    pub reshaped_any: bool,
    /// DECISIONS 234: lookups of an own definite data key that skipped the
    /// builtin members of the chain (`Model::shadows`), by receiver: (key,
    /// the read, method call or passive descriptor query that looked it up,
    /// whether the receiver's own builtin members were skipped too).
    /// Once the key no longer shadows,
    /// the lookup takes them.
    pub shadowed: FxHashMap<Tok, Filed<(Atom, ChainAct, bool)>>,
    /// The receivers of `shadowed` by the key they skipped and by each class
    /// `Model::shadows` consults for them (the template of an object; the
    /// classes a receiver token or marker stands for, also those
    /// `register_virt` adds later). An event that can revoke a shadow names
    /// its key (`reshape`, `top_reshape`) or its classes (`note_inst`,
    /// `flush_present_reads`) and re-checks the lookups filed under it; an
    /// event of every key re-checks all (`flush_shadowed(None)`). Entries
    /// stay once filed (`shadowed_keyed`, `shadowed_classed`: filed once).
    pub shadowed_by_key: FxHashMap<Atom, Vec<Tok>>,
    pub shadowed_by_class: FxHashMap<TmplId, Vec<Tok>>,
    pub shadowed_keyed: crate::pts::FxHashSet<(Tok, Atom)>,
    pub shadowed_classed: crate::pts::FxHashSet<Tok>,
    /// ECMA-262 10.1.8.1 OrdinaryGet: reads and method-call lookups (with
    /// their origin) of a key `Model::surely_own_data` holds on the
    /// receiver, answered by its own field alone. Filed with
    /// `note_shadowed`, so every event that revokes the key re-checks them
    /// (`flush_own_stopped`): the lookup then runs again, chain included.
    pub own_stopped: FxHashMap<Tok, Filed<(Tok, Atom, ChainAct)>>,
    /// Rule C1: by typed array, the node its `length` loads read beside the
    /// %TypedArray%.prototype getter's Number while `Model::ta_length_getter`
    /// holds, and whether it has taken the own `length` field
    /// (`Model::ta_len_open`, once an own `length` may exist).
    pub ta_len_gates: FxHashMap<Tok, (NodeId, bool)>,
    /// DECISIONS 234: keys a delete or defineProperty through ⊤ may have
    /// removed or redefined (`top_reshaped_any`: every key), in any unit
    /// (`SharedWrite::Hard(Shared::Top, ..)`). ⊤ denotes escaped objects
    /// only (DECISIONS 150): it revokes no other object's key.
    pub top_reshaped_keys: crate::pts::FxHashSet<Atom>,
    pub top_reshaped_any: bool,
    /// HOSTINDEX: named reads of host instances the declared prototype
    /// chain hides (instance, key, destination; `host::legacy`).
    pub host_named_hidden: Vec<(Tok, Atom, NodeId)>,
    /// Templates and classes some instance of which escaped (`inst_escaped`)
    /// or met a delete, defineProperty or `with` (`inst_lose`): for a
    /// class, an instance of it or of a subclass, or a receiver of it.
    pub inst_escaped: crate::pts::FxHashSet<TmplId>,
    pub inst_lose: crate::pts::FxHashSet<TmplId>,
    /// B-del: objects a delete (or `with`, whose `delete x` deletes a key of
    /// the object) may have taken an own key from (`Model::enum_kept`);
    /// `enum_top_lost`: a delete went through ⊤ (in any unit).
    pub enum_lost: crate::pts::FxHashSet<Tok>,
    pub enum_top_lost: bool,
    /// B-del: the enumerable reads taken on a token while `enum_kept` held,
    /// by token: they run again as the ordinary read once it does not
    /// (`Model::enum_flush`).
    pub enum_filed: FxHashMap<Tok, Vec<EnumFiled>>,
    pub enum_filed_seen: crate::pts::FxHashSet<(Tok, EnumFiled)>,
    /// E7DEL2: the enumerable reads of a token a delete may have taken a
    /// key from, read per key of its walk (`Model::enum_lost_read`): each
    /// key it gains later is read too, and all of them run as the ordinary
    /// read once its keys stop being the walk's (`enum_lost_widen`).
    pub enum_lost_reads: FxHashMap<Tok, Vec<EnumFiled>>,
    pub enum_lost_seen: crate::pts::FxHashSet<(Tok, EnumFiled)>,
    pub enum_lost_keys: crate::pts::FxHashSet<(Tok, EnumFiled, Atom)>,
    /// Calls the runtime makes for a protocol (ToPrimitive, iteration …).
    pub protocol_calls: crate::pts::FxHashSet<CallId>,
    /// The `[util.inspect.custom]` calls among them, until a function that
    /// can run them is found (`Model::inspect_hook_found`).
    pub inspect_hook_calls: crate::pts::FxHashSet<CallId>,
    /// The `join` calls of the Array.prototype.toString model (ECMA-262
    /// 23.1.3.36 step 3): a callee without [[Call]] is no throw there, the
    /// result is the String of Object.prototype.toString (20.1.3.6).
    pub tostring_join_calls: crate::pts::FxHashSet<CallId>,
    /// What the program put under `join` where `Array.prototype.toString`
    /// looks it up on this array (`builtins::collections::arrays`).
    pub array_program_join: crate::pts::FxHashMap<Tok, NodeId>,
    /// The runtime's own runs of a step closure: the first run of an async
    /// activation and each resume after an `await` or an async generator's
    /// queue (`Gen::async_callback`). No program call: the callee is the
    /// suspended body itself (ECMA-262 27.7.5.3 Await steps 3-5, 27.6.3.x),
    /// which R-GEN-NOT-CALLABLE lets run (`Model::generator_object`).
    pub step_calls: crate::pts::FxHashSet<CallId>,
    /// What `Array.prototype.<name>` does to a receiver `t` that is no
    /// array beyond its indices (`non_array_this`): it reads only `t`
    /// (`length`, ToPrimitive of it, the length store, an index delete,
    /// `@@isConcatSpreadable`), never the call, so one model per
    /// (receiver, method) serves every call site (`array_like_this`);
    /// `toString`'s `join` call is the call's own.
    pub array_like_this: crate::pts::FxHashMap<(Tok, crate::model::Atom), NodeId>,
    /// Rule W10-IDX: the index values an Array.prototype method reads from
    /// a receiver that keeps no elements in its any-key field
    /// (`Model::array_like_elems`), one node per receiver.
    pub array_like_elems: crate::pts::FxHashMap<Tok, NodeId>,
    /// Rule W10-IDX: the node whose values such a method writes under an
    /// index key of that receiver (`Model::array_like_put`).
    pub array_like_put: crate::pts::FxHashMap<Tok, NodeId>,
    /// The template a `GetIterator` site makes for the iterator object its
    /// source's `@@iterator` may return (`[iterator#n]`), with the node of
    /// that source (`gen_sources`: a source whose `@@iterator` returns the
    /// source itself never makes that object).
    pub get_iterator_src: FxHashMap<TmplId, NodeId>,
    /// Rule RP2: the templates whose objects are born ordinary Arrays with
    /// `%Array.prototype%` (an array literal, a spread literal, an
    /// `Object.entries` pair): never an iterator model.
    pub ordinary_arrays: crate::pts::FxHashSet<TmplId>,
    /// Rule RP2: (token, dst) of each `Cons::RecordEntry` that held the
    /// token back (`record_entry_holds`), looked at again in
    /// `settle_record_entry`.
    pub record_entry_held: Vec<(Tok, NodeId, RecordOf)>,
    /// (module, source offset, source, builtin) of each walked for-of over a
    /// source annotated `Map` or `Set` (`collection_walks`).
    pub collection_walks: Vec<(u32, u32, NodeId, RecordOf)>,
    /// Rules NOT-ERROR, NOT-INSTANCE: (token, constructor, hook, dst) of
    /// each `Cons::NotInstance` that dropped the token
    /// (`not_instance_drops`), looked at again in `settle_not_error`; the
    /// set keeps each one once.
    pub not_instance_held: Vec<(Tok, BuiltinNs, NodeId, NodeId)>,
    pub not_instance_seen: crate::pts::FxHashSet<(Tok, BuiltinNs, NodeId, NodeId)>,
    /// The ordinary dispatch behind a name-keyed fold
    /// (`Gen::name_fold_call`), with the builtin kind the fold's helper
    /// serves itself: `method_on` makes it on every other receiver.
    pub name_fold_calls: FxHashMap<CallId, &'static str>,
    /// The `prototype` of the new target of a `Reflect.construct` whose
    /// result is unknown goes to ⊤ with it (`Model::new_target_unknown`,
    /// `reach::new_target`).
    pub reach_new_target: bool,
    /// An iteration consumer reads `done` of each step result
    /// (`Model::step_done`, `reach::step_done`).
    pub reach_step_done: bool,
    /// A `JSON.stringify` replacer function is called with the values
    /// serialized and their holders (`Model::json_replacer_calls`,
    /// `reach::json_replacer`).
    pub reach_json_replacer: bool,
    /// The JSON.parse revivers called with the parse objects' own values:
    /// the parse's templates, the parsed node and the value argument
    /// (`Model::json_reviver_flush`).
    pub json_reviver_own: Vec<(Vec<TmplId>, NodeId, NodeId)>,
    /// A generator object has the members it inherits
    /// (`builtins::gen_members`, `reach::gen_members`).
    pub reach_gen_members: bool,
    /// A built-in consumer that can stop early closes its iterator
    /// (`Gen::iterate_closed`, `builtins::iterate`; `reach::iter_close`).
    pub reach_iter_close: bool,
    /// A promise adopts a thenable it is resolved with (`Cons::Fulfil`,
    /// `builtins::resolver`; `reach::thenable`).
    pub reach_thenable: bool,
    /// A hand-written built-in rule's positions hold what a spread
    /// argument supplies (`Model::builtin_args_view`, `reach::spread_args`).
    pub reach_spread_args: bool,
    /// An accessor installed on a built-in prototype is called by reads
    /// and writes the solve does not walk (`reach::proto_accessors`).
    pub reach_proto_accessors: bool,
    /// Shared prototype-chain value nodes: (token, key) → node.
    /// `true`: with the builtin prototypes' members; `false`: the program
    /// prototypes only (an own key shadows the builtin ones, DECISIONS 234).
    pub cv_nodes: FxHashMap<(Tok, Key, bool), NodeId>,
    /// The member node of a builtin prototype chain under a computed key
    /// (family, kind, key) → node: what the chain holds under every name
    /// the key may spell, filled once and shared by every read of every
    /// value with that chain (`builtins::family_any`), as `cv_nodes` are
    /// for program prototypes.
    pub chain_any_nodes: FxHashMap<(crate::builtins::Family, Option<&'static str>, Key), NodeId>,
    /// Prototype closure nodes: token → node.
    pub cp_nodes: FxHashMap<Tok, NodeId>,
    /// Shared chain unions that stopped at a declared member: resumed when
    /// that prototype is mutated.
    pub stopped_shared: FxHashMap<Tok, Vec<(Key, NodeId, bool)>>,
    /// R-STOP-OWN: class prototypes a HARD mark other than a definition
    /// reached. A definition (ECMA-262 10.1.6.3
    /// ValidateAndApplyPropertyDescriptor) creates or changes a property and
    /// removes none, so a prototype outside this set still has every member
    /// it was born with (`stopping_members`).
    pub stop_lost: crate::pts::FxHashSet<Tok>,
    /// Wrong-fact control `stopown`: no HARD mark loses the stop.
    pub stopown_sabotage: bool,
    /// R-STOP-OWN: lookups that ended at an own member of this prototype
    /// (`Model::stop_visit`). An accessor installed there later runs for
    /// them (`visits_of_key`), as for the lookups of `visits`; apart from
    /// `visits` because no walk starts again behind a stop
    /// (`deferred_walks`).
    pub stop_visits: FxHashMap<Tok, crate::pts::FxHashSet<(Tok, Key, ChainAct)>>,
    /// Wrong-fact control `stopvisit`: a stopped lookup is not recorded.
    pub stopvisit_sabotage: bool,
    /// The definitions under a named key of class prototype `t`, by (`t`,
    /// key): the node of each descriptor's `enumerable` (`NO_NODE`:
    /// not known). Asked when needed (`Model::member_enumerable`): a value
    /// the node gets later counts.
    pub member_defs: FxHashMap<(Tok, Atom), Vec<NodeId>>,
    /// The definitions whose descriptor held no true `enumerable` when they
    /// were met: (token, key, the node of `enumerable`), looked at again in
    /// `settle_enum_defs`.
    pub enum_defs: crate::pts::FxHashSet<(Tok, Atom, NodeId)>,
    /// Wrong-fact control `enumdefine`: no definition makes a key enumerable.
    pub enumdefine_sabotage: bool,
    /// `Model::define_enumerable`.
    pub define_en: FxHashMap<(NodeId, Atom), NodeId>,
    /// Wrong-fact control `forininst`: a member of a class prototype is
    /// taken as not enumerable whatever was done to the prototype.
    pub forininst_sabotage: bool,
    /// The descriptors of R-DESCS-KEYED (map, key) whose `enumerable` is
    /// `false` alone so far.
    pub descs_hidden: crate::pts::FxHashSet<(Tok, Atom)>,
    /// Wrong-fact control `namesdefine`: `proto_keys` lacks the defined names.
    pub namesdefine_sabotage: bool,
    /// Keys some accessor may be defined under (known at generation): only
    /// lookups of these keys walk the chain per receiver.
    pub accessor_atoms: crate::pts::FxHashSet<Atom>,
    /// R9READ2 rule I: the birth value nodes of reservations a class's
    /// construction stores before `this` is observed once its chain reads
    /// run no code (`Template::inert_definite`): (class, key, node). The
    /// node gets the reservation's `undefined` when that stops holding
    /// (`Model::inert_undef`, `add_accessor_atom`).
    pub inert_births: Vec<(TmplId, Atom, NodeId)>,
    /// One of `accessor_atoms` is a numeric string: a read under a number
    /// key walks accessors (`Model::plain_key`, DECISIONS 217).
    pub numeric_accessor: bool,

    /// The relations dump, if requested: one line per primitive relation.
    pub relations: Option<Vec<String>>,
    /// First-arrival provenance (`PERRY_FACTS_PROVENANCE=1`, `provenance.rs`):
    /// diagnostic only, never read by facts.
    pub(crate) prov: Option<Box<crate::provenance::Prov>>,
    /// How the current arrival is delivered (`provenance::PM_*`).
    pub(crate) prov_mode: u8,
    /// The constraint being applied (provenance only).
    pub(crate) prov_rule: Option<(NodeId, Cons)>,
    /// The call being bound, plus one (0: none; provenance only).
    pub(crate) prov_call: u32,
    /// Relation phase tag: b'G' generation (inputs), b'S' solver rules
    /// (re-derived by the checker), b'B' builtin summaries (axioms).
    pub rel_phase: u8,
    pub stats_cons: u64,
    /// Per-call-site templates (`builtins::site_tmpl_born`) by source site,
    /// `what` and whether the birth is plain (`TmplKind::Arr::plain`): a
    /// plain birth never shares its template with a runtime-born one at the
    /// same site (REVIEW-p4l1 R1).
    pub site_tmpls: FxHashMap<(CallId, &'static str, bool, Option<(&'static str, usize)>), Tok>,
    /// Generation-time birth templates (literals, arrays, builtin objects)
    /// -> the function whose body makes them.
    pub tmpl_fn: FxHashMap<TmplId, FnIdx>,
    /// Template tokens of literals a summary births per instance: they live
    /// on observation nodes only, so their own nodes observe too. A template
    /// keeps its birth state; it is never read alone, because the shared
    /// node of its birth slot also observes every instance's token
    /// (R-OBS-BIRTH, `summary/fill.rs`).
    pub obs_toks: crate::pts::FxHashSet<Tok>,
    /// Typed-array owner templates born by `TypedArrayNew` with a known
    /// element kind (`perry_hir::TYPED_ARRAY_KIND_*`).
    pub ta_elem: FxHashMap<TmplId, u8>,
    pub ta_min_len: FxHashMap<TmplId, u32>,
    pub ta_exact_len: FxHashMap<TmplId, u32>,
    /// The argument node of each owner birth. It decides only whether the
    /// birth makes an owner (R-TA-BIRTH-PRIM); the node's Number interval is no
    /// length (`undefined` beside the Numbers is born with length 0).
    pub ta_birth_input: FxHashMap<TmplId, NodeId>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=tabirthlen`): that interval is
    /// taken as the length.
    pub ta_birth_len_sabotage: bool,
    /// Rule R-ABUF-LEN off (`PERRY_FACTS_ABUF_LEN=0`): a buffer constructor
    /// called through a value shares its argument's bytes, as before the
    /// rule (`builtins::constructors::new_builtin_ns`).
    pub abuf_len_off: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=abufview`): a view constructor
    /// called through a value shares nothing with its argument either.
    pub abuf_view_sabotage: bool,
    /// R-TA-VIEW: the views a typed array's method makes over the memory of
    /// its receiver, by the view's template: whether the view keeps the
    /// receiver's kind (`subarray`, 23.2.3.29, default species), and the
    /// receiver tokens it was made from (`typed_array_methods`).
    pub ta_views: FxHashMap<TmplId, (bool, Vec<Tok>)>,
    /// R-TA-VIEW: the `constructor` and `@@species` loads of each `subarray`
    /// view template (23.2.4.1 TypedArraySpeciesCreate).
    pub ta_view_species: FxHashMap<TmplId, Vec<NodeId>>,
    /// `PERRY_FACTS_SABOTAGE=taproto`: writes onto a kind's own prototype and
    /// the species of a `subarray` are not seen.
    pub ta_proto_sabotage: bool,
    /// R-TA-VIEW: templates of typed arrays, Buffers and DataViews a read
    /// that may name `buffer` or `parent` reached (`builtins::loads::
    /// tok_read`; a named `byteOffset` / `offset` read is a Number):
    /// their buffer is observed, so another view, a transfer or a detach
    /// may reach it. R-DV-READONLY (`dv_watch`) adds the sources of open
    /// watches after the solve.
    pub ta_buffer_seen: crate::pts::FxHashSet<TmplId>,
    /// R-DV-READONLY (`dv_watch`): the `.buffer` read node that is the
    /// buffer argument of an intrinsic `new DataView(..)`, by its watch.
    pub dv_buf_reads: FxHashMap<NodeId, u32>,
    /// R-DV-READONLY: one watch per such construct (`dv_watch::DvWatch`).
    pub dv_watch: Vec<crate::dv_watch::DvWatch>,
    /// R-DV-READONLY: the watch of a DataView template born at a watched
    /// construct.
    pub dv_of: FxHashMap<TmplId, u32>,
    /// `PERRY_FACTS_DV_READONLY=0`: no watch (every `.buffer` read is seen).
    pub dv_readonly_off: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=dvreadonly`): no watch ever
    /// opens.
    pub dv_readonly_sabotage: bool,
    /// R-TA-SLICE-OWNER (`ta_slice`): the result template of each typed
    /// array `slice` / `with` site, with its receivers and species nodes.
    pub ta_slices: FxHashMap<TmplId, crate::ta_slice::TaSlice>,
    /// R-TA-SLICE-OWNER: the intrinsics whose writes S1/S2 ask about.
    pub ta_slice_guards: crate::ta_slice::SliceGuards,
    /// R-TA-SLICE-OWNER: the element kind of a typed-array site template
    /// the intrinsic constructors made (`construct_named`; `u8::MAX`: two
    /// kinds), a receiver kind for `ta_slice`.
    pub ta_site_kind: FxHashMap<TmplId, u8>,
    /// `PERRY_FACTS_TA_SLICE_OWNER=0`: no slice result is an owner.
    pub ta_slice_off: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=sliceowner`): no species
    /// check and no species construct.
    pub ta_slice_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=tafrom`): `%TypedArray%.from`
    /// with the realm constructor calls no map function and converts no element.
    pub ta_from_sabotage: bool,
    /// `PERRY_FACTS_BYTES_OPERAND=0`: the fs write data operand is `Any`
    /// (R-BYTES-OPERAND off).
    pub bytes_operand_off: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=bytesoperand`): every
    /// primitive builtin operand (`Gen::prim_op` under `Any`) is a
    /// `BytesOperand`, whatever value it holds.
    pub bytes_operand_sabotage: bool,
    /// Rule TA-LEN (`Model::ta_fixed_len`): the length a typed-array
    /// template is born with (-1 when its births disagree) and the Array
    /// literal nodes it was constructed from, whose iteration must stay the
    /// intrinsic one.
    pub ta_birth_len: FxHashMap<TmplId, (i64, Vec<NodeId>)>,
    /// The module whose code gives birth to such a template.
    pub ta_birth_module: FxHashMap<TmplId, u32>,
    /// Typed-array tokens whose length node was born fixed under rule
    /// TA-LEN; `settle_ta_len` widens one once the rule stops holding.
    pub ta_len_watch: Vec<Tok>,
    pub resolvers: FxHashMap<NodeId, Tok>,
    /// The reject functions (`builtins::rejecter`) by the node they feed.
    pub rejecters: FxHashMap<NodeId, Tok>,
    /// The executors of promise capabilities (`builtins::capability_executor`),
    /// by the nodes of the value their capability is resolved and rejected
    /// with.
    pub executors: FxHashMap<(NodeId, NodeId), Tok>,
    /// The function standing for another unit's accessors on the shared
    /// objects (`builtins::other_unit_accessor`).
    pub other_accessor: Option<Tok>,
    /// The bodies of closure expressions and of function declarations
    /// (`bindings::BodyRef`: what codegen may call without the dispatcher).
    pub closures: crate::pts::FxHashSet<FnIdx>,
    pub decls: crate::pts::FxHashSet<FnIdx>,
    /// A class's declared named static fields (FVA 3.4,
    /// `derive::constant_statics`).
    pub static_fields: crate::pts::FxHashSet<(TmplId, Atom)>,
    pub thrown: NodeId,
    /// Rule THROW-EXTENT: what a `catch`, a rejection handler or an await
    /// receives beside its own region's throws. It is `thrown` itself
    /// unless the rule is on (interpreter linked, whole program,
    /// `PERRY_FACTS_THROWEXT` not 0); then `thrown` and every extent node
    /// (`Model::extent_region`) feed it, and only `thrown` is what
    /// interpreted code catches whole.
    pub caught: NodeId,
    /// THROW-EXTENT: the extent nodes made before interpreted code may run,
    /// each with the region its throws complete in. `interpreted_code_runs`
    /// joins each to its region; a later one joins when it is made.
    pub extent_pending: Vec<(NodeId, NodeId)>,
    /// THROW-EXTENT: the last region `extent_region` named and its node.
    pub extent_last: (NodeId, NodeId),
    /// The throw region generation is in (the walked body's `FuncInfo::raise`,
    /// a try body's node); `None` outside generation of a body.
    pub gen_region: Option<NodeId>,
    /// Rule M1: generation is inside a clause of a switch on a parameter
    /// (`switch_runs`): (that function, the clause's reach mask). What the
    /// function's body makes there records the mask (`edge_reach`,
    /// `cons_reach`, `call_reach`).
    pub clause: Option<(FnIdx, u64)>,
    /// Reach masks of what generation made inside such a clause: bit e set
    /// = the run that enters the switch at clause e runs it (ECMA-262
    /// 14.12.4 CaseBlockEvaluation: from the selected clause on until a
    /// clause that cannot complete normally). Absent = every run. An edge
    /// made again outside every clause is every run's.
    pub edge_reach: crate::pts::FxHashMap<(NodeId, NodeId), u64>,
    pub cons_reach: crate::pts::FxHashMap<(NodeId, u32), u64>,
    pub call_reach: crate::pts::FxHashMap<CallId, u64>,
    /// Rule M1: per function, its switch on a parameter (outside every loop,
    /// try and other switch of the body; case tests all string literals): (the
    /// parameter's index, per clause its label, `None` the default).
    pub switch_runs: crate::pts::FxHashMap<FnIdx, (u32, Vec<Option<crate::model::Atom>>)>,
    /// The region of calls unknown code makes to escaped functions: what they
    /// throw goes to unknown code (sunk; no catch reads it).
    pub esc_raise: NodeId,
    /// R-HOSTREPORT: what the runtime reports as uncaught (perry-runtime
    /// exception.rs `with_uncaught_trap`, exception.rs `print_uncaught`,
    /// promise/rejection.rs `report_unhandled`). Its readers are the
    /// runtime's; it reaches `esc_raise` only when the program may register
    /// a process listener, which is handed the value.
    pub host_report: NodeId,
    /// R-HOSTREPORT: what ends a Worker is read once more to be sent to the
    /// parent (`builtins::worker_reports`): per read of the own properties, the
    /// node of the getters it calls and the node of what they return. `None`:
    /// the program constructs no Worker.
    pub worker_report: Option<[(NodeId, NodeId); 3]>,
    /// The throw regions of the modules only `import()` loads: the import
    /// rejects with what they throw, but a Worker may run such a module too.
    pub dynamic_raises: Vec<NodeId>,
    /// Negative control `workerreport`: what ends a Worker has no reader
    /// beside the printed report's.
    pub worker_report_off: bool,
    /// W-HOST: the process object's `[[ProcessEvent]]`, what the realm emits
    /// on it beside reports: the `worker` event's Worker (worker_surface.rs
    /// `emit_process_worker_event`) and the object a program hands
    /// `process.emitWarning` (declared at its body, env_misc.rs). No reader
    /// of its own: it reaches the `worker` and `warning` listeners of a
    /// registration (R-PROCLISTEN, `builtins::process_listener_registered`)
    /// and, once unknown code holds the realm, `esc_raise`.
    pub process_event: NodeId,
    /// R-PROCLISTEN: the promises the runtime may name to a rejection
    /// listener (promise/rejection.rs `report_unhandled` and
    /// `emit_rejection_handled`): every promise token whose rejection reason
    /// exists (`builtins::promise_reason`).
    pub host_promises: NodeId,
    /// The accessor functions of escaped values (unknown code reads them
    /// with `Object.getOwnPropertyDescriptor`): sunk, no one reads it.
    pub esc_accessors: NodeId,
    /// What a module body run lazily may throw (a deferred CommonJS target,
    /// a factory the path registry re-runs): the region of a call that can
    /// run one (a require through the path registry) holds it.
    pub lazy_raise: NodeId,
    /// The native call being dispatched: a value it hands to unknown code
    /// may run there, throwing into the call's region.
    pub cur_native_call: Option<CallId>,
    /// NATIVE-SITE: the builtin model run in progress past the work bound
    /// (`Model::with_native`): its call, and how many nodes it made so far
    /// at each (model run, code position under `builtins/`).
    pub native_site: Option<(CallId, FxHashMap<(NativeRun, &'static str, u32, u32), u32>)>,
    /// NATIVE-SITE: the node the first widened run of a builtin model at a
    /// call made at (model run, code position, ordinal); the runs of later
    /// receivers of the same model at the call make no node there, they
    /// join it.
    pub native_site_nodes: FxHashMap<(CallId, NativeRun, &'static str, u32, u32, u32), NodeId>,
    /// The native calls being dispatched (`Model::native_frame`), innermost
    /// last: (call, the builtin function or namespace run, its receiver).
    pub native_callees: Vec<(CallId, Tok, Option<Tok>)>,
    /// The class objects unknown code can reach (escaped): a `Reflect.construct`
    /// whose target may be unknown constructs each of them (`Cons::ReflectNew` here).
    pub escaped_classes: NodeId,
    /// E14: interpreted code can run (and patch `Object.prototype`).
    pub dyn_eval: Option<String>,
    /// An async_hooks hook may be enabled (why): its `init` is unknown code
    /// (`createHook` is undeclared) that gets every resource the runtime
    /// makes, as the declarations say (`async_resource`).
    pub async_hooks: Option<String>,
    /// The values declared `async_resource` while no hook may be enabled:
    /// they escape once one may.
    pub async_resources: Vec<(NodeId, &'static str)>,
    /// The dyn-eval interpreter is linked (the driver's link decision): a
    /// solved call or construct that may be the Function constructor then
    /// runs interpreted code (DECISIONS 235).
    pub interp_linked: bool,
    /// Rule DYN-SRC (`builtins::dynamic_function`, `indirect_eval`): a call
    /// of the Function constructor or of `eval` gives its arguments to no
    /// unknown code. Off: `PERRY_FACTS_DYNSRC=0` or sabotage `dynsrc`.
    pub dyn_src: bool,
    /// Interpreted code may run: its global writes and its catch of thrown
    /// values are in the solve (`builtins::interpreted_code_runs`).
    pub interp_runs: bool,
    /// Unknown code exists (a value escapes, an unknown function value is
    /// called, interpreted code may run): it holds the whole realm, every
    /// intrinsic object and every intrinsic function, whether or not the
    /// program hands it one (`Model::hold_realm`).
    pub realm_held: bool,
    /// The whole-program solve (`compute_act`): its first hold stops it
    /// (`hold_restart`), and it runs again with the realm held from its
    /// seed. The hold is a fact of the whole program (unknown code exists),
    /// not of a moment of the solve: what the rules made under
    /// `!realm_held` before a flip midway would stay in the result.
    pub restart_on_hold: bool,
    /// The solve met its first hold under `restart_on_hold` and stopped.
    pub hold_restart: bool,
    /// The unknown code of that first hold, when its site names it
    /// (`unknown_method_at`, e.g. E14 dynamic code): the seeded analysis
    /// holds the realm for that reason, so a value the held realm makes
    /// unknown names the code that holds it (`ledger::route`).
    pub hold_why: Option<String>,
    /// The reason the realm is held (`hold_realm`): an intrinsic the held
    /// realm reaches later (`realm_hold_tok`, a lazily made built-in) is
    /// unknown for that reason, so it names the code that holds the realm.
    pub(crate) hold_reason: Option<u32>,
    /// `PERRY_FACTS_LEDGER` only (`hold_ledger`): the realm is never held
    /// and each hold's effects carry their root. `None` otherwise.
    pub(crate) ledger: Option<Box<crate::hold_ledger::HoldLedger>>,
    /// `PERRY_WPF_KEYREAD=1` only (`diagnostics::keysnap_plan`): the nodes
    /// snapshotted when the realm is first held; `None` otherwise.
    pub keysnap: Option<Box<crate::diagnostics::KeySnap>>,
    /// No interpreted code can run in the program (no dynamic code, no
    /// dynamic code reach, no direct eval scope): what this unit publishes
    /// reaches compiled units only, which use another unit's stand-in
    /// through its contract (DECISIONS 120, `Model::escape`).
    pub interp_free: bool,
    /// The bound value per (birth site, root target, whether the target is
    /// itself a bound value).
    pub bound_index: FxHashMap<(CallId, Tok, bool, usize, bool, ArgList), u32>,
    /// PROXY2: the Proxy objects, one per birth context of a `new Proxy`.
    pub proxies: Vec<crate::solve::proxy::ProxyRec>,
    pub proxy_index: FxHashMap<CallId, u32>,
    /// Calls the solver makes through a bound value's target (`call_bound`,
    /// `construct`): a bound target reached by one of them goes through
    /// that bound value's one merged call (`Model::bound_merged`).
    pub bound_synth: crate::pts::FxHashSet<CallId>,
    /// `NewPromiseCapability(C)` calls from `Promise.*` statics
    /// (`builtins::namespace_calls::statics::promise_capability_this`).
    pub promise_cap_calls: crate::pts::FxHashSet<CallId>,
    /// Class templates whose class declares an instance field (HIR
    /// `Class::fields` not empty). Every class template has a `field_init`,
    /// an empty one included, so that alone says nothing
    /// (`Model::runs_field_inits`).
    pub fielded_tmpls: crate::pts::FxHashSet<TmplId>,
    /// MATHB1B: the generic-arm call of a namespace pair
    /// `NamespacePatched(N) ? N.m(…) : <intrinsic>` and the member (N, m)
    /// it names (`Gen::namespace_pair`). The pair's intrinsic arm is walked
    /// for the original member's effect; this call binds every callee but
    /// that original (`call_tok`).
    pub ns_pair_calls: crate::pts::FxHashMap<CallId, (BuiltinNs, Atom)>,
    /// A named member call `o.k(…)` at a read site (`Gen` call arm) and
    /// its key and receiver node: the site's own dispatch obligation
    /// states the route of the native member it binds (`call_tok`).
    pub named_calls: crate::pts::FxHashMap<CallId, (Atom, NodeId)>,
    /// The namespace pairs are the knob's (`FactsConfig::namespace_pairs`):
    /// every direct namespace call is one, walked as one call
    /// (`Gen::namespace_pair`). Off, a pair is main's shadow-bit guard of a
    /// program with dynamic code or a `globalThis[k] = v` store, walked as a
    /// conditional of its two arms.
    pub ns_pairs: bool,
    /// Calls `Model::solver_call` made (`Stats::solver_calls`).
    pub solver_made: u64,
    /// (bound value, `new`) → its merged call.
    pub bound_merged: FxHashMap<(u32, u8), CallId>,
    /// A call with spread arguments -> the call a builtin model reads
    /// (`Model::builtin_args_view`); a view maps to itself.
    pub spread_view: FxHashMap<CallId, CallId>,
    pub spread_view_source: FxHashMap<CallId, CallId>,
    pub argument_projections: FxHashMap<(CallId, ArgumentPosition), NodeId>,
    pub argument_guards: std::collections::BTreeMap<(CallId, ArgumentPosition), Option<Vec<usize>>>,
    pub bound_literal_guards: std::collections::BTreeMap<(CallId, Tok), Option<Vec<usize>>>,
    pub bound_spread_reads: FxHashMap<(NodeId, u32), NodeId>,
    pub bound_list_spread: FxHashMap<u32, NodeId>,
    /// Rule EE-ONCE: the parts of each once wrapper (`Native::OnceWrapper`),
    /// one per registration site (`once_wrap_index`).
    pub once_wraps: Vec<OnceWrap>,
    pub once_wrap_index: FxHashMap<CallId, u32>,
    /// Emitter -> the one map that stands for every `_events` the runtime
    /// makes for it (`builtins::program_events`, `fresh_events`).
    pub fresh_events: FxHashMap<Tok, Tok>,
    pub(crate) spread_elems: FxHashMap<SpreadProjection, NodeId>,
    /// An Annex B define call (`annexb_define`) -> its holder node per
    /// (own receiver, setter): every receiver of the call that defines the
    /// same way is a token of that one node.
    pub annexb_holders: FxHashMap<(CallId, u8, bool), NodeId>,
    /// Solver-made call → the call its chain of solver-made calls started
    /// at (`Model::solver_call`): a program call, or a call no solver
    /// maker made.
    pub made_root: FxHashMap<CallId, CallId>,
    /// (program root of the maker chain, native code position) -> the made
    /// site of every
    /// solver-made call a maker passes its own id as site
    /// (`Model::solver_call_raw`, FRESHSITE R1).
    pub made_sites: FxHashMap<(CallId, &'static std::panic::Location<'static>), CallId>,
    /// (root, maker, aux, aux2, args, spreads, list, under chain) → the one call that maker
    /// makes for every call of that root, and the node its callee
    /// constraint sits on (`Model::solver_call_keyed`).
    pub solver_keyed:
        FxHashMap<(CallId, u8, u32, u32, u32, u32, ArgList, bool), (CallId, Option<NodeId>)>,
    /// One call of each declared accessor on a receiver under a property key.
    pub recv_calls: FxHashMap<(Tok, Atom, &'static str), CallId>,
    /// (chain root, code position, discriminator, argument count, spread
    /// count, list, under chain, `this` undefined, target) → the one call natives make there while
    /// they run under that root (`Model::chain_call`).
    /// The value: (the call, its own target node, which every run's
    /// callee node flows into and the callee constraint sits on).
    pub chain_calls: FxHashMap<
        (
            CallId,
            &'static std::panic::Location<'static>,
            u32,
            u32,
            u32,
            ArgList,
            bool,
            bool,
            NodeId,
        ),
        (CallId, NodeId),
    >,
    /// A call -> the root-level native-made call it descends from (the call
    /// a native made while it ran for a call that is not itself under such
    /// a root): the chain root of `chain_calls`' keys.
    pub chain_root: FxHashMap<CallId, CallId>,
    /// Lookups that visited a holder token: replayed when an accessor is
    /// installed on it later.
    pub visits: FxHashMap<Tok, crate::pts::FxHashSet<(Tok, Key, ChainAct)>>,
    /// The entries of `visits` whose act is not a descriptor query
    /// (`ChainAct::Lookup`), arranged by key: (holder, origin, key, act) under
    /// a computed key, (holder, origin, act) per named key. Each is added
    /// when `visit_insert` adds it to `visits`, and neither ever loses one, so
    /// they hold the same entries; `deferred_walks` takes the ones a new
    /// accessor key restarts from here instead of scanning every holder.
    pub visits_any: Vec<(Tok, Tok, Key, ChainAct)>,
    pub visits_named: FxHashMap<Atom, Vec<(Tok, Tok, ChainAct)>>,
    /// SPREADOWN: the copies (spread, rest, `Object.assign`) from a builtin
    /// function value, by source: the any-key node each copies into. A
    /// native minted later that may denote the source joins them
    /// (`builtin_token_created`).
    pub native_descriptor_uses: FxHashMap<Tok, Vec<(Key, [NodeId; 3])>>,
    pub own_copies: FxHashMap<Tok, Vec<NodeId>>,
    /// An accessor was installed on `Object.prototype` while solving: every
    /// lookup in the program may run it. Kills every fact (derive).
    pub objproto_accessor: bool,
    /// R-FREEZE-OBJPROTO: a freeze, seal or preventExtensions may reach
    /// `Object.prototype` (the first such mark and its reason). It writes no
    /// value and adds or removes no key (SetIntegrityLevel, ECMA-262 7.3.15),
    /// so it is no HARD mark (`hard`): its one effect is that later writes
    /// fail, of which only a failed [[Set]] that would have created a key
    /// matters to a fact (`objproto_frozen_sets_fail`).
    pub objproto_frozen: Option<(Hard, u32)>,
    /// Per unit: what this unit's code does to the shared objects
    /// ([`SharedWrite`]), not counting what it replays of other units'.
    pub shared_out: std::collections::BTreeSet<SharedWrite>,
    /// Writing for other units' code: replaying their shared writes
    /// (`Model::replay_shared`), or the unit boundary standing in for what
    /// they do with this unit's values (`Gen::unit_boundary`). Each unit
    /// publishes its own writes; these are not this unit's.
    pub shared_replay: bool,
    /// The boundary's store standing in for other units' stores into what
    /// this unit gives them (`Gen::unit_boundary`): not this unit's write.
    pub other_units_store: Option<NodeId>,
    /// This run is one unit of a per-unit solve (`Config::unit`).
    pub unit_mode: bool,
    /// Prototype nodes of escaped values (`Model::escape_inner`): what
    /// escapes there is reached along a chain, not handed over as a value.
    pub chain_sinks: crate::pts::FxHashSet<NodeId>,
    /// Escaping through a node of `chain_sinks`.
    pub chain_escape: bool,
    /// Why `%Function.prototype%.bind` (or the `name`/`length` it reads off
    /// its target) may not be the builtin's own data property: the first
    /// store, accessor, definition or deletion under one of those keys (or a
    /// computed key) whose target may be a builtin prototype (collapsed into
    /// `ObjectProto`) or a value from unmodeled code, which may hold any of
    /// them. `None` after the solve: compiled code never writes them
    /// ([`Model::note_fnproto_write`]).
    pub fnproto_write: Option<u32>,
    pub fnproto_borrow_write: Option<u32>,
    /// #13645: why iterating an array may not read the builtin
    /// `%Array.prototype%[@@iterator]`: the first write under
    /// `Symbol.iterator`, `__proto__` or a computed key, definition or
    /// prototype change on a value that may be an array (or a prototype on
    /// an Array subclass's chain), or a `Reflect.construct` with a new
    /// target ([`Model::note_array_member_write`]). Writes that may reach a
    /// builtin prototype are in [`Model::native_writes`]
    /// ([`Model::array_iteration_writes`]).
    pub array_member_write: Option<u32>,
    /// #13645: computed-key stores (site, reason) on a value that may be an
    /// array: a write of `@@iterator` or `__proto__` only if the site's key
    /// can hold a string, a symbol or an object once the solve is done
    /// ([`Model::array_iteration_writes`]); a number key is an element.
    pub array_keyed_stores: Vec<(SiteId, u32)>,
    /// #13645: writes (token, computed-store site, reason)
    /// [`Model::note_array_member_write`] holds back because the token's
    /// class had an `extends` value with no Array parent in it then
    /// (`tmpl_may_be_array_now`). Each counts once that value may be one
    /// (and, with a site, once its key may name a member), when
    /// [`Model::array_iteration_writes`] asks.
    pub array_member_unsure: Vec<(Tok, Option<SiteId>, u32)>,
    /// Native parent prototypes (`EventEmitter.prototype`, `Error.prototype`
    /// …) are runtime-owned, like `Object.prototype`: sealed static layouts
    /// whose keys the analysis knows ([`crate::builtins::native_proto_keys`]),
    /// so a lookup of a key one does not define continues up the chain
    /// instead of running an opaque member. Why one may be written anyway,
    /// per (target, key): the target is the prototype's own token,
    /// `ObjectProto` (a global native's prototype collapses into it) or ⊤ (a
    /// native module's values, interpreted code); key `None`: every key.
    /// Ordered by target, so the writes on one token are one range.
    pub native_writes: std::collections::BTreeMap<(Tok, Option<Atom>), NativeWrite>,
    /// GUARDS1: the `ObjectProto` writes of [`Model::native_writes`] that may
    /// land on `%Object.prototype%` itself, per key (`None`: every key), with
    /// the first reason. A store, definition or delete whose receiver set
    /// holds a builtin prototype taken as a value and no `ObjectProto`
    /// (`solve::native_proto_alias`) is recorded under `ObjectProto` for the
    /// collapsed model, but [[Set]] (no setter met), [[DefineOwnProperty]]
    /// and [[Delete]] change the receiver alone (ECMA-262 10.1.9.2 step 2.c-e,
    /// 10.1.6, 10.1.10): it lands on that prototype, whose own entry records
    /// it, never on `%Object.prototype%`.
    pub objproto_direct: std::collections::BTreeMap<Option<Atom>, u32>,
    /// Set while such a receiver-only operation runs through the alias.
    pub objproto_alias: bool,
    /// Lookups of a key their native prototype does not define: they run
    /// today's opaque member once that key may be written there.
    pub native_missing: Vec<(Tok, Atom, NativeMiss)>,
    /// Lookups of a key that only writes with known stored values
    /// (`NativeWrite::stored`) may have written: each reads those values
    /// through its node (the last field), refilled as the writes grow, and
    /// runs today's opaque member once an opaque write reaches the key.
    pub native_answered: FxHashMap<(Tok, Atom, NativeMiss), NodeId>,
    /// The node of each key (native prototype, key) of the answered
    /// lookups (`native_answered`): it holds what the writes that may have
    /// written the key stored, each value once, and every answered lookup
    /// of the key reads that one node.
    pub native_answer_nodes: FxHashMap<(Tok, Atom), NodeId>,
    /// Profile counters of the answered lookups: replays run, values fed.
    pub native_replays: u64,
    pub native_fed: u64,
    /// The lookups of [`Model::native_missing`] a replay found unwritten,
    /// by (key, native prototype): a write replays only the groups whose
    /// answer it may change (`builtins::native_protocol::reached`).
    /// `native_missing` holds the lookups no replay has seen yet.
    pub native_parked: std::collections::BTreeMap<(Atom, Tok), Vec<NativeMiss>>,
    /// The accessor queries among them (`NativeMiss::reads_accessors_only`):
    /// a plain store or a delete never answers one, so its replay leaves
    /// them.
    pub native_parked_accessors: std::collections::BTreeMap<(Atom, Tok), Vec<NativeMiss>>,
    /// The keys of [`Model::native_answer_nodes`], by (key, native
    /// prototype), with the same node: what a write may refill.
    pub native_answer_keys: std::collections::BTreeMap<(Atom, Tok), NodeId>,
    /// An accessor or a prototype was given to the global object: the
    /// next replay runs every parked lookup (a global binding's write
    /// entries count by them, `written_by`'s `stored_key`).
    pub native_replay_all: bool,
    /// Bumped by each replay and by `native_replay_all`: lookups a replay
    /// kept while another ran (or the flag was set) wait for the next one.
    pub native_replay_seq: u64,
    /// `note_realm_held` ran its replay (until then every replay is full).
    pub native_realm_replayed: bool,
    /// [`crate::solve::numeric_key`] of each atom, by atom.
    pub atom_numeric: Vec<bool>,
    /// Rule R1 (`solve/builtin_fields.rs`): the built-in objects holding
    /// fields under keys they do not declare.
    pub r1_holders: crate::pts::FxHashSet<Tok>,
    /// Rule R1 sinks (`builtin_fields_sink`): [namespace holders, of them
    /// holding fields; native function values, of them holding fields].
    pub r1_sinks: [u64; 4],
    /// Rule KEPT-STATE (`held_state_sink`): the host objects whose kept
    /// state unknown code may run, with the reason.
    pub held_state: FxHashMap<Tok, u32>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=heldstate`): an undescribed
    /// operation runs nothing a host object keeps.
    pub held_state_sabotage: bool,
    /// FVA 4.3b: a for-in body run's copy of its key variable -> the run's one
    /// key (the variable holds nothing else).
    pub key_nodes: FxHashMap<NodeId, Atom>,
    /// Interned computed-key shapes (`model/key_shape.rs`; 0 is none).
    pub key_shapes: Vec<KeyShape>,
    /// `any_symbol_shape`, which every step of an accessor walk asks for.
    pub any_symbol_key: Option<KeyShapeId>,
    pub key_shape_ids: FxHashMap<KeyShape, KeyShapeId>,
    /// Computed-key sites generated, those with a shape, and those whose
    /// shape excludes `constructor` (the profile's `key shapes` line).
    pub key_shape_census: [u64; 3],
    /// A shaped key's own-field read of an object: the fields whose name the
    /// shape admits and every write under a computed key
    /// (`solve/shaped_keys.rs`).
    pub shaped_reads: FxHashMap<(Tok, KeyShapeId), NodeId>,
    /// P-PROTOKEY: a class constructor's own fields under a key of unknown
    /// String (`Model::class_any_read`): every own field but `prototype`.
    pub class_any_reads: FxHashMap<Tok, NodeId>,
    /// A shaped key's store into an object: it reaches only the fields
    /// whose name the shape admits, and computed-key reads.
    pub shaped_stores: FxHashMap<(Tok, KeyShapeId), NodeId>,
    /// The shaped reads and stores of each object, for fields made later.
    pub shaped_of: FxHashMap<Tok, Vec<(KeyShapeId, NodeId, bool)>>,
    /// For-in bodies run per key: (call, body token, the literal), checked
    /// again once the worklist is empty (`settle_for_in`).
    pub for_in_runs: Vec<(CallId, Tok, Tok, KeyList)>,
    /// Runs of one function value (`bind_layout_run`): (call, function
    /// token, receiver, receiver primitives, the value), checked again once
    /// the worklist is empty (`settle_val_runs`).
    pub val_runs: Vec<(CallId, Tok, Option<Tok>, u16, crate::summary::RunVal)>,
    /// (call, body token) run once with every key.
    pub for_in_any: crate::pts::FxHashSet<(CallId, Tok)>,
    /// The atom count when the fixpoint started (`solve_fixpoint`): the
    /// atoms below it are the names the program and the realm spell
    /// (finitely many); an atom at or past it is a text a solver rule made
    /// (a concatenation, a case mapping, a for-in key folded into one).
    /// `None` before the first solve: every atom is a spelled name.
    pub spelled_atoms: Option<usize>,
    /// FORIN1: (call, body token, the literal) of a shared run over named
    /// keys (`for_in_named_run`), checked again in `settle_for_in`.
    pub for_in_named: Vec<(CallId, Tok, Tok, KeyList)>,
    /// Rule FORIN-KEYS (a): (call, body token, primitive kinds) of each
    /// for-in over a primitive whose keys were known (`for_in_prim`),
    /// checked again in `settle_for_in`; the set dedups.
    pub for_in_prims: Vec<(CallId, Tok, u16)>,
    pub for_in_prims_seen: crate::pts::FxHashSet<(CallId, Tok, u16)>,
    /// Rule EK: (literal, key node) of each `Cons::OwnKeys` that gave the
    /// literal's known keys (`own_keys_of`), checked again in
    /// `settle_for_in`; the set dedups.
    pub own_keys_on: Vec<(Tok, NodeId)>,
    pub own_keys_seen: crate::pts::FxHashSet<(Tok, NodeId)>,
    /// Rule PK: (class prototype, key node) of each `Cons::OwnNames` that
    /// gave the prototype's known names (`own_names_of`), checked again in
    /// `settle_for_in`; the set dedups.
    pub own_names_on: Vec<(Tok, NodeId)>,
    pub own_names_seen: crate::pts::FxHashSet<(Tok, NodeId)>,
    /// Rule R-DESCS-KEYED (`solve/own_descs.rs`): the objects described key
    /// by key, checked again in `settle_own_descs`; the set dedups.
    pub own_descs_on: Vec<crate::solve::own_descs::DescsUse>,
    pub own_descs_seen: crate::pts::FxHashSet<crate::solve::own_descs::DescsUse>,
    /// The template of the map of an object born at a template (no key), or
    /// of its descriptor of a key.
    pub descs_tmpls: crate::pts::FxHashMap<(TmplId, Tok, Option<Atom>), TmplId>,
    /// Map -> the object it describes.
    pub descs_maps: crate::pts::FxHashMap<Tok, Tok>,
    /// (map, result node) given.
    pub descs_given: crate::pts::FxHashSet<(Tok, NodeId)>,
    /// (map, key) whose field holds its descriptor.
    pub descs_done: crate::pts::FxHashSet<(Tok, Atom)>,
    /// The value, getter and setter nodes of (object, key).
    pub descs_read: crate::pts::FxHashMap<(Tok, Atom), [NodeId; 3]>,
    /// FORIN1: (key node, stored value, constant) of a for-in keyed store
    /// made per String constant of its key (`Cons::StoreKeyed`).
    pub keyed_named: crate::pts::FxHashSet<(NodeId, NodeId, Atom)>,
    /// FORIN1: (call, body token) -> (the shared run's call, its key node).
    pub for_in_named_call: crate::pts::FxHashMap<(CallId, Tok), (CallId, NodeId)>,
    /// (object node, body token, call) whose `ForInKeys` is attached.
    pub for_in_on: crate::pts::FxHashSet<(NodeId, Tok, CallId)>,
    /// (key node, operand, kind) a keyed rule (`DefineKeyed`, `StoreKeyed`,
    /// `AccessorKeyed`) has applied once.
    pub keyed_done: crate::pts::FxHashSet<(NodeId, NodeId, u8)>,
    /// DEL-KEY: (key node, receiver node, constant) of a computed-key delete
    /// made by name per String constant of its key (`Cons::DeleteKeyed`).
    pub delete_keyed: crate::pts::FxHashSet<(NodeId, NodeId, Atom)>,
    /// DEF-KEY: (key node, receiver or accessor node, constant, kind: 0 the
    /// define, 2 / 3 the getter / setter install) of a computed-key define
    /// made by name per String constant of its key (`Cons::DefineKeyed`,
    /// `Cons::AccessorKeyed`).
    pub define_keyed: crate::pts::FxHashSet<(NodeId, NodeId, Atom, u8)>,
    /// (key node, receiver node, value node, store site, index) a
    /// `StoreIndexed` store has been added for: `true` the index store,
    /// `false` the computed-key one. A shared body's replay has its own key
    /// node; a captured key is one node for every run, whose receivers
    /// differ (13.15.2: each evaluation performs its own PutValue).
    pub index_store_done: crate::pts::FxHashSet<(NodeId, NodeId, NodeId, SiteId, u8)>,
    /// (key node, receiver node, value node, store site, index) a
    /// `StoreIndexed` store has named one constant index for (rule
    /// R-NUM-KEY: each index string of the key and its one Number).
    pub const_index_done: crate::pts::FxHashSet<(NodeId, NodeId, NodeId, SiteId, u32)>,
    /// (value, store site) a typed array element store has run its value's
    /// ToNumber / ToBigInt for (`typed_array_element_store`).
    pub ta_store_done: crate::pts::ProbeSet<(NodeId, SiteId)>,
    /// (key node, receiver node, value node, store site, atom) a
    /// `StoreIndexed` named store has been added for, by a string constant
    /// of the key (`Node::strs`).
    pub str_store_done: crate::pts::FxHashSet<(NodeId, NodeId, NodeId, SiteId, Atom)>,
    /// (key node, holder, destination, entry) a rule-M3 `IdxKey` read has
    /// been made for: one per string constant or known prefix of the key.
    pub idx_atom_done: once::AtomsDone,
    /// (key node, holder, call, entry) a rule-M3-CALL `IdxKeyCall` lookup
    /// has been made for: one per string constant or known prefix of the key.
    pub idx_call_atom_done: crate::pts::FxHashSet<(NodeId, Tok, CallId, Atom)>,
    /// The interned string-constant sets (`StrSet`) and their index.
    pub str_sets: Vec<Box<[Atom]>>,
    pub str_set_index: crate::solve::strs::StrSetIndex,
    /// Per set of `str_sets`: does it hold a span (`strs::SET_SPAN`), any
    /// other entry (`strs::SET_ENTRY`).
    pub(crate) str_set_class: Vec<u8>,
    /// What the `+` rules made of large sets (`strs::SumMemo`).
    pub(crate) sum_memo: crate::solve::strs::SumMemo,
    /// One source node per string literal atom (`Gen::str_literal`).
    pub str_literals: crate::pts::FxHashMap<Atom, NodeId>,
    /// For-in bodies that define a property under their key.
    pub for_in_defines: crate::pts::FxHashSet<FnIdx>,
    /// The key variable of every for-in body: a run's copy of it holds the
    /// run's key (`key_nodes`).
    pub for_in_key_vars: crate::pts::FxHashSet<NodeId>,
    /// The keys such a body may define, accessor keys from generation on
    /// (`Gen::note_for_in_define_keys`).
    pub for_in_define_keys: crate::pts::FxHashSet<Atom>,
    /// `defineProperties` maps defined key by key: (map, o, descs, value,
    /// site, reason) of the `DefineAll`, checked again once the worklist is
    /// empty (`settle_define`).
    pub define_runs: Vec<(Tok, NodeId, NodeId, NodeId, SiteId, u32)>,
    /// (map, target node, site, key) a descriptor map defined key by key
    /// has defined (rule R-MAP-KEYS, `define_map_keys`).
    pub define_map_done: crate::pts::FxHashSet<(Tok, NodeId, SiteId, Atom)>,
    /// (runtime object or ⊤, prototype node) of each `setPrototypeOf` that
    /// may give a runtime object a new prototype: its lookups may now reach
    /// the keys of that prototype's chain (`settle_native_given`).
    pub native_given: Vec<(Tok, NodeId)>,
    /// GP1: the read of key `k` on a given prototype `src`'s chain, the value
    /// a lookup of `k` on the built-in it was given to finds past its own
    /// keys (`settle_native_given`), one node per (src, k).
    pub given_reads: crate::pts::FxHashMap<(NodeId, Atom), NodeId>,
    /// Gives to a built-in whose chain's keys or values are not known
    /// (`settle_native_given`): every member escapes, as for ⊤.
    pub given_inexact: crate::pts::FxHashSet<(Tok, NodeId)>,
    /// (descs, map) defined under any key; descs whose E5 and store under
    /// any key are attached.
    pub define_any: crate::pts::FxHashSet<(NodeId, Tok)>,
    pub define_any_on: crate::pts::FxHashSet<NodeId>,
    /// Accessor descriptors a `DefineDesc` defined by: (descriptor, o, key,
    /// site, reason), checked again once the worklist is empty.
    pub desc_runs: Vec<(Tok, NodeId, Atom, SiteId, u32)>,
    /// (o, key, descriptor) defined as data.
    pub desc_data: crate::pts::FxHashSet<(NodeId, Atom, Tok)>,
    /// (o, key, data): a key defined on `o` (`STAR_KEY`: under a computed
    /// key); a named key has its `DefineKey` attached.
    pub define_on: crate::pts::FxHashSet<(NodeId, Atom, bool)>,
    /// Data definitions whose own descriptor explicitly sets enumerable to false.
    pub hidden_data_defines: crate::pts::FxHashSet<SiteId>,
    /// The node a `Cons::Store` runs on, while it runs.
    pub store_at: Option<NodeId>,
    /// The throw region of that `Cons::Store` (`Cons::Store::region`).
    pub store_region: Option<NodeId>,
    /// The throw region of the read constraint being applied
    /// (`Cons::read_region`, ACCREGION): what a getter the read runs throws
    /// completes that member access (ECMA-262 10.1.8.1 step 7).
    pub load_region: Option<NodeId>,
    /// The Receiver of that store when it is not the object stored into:
    /// a Proxy's forward target.[[Set]](P, V, Receiver) (`Cons::FwdStore`).
    pub store_recv: Option<Tok>,
    /// A call's constant first argument as a property-key spelling. Value
    /// callees record strings only (`BuiltinNs::Require`). Compiler data.
    pub call_lit: FxHashMap<CallId, Atom>,
    /// The CommonJS registry: every published record (`CJSREG`), the
    /// records under an unknown path (`CJSUNKNOWNPATH`), and the records
    /// published under each constant path (`Gen::cjs_path_node`).
    pub cjs_union: NodeId,
    pub cjs_unknown: NodeId,
    /// DECISIONS 171: cell nodes nothing in the unit consumed when it was
    /// seeded (`Gen::seed_cell`); the first successor or constraint of one
    /// moves it to `cell_woken`, and the unit seeds it then.
    pub cell_watch: crate::pts::FxHashSet<NodeId>,
    pub cell_woken: Vec<NodeId>,
    pub cjs_paths: FxHashMap<Atom, NodeId>,
    /// Rule CJS-FRESH-KEY (`cjs_fresh_key`): the names of compiled modules
    /// the runtime never caches a record of its own making under. Set once,
    /// before generation.
    pub cjs_compiled: Vec<String>,
    /// `require.cache` / `require.extensions` of [`BuiltinNs::Require`]:
    /// the runtime's own objects, opaque, when no CommonJS support module
    /// installs the program's (`cjs_cache`, `cjs_ext` hold them as well).
    pub require_parts: Option<(Tok, Tok)>,
    /// The GC-rooted ordinary object held in the realm's NULL_STUB_SLOT.
    pub unresolved_namespace: Option<Tok>,
    /// The `prototype` object MakeConstructor gives a host function
    /// (`builtins::host_prototype`), one for all of them.
    pub host_prototype: Option<Tok>,
    /// The records the runtime's `link_parent` (`module_require.rs`) links
    /// to the requiring module's record (`builtins::cjs_linked`).
    pub cjs_linked: Option<NodeId>,
    /// What every computed `require` reads of the loader state, once per
    /// model (`modules.rs` `cjs_cached`): the program's `require.cache`
    /// under any key, those records' `exports`, the `require.extensions`
    /// handlers.
    pub cjs_cached: Option<(NodeId, NodeId, NodeId)>,
    /// The record the runtime's `cache_exports` makes for a value a
    /// computed require loads (`modules.rs` `fresh_cache_record`, rule
    /// CJS-FRESH-ONE): one allocation site, one token.
    pub cjs_fresh: Option<Tok>,
    /// The realm's `navigator` object (namespace `navigator`, its
    /// [[Prototype]] `Navigator.prototype`), born once per model: what
    /// Node's `get navigator` on the global object returns.
    pub navigator: Option<Tok>,
    /// HOSTSURF: each provider pool's node and each birth's tokens
    /// (`host::effects`), made on first use.
    pub host_pools: Vec<(&'static str, NodeId)>,
    /// `interned(family, ..)`: the one object of each constant key
    /// (`None`: every other key's shared object), and each family's node,
    /// which holds every object of the family (a key no constant names may
    /// equal any of them at run time).
    pub interned: FxHashMap<(String, Option<Atom>), Tok>,
    pub interned_all: FxHashMap<String, NodeId>,
    pub host_births: Vec<(&'static str, Vec<Tok>)>,
    /// What `require.cache` / `require.extensions` / `require.main` are at
    /// run time: the support module's cache and the extensions the runtime
    /// returned to it (`__perry_runtime.cjsInstall`), the runtime's own
    /// objects otherwise, and the main record or `undefined`.
    pub cjs_cache: NodeId,
    pub cjs_ext: NodeId,
    /// A URL a program `module.registerHooks` resolve hook returns: the
    /// specifier an async `import()`'s no-match fallback then gets
    /// (`js_module_dynamic_import_apply_hooks`), any string once a
    /// `registerHooks` call is reached.
    pub import_hook_url: NodeId,
    pub cjs_main: NodeId,
    /// `syncBuiltinESMExports` may run (`builtins::esm_sync_may_run`): a
    /// node module's namespace then also reads what its `default` export
    /// holds. Per namespace token read so far, the node that holds that
    /// export from then on (empty before).
    pub esm_sync_runs: bool,
    pub esm_synced_exports: FxHashMap<Tok, NodeId>,
    /// The keys of `process` the realm declares as host arrays of strings
    /// (`argv`, `execArgv`) or a host object of strings (`env`): per key,
    /// what the property holds (the one array / object the runtime makes,
    /// an "arraybox" / "stringrecord", or what the program stores there) and
    /// that object.
    pub process_arrays: Vec<(Atom, NodeId, Tok)>,
    /// The host arrays of strings a node module namespace declares by
    /// reference (`strings` rows: `tls.rootCertificates`,
    /// `module.globalPaths`): per declaration, its property node and the
    /// one array the runtime makes (`Model::namespace_string_array`).
    pub ns_string_arrays: Vec<(&'static str, NodeId, Tok)>,
    /// Fields of the global object under program-owned keys.
    pub global_fields: Vec<(Atom, NodeId)>,
    /// GLOBS1: the computed reads of the global object under a known key
    /// shape (the global object's token, the key, the destination): a
    /// global named later that the shape can spell is read into each.
    pub global_shaped_reads: Vec<(Tok, Key, NodeId)>,
    /// GALL: the global object's read under a key of no shape (`Key::any()`):
    /// the union of all its own values and what `Object.prototype` holds
    /// under any key (`global_shaped_read`), one node of the global object
    /// as an object's any-key read is its `all_fields` node.
    pub global_all: Option<NodeId>,
    /// MALL: a builtin namespace object's read under a computed key, one
    /// node per (namespace token, key) (`builtins::loads::namespace_any_read`),
    /// as a chain's is `chain_any_nodes`.
    pub namespace_any_reads: FxHashMap<(Tok, Key), NodeId>,
    /// GETV1: the value [[Get]] of a key reads on a token with that token
    /// as receiver (7.3.2 GetV of a method call), one node per (token,
    /// key) (`Model::member_value`): it does not depend on the call.
    pub member_values: FxHashMap<(Tok, Key), NodeId>,
    /// F3: the receiver node of a native body whose work depends on the
    /// receiver only through the tokens it holds, one per (call, body)
    /// (`Model::native_recv`); each receiver the call runs with adds its
    /// token to it.
    pub native_recvs: FxHashMap<(CallId, &'static str), NodeId>,
    /// ToObject of a node's values (7.1.18), one node per (value node, the
    /// four wrapper tokens of the birth) (`builtins::to_object`): the
    /// result depends on nothing else, so each run of a native body over
    /// the same operand reads the same node.
    pub to_objects: FxHashMap<(NodeId, [Tok; 4]), NodeId>,
    /// `Object(value)` results stated (`builtins::object_ctor_result`):
    /// (call, the ordinary object's token, the ToObject node). The result
    /// does not depend on the receiver the call runs with.
    pub object_ctors: crate::pts::FxHashSet<(CallId, Tok, NodeId)>,
    /// GLOBK G2: the global object's fields under String keys the solver
    /// cannot name: what the program stores there under a key proven a
    /// String (ECMA-262 7.1.19, 10.1.9), one field per key shape (0: any
    /// String). GLOBS4: a global binding read takes the fields whose shape
    /// can spell its name (`global_any_reads`).
    pub global_any_fields: Vec<(KeyShapeId, NodeId)>,
    /// G2: every global binding read, with what it names (a field made
    /// later links to the reads its shape can spell).
    pub global_any_reads: Vec<(crate::builtins::GlobalAnyRead, NodeId)>,
    /// G2: every `new K(...)` of a literal global name `K`.
    pub global_any_news: Vec<(String, u32)>,
    /// RTREAD14: the runtime's call of each global it reads by name
    /// (`builtins::runtime_global_call`).
    pub runtime_global_calls: Vec<(String, u32)>,
    /// RTREAD14: the argument node of those calls (the runtime's message
    /// event) and whether its event is born yet (`runtime_global_event`).
    pub runtime_event: Option<NodeId>,
    pub runtime_event_born: bool,
    /// G2: the realm navigator's [[Prototype]] was linked to what the
    /// any-key stores' `prototype` holds (perry-runtime navigator.rs:119
    /// reads the live `Navigator` at the first `navigator` read).
    pub global_any_nav: bool,
    /// The realm `Error` a failed runtime operation throws
    /// (`Model::runtime_error`): one object for the program.
    pub runtime_err: Option<Tok>,
    /// The callee node of `Error.prepareStackTrace` a stack getter calls
    /// (`builtins::stack::stack_hook`): one for the program.
    pub stack_hook: Option<NodeId>,
    /// G2 off: a native the model does not follow reads a global by name
    /// (a text-encoding stream's `.constructor`, class_meta): the any-key
    /// stores take the realm sink again (`global_any_stores` replayed).
    pub global_any_off: bool,
    /// G2: the any-key stores taken, for that replay.
    pub global_any_stores: Vec<(Tok, Key, NodeId, u32)>,
    /// Rule W10-IDX: the global object's field under Number keys
    /// (`builtins::global_num_field`), made by the first such store.
    pub global_num_field: Option<NodeId>,
    /// GLOBK3: the global object's field of what `defineProperty` under a
    /// computed key defines there (`DefineAny`): it flows into the any-key
    /// field and, as a define may replace the configurable accessor
    /// `navigator` (which a store cannot), into the navigator reads.
    pub global_def: Option<NodeId>,
    /// GLOBK3: the navigator reads made before `global_def` exists.
    pub global_def_navs: Vec<NodeId>,
    /// GLOBK3: the computed-key defines taken onto the global object,
    /// replayed onto the old path when G2 turns off.
    pub global_defs: Vec<(DefineAny, Tok)>,
    /// GLOBK3: the defines already taken onto the global object, by
    /// `DefineAny::id`.
    pub global_def_done: crate::pts::FxHashSet<(NodeId, NodeId)>,
    /// Rule KEY-SYM (defines): the Symbol-only-key defines already taken
    /// onto the global object (`define_global_sym`), by `DefineAny::id`.
    /// Direct finite-name alternatives already given their accessor constraint.
    pub global_named_accessor_done: crate::pts::FxHashSet<((NodeId, NodeId), Atom)>,
    /// Callable [[Get]] and [[Set]] alternatives installed on the global
    /// object under the any-Symbol shape, shared by its two token aliases.
    pub symbol_descriptors: crate::pts::FxHashMap<Tok, (NodeId, NodeId)>,
    /// Accesses that can reach that shape, including accesses preceding
    /// installation in worklist order. Replayed on the first install.
    pub symbol_uses: crate::pts::FxHashMap<Tok, crate::pts::FxHashSet<(Tok, ChainAct)>>,
    /// By (getter or setter node of `symbol_descriptors`, receiver layout):
    /// the one call that runs it, and that call's receiver node.
    pub symbol_calls: crate::pts::FxHashMap<(NodeId, u32), (CallId, NodeId)>,
    pub ordinary_def_holders: crate::pts::FxHashMap<((NodeId, NodeId), Tok, Key), NodeId>,
    pub global_sym_def_done: crate::pts::FxHashSet<(NodeId, NodeId)>,
    /// E5 exact key set: per computed-key define on the global object
    /// (`DefineAny::id`), the node its `get` call returns into
    /// (`Model::define_global_keys`).
    pub global_key_def_ret: crate::pts::FxHashMap<(NodeId, NodeId), NodeId>,
    /// E5 exact key set: the (define, key) pairs already written.
    pub global_key_def_done: crate::pts::FxHashSet<((NodeId, NodeId), Atom)>,
    /// GLOBK3: the holder node of a computed-key define's old path (E5
    /// HARD), by `DefineAny::id`: two defines under one key node (one local
    /// key) each install their own descriptor.
    /// The second node holds the receivers whose HARD mark writes every
    /// field. The flag: the receivers of an Annex B define under an unknown
    /// key (R-ANNEXB-ANY), which take none of its functions by name.
    pub define_any_old: crate::pts::FxHashMap<((NodeId, NodeId), bool), (NodeId, NodeId)>,
    /// PROCON4: the receiver node of a computed-key data define on a host
    /// object whose own properties the realm declares, by `DefineAny::id`.
    /// One per key: `Some(key)` for each String constant of a key of
    /// finitely many, `None` the any-key store.
    pub define_any_host: crate::pts::FxHashMap<((NodeId, NodeId), Option<Atom>), NodeId>,
    /// ToPropertyKey (7.1.19): the result node of ToPrimitive on a token
    /// (`implicit`); a computed key's object value stores under what its
    /// ToPrimitive returns (`Cons::StoreIndexed` on that node).
    pub to_prim_ret: crate::pts::FxHashMap<Tok, NodeId>,
    pub to_prim_ret_nodes: crate::pts::FxHashSet<NodeId>,
    pub to_prim_key_done: crate::pts::FxHashSet<(NodeId, NodeId, u32)>,
    /// A ⊤ value may be the global object: it reached unmodeled code, or
    /// dynamic code may hand it out (`Function('return this')()`). Until
    /// then a store into ⊤ cannot write a global.
    pub global_in_top: bool,
    /// A module outside the program that is no builtin runs at load
    /// (`Gen`'s import walk): code the closed world does not cover, which may
    /// call the Function constructor it is handed (`escape_body`).
    pub unseen_module_runs: bool,
    /// Calls of a body-less `declare function` (an FFI symbol: native code
    /// outside the program, `Module::extern_funcs`) that no all-primitive
    /// manifest describes (`Gen::native_extern`): foreign code.
    pub foreign_calls: crate::pts::FxHashSet<CallId>,
    /// Such an extern is read as a value, or called (its result may be a
    /// function foreign code made): any call of ⊤ may be foreign code.
    pub foreign_fn_value: bool,
    /// The escape reason of a value handed to foreign code.
    pub foreign_reason: Option<u32>,
    /// The escape reason of an argument of a foreign call
    /// (`Model::foreign_call`): native code may call a function it is
    /// handed so, through the call's `foreign_callback`. Only the values of
    /// the argument node itself carry it: past the hand (`escape_at`) it is
    /// `foreign_reason`, so what such a value reaches escapes by that one.
    pub foreign_arg_reason: Option<u32>,
    /// The call native code makes in the course of a program's foreign
    /// call (the origin) when it runs a native-born value: one per
    /// (origin, native-born value) (`Model::foreign_callback`).
    pub foreign_cbs: crate::pts::FxHashMap<(CallId, Tok), CallId>,
    /// The origin of each call in `foreign_cbs`.
    pub foreign_cb_origin: crate::pts::FxHashMap<CallId, CallId>,
    /// Diagnostics only: the per-call reasons of the values a call of ⊤
    /// hands to foreign code (`[call N]`, as a call of an unknown function
    /// value names its call; `diagnostic_esc_via`'s callee rule).
    pub foreign_call_reasons: crate::pts::FxHashSet<u32>,
    /// Foreign code was handed a value: it holds ⊤ (`note_foreign_holds`).
    pub foreign_holds: bool,
    /// R-EXT-RESULT: the values handed to foreign code (the `jsvalue`
    /// arguments of every manifest call, the arguments and receivers of a
    /// call of a native-born value, what is stored into one). Native code
    /// reaches a program object only through them (P-NV), so every
    /// native-born value may be one of them.
    pub foreign_held: Option<NodeId>,
    /// R-UI-ROW: the program values the perry/ui runtime keeps (`Held`
    /// arguments) and hands back to callbacks (`Model::ui_held_node`).
    pub ui_held: Option<NodeId>,
    /// R-UI-ROW: what a perry/ui callback whose throw the runtime does not
    /// trap throws (`Model::ui_loop_region`).
    pub ui_loop: Option<NodeId>,
    /// One bit per token: the token is native-born (`is_native_value`).
    pub native_value_bits: Vec<u64>,
    /// Calls of ⊤ that ran while no native-born value had reached unknown
    /// code (`sink_this`): once one does (`native_value_escapes`), each is
    /// a foreign call too.
    pub top_plain_calls: Vec<(CallId, bool)>,
    /// The final fixpoint was read as the verdicts read it
    /// (`native_values_unknown_to_verdicts`): no solve runs after it.
    pub verdict_view: bool,
    /// Negative control `extcallee`: a native-born value that reaches
    /// unknown code does not make a call of ⊤ foreign.
    pub ext_callee_sabotage: bool,
    /// Negative control `nbtruthy` (`Model::native_value_apply`).
    pub nb_truthy_sabotage: bool,
    /// Negative control `px_iter_self` (rule PX-ITER-SELF): GetIterator
    /// keeps a Proxy as its own iterator again (`Cons::IterSelf` on a Proxy).
    pub px_iter_self_sabotage: bool,
    /// Negative control `px_native_this` (rule PXNT-ARRAY): an
    /// `Array.prototype` method on a Proxy `this` it reached through a
    /// receiver node (`Cons::NativeThis`) is the escape again.
    pub px_native_this_sabotage: bool,
    /// Negative control `px_key_num` (rule PX-KEY-NUM): a Number-keyed
    /// access passes a Proxy trap any String or Symbol again
    /// (`Model::proxy_key_arg`).
    pub px_key_num_sabotage: bool,
    /// Negative control of rule R-PX-ARM (`PERRY_FACTS_SABOTAGE=px_arm`):
    /// every Proxy operation takes both arms, whatever its trap read holds.
    pub px_arm_sabotage: bool,
    /// Per module: a Worker of the program may run it (`Gen::worker_side`):
    /// it is reachable from a Worker entry module, or some Worker's entry
    /// is not named. A module past the end counts as one (unknown).
    pub worker_side: Vec<bool>,
    /// Explain: builtin function values minted, by the arm that minted them.
    pub bf_mints: FxHashMap<&'static str, u32>,
    /// Per unit (design §17.16 (b)): the global object's program-owned
    /// fields are cells (`global:<key>`), made at the unit boundary. A field
    /// first named later holds ⊤ and sets `global_late`: the unit then
    /// publishes `global:*` unknown, as for a global unmodeled code writes.
    pub global_cells: bool,
    pub global_late: bool,
    /// This unit's own code (not a replayed write of another unit's,
    /// `shared_replay`) put the globals in reach of unmodeled code: the
    /// global object reached ⊤, a computed key of it was written, a global
    /// was named after the boundary. Its `global:*` write says so; a
    /// replayed one is its writer's, published there already.
    pub global_written_own: bool,
    /// DECISIONS 94: arrays published through an element cell
    /// (`arr:<name>`, `Gen::arr_leaves`) and other units' arrays this unit
    /// holds, each with the seed of cell `arr:<name>#named`: a named field
    /// of one holds what that seed holds (⊤ once another unit stored a
    /// named key) and what is stored there escapes (no contract describes
    /// it). `arr_named`: the ones this unit stored a named key into.
    pub cell_arrs: FxHashMap<Tok, NodeId>,
    pub arr_named: crate::pts::FxHashSet<Tok>,
    /// What was stored under a named key into an array, per array (in unit
    /// mode; sunk if the array turns out to be shared, `Gen::arr_leaves`).
    pub arr_named_srcs: FxHashMap<Tok, Vec<NodeId>>,
    /// Targets of a possible [[Prototype]] write (TOP included).
    pub super_relink: crate::pts::FxHashSet<Tok>,
    /// The `JSON.parse` objects of `super_relink` whose [[Prototype]] write
    /// is a `__proto__` store (`solve::store`): the chain is modeled
    /// (`given_prototype`), `derive::json_relink_closed` reads it.
    pub json_relink: crate::pts::FxHashSet<Tok>,
    /// SKINROOT12: (same-key copy site, receiver) pairs whose copy store
    /// may name `__proto__` (`StoreSite::proto_of`).
    pub proto_copy_hit: crate::pts::FxHashSet<(SiteId, Tok)>,
    /// U8: the own computed keys of each object that may be `"__proto__"`
    /// (`Cons::OwnComputedKey`, `Cons::OwnProtoKey`), and the
    /// `Object.assign` copies (target, site) each object is a source of.
    pub own_computed: FxHashMap<Tok, OwnKeys>,
    pub assign_into: FxHashMap<Tok, crate::pts::FxHashSet<(Tok, SiteId)>>,
    /// Rule U8-OWN: the copies that carry each object's own computed keys
    /// to another object (`OwnCopy`): a spread / rest copy
    /// (CopyDataProperties, ECMA-262 7.3.25) makes them own keys of its
    /// target; a `defineProperties` / `Object.create` props object
    /// (20.1.2.3.1) defines each under its key on the defined object, with
    /// the value its descriptor gives. A key arriving at a source walks them
    /// (`Model::own_key_arrive`) as it walks `assign_into`.
    pub own_copy_into: FxHashMap<Tok, crate::pts::FxHashSet<OwnCopy>>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=assignpairs`): a new
    /// `Object.assign` copy (target, site) does not replay the computed own
    /// keys its source already holds (U8 misses them).
    pub assign_pairs_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=protomay`): with
    /// `--allow-computed-proto-writes` a store's key that may be the String
    /// `"__proto__"` without knowing it relinks nothing
    /// (`Model::store_key_names_proto` asks the known strings only).
    pub proto_may_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=assignkey`): a copy's Set of
    /// a key the model does not name on a builtin object makes no property
    /// write record (rule ASSIGN-KEY off: `Model::note_copied_key`).
    pub assign_key_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=sharedcapture`): a store of a
    /// shared closure body stays off the creating frame's binding
    /// (`gen::shared_closures`).
    pub shared_capture_sabotage: bool,
    /// Negative control (`FactsConfig::sabotage` = `work`): the old work
    /// accounting, without the BOUND1 R-WORK charges (`charge_step`).
    pub work_sabotage: bool,
    /// SKINROOT12: a copy's named `__proto__` stores (value node, site) into
    /// a receiver whose copy store has not reached `__proto__` yet.
    pub proto_copy_wait: crate::pts::FxHashMap<(SiteId, Tok), Vec<(NodeId, SiteId)>>,
    /// Another unit's classes this unit gives as a class object's parent:
    /// their constructor runs on a receiver their unit does not see. The
    /// census reports each (`Gen::reports`, `extends <class>`).
    pub relinked_parents: crate::pts::FxHashSet<TmplId>,
    /// Source constructor of a type-specialized instance layout (compiler data).
    pub constructor_origins: FxHashMap<TmplId, TmplId>,
    pub constructor_this_done: crate::pts::FxHashSet<(CallId, TmplId, Tok)>,
    /// Wall-clock budget on generation and solve; when exceeded the pass
    /// stops and the program gets no facts at all (every fact off: the
    /// sound fallback).
    pub budget: Option<(std::time::Instant, std::time::Duration)>,
    /// The work counter at the last budget check (`solve`).
    pub budget_work_at: u64,
    pub aborted: bool,
    /// The replays of attached rules as a worklist (`Model::replay_cons`).
    /// `replaying`: a replay is on the stack; a rule attached meanwhile is
    /// attached at once (so the solve sees it for later tokens) and its
    /// replay on what its node holds now is queued in `replay_q`, drained
    /// by the outermost replay, instead of recursing one Rust frame group
    /// per rule a replay attaches (SKINROOT27: 55k prototype levels of
    /// `Cons::EnumChain` overflowed r8; R12H: a native namespace call whose
    /// stored answer attaches a `Cons::CallThis` that makes the next one).
    pub replaying: bool,
    pub replay_q: Vec<(NodeId, Cons, u32)>,
    /// Past the work bound (`Model::past_work_bound`): a call that would
    /// make a new calling context runs the function's shared instance
    /// (`Model::bind_layout`), so the solve reaches a coarser fixpoint.
    pub widened: bool,
    /// Selected before generation on a fresh fallback solve. A generated
    /// string uses an unrestricted key, including a class's own prototype.
    pub finite_fallback: bool,
    /// Rule FB-RECV (finite fallback only; `PERRY_FACTS_FBRECV=0` turns it
    /// off): a method call binds a builtin method once per (call, callee);
    /// what the method does with each receiver that does not depend on
    /// which method it is runs once per (call, receiver)
    /// (`solve::native_value::FB_RECV`).
    pub fb_recv: bool,
    /// Rule FB-RECV-BIND (finite fallback only; `PERRY_FACTS_FBBIND=0`
    /// turns it off): the receivers a method lookup finds a summarized
    /// function on are inputs of the function's runs, never a part of a
    /// binding. Each joins the function value's one lookup node
    /// (`fb_lookup_this`) once; a method call binds the run once per
    /// (call, function), its `this` term fed by that node
    /// (`Model::fb_bind_run`): Σ (function, receiver) + Σ (call,
    /// function), never calls × functions × receivers.
    pub fb_bind: bool,
    /// Rule FB-ONE-RUN, builtin half (finite fallback only;
    /// `PERRY_FACTS_FBONERUN=0` turns it off): a builtin model whose steps
    /// do not branch on its receiver runs once per (call, native,
    /// receiver class) on a receiver node (`fb_class_recv`) each receiver
    /// token joins, never once per (call, native, receiver).
    pub fb_one_run: bool,
    /// FB-ONE-RUN: the receiver node of each (call, native, receiver
    /// class) run.
    pub fb_class_recv: FxHashMap<(CallId, Tok, u8), NodeId>,
    /// Rule FB-WALK-SITE, step 1 (finite fallback only;
    /// `PERRY_FACTS_FBWALK=0` turns it off): a load, call or lookup walk
    /// node (`Model::shared_act`) and its raise node make their site edges
    /// when they first hold a value (`Cons::WalkLive`); until then the
    /// sites wait here, as a store walk's sources wait for a consumer
    /// (`walk_store_pending`). An empty walk costs no edges.
    pub fb_walk: bool,
    /// FB-WALK-SITE: the site nodes each empty walk node waits to feed.
    pub walk_live_pending: FxHashMap<NodeId, Vec<NodeId>>,
    /// Finite fallback: the longest explicit argument list of a program
    /// call (`Model::finite_call_list`), computed at the first made call.
    pub finite_arity: Option<usize>,
    /// Legacy report field. A fallback fixed point has no second work bound.
    pub widened_stop: bool,
    pub pops: u64,
    /// Calls/`new` of a ⊤ callee: with the interpreter linked, one could be
    /// the Function constructor or `vm` (E14).
    pub top_calls: u64,
    /// Dump only: `index_slots_merge` runs that found a slot to merge.
    pub index_slot_merges: u64,
    /// The receiver token a builtin method summary runs for.
    pub cur_this: Option<Tok>,
    /// Lookups that stopped at a declared prototype member: resumed if that
    /// prototype later becomes HARD or escapes.
    pub stopped: FxHashMap<Tok, Vec<(Tok, Key, ChainAct)>>,
    /// Optional per-constraint-kind profile (PERRY_FACTS_PROFILE).
    pub profile: Option<FxHashMap<&'static str, (u64, std::time::Duration)>>,
    /// With the profile: propagation work by source-node label
    /// (delta × successors, delta × constraints).
    pub label_work: FxHashMap<&'static str, (u64, u64, u64)>,
    /// With the profile: where the solve work went (`WorkProfile`).
    pub prof: Option<Box<WorkProfile>>,
    pub fn_inst: FxHashMap<FnIdx, TmplId>,
    /// Per-unit contracts (design §11.2): the methods of a published class
    /// run on its receiver token (`Model::publish_class`), one per published
    /// class whose chain inside the unit holds the method.
    pub published_this: FxHashMap<FnIdx, Vec<Tok>>,
    /// A published class's receiver token -> its class.
    pub recv_class: FxHashMap<Tok, TmplId>,
    /// Receiver tokens and receiver markers (DECISIONS 59): their prototype
    /// chain (the published classes they stand for), and the method keys a
    /// named load resolves through it instead of the own field.
    pub virt_protos: FxHashMap<Tok, Vec<TmplId>>,
    pub virt_by_class: FxHashMap<TmplId, Vec<Tok>>,
    /// Named-load nodes on those tokens, and their keys per token.
    pub virt_nodes: FxHashMap<(Tok, Atom), NodeId>,
    pub virt_tok_keys: FxHashMap<Tok, Vec<Atom>>,
    /// Keys an instance of a published class may hold as own keys (stored
    /// by the class code), and classes whose instances may hold any key (a
    /// computed store, a hard operation, an escape).
    pub virt_revoked: crate::pts::FxHashSet<(TmplId, Atom)>,
    pub virt_open: crate::pts::FxHashSet<TmplId>,
    /// DECISIONS 231(c): keys the code of this unit stores, with known
    /// values, into an instance or receiver of each published class or a
    /// subclass (`virt_store`), and the node holding those values: the own
    /// field a receiver of the class reads.
    pub virt_stored: FxHashMap<(TmplId, Atom), NodeId>,
    /// Published classes an instance or receiver of which escaped: a store
    /// into ⊤ under a key (any unit's, `top_stored`) may be a store into it.
    pub virt_escaped: crate::pts::FxHashSet<TmplId>,
    /// The keys stored into ⊤ (this unit's stores and the replayed ones);
    /// `None`: under a computed key.
    pub top_stored: crate::pts::FxHashSet<Option<Atom>>,
    /// DECISIONS 231(b): argument markers that stood for receiver markers
    /// only and now stand for another value too: every key may be an own
    /// key of what they denote, as for an opened class (`virt_own`).
    pub virt_tok_open: crate::pts::FxHashSet<Tok>,
    /// The argument markers (no reach) each marker is a member of, for the
    /// receiver classes an argument marker stands for (`virt_member`).
    pub virt_member_of: FxHashMap<Tok, Vec<Tok>>,
    /// Census: keys a subclass of another unit defines, per published
    /// class (`override <k> of <display>`; `*`: any key).
    pub override_keys: FxHashMap<TmplId, Vec<Atom>>,
    /// The callee node of a call of an override-only key on a receiver of
    /// a published class (`Model::override_node`, DECISIONS 97): it holds
    /// one function token per (class, key), the method another unit's
    /// subclass defines under the key.
    pub override_fns: FxHashMap<(TmplId, Atom), NodeId>,
    /// A published class's receiver token -> the instances other units
    /// hold: the one they construct, then each one this unit gives them
    /// through a contract (`Model::give_out`). What a method does to its
    /// receiver happens to each of them.
    pub contract_recv: FxHashMap<Tok, Vec<Tok>>,
    /// What the methods did to a receiver token so far: replayed on an
    /// instance given out later.
    pub recv_log: FxHashMap<Tok, Vec<RecvEffect>>,
    /// A published class -> its receiver token.
    pub contract_recv_of: FxHashMap<TmplId, Tok>,
    /// DECISIONS 125: the call by which other units construct a published
    /// class (`Model::publish_class`): its instance is the class's own
    /// token `Obj(tm, NO_CTX)`, the one its receiver token and the
    /// published receivers (DECISIONS 107) stand for (`Model::site_tok`).
    pub contract_new: crate::pts::FxHashSet<CallId>,
    /// DECISIONS 116: published classes no other unit names (given out
    /// through a contract result or value): their methods run on the
    /// instances given out only.
    pub sealed: crate::pts::FxHashSet<TmplId>,
    /// The `this` nodes of the methods that run on the instances given out
    /// (`Model::escape_this`: a sealed class's methods, DECISIONS 116, and
    /// the methods run on published receivers, DECISIONS 125), which every
    /// later `give_out` reaches.
    pub given_this: FxHashMap<FnIdx, Vec<NodeId>>,
    /// The receiver contracts of other units' methods this unit calls
    /// (`Cons::ContractThis`'s `this`, DECISIONS 57).
    pub this_contracts: Vec<ThisContract>,
    /// The keys a published method stores into its receiver marker
    /// (DECISIONS 57); in `this_open` when a key is computed.
    pub this_stores: FxHashMap<FnIdx, Vec<Atom>>,
    /// The override-only keys a published method calls on its receiver
    /// (DECISIONS 97): only another unit's subclass defines them, so the
    /// readers run the call (`FnContract::this_calls`).
    pub this_calls: FxHashMap<FnIdx, Vec<Atom>>,
    pub this_open: crate::pts::FxHashSet<FnIdx>,
    /// The same for a contract function's parameter (DECISIONS 84): the
    /// keys it stores into the argument, by (function, parameter index).
    pub param_stores: FxHashMap<(FnIdx, u32), Vec<Atom>>,
    pub param_open: crate::pts::FxHashSet<(FnIdx, u32)>,
    /// What a contract function stores under a named key into its argument
    /// or into what that reaches (DECISIONS 118), under any key into what
    /// an argument or its receiver reaches (DECISIONS 149), by (function,
    /// parameter, into its reach, key): the parameters whose arguments are
    /// stored, and whether another value (⊤ to the reader) or primitives
    /// are.
    pub store_flows: FxHashMap<StoreFlowKey, StoreFlow>,
    pub store_out_done: crate::pts::FxHashSet<(NodeId, FnIdx, u32, bool, Option<Atom>, Key, Tok)>,
    /// DECISIONS 149d: per (stored node, function) the node of its values
    /// that are not the function's markers (`Cons::OwnOnly`).
    pub rooted_own: FxHashMap<(NodeId, FnIdx), NodeId>,
    /// Per stored node, its value as this unit's own instances hold it
    /// (`Cons::CallerValue`).
    pub caller_value: FxHashMap<NodeId, NodeId>,
    /// DECISIONS 118, argument markers: the named-key stores into one (each
    /// replayed on every marker that links in later), the `StoreOut`s it is
    /// the source of (function, parameter, reason: a member other than that
    /// parameter's marker escapes), the parameter node it is the marker of,
    /// and the links not replayed yet (the solver loop replays them).
    pub arg_stores: FxHashMap<Tok, Vec<(Key, NodeId, SiteId)>>,
    pub arg_store_done: crate::pts::FxHashSet<(Tok, Key, NodeId)>,
    pub arg_src_watch: FxHashMap<Tok, Vec<(FnIdx, u32, u32)>>,
    /// DECISIONS 152: the markers handed to a closed class's constructor
    /// (marker, constructor token, argument), published per parameter by
    /// the function the marker is of; per argument marker the reasons a
    /// member that is no parameter marker escapes with, as members link in.
    pub handed: crate::pts::FxHashSet<(Tok, Tok, u32)>,
    pub handover_watch: FxHashMap<Tok, Vec<u32>>,
    /// DECISIONS 136: a store flow whose stored value is (what) an argument
    /// marker (reaches): (stored marker, flow, reason) per argument marker
    /// whose members it stands for, replayed as members link in; the
    /// receiver reach marker stored into when the store met it
    /// (DECISIONS 151).
    pub arg_src_flows: FxHashMap<Tok, Vec<(Tok, StoreFlowKey, u32, Option<Tok>)>>,
    /// `arg_src_flows` entries by (argument marker, entry): each once.
    pub arg_src_flow_done: crate::pts::FxHashSet<(Tok, Tok, StoreFlowKey, u32, Option<Tok>)>,
    /// An argument marker's reach marker -> the argument marker.
    pub arg_reach_base: FxHashMap<Tok, Tok>,
    pub arg_marker_node: FxHashMap<Tok, NodeId>,
    /// The function and parameter index of each parameter node: the
    /// function's own and each summary instance's (a method run through an
    /// instance holds its argument marker on the instance's node).
    pub param_at: FxHashMap<NodeId, (FnIdx, u32)>,
    pub marker_links: Vec<(Tok, Tok)>,
    /// Published classes whose constructor is a contract (DECISIONS 57).
    pub ctor_published: crate::pts::FxHashSet<TmplId>,
    /// Foreign classes whose constructor chain may return an object other
    /// than `this` (`ClassContract::ctor_returns`): their `new` is unknown.
    pub foreign_ctor_returns: crate::pts::FxHashSet<TmplId>,
    /// Another unit's templates this unit sees through a contract, with the
    /// facts their defining unit published (design §11.2).
    pub foreign: FxHashMap<TmplId, crate::TemplateFacts>,
    /// Foreign templates this unit stored into (a census report).
    pub foreign_written: crate::pts::FxHashSet<TmplId>,
    /// Existing data fields of other units' literal layouts and class
    /// instances this unit stored into: store effects, not census reports
    /// (decision 17), with the node of each stored value (its kinds are
    /// published, DECISIONS 73).
    pub foreign_stores: crate::pts::FxHashSet<(TmplId, Atom, NodeId)>,
    /// Published functions with a contract (design §11.2): their results
    /// are checked after the solve instead of escaping.
    pub contract_fns: crate::pts::FxHashSet<FnIdx>,
    /// DECISIONS 224: contract functions of this unit published to a known
    /// closed callee (DECISIONS 223, `Gen::closed_arg_functions`). Their
    /// contract asks every unit that runs them to publish what it passes
    /// (`FnContract::callable`), as a published method's does (DECISIONS
    /// 148/165): their parameter markers stand beside that join.
    pub callable_pub: crate::pts::FxHashSet<FnIdx>,
    /// Closed functions (decision 13): per parameter the node holding what
    /// the other units' calls pass (`Gen::closed_params`), instead of ⊤.
    pub closed_params: FxHashMap<FnIdx, Vec<NodeId>>,
    /// DECISIONS 194: the closed functions another unit's code calls (an
    /// argument contract names them): only their parameters carry store
    /// flows across the unit edge.
    pub closed_called_out: crate::pts::FxHashSet<FnIdx>,
    /// Per closed function: which parameters every caller passes a
    /// described value (no unknown one) (decision 17).
    pub closed_described: FxHashMap<FnIdx, Vec<bool>>,
    /// Argument markers (and their reach markers) that stand only for
    /// markers beside their values (`beside_values`, DECISIONS 74, 75).
    /// A marker leaves it when a member that is not beside links in.
    pub beside_markers: crate::pts::FxHashSet<Tok>,
    /// Per beside argument marker: the argument markers it is a member of
    /// that are beside too (they leave with it, DECISIONS 75).
    pub beside_up: FxHashMap<Tok, Vec<Tok>>,
    /// Per beside argument marker: the arithmetic results that took no
    /// object kinds for it (DECISIONS 75); they take them if it leaves.
    pub beside_arith: FxHashMap<Tok, Vec<(NodeId, u16)>>,
    /// Per beside argument marker: the guards (`from`, `dst`) it did not
    /// admit (a marker beside its values is no value, DECISIONS 74); their
    /// edges follow if it leaves (75).
    pub beside_guard: FxHashMap<Tok, Vec<GuardWake>>,
    /// `PERRY_WPF_FILTER_CHECK=1` (diagnostic only, off by default): per
    /// output of a `Cons::FieldTruthy`, its hosts; a token reaching the
    /// output that no host holds at that moment is printed
    /// (`Model::filter_check`).
    pub ft_check: Option<FxHashMap<NodeId, Vec<NodeId>>>,
    pub ft_violations: u32,
    /// Rule G2/G1 (`Cons::FieldTruthy`): per (token, key), the token's
    /// node and its read of `key`, shared by every test of that read.
    pub ft_reads: FxHashMap<(Tok, Key), (NodeId, NodeId)>,
    /// Decision 19: the reason a closed function is published to the
    /// module's other units (`Gen::unit_boundary`). Published that way its
    /// token does not escape: its parameters hold the closed contract's
    /// stand-ins (`escape_fn_params`). Any other escape is a real one
    /// (unknown code may call it): ⊤ parameters.
    pub closed_pub_reason: Option<u32>,
    /// The reason of a publication to another unit (`unit_boundary`): a
    /// published method's receiver is its contract's then (DECISIONS 85).
    pub pub_reason: Option<u32>,
    /// The reason thrown values reach interpreted code (`compute_in`), and
    /// what the seed of cell `thrown` holds: the values the other units
    /// threw (DECISIONS 174), as their contracts name them. Another unit's
    /// value thrown there escaped in its thrower's solve (`escape`).
    pub thrown_reason: Option<u32>,
    pub thrown_in: crate::pts::FxHashSet<Tok>,
    /// The function contracts the census broke (`fn:<name>`): published as
    /// escapes, not contracts.
    pub broken_fns: crate::pts::FxHashSet<String>,
    /// The stand-in function of each `this_contracts` entry: a receiver
    /// its contract does not admit is a use beyond it (DECISIONS 85).
    pub this_contract_fns: Vec<Tok>,
    /// DECISIONS 107: (`this_contracts` index, receiver) for every receiver
    /// this unit runs another unit's method on.
    pub this_admitted: Vec<(u32, Tok)>,
    /// DECISIONS 107: a published method's receivers as the units running
    /// it published them (`Gen::published_receivers`).
    pub this_args: FxHashMap<FnIdx, NodeId>,
    /// DECISIONS 165: the published methods no unit runs
    /// (`Gen::published_args`): per parameter, its marker stands for no
    /// value of another unit.
    pub method_described: FxHashMap<FnIdx, Vec<bool>>,
    /// DECISIONS 148: a published method some unit runs: per parameter the
    /// node holding what the running units pass (`Gen::published_args`),
    /// `NO_NODE` where some call passes an undescribed value.
    pub method_params: FxHashMap<FnIdx, Vec<NodeId>>,
    /// DECISIONS 165: the functions a call bound (`bind_args`), in any
    /// context.
    pub called: crate::pts::FxHashSet<FnIdx>,
    /// DECISIONS 210: the stand-ins of other units' contract functions, each
    /// with the node holding the stand-in instance of its owner's `new <f>`
    /// layout and that layout's template, `None` until the owner publishes
    /// it. A `new` of one constructs that layout (`construct`), never a
    /// template of this unit; the construction is published (`constructed`,
    /// `ProgramFacts::ctor_runs_out`).
    pub foreign_ctor: FxHashMap<FnIdx, Option<(NodeId, TmplId)>>,
    pub constructed: crate::pts::FxHashSet<FnIdx>,
    /// DECISIONS 210: this unit's constructions of its own contract
    /// functions for the units that construct them (`Gen::published_ctors`):
    /// function and result node. The instance's layout is published to them
    /// (`Gen::contract_check`, `fn_inst_published`).
    pub own_ctor_runs: Vec<(FnIdx, NodeId)>,
    pub fn_inst_published: crate::pts::FxHashSet<TmplId>,
    /// DECISIONS 210: stand-ins of other units' functions this unit used as
    /// objects beyond their contract (a store into one, its `prototype`
    /// read while its owner published no layout): census reports.
    pub fn_touched: crate::pts::FxHashSet<Tok>,
    /// DECISIONS 210: this unit's contract functions published to other
    /// units (`Model::escape_props`): every own property but `prototype`
    /// left with the function (unknown code reads and writes them); the
    /// reason it left.
    pub props_escaped: FxHashMap<Tok, u32>,
    /// DECISIONS 241: what this unit's code stored on a function token's
    /// own property (`store_into`), apart from what its fields hold from
    /// the join (`fn_joined`): the unit publishes these
    /// (`ProgramFacts::fn_stores_out`). Not `prototype` (DECISIONS 210(1)).
    pub fn_stored: FxHashMap<(Tok, Atom), NodeId>,
    pub fn_stored_any: FxHashMap<Tok, NodeId>,
    /// DECISIONS 241: per function (this unit's or a stand-in), the values
    /// every unit stored on its own properties (`Published::fn_stores`),
    /// each a node holding their stand-ins: each token of the function
    /// reads them under its key (`field`), its computed key (`field_any`)
    /// and every key (`all_fields`).
    pub fn_joined: FxHashMap<FnIdx, FnJoined>,
    /// DECISIONS 241: function tokens that reached unknown code (not a
    /// publication to another unit, `UNDESCRIBED`): any key of theirs may
    /// hold anything, published as an unknown computed-key store.
    pub fn_props_top: crate::pts::FxHashSet<Tok>,
    /// DECISIONS 210/211: the functions unknown code constructs
    /// (`Model::construct_unknown`), once each.
    pub unknown_new: crate::pts::FxHashSet<FnIdx>,
    /// DECISIONS 210: the `new` calls of other units' functions: no call
    /// of the function (`called`; their arguments go by `ctor_runs_out`).
    pub ctor_calls: crate::pts::FxHashSet<CallId>,
    /// The reason a published literal's field function escapes
    /// (`Gen::note_field_fns`): a contract publication, as `pub_reason`.
    pub field_fn_reason: Option<u32>,
    /// DECISIONS 165: the stand-in methods of other units' classes with no
    /// function contract (`Gen::stub_fn`): named as the method.
    pub stub_methods: crate::pts::FxHashSet<FnIdx>,
    pub closed_pub: crate::pts::FxHashSet<Tok>,
    pub contract_rets: Vec<(FnIdx, NodeId)>,
    /// The calls through a contract function's parameter marker
    /// (function, parameter, method key, call): `p(..)` (no key, DECISIONS
    /// 140) or `p.k(..)` (DECISIONS 144). Their arguments go to the
    /// caller's unit, described as the result is. DECISIONS 236: with a
    /// path (parameter `u32::MAX`, path `Some(f)`), `this.f.k(..)` through
    /// the receiver marker's keyed reach: each unit holding a receiver runs
    /// it on what its object holds under `f`.
    pub marker_calls: Vec<(FnIdx, u32, Option<Atom>, Option<Atom>, CallId)>,
    /// A contract function's parameter markers: one object token per
    /// parameter standing for everything the caller passes (anything read
    /// from it is the marker again), and what the callee did with it
    /// (`MARK_*`).
    pub param_marker: FxHashMap<Tok, (FnIdx, u32)>,
    pub marker_of: FxHashMap<(FnIdx, u32), Tok>,
    pub marker_use: FxHashMap<Tok, u8>,
    /// The markers of what a parameter or argument reaches (not the
    /// argument itself).
    pub reach_marker: crate::pts::FxHashSet<Tok>,
    /// A parameter marker's reach marker.
    pub marker_reach: FxHashMap<Tok, Tok>,
    /// A parameter marker's reach markers by the named key it was read
    /// under (`p.k`, design §18.4): what the argument reaches through `k`.
    /// The reach marker above stands for what a computed key reaches.
    pub keyed_reach: FxHashMap<Tok, Vec<(Atom, Tok)>>,
    /// An argument marker's keyed reach marker -> (the argument marker, key).
    pub keyed_parent: FxHashMap<Tok, (Tok, Atom)>,
    /// DECISIONS 158: a parameter's keyed reach marker, and each step below
    /// it -> (the marker it was read from, the key; `None`: a computed
    /// key). A path marker stands for the values at its path in the
    /// argument (the shape's path), not for everything read from them.
    pub path_parent: FxHashMap<Tok, (Tok, Option<Atom>)>,
    /// A path marker's step under a key: a marker of its own, or the
    /// earlier marker on its path read under the same key (the fold).
    pub path_step: FxHashMap<(Tok, Option<Atom>), Tok>,
    /// The steps made below each path marker (not the folds).
    pub path_steps: FxHashMap<Tok, Vec<Tok>>,
    /// The keys a fold repeats at a path marker: the path goes on through
    /// them any number of times there.
    pub path_loops: FxHashMap<Tok, Vec<Option<Atom>>>,
    /// A parameter marker's uses under a named key that reach it through
    /// argument markers, settled after the solve (`settle_keyed_uses`):
    /// the contract publishes them.
    pub keyed_uses: FxHashMap<Tok, Vec<(Atom, u8)>>,
    /// DECISIONS 242 (contract half): the miss sites (`note_chain_miss`)
    /// met on a marker token during the solve, and, settled after it over
    /// `marker_members` (`settle_marker_ops`), per parameter marker: the
    /// contract publishes them (`reach_keys`), the caller runs them on its
    /// argument (`Cons::Miss`).
    pub marker_reads: FxHashMap<Tok, Vec<Key>>,
    pub param_reads: FxHashMap<Tok, Vec<Key>>,
    /// DECISIONS 242 (contract half): the defineProperty calls (key, `None`
    /// computed; data) met on a marker token, and per parameter marker
    /// after the solve (`settle_marker_ops`): `FnContract::param_defines`.
    pub marker_defines: FxHashMap<Tok, Vec<(Option<Atom>, bool)>>,
    pub param_defines: FxHashMap<Tok, Vec<(Option<Atom>, bool)>>,
    /// An argument marker: the uses some named key of it had, its own
    /// (its keyed reach markers') and its containers' (`keyed_use`). During
    /// the solve a keyed use matters to the markers it stands for only as
    /// these bits; the keys themselves are settled after it.
    pub keyed_any: FxHashMap<Tok, u8>,
    /// Markers that read as ⊤ (DECISIONS 42), a bit per token: the
    /// contract records the escape, so the consumer sinks the argument and
    /// reads nothing else of it; the marker says no more than the ⊤ beside
    /// it.
    pub marker_top: Vec<u64>,
    /// DECISIONS 44: a parameter node's argument marker. The markers its
    /// arguments carry arrive as this one token, which stands for each of
    /// them: they take its uses, and the readers after the solve read it as
    /// them (`marker_members`). One body shared by many callers then holds
    /// one marker per parameter, not every caller's.
    pub arg_marker_of: FxHashMap<NodeId, Tok>,
    /// An argument marker -> the markers it stands for.
    pub arg_members: FxHashMap<Tok, Vec<Tok>>,
    /// The parameter markers each argument marker stands for, settled
    /// over the member graph as the readers ask (`marker_members`); the
    /// graph only grows while solving, so a solve starts it over.
    pub members_settled: std::cell::RefCell<FxHashMap<Tok, std::rc::Rc<[Tok]>>>,
    /// DECISIONS 193: per argument marker, the readers it stands for: each
    /// non-argument marker below it (`None`), or what one reaches under a
    /// key (an argument marker's keyed reach below it, DECISIONS 121); kept
    /// once each (`arg_reader_seen`). The argument markers a marker is a
    /// member of (`arg_parents`; a keyed reach's base by key:
    /// `arg_keyed_parents`) take the readers it gains.
    pub arg_readers: FxHashMap<Tok, Vec<(Tok, Option<Atom>)>>,
    pub arg_reader_seen: crate::pts::FxHashSet<(Tok, Tok, Option<Atom>)>,
    pub arg_parents: FxHashMap<Tok, Vec<Tok>>,
    pub arg_keyed_parents: FxHashMap<Tok, Vec<(Atom, Tok)>>,
    pub arg_linked: crate::pts::FxHashSet<(Tok, Tok)>,
    /// Argument markers, a bit per token.
    pub arg_bits: Vec<u64>,
    /// DECISIONS 44 (b): per token of an argument marker's family (the
    /// marker, its reach marker, its keyed reach markers) the marker and
    /// its home, the instance whose relative parameter holds it (+ 1; 0:
    /// none, the family is never substituted).
    pub fam: Vec<(Tok, u32)>,
    /// The `this` node of each instance method / accessor of a class: the
    /// binding its entry guard tests (design §11.4).
    pub this_class: FxHashMap<NodeId, TmplId>,
    /// Birth keys / definite keys of `new f()` instances, from the
    /// construction-phase analysis of `f`'s body.
    pub fn_birth: FxHashMap<FnIdx, (Vec<Atom>, Vec<Atom>)>,
    /// Diagnostics (`PERRY_FACTS_EXPLAIN=1`): where ⊤ first entered each
    /// node: (source node or `NO_NODE`, reason id). Never read by facts.
    pub explain: bool,
    pub top_pred: FxHashMap<NodeId, (NodeId, u32)>,
    pub cur_src: NodeId,
    pub cur_why: u32,
    /// `PERRY_FACTS_STOP_ON_TOP` (`topstop`): `None` when off.
    pub stop_top: Option<Box<crate::topstop::StopTop>>,
    pub top_vals: FxHashMap<String, NodeId>,
    /// The function whose body generation is walking (`NO_FN` outside).
    pub cur_fn: FnIdx,
    /// Owner of each node: the function whose body made it (`Gen::tmp`,
    /// `Gen::tok_node`, `Gen::local`), `NO_FN` for every other node.
    pub node_fn: NodeVec<FnIdx>,
    /// (node, function): a function references a node another function
    /// owns (a local, a parameter, or the enclosing `this` of an arrow).
    pub captures: crate::pts::FxHashSet<(NodeId, FnIdx)>,
    pub sum: crate::summary::SumState,
    /// DECISIONS 225: the function bodies that can run, when the analysis
    /// gates bodies on it (`None`: every body runs).
    pub act: Option<Act>,
    /// What the solve observed of the runtime families (`family_reach`).
    pub(crate) family_reach: crate::family_reach::State,
}

/// DECISIONS 225: which function bodies can run. A body is active once its
/// module runs it, a transfer of an active body solves to it, or it escapes
/// (unknown code may call anything escaped, DECISIONS 150). The set only
/// grows; generation walks a body once it is active (`Gen::walk_activated`).
#[derive(Default, Clone, Debug)]
pub struct Act {
    /// The active functions, by their stable identity (`Model::act_key`).
    pub on: crate::pts::FxHashSet<(u32, u32, String)>,
    /// Activated since generation last walked.
    pub queue: Vec<FnIdx>,
    /// A supplied classification (or the final set after solving).
    /// With inert delivery the supplied set can still grow.
    pub fixed: bool,
    /// The bodies the analysis after the activation pass walked (by
    /// `Model::act_key`): what can run, module bodies and static
    /// initializers included (`ProgramFacts::body_reach`).
    pub walked: crate::pts::FxHashSet<(u32, u32, String)>,
    /// Every function the activation pass generated (by `Model::act_key`).
    /// A body outside it is one a later pass minted: it is walked (sound),
    /// the pass never asked whether it can run.
    pub seen: crate::pts::FxHashSet<(u32, u32, String)>,
    /// The negative control (`PERRY_FACTS_SABOTAGE=activation:<path>[+<path>..]`):
    /// the named activation paths left out, so a refusal fixture reached
    /// only through them proves wrongly (two paths that both carry one
    /// transfer, such as a call into a summarized callee and its instance,
    /// are left out together).
    pub sabotage: Option<String>,
    /// D2 (owner 11-24, PROF C1 A): the final solve decides the set. Every
    /// body is generated (and summarized) whole-program; a body outside
    /// the set is inert: its nodes deliver nothing and the rules it attached
    /// to nodes it does not own are kept aside (`Act::foreign`) until it
    /// activates (`Model::wake_activated`).
    pub inert: bool,
    /// By `FnIdx`, inert mode: `FN_LIVE` (not met at a deferral point, or
    /// met already active), `FN_INERT`, `FN_ACTIVE`.
    pub state: Vec<u8>,
    /// By `FnIdx`, inert mode: the nodes a function not yet active owns
    /// (`Model::set_owner`), re-delivered when it activates.
    pub fn_nodes: Vec<Vec<NodeId>>,
    /// What an inert body attached in generation to nodes it does not own,
    /// unapplied; detached once the summaries are built
    /// (`Model::detach_foreign`), re-attached when the body activates.
    pub foreign: FxHashMap<FnIdx, Vec<Foreign>>,
    /// The foreign edges no live rule made as well (an equal edge a live
    /// rule adds is that rule's: it stays).
    pub foreign_edges: crate::pts::FxHashSet<(NodeId, NodeId)>,
    /// Activated inert functions waiting for re-delivery (the solve's fill
    /// step).
    pub woken: Vec<FnIdx>,
    /// The bodies generation walked (inert mode; `walked` is derived).
    pub walked_fns: Vec<FnIdx>,
    /// The fixed set's invariant broken: transfers of the analysis after
    /// the activation pass that solved to a body the pass classified and
    /// left inactive (`Model::activate`). Must be 0; any makes the body
    /// reach incomplete (every body may run) and the solve claim nothing.
    pub missed: usize,
}

/// `Act::state` values.
pub const FN_LIVE: u8 = 0;
pub const FN_INERT: u8 = 1;
pub const FN_ACTIVE: u8 = 2;

/// A rule an inert body attached to a node it does not own (`Act::foreign`).
#[derive(Clone, Copy, Debug)]
pub enum Foreign {
    /// The edge holder -> dst.
    Edge(NodeId, NodeId),
    /// The holder's constraint at its index; `true` once detached (the
    /// index holds `Cons::Detached`).
    Cons(NodeId, u32, Cons, bool),
    /// A generation side effect of the body (`Model::effect_in`).
    Effect(Effect),
}

/// D2 (owner 11-24, PROF C1 A): what generating a body does beyond the
/// rules it attaches. In an inert body it waits for the body's activation
/// (`Act::foreign`, applied by `Model::wake_activated`): a body that never
/// runs never does it.
#[derive(Clone, Copy, Debug)]
pub enum Effect {
    /// The body's code activates the function (a module's static import of
    /// a dynamic-only module, a dynamic import's target, its owned async
    /// body, a computed accessor with its class).
    Activate(FnIdx, &'static str),
}

/// The accessors of one holder under one key (or every key, `Key::Any`),
/// as shared nodes: a lookup from receiver `o` adds `o` to `gt` (getters'
/// `this`) and reads `ar` (getter results), or adds `o` to `st` (setters'
/// `this`) and feeds `sp` (setters' parameter). The accessors' own nodes
/// hang off these, so a new accessor connects once instead of replaying
/// every lookup, and a lookup costs O(1) instead of O(accessors).
#[derive(Clone, Debug)]
pub struct AccGroup {
    /// Results every receiver's read gets (an accessor whose function value
    /// is unknown returns ⊤ whatever its receiver): it feeds each
    /// sub-group's result.
    pub ar: NodeId,
    /// What the group's getters throw: it reaches the region of every
    /// read or call that runs them (`group_hit`); [[Get]] runs only the
    /// getter (ECMA-262 10.1.8.1).
    pub rg: NodeId,
    /// What the group's setters throw: it reaches the region of every
    /// store that runs them; [[Set]] runs only the setter (10.1.9.2).
    pub rs: NodeId,
    pub has_setter: bool,
    /// Store sources waiting for a first setter, with the sub-group key of
    /// the store's receiver.
    pub pending: Vec<(u32, NodeId)>,
    /// Rule R-ACC-RECV: the group's sub-groups by receiver layout
    /// (`recv_lay` of the hit's origin), and their keys in creation order.
    pub subs: FxHashMap<u32, AccSub>,
    pub lays: Vec<u32>,
    /// The getter and the setter values every sub-group's calls are bound
    /// to.
    pub getters: Vec<Tok>,
    pub setters: Vec<Tok>,
    /// An Any group: the keys of the named groups linked under it
    /// (`group_link`), in link order. Each of its sub-groups runs the
    /// same layout's sub-group of each of them, and of no other group.
    pub linked: Vec<Atom>,
}

/// Rule R-ACC-RECV: one receiver layout of an accessor group. A [[Get]]
/// that finds an accessor runs `Call(getter, Receiver)` (ECMA-262 10.1.8.1
/// step 7): `getc` is that call for the receivers of this layout, with
/// `gt` as its `this` operand and `ar` as its result. A [[Set]] runs
/// `Call(setter, Receiver, « V »)` (10.1.9.2 step 7): `setc`, with `st` as
/// its `this` operand and `sp` as its one argument. Each call is bound to
/// each getter or setter of the group as any call is (`call_tok`).
#[derive(Clone, Copy, Debug)]
pub struct AccSub {
    pub gt: NodeId,
    pub ar: NodeId,
    pub getc: CallId,
    pub st: NodeId,
    pub sp: NodeId,
    pub setc: CallId,
}

pub const NO_NODE: NodeId = u32::MAX;

/// The step from a JSON position class to its child (`solve::json_pos`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JsonStep {
    Root,
    Named(Atom),
    /// The children under a key no read names, by their parent.
    Any(JsonParent),
    Elem,
}

/// R-JSON-WILD-PARENT: the parent of a wildcard child class, by the last
/// step of the parent's own path: a name the program reads, the root of
/// the parse, or anything else (a parent that is itself a wildcard child
/// or an array element).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JsonParent {
    Named(Atom),
    Root,
    Other,
}

/// A JSON position class: the root object token of its parse, the last
/// step of its path (`Root` at the root) and the class's object and array
/// tokens.
#[derive(Clone, Copy, Debug)]
pub struct JsonPos {
    pub root: Tok,
    pub step: JsonStep,
    pub obj: Tok,
    pub arr: Tok,
}
pub const NO_FN: FnIdx = u32::MAX;
/// The run of a function with one body for every call (`Node::frame`);
/// instance runs count from 1 below it.
pub const FN_RUN: u32 = 1 << 31;

/// Marks a `super` walk's start in `Model::walk_nodes` keys (it begins with
/// a stop check at the start prototype, unlike a receiver's own walk).
pub const SUPER_BIT: Tok = 1 << 31;

#[path = "model/key_shape.rs"]
mod key_shape;
#[path = "model/operations.rs"]
mod operations;
pub use key_shape::KeyShape;
pub(crate) use key_shape::{INSPECT_CUSTOM_SF, SF_PREFIX, SY_PREFIX, SYM_ANY};
pub(crate) use operations::why_act;

/// A property key as one whitespace-free token for the dump and the
/// relations (`scripts/wpfacts_recompute.py` `unesc` is the inverse):
/// `\\` `\*` `\s` `\n` `\r` `\t`, other whitespace or control characters as
/// `\u{hex}`, and the empty key as `\e`.
pub fn esc_key(s: &str) -> String {
    if s.is_empty() {
        return "\\e".to_string();
    }
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            // `*` alone is the any-key token; a key holding `*` is escaped
            // so a property literally named `*` stays a named key.
            '*' => o.push_str("\\*"),
            ' ' => o.push_str("\\s"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if c.is_whitespace() || c.is_control() => {
                o.push_str(&format!("\\u{{{:x}}}", c as u32))
            }
            c => o.push(c),
        }
    }
    o
}

/// A contract parameter's marker was read through (the caller's getters
/// may run), touched by a builtin protocol (ToPrimitive, iteration …: the
/// caller's methods may run), or used beyond that (stored into, opened,
/// called, a method called on it, escaped: the argument escapes).
pub const MARK_READ: u8 = 1;

#[inline]
pub(crate) fn marker_top_bit(bits: &[u64], t: Tok) -> bool {
    bits.get((t >> 6) as usize)
        .is_some_and(|w| w >> (t & 63) & 1 != 0)
}
pub const MARK_TOUCH: u8 = 2;
pub const MARK_ESCAPE: u8 = 4;
/// A touch by a protocol whose keys ECMA-262 fixes (`Protocol::keys`):
/// the reader runs that protocol on its value, not `Protocol::Any`
/// (`MARK_TOUCH`: a touch whose keys are any, `Any` and JSON).
pub const MARK_TOUCH_PRIMITIVE: u8 = 8;
pub const MARK_TOUCH_ITERATE: u8 = 16;
pub const MARK_TOUCH_ITER_NEXT: u8 = 32;
pub const MARK_TOUCH_ITER_RESULT: u8 = 64;
pub const MARK_TOUCH_HAS_INSTANCE: u8 = 128;
/// Every touch bit.
pub const MARK_TOUCHES: u8 = MARK_TOUCH
    | MARK_TOUCH_PRIMITIVE
    | MARK_TOUCH_ITERATE
    | MARK_TOUCH_ITER_NEXT
    | MARK_TOUCH_ITER_RESULT
    | MARK_TOUCH_HAS_INSTANCE;

mod token_values;

impl Model {
    /// A Worker of the program may run module `mi` (`worker_side`).
    pub(crate) fn worker_side_module(&self, mi: u32) -> bool {
        self.worker_side.get(mi as usize).copied().unwrap_or(true)
    }

    pub(crate) fn charge_work(&self, amount: u64) {
        self.work.set(self.work.get() + amount);
    }

    /// BOUND1 R-WORK (I4): a step the solver takes besides a pop or a
    /// delivery (an edge probe, a node birth, a rule's dedup probe or scan) is
    /// work too. `PERRY_FACTS_SABOTAGE=work` leaves these uncharged (the
    /// old accounting).
    #[inline]
    pub(crate) fn charge_step(&self, amount: u64) {
        if !self.work_sabotage {
            self.charge_work(amount);
        }
    }

    /// The solve's work: the counted work, and the probes of the rules'
    /// "done" sets (`ProbeSet`). The bound, the profile and the stats read
    /// this.
    #[inline]
    pub(crate) fn work_total(&self) -> u64 {
        let w = self.work.get();
        if self.work_sabotage {
            return w;
        }
        w + self.bind_done.probes() + self.spread_done.probes() + self.ta_store_done.probes()
    }

    /// `visits.insert` of one chain-walk registration (one probe of work).
    pub(crate) fn visit_insert(&mut self, t: Tok, v: (Tok, Key, ChainAct)) -> bool {
        self.charge_step(1);
        let new = self.visits.entry(t).or_default().insert(v);
        let (origin, key, act) = v;
        if new && !matches!(act, ChainAct::Lookup { .. }) {
            match key {
                Key::Any(_) => self.visits_any.push((t, origin, key, act)),
                Key::Named(a) => self
                    .visits_named
                    .entry(a)
                    .or_default()
                    .push((t, origin, act)),
            }
        }
        new
    }

    /// The program observes the identity of what `n` holds.
    /// Recorded only with value records on, so the model without the
    /// lever is unchanged.
    pub(crate) fn identity(&mut self, n: NodeId, route: IdentityRoute) {
        if self.value_records && n != NO_NODE {
            self.cons(n, Cons::Identity { route });
        }
    }
}

impl FuncInfo {
    /// Its `arguments` object, if it has one, is a fresh object of each
    /// call that holds only that call's arguments (10.2.11
    /// FunctionDeclarationInstantiation step 22), so a run of the body
    /// births its own (as for a rest array): the unmapped object of strict
    /// code without a rest parameter. A mapped object's indices alias the
    /// parameters (10.4.4.7), and a rest parameter beside it is a second
    /// per-call array; such a body stays one shared body.
    pub fn arguments_per_run(&self) -> bool {
        // (The HIR lowers `arguments` as the rest local when the function
        // has no rest parameter of its own.)
        !self.has_arguments
            || matches!(self.arguments, Some((n, true)) if self.rest.is_none_or(|r| r == n))
    }

    /// The step closure of a transformed generator (`gen_proto`).
    pub fn gen_step(&self) -> bool {
        self.gen_proto.is_some()
    }
}

/// Negative controls (`FactsConfig::sabotage`): what `Model::rest_was_sent`
/// takes for granted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyEdgeSabotage {
    #[default]
    None,
    /// `copyedge-foreign`: an edge an inert body set aside counts as
    /// registered.
    Foreign,
    /// `copyedge-late`: a member that arrived after the pop took its delta
    /// counts as sent.
    Late,
    /// `copyedge-woken`: a node of a body activated since the last
    /// `Model::wake_activated` is popped before its edges are registered.
    Woken,
    /// `submemo-dropped`: a target that left a member out earlier counts as
    /// holding what it was sent (rule SUBSET-EDGE, `Model::subset_learn`).
    Dropped,
    /// `submemo-size`: a delivery with as many members as the source's set
    /// counts as that set (rule SUBSET-EDGE).
    Size,
}

/// The source of a gate copy (`Model::gate_src`).
#[derive(Clone, Copy, Debug)]
pub struct GateSrc {
    /// The node the copy reads.
    pub from: NodeId,
    /// The arm's `live` node that opens the gate (`Gen::live_gate`); none if
    /// the tested value itself does (`Gen::presence_read`).
    pub live: Option<NodeId>,
}

/// The order nodes leave the worklist (test-only; FIFO by default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WlOrder {
    #[default]
    Fifo,
    Lifo,
    /// A pseudo-random pick per pop, deterministic for a seed.
    Shuffle(u64),
}

impl WlOrder {
    /// `PERRY_FACTS_TEST_ORDER=fifo|lifo|shuffle:<seed>` (unit tests only):
    /// every solve of the test binary runs in that order.
    #[cfg(test)]
    pub fn test_override() -> Option<WlOrder> {
        static ORDER: std::sync::OnceLock<Option<WlOrder>> = std::sync::OnceLock::new();
        *ORDER.get_or_init(
            || match std::env::var("PERRY_FACTS_TEST_ORDER").as_deref() {
                Ok("fifo") => Some(WlOrder::Fifo),
                Ok("lifo") => Some(WlOrder::Lifo),
                Ok(s) if s.starts_with("shuffle:") => {
                    Some(WlOrder::Shuffle(s[8..].parse::<u64>().unwrap_or(1).max(1)))
                }
                _ => None,
            },
        )
    }
    /// `PERRY_FACTS_ORDER=fifo|lifo|shuffle:<seed>`, read once; unset or
    /// anything else is FIFO.
    pub fn from_env() -> WlOrder {
        static ORDER: std::sync::OnceLock<WlOrder> = std::sync::OnceLock::new();
        *ORDER.get_or_init(|| match std::env::var("PERRY_FACTS_ORDER").as_deref() {
            Ok("lifo") => WlOrder::Lifo,
            Ok(s) if s.starts_with("shuffle:") => {
                WlOrder::Shuffle(s[8..].parse::<u64>().unwrap_or(1).max(1))
            }
            _ => WlOrder::Fifo,
        })
    }
}
