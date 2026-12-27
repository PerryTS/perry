//! Complex constraints (`Cons`), attached to the node whose new tokens trigger them.

use super::*;

/// What an own-property test's gate node (`Cons::OwnGate`) holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OwnGateAt {
    /// The callee `H` of `H.call(o, k)` or the member `o.hasOwnProperty`:
    /// `Object.prototype.hasOwnProperty` / `propertyIsEnumerable` pass (and
    /// gate on their own `call` field: a written one runs instead of
    /// `Function.prototype.call`); any other token opens.
    OwnFn,
    /// A program function whose body derives the own-test predicate.
    Helper,
    /// Propagate a predicate refutation marker, never a program value.
    Refuted,
    /// The `Object` constructor of `Object.hasOwn(o, k)`: it gates on its
    /// `hasOwn` field (the program may replace the static); any other token
    /// opens.
    ObjectCtor,
    /// A value that holds no token unless the test ran other code (the
    /// test's result, a written `call` or `hasOwn` field): any token opens.
    Value,
}

/// Rule PXCLASS: what an operation does to a Proxy operand of its node
/// (`Cons::proxy_operand`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyOperand {
    /// No internal method of the Proxy runs: the ordinary rule decides.
    Value,
    /// An internal method of the Proxy runs: a trap or the forward to its
    /// target (`Model::proxy_apply`'s PX model of the rule; PXESC where none
    /// is built yet).
    Trap,
    /// The Proxy reaches code the solve does not see: it escapes.
    Contract,
}

/// Where a program observes the identity of what a node holds
/// (`Cons::Identity`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdentityRoute {
    /// `===` / `!==` between two values neither of which is a primitive
    /// literal (a comparison with one is a presence test).
    StrictEq,
    /// `==` / `!=`: object against object is identity.
    LooseEq,
    /// A `switch` discriminant and its case expressions (`===`).
    Switch,
    /// `Object.is`.
    ObjectIs,
    /// `Object.prototype.isPrototypeOf`: the receiver against each object on
    /// the argument's chain.
    IsPrototypeOf,
    /// A Map/Set/WeakMap/WeakSet key (SameValueZero, or identity).
    Collection,
    /// `structuredClone` keeps the sharing of what it copies.
    Clone,
    /// A realm declaration's `identity(slot)`.
    Native,
    /// `JSON.stringify` with a replacer that is no literal `null`,
    /// `undefined` or array: the replacer receives every value serialized,
    /// unseen by the model.
    JsonReplacer,
}

impl IdentityRoute {
    pub fn name(self) -> &'static str {
        match self {
            IdentityRoute::StrictEq => "===",
            IdentityRoute::LooseEq => "==",
            IdentityRoute::Switch => "switch",
            IdentityRoute::ObjectIs => "Object.is",
            IdentityRoute::IsPrototypeOf => "isPrototypeOf",
            IdentityRoute::Collection => "collection-key",
            IdentityRoute::Clone => "structuredClone",
            IdentityRoute::Native => "native",
            IdentityRoute::JsonReplacer => "JSON replacer",
        }
    }
}

/// The keys a loop body run per key visits (FVA 4.3b, `Cons::ForInBody`).
/// A run per key exists exactly where the rule that lists the keys gives
/// String constants; any other value runs the body with every key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyList {
    /// `for (k in o)`: the enumerable String keys of `o` and its chain
    /// (ECMA-262 14.7.5.9 EnumerateObjectProperties; `Model::enum_keys`).
    ForIn,
    /// `for (const k of Object.keys(o))`: the own enumerable String keys
    /// (20.1.2.18, 7.3.23; rule EK, `Model::own_keys_of`).
    OwnKeys,
    /// `for (const k of Object.getOwnPropertyNames(o))`: the own String keys
    /// (20.1.2.10, 10.1.11.1; rule PK, `Model::proto_names`).
    OwnNames,
}

/// Rule PXINV: the internal methods `Cons::Meta` runs (ECMA-262 10.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MetaOp {
    /// [[IsExtensible]] (10.5.3).
    IsExtensible,
    /// [[GetPrototypeOf]] (10.5.1), its result compared, not kept.
    ProtoOf,
    /// [[OwnPropertyKeys]] (10.5.11), its list compared, not kept.
    OwnKeys,
    /// [[GetOwnProperty]] (10.5.5), its result kept as `Cons::OwnDescriptor`
    /// keeps it. For a reader whose reads of an ordinary object are stated
    /// as [[Get]]s of their own.
    Descriptor {
        key: Option<Key>,
        fields: [NodeId; 3],
    },
}

/// FORIN-SAMEKEY: `D[k] = S[k]` in `for (k in S)` (`k` and `S` never
/// written): the read `S[k]`'s key shape and whether it is the enumerable
/// read (FORIN-SAMEKEY-ENUM: always, unless switched off).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SameKey {
    /// For a path subject, the node carrying it once F-A loses stability.
    pub path_gate: Option<NodeId>,
    pub shape: KeyShapeId,
    pub enumerable: bool,
}

/// FORIN-SAMEKEY on a subject token or a link of its chain: the for-in
/// key node (`idx`, the read's key), the read (`key`) and the subject token
/// whose chain the link is (`origin`; `None` on the subject itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SameCopy {
    pub idx: NodeId,
    pub key: SameKey,
    pub origin: Option<Tok>,
}

/// The literal of `Cons::PrimEqual`: `undefined`, `null`, `true`, `false`,
/// a String literal (its constant atom) or a well-known Symbol (its
/// identity atom `@@__perry_wk_<name>`, the atom `Node::syms` holds for
/// that Symbol: ECMA-262 6.1.5.1, one value shared by all realms).
/// An optional node, token or atom in four bytes (no id is `u32::MAX`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Opt32(u32);

impl Opt32 {
    pub fn get(self) -> Option<u32> {
        (self.0 != u32::MAX).then_some(self.0)
    }
}

impl From<Option<u32>> for Opt32 {
    fn from(v: Option<u32>) -> Self {
        debug_assert!(v != Some(u32::MAX));
        Opt32(v.unwrap_or(u32::MAX))
    }
}

impl std::fmt::Debug for Opt32 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.get().fmt(f)
    }
}

/// The shape and `enumerable` of a `SameKey` in three bytes, or that there
/// is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CopyShape([u8; 3]);

impl CopyShape {
    pub const NONE: Self = CopyShape([u8::MAX; 3]);
    const SHAPES: u32 = (1 << 23) - 1;

    fn of(k: SameKey) -> Self {
        // A shape past the room is every key: shape 0 admits what it does.
        let shape = if k.shape < Self::SHAPES { k.shape } else { 0 };
        let [a, b, c, _] = (shape << 1 | u32::from(k.enumerable)).to_le_bytes();
        CopyShape([a, b, c])
    }

    fn key(self, gate: Opt32) -> Option<SameKey> {
        let [a, b, c] = self.0;
        let v = u32::from_le_bytes([a, b, c, 0]);
        (self != Self::NONE).then(|| SameKey {
            path_gate: gate.get(),
            shape: v >> 1,
            enumerable: v & 1 != 0,
        })
    }
}

/// An optional `SameKey` in eight bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CopyKey {
    gate: Opt32,
    shape: CopyShape,
}

impl CopyKey {
    pub fn get(self) -> Option<SameKey> {
        self.shape.key(self.gate)
    }
}

impl From<Option<SameKey>> for CopyKey {
    fn from(k: Option<SameKey>) -> Self {
        CopyKey {
            gate: k.and_then(|k| k.path_gate).into(),
            shape: k.map_or(CopyShape::NONE, CopyShape::of),
        }
    }
}

impl std::fmt::Debug for CopyKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.get().fmt(f)
    }
}

// A rule stays at 32 bytes: a node's rules are the solve's second largest
// storage.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Cons>() == 32);

impl Cons {
    /// `Cons::EnumKeyStore` for `copy`.
    pub fn enum_key_store(
        o: NodeId,
        src: NodeId,
        site: SiteId,
        from: Option<Tok>,
        copy: Option<SameCopy>,
    ) -> Cons {
        Cons::EnumKeyStore {
            o,
            src,
            site,
            from: from.into(),
            idx: copy.map_or(NO_NODE, |c| c.idx),
            gate: copy.and_then(|c| c.key.path_gate).into(),
            origin: copy.and_then(|c| c.origin).into(),
            shape: copy.map_or(CopyShape::NONE, |c| CopyShape::of(c.key)),
        }
    }

    /// The copy a `Cons::EnumKeyStore` makes.
    pub fn same_copy(&self) -> Option<SameCopy> {
        match *self {
            Cons::EnumKeyStore {
                idx,
                gate,
                origin,
                shape,
                ..
            } => shape.key(gate).map(|key| SameCopy {
                idx,
                key,
                origin: origin.get(),
            }),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrimLit {
    Undef,
    Null,
    True,
    False,
    Str(Atom),
    Sym(Atom),
}

/// The spelling in the solver's line and packet dumps.
impl std::fmt::Display for PrimLit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            PrimLit::Undef => f.write_str("0"),
            PrimLit::Null => f.write_str("1"),
            PrimLit::True => f.write_str("2"),
            PrimLit::False => f.write_str("3"),
            PrimLit::Str(a) => write!(f, "{}", 4 + u64::from(a)),
            PrimLit::Sym(a) => write!(f, "sym{a}"),
        }
    }
}

/// The builtin whose intrinsic iteration a loop reads without its iterator
/// (`Cons::RecordEntry`): an Array record's, or the collection a source
/// annotated `Map` / `Set` is (`collectionWalkIterator`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RecordOf {
    Array,
    Map,
    Set,
    /// An Array IsConcatSpreadable (ECMA-262 23.1.3.2.1) is true of
    /// (`Model::concat_spreads`): as an item of `concat` it gives its
    /// elements, never itself.
    Spreadable,
}

/// A `String.prototype` method whose result `Model::text_op` computes from
/// the entries of the receiver (`Cons::TextOp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextOp {
    Anchor,
    Big,
    Blink,
    Bold,
    Fixed,
    FontColor,
    FontSize,
    Italics,
    Link,
    Small,
    Strike,
    Sub,
    Sup,
    Normalize,
    Trim,
    TrimStart,
    TrimEnd,
}

impl TextOp {
    /// The method of `String.prototype` called `name`.
    pub fn of(name: &str) -> Option<TextOp> {
        Some(match name {
            "anchor" => TextOp::Anchor,
            "big" => TextOp::Big,
            "blink" => TextOp::Blink,
            "bold" => TextOp::Bold,
            "fixed" => TextOp::Fixed,
            "fontcolor" => TextOp::FontColor,
            "fontsize" => TextOp::FontSize,
            "italics" => TextOp::Italics,
            "link" => TextOp::Link,
            "small" => TextOp::Small,
            "strike" => TextOp::Strike,
            "sub" => TextOp::Sub,
            "sup" => TextOp::Sup,
            "normalize" => TextOp::Normalize,
            "trim" => TextOp::Trim,
            // B.2.2.15 / .16: the same function objects.
            "trimStart" | "trimLeft" => TextOp::TrimStart,
            "trimEnd" | "trimRight" => TextOp::TrimEnd,
            _ => return None,
        })
    }

    /// The `tag` and `attribute` ("": none) the method hands to CreateHTML
    /// (ECMA-262 B.2.2.2 - B.2.2.14); `None`: no CreateHTML method.
    pub fn html(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            TextOp::Anchor => ("a", "name"),
            TextOp::Big => ("big", ""),
            TextOp::Blink => ("blink", ""),
            TextOp::Bold => ("b", ""),
            TextOp::Fixed => ("tt", ""),
            TextOp::FontColor => ("font", "color"),
            TextOp::FontSize => ("font", "size"),
            TextOp::Italics => ("i", ""),
            TextOp::Link => ("a", "href"),
            TextOp::Small => ("small", ""),
            TextOp::Strike => ("strike", ""),
            TextOp::Sub => ("sub", ""),
            TextOp::Sup => ("sup", ""),
            TextOp::Normalize | TextOp::Trim | TextOp::TrimStart | TextOp::TrimEnd => return None,
        })
    }
}

/// Complex constraints, attached to the node whose new tokens trigger them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cons {
    /// A declaration arm at this index in the bound node's constraint store.
    DeclaredArm {
        index: u32,
        kind: perry_hir::realm_manifest::RealmArmKind,
        dst: NodeId,
    },
    /// Strict identity of two object operands; the result updates from either node.
    SameObject {
        left: NodeId,
        right: NodeId,
        dst: NodeId,
        same_binding: bool,
        primitives: bool,
    },
    /// Strict equality to a declared integer literal.
    IntegerEqual { value: i32, dst: NodeId },
    /// Rule R-PRIM-EQ: `x === lit` (`x !== lit` when `ne`) with `lit` a
    /// String, Boolean, `null` or `undefined` literal, or a well-known
    /// Symbol (R-PRIM-EQ-SYM) (`PrimLit`): IsStrictlyEqual (ECMA-262
    /// 7.2.15) decided per value of `x`. `dst` holds only the Booleans the
    /// values give, so an arm the compare guards opens when a value that
    /// may equal `lit` arrives, not before.
    PrimEqual { lit: PrimLit, ne: bool, dst: NodeId },
    /// Rule R-SWITCH-TOTAL: the node is the discriminant of a `switch`
    /// without a `default` clause whose case tests are the literals
    /// `kinds` (the `prim` bits of its `undefined`, `null`, `true` and
    /// `false` tests) and `strs` (the set of its String tests), and which
    /// a body leaves only by `return` or `throw` once a clause is entered.
    /// No clause is entered exactly when the value is strictly equal to no
    /// case value (ECMA-262 14.12.2 CaseBlockEvaluation, 14.12.3
    /// CaseClauseIsSelected, 7.2.15 IsStrictlyEqual); only then the body
    /// completes normally and returns `undefined` (10.2.1.4). `dst`, the
    /// body's result, gains `undefined` when a value of the node may be
    /// such a value, per value, not before.
    PrimNoneOf {
        kinds: u16,
        strs: StrSet,
        dst: NodeId,
    },
    /// Rule R-TYPEOF-STR: `typeof x` (ECMA-262 13.5.3) is the String set of
    /// the type names of `x`'s values, not any String.
    TypeofValue { dst: NodeId },
    /// Relational result; operand coercions are installed separately.
    GreaterThan {
        left: NodeId,
        right: NodeId,
        dst: NodeId,
    },
    /// ProxyCreate inherits [[Call]] from its target. Project a matching
    /// target to the original Proxy for the declaration arm on its value.
    ProxyArmTarget {
        owner: NodeId,
        index: u32,
        proxy: Tok,
    },
    /// The program observes the identity of every object the node holds
    /// (`route`). No flow and no effect on the solve: a fact the value-record
    /// derive reads (R4). Generated only under
    /// `PERRY_FACTS_VALUE_RECORDS=1` (`Model::value_records`).
    Identity { route: IdentityRoute },
    /// D2: a rule an inert body attached to a node it does not own, set
    /// aside at its index until the body activates (`Act::foreign`): no
    /// flow, no effect.
    Detached,
    /// The node is the value a contract function `f` stores under `key`
    /// into its parameter `dst`'s argument (`reach`: into what it reaches)
    /// (DECISIONS 118; `dst` `u32::MAX`: into what its receiver reaches,
    /// and `Key::Any` a computed key, DECISIONS 149): a marker of one of
    /// `f`'s parameters is that argument, which the reader stores; any
    /// other value escapes.
    StoreOut {
        f: FnIdx,
        dst: u32,
        reach: bool,
        /// A keyed reach (design §18.4): what the argument holds under it.
        via: Opt32,
        /// The key: `Key::Named(key)` when `named`, else `Key::Any(key)`
        /// (`Key::of_parts`).
        named: bool,
        key: u32,
        reason: u32,
        /// The receiver's reach marker stored into (`dst` `u32::MAX`).
        at: Tok,
        /// What the store met: `at`, or (a receiver-rooted store, DECISIONS
        /// 149b) another function's marker or ⊤.
        to: Tok,
    },
    /// dst ⊇ read(read(t, `prototype`), key) for every t in the node
    /// (`E.prototype.key`): a builtin namespace whose prototype's own
    /// member `key` is final reads the native it names
    /// (`Model::proto_key`).
    ProtoKey { key: Atom, dst: NodeId },
    /// dst ⊇ read(t, key) for every t in the node.
    Load {
        key: Key,
        dst: NodeId,
        /// The throw region of the access (ECMA-262 10.1.8.1 step 7: a getter
        /// the read runs completes the access; ACCREGION).
        region: NodeId,
    },
    /// `Load`, of a read R-EXPORTS-KEY ties to one `require_x()` whose
    /// callback surely stored `key` (`gen/exports_key.rs`): on the exports
    /// literal of a wrapper helper (`Model::exports_tmpls`) the key is
    /// present while `Model::exports_sure` holds.
    ExportsLoad {
        key: Key,
        dst: NodeId,
        region: NodeId,
    },
    /// The node holds what `GetV(t, "toJSON")` gives JSON's touch of `t`
    /// (rule JSON-TOJSON, ECMA-262 25.5.2.2 step 2): a callable value is
    /// called and its result replaces `t`; at the first value that is not
    /// surely callable (a primitive, the `undefined` of a missing key
    /// included) `t` itself may be serialized (`Protocol::JsonValue`).
    JsonOwn {
        t: Tok,
        reason: u32,
        /// The touch's throw region.
        region: NodeId,
        /// The throw region of the own values' reads.
        reads: NodeId,
    },
    /// Values of own properties only (enumerability over-approximated).
    OwnValues {
        dst: NodeId,
        /// The throw region of the access (ECMA-262 10.1.8.1 step 7: a getter
        /// the read runs completes the access; ACCREGION).
        region: NodeId,
    },
    /// Rule MAP-KV: the entry part a typed Map's `[k, v]` for-of reads
    /// (HIR `MapEntryKeyAt` / `MapEntryValueAt`: `js_map_entry_key_at` /
    /// `js_map_entry_value_at` read the Map's own entry list): of a Map its
    /// keys (`Model::map_keys`, `value` false) or its values
    /// (`Model::map_vals`), of any other value what an element read reads.
    MapEntryAt { value: bool, dst: NodeId },
    /// Rule R-MAP-GET-KEY (`solve/map_vals.rs`): the node is the key of a
    /// `set` (`get` false, `node` the value) or a `get` (`node` the result)
    /// of closed Map `t`. The key's String constants, finitely many, store
    /// under or read each constant's value node; any String stores into the
    /// common node, any other `get` key reads the whole value node
    /// (`Model::map_keyed`).
    MapKeyed { t: Tok, node: NodeId, get: bool },
    /// Rule EK: the String keys of own properties (ECMA-262 20.1.2.5
    /// Object.entries, 7.3.23 EnumerableOwnProperties): of a literal whose
    /// enumerable keys are known (`Model::enum_keys`), those keys, each a
    /// String constant; of any other value, any String. Looked at again
    /// once the worklist is empty (`settle_for_in`), so a key written later,
    /// an escape or a write under a key no name lists widens dst.
    OwnKeys { dst: NodeId },
    /// Rule PK: the String keys of own properties, enumerable or not
    /// (ECMA-262 20.1.2.10 Object.getOwnPropertyNames, 10.1.11.1
    /// OrdinaryOwnPropertyKeys). Of a class prototype of this unit whose
    /// keys are known (`Model::proto_names`): the keys the class defines on
    /// it (methods, accessors, `constructor`) and those the program wrote
    /// on it, each a String constant; of any other value, any String.
    /// Looked at again in `settle_for_in`, as rule EK.
    OwnNames { dst: NodeId },
    /// ToPropertyKey of this operand selects an own descriptor of `object`.
    /// The outputs are its value, getter and setter, in that order.
    DescriptorKey { object: NodeId, fields: [NodeId; 3] },
    /// [[GetOwnProperty]] on this receiver. None enumerates all own keys.
    OwnDescriptor {
        key: Option<Key>,
        fields: [NodeId; 3],
    },
    /// `Object.getOwnPropertyDescriptors` of this operand (rule
    /// R-DESCS-KEYED, `solve/own_descs.rs`): `dst` gains, per object whose
    /// own names are known, a map holding each key's own descriptor; any
    /// other value joins `rest`, the operand of the merged descriptor, and
    /// `dst` the map in `map`, which holds that one under every key.
    OwnDescs {
        map: NodeId,
        rest: NodeId,
        dst: NodeId,
    },
    /// A store under an index of each Array in the node: it may leave a
    /// hole (`Model::mark_hole`); an append never does.
    IndexHole,
    /// A store under an index of each Array in the node whose key node
    /// `key` holds Numbers only: it leaves a hole only at an index past the
    /// end (10.4.2.1 [[DefineOwnProperty]] of an index below the length
    /// writes that element, the length stays). A program Array of this unit
    /// with a length interval watches the key and the length
    /// (`Model::index_hole_in`); any other Array may get one at once.
    IndexHoleIn { key: NodeId },
    /// A store under an index of each Array in the node, at a site whose
    /// key gen proved at most the Array's length there
    /// (`Model::inbounds_sites`): it leaves no hole in an Array whose length
    /// never shrinks (`Model::index_kept`), and may leave one in any other.
    IndexKept,
    /// `registerPathModule`: dst ⊇ a CommonJS record's live `exports` (the
    /// wrapper's record literal carries `__perry_cjs_record` at birth), or
    /// the published value itself for a raw publication.
    CjsPublish { dst: NodeId },
    /// Values stored in the outer binding of each class object flow to the getter.
    ClassBindingGet { dst: NodeId },
    /// The setter writes to the class object's private own binding field.
    ClassBindingSet { src: NodeId },
    /// write(t, key) ⊇ src for every t in the node.
    Store {
        key: Key,
        src: NodeId,
        site: SiteId,
        /// The throw region the store runs in: a setter it runs throws there.
        region: NodeId,
    },
    /// The node is a callee.
    Call { call: CallId },
    /// The node is a callee whose `this` is fixed to one receiver token
    /// (a method found on that receiver or its chain).
    CallThis { call: CallId, this: Tok },
    /// The node is a `new` callee.
    New { call: CallId },
    /// The node holds the constructor a built-in makes its result with
    /// (the `this` of `Array.from`/`Array.of`, an array's species): a
    /// program constructor (a class or function of the program's code) is
    /// constructed by `call`. The realm's own constructors, `%Array%` among
    /// them, make the built-in's own array, which the built-in's rule makes.
    NewProgram { call: CallId },
    /// The target of Reflect.construct; allocation is selected by new_target.
    ReflectNew { call: CallId, new_target: NodeId },
    /// New-target values paired with one target, rebuilt from ReflectNew.
    ReflectNewTarget { call: CallId, target: Tok },
    /// `new Name(...)` of a builtin constructor named in the source: runs
    /// once per call (the holder holds one marker token), so an instance
    /// that renames the call constructs its own object.
    NewNamed { name: Atom, call: CallId },
    /// The node is a method-call receiver (`recv.key(...)`).
    MCall { key: Key, call: CallId },
    /// The node is `ProtoNode(cur)`: continue a lookup for `origin`.
    Chain {
        origin: Tok,
        key: Key,
        act: ChainAct,
    },
    /// Every token escapes (goes to ⊤), with the reason.
    TopSink { reason: u32 },
    /// DECISIONS 225: an eval-like source site (a direct `eval`, a `vm`
    /// call) of the body that owns the node runs interpreted code once that
    /// body runs: the site's node holds the global object (what the code can
    /// name) and delivers when the body is active (`Model::wake_activated`).
    InterpRuns { reason: u32 },
    /// An operation on the node runs in throw region `region` (DESIGN SEEDE
    /// section 8): once ⊤ is here, unknown code may run (a getter, a trap,
    /// ToPrimitive, a callee) and throw anything into the region.
    Raise { region: NodeId },
    /// The node is a value a native hands to unknown code (`sink_node`)
    /// during a call that runs in throw region `region`: once a value
    /// (a token, ⊤ included) is here, that code may run with it and throw
    /// anything into the region. Primitives run no code; an empty node
    /// hands nothing and raises nothing.
    HandRaise { region: NodeId },
    /// A realm field already retains its canonical value. Storing it again
    /// exposes no new reach; every other alternative takes the usual sink.
    RuntimeStore { reason: u32, retained: Tok },
    /// A parameter of a closed class's stand-in constructor (design §18.13,
    /// DECISIONS 109): an instance of another unit's contract (a stand-in)
    /// goes to the defining unit's constructor through the argument
    /// contract, which describes it there as the same stand-in, so that
    /// unit's census covers what the constructor does with it; an array
    /// leaves by its element cell (DECISIONS 94, 149e: the parameter is
    /// checked as a published value, `Gen::check_value`, and the argument
    /// contract names it); any other token escapes, with the reason.
    /// DECISIONS 152: a parameter marker of this unit's function (its
    /// callers' value) is handed over by that function's contract
    /// (`FnContract::param_handovers`): the callers' units pass what they
    /// hold to argument `arg` of the constructor `ctor` themselves.
    HandOver { reason: u32, ctor: Tok, arg: u32 },
    /// DECISIONS 149d: what a receiver-rooted store of function `f` puts
    /// into an object of this unit: every value but `f`'s parameter and
    /// argument markers, which are `f`'s receiver flow (`Cons::StoreOut`).
    OwnOnly { f: FnIdx, dst: NodeId },
    /// SHC6 h4: what a store into a published method's receiver marker
    /// puts into this unit's own instances (`store_into_own_instances`):
    /// every value, a marker (a caller's value, relative to a caller that
    /// may run the method unseen) as ⊤.
    CallerValue { dst: NodeId, reason: u32 },
    /// The `this` of a contract stand-in of another unit's class `tmpl`
    /// (design §11.2): its instances are inside the contract; any other
    /// receiver escapes (that unit runs the method on it unseen).
    /// `this` of another unit's method: only that class's instances (and,
    /// for a static method, its class object); any other receiver escapes.
    /// `this` (`Model::this_contracts`, `u32::MAX`: none) is the method's
    /// receiver contract (DECISIONS 57): a token of a subclass of `tmpl` is
    /// admitted with the published effects on it.
    ContractThis {
        tmpl: TmplId,
        reason: u32,
        statics: bool,
        this: u32,
    },
    /// `this` of the override token of (`tmpl`, `key`) (DECISIONS 97): a
    /// method's receiver marker records the call (`Model::this_calls`);
    /// `tmpl`'s receiver token passes (it stands for the class's own
    /// instances, which no subclass key reaches); any other receiver
    /// escapes with `reason`, as for an unknown callee.
    OverrideThis {
        tmpl: TmplId,
        key: Atom,
        reason: u32,
    },
    /// Once anything (a token or a primitive) reaches the node, `dst` holds
    /// ⊤ and everything `from` holds: the result of a call that exists only
    /// when an argument reaches it.
    /// (`reason` `None`: only `from`, no ⊤; `from` = `dst`: only ⊤.)
    TopIfAny {
        dst: NodeId,
        from: NodeId,
        reason: Option<u32>,
    },
    /// The specifier of `require` call `call` (R-SPEC): each string
    /// constant that reaches the node resolves as that literal does
    /// (`builtins::require_by_spec`); a value no constant spells (any
    /// string, a token, ⊤) resolves as anything. Other primitives resolve
    /// to nothing: the loader throws on a specifier that is no string.
    RequireSpec { call: CallId },
    /// The no-match fallback of an async `import(spec)` (perry-runtime
    /// `dynamic_import_fallback_promise`), per value of the specifier as
    /// `RequireSpec`: a string constant resolves as that literal does
    /// (`builtins::import_by_spec`), a value no constant spells as any
    /// string. `loaders`: the site passes options, so an import attribute
    /// `type` may pick a data loader.
    ImportSpec { call: CallId, loaders: bool },
    /// Once ⊤ reaches the node, `dst` holds ⊤ (all kinds) for `reason`; a
    /// data value or a marker leaves it inert (an instance's ⊤ arrives as
    /// ⊤). The result of a rule that is unknown only when the node is: an
    /// accessor walk over a holder whose any-key node holds ⊤.
    TopIfTop { dst: NodeId, reason: u32 },
    /// `from` flows into `dst` once the node may hold a value `test`
    /// admits (`guard`): a conditional's branch, a logical operator's right
    /// operand, a destructuring default reach the result only when their
    /// test can take the value that selects them. A node that never holds
    /// such a value is a test that never selects the branch.
    Guard { test: u8, from: NodeId, dst: NodeId },
    /// The node's values flow into `dst` without `undefined`: the chain of
    /// a read whose own data key the object surely holds. The lookup stops
    /// at the object, so the chain's end (a key no link defines reads
    /// `undefined`) is never reached; its values stay, a superset.
    Defined { dst: NodeId },
    /// The left operand of `l ?? r`: its values but `null` and `undefined`
    /// flow into `dst` (the result is `l` only when it is neither). A rule
    /// of the program text, so a summary replays it per call; `Defined` is
    /// the solver's, decided for the values one solve saw.
    NotNullish { dst: NodeId },
    /// Rule G2 (property truthiness): `x` read where `x.key` tested truthy
    /// (`if (x && x.key)`, ECMA-262 7.1.2, 13.13, 14.6, 13.14). Its values
    /// flow into `dst` but the ones the test excludes: `null` and
    /// `undefined` (reading `key` on them throws), and an object token whose
    /// read of `key` (own field, prototype chain, unknown-key field,
    /// accessor; `Model::load_from`) holds only `undefined`/`null`. One
    /// predicate (`guard::TRUTHY` on that read): any object, function,
    /// marker, ⊤ or primitive kind other than `undefined`/`null` in the read
    /// passes the token, re-checked as the read grows (monotone). ⊤ and
    /// markers in `x` always pass. A rule of the program text, like
    /// `NotNullish`. `test` is the read's guard: `guard::TRUTHY` (rule G2,
    /// `x.key` truthy) or one of `guard::IS_FALSE`/`NOT_FALSE`/`IS_TRUE`/
    /// `NOT_TRUE` (rule G1, `x.key === false`/`true` decided).
    FieldTruthy { key: Key, test: u8, dst: NodeId },
    /// A value a promise is resolved with (Promise Resolve Functions,
    /// ECMA-262 27.2.1.3.2 steps 7-15; a then-callback's result,
    /// `Promise.resolve`, `await`): it fulfils the promise as itself only
    /// when its `then` read is not callable. Its primitives, ⊤ and markers
    /// flow into `dst`; an object token flows once its read of `then` (own
    /// field, chain, accessor; `Model::load_from`) may hold a value no call
    /// takes (`guard::NOT_CALLABLE`: a primitive, `undefined` of a missing
    /// key, a non-function object, ⊤), re-checked as the read grows
    /// (monotone). A token whose `then` is callable is adopted instead
    /// (`builtins::adopt`: its [[PromiseResult]], its `then` called with
    /// resolve functions). One predicate for every resolution.
    Fulfil { dst: NodeId },
    /// R-ITER-SELF: the value GetIterator leaves as its own iterator. The
    /// runtime's `js_get_iterator` returns a value itself (the for-of then
    /// steps `v.next()` on it) only where its `@@iterator` read finds
    /// `undefined` (perry-runtime symbol/iterator.rs `iterator_from_method`;
    /// any other non-callable value throws, and a method whose closure
    /// pointer is null, a non-pointer callable such as a class ref, also
    /// leaves the value). Its primitives, ⊤, markers and array-likes (the
    /// array arm's, or a for-of record's payload) flow into `dst`; an
    /// object token flows once its `@@iterator` read (own field, chain,
    /// accessor; `Model::load_from`) may hold a value that is no program,
    /// native or bound function (`guard::ITER_SELF`), re-checked as the
    /// read grows (monotone). A Proxy always flows (its get trap decides).
    IterSelf { dst: NodeId },
    /// The left operand of `l && r`: its falsy part flows into `dst` (the
    /// result is `l` only when it is falsy, and every object is truthy):
    /// its primitive kinds that have a falsy value, ⊤ as those kinds only,
    /// and its parameter or argument markers (a caller's value). No object
    /// or function token. A rule of the program text, like `NotNullish`.
    Falsy { dst: NodeId },
    /// The argument of a defaulted parameter: its values but `undefined`
    /// flow into the parameter's local `dst` (the default replaces
    /// `undefined`, a `Guard` on the argument). A rule of the program text,
    /// like `NotNullish`.
    NotUndefined { dst: NodeId },
    /// Rule T1: a local `x` where `x !== null` held (`x === null` failed):
    /// its values but `null` flow into `dst` (ECMA-262 7.2.16
    /// IsStrictlyEqual: values of different types are never strictly
    /// equal, and the Null type has the one value `null`; `undefined`
    /// passes). A rule of the program text, like `NotNullish`.
    NotNull { dst: NodeId },
    /// Rule RP2 (`solve/record_entry.rs`): the values the protocol arm of a
    /// guarded iterator record may see: every value but an ordinary Array
    /// the runtime takes the array arm for (`Model::record_entry_holds`),
    /// which is held back until it no longer qualifies
    /// (`settle_record_entry`).
    RecordEntry { dst: NodeId, of: RecordOf },
    /// Rule RP2-false (`solve/record_entry.rs`): the values the array arm of
    /// a guarded iterator record may see: only those
    /// `arrayRecordNeedsIterator` may answer false for
    /// (`Model::array_arm_may_see`: an Array object, ⊤, a marker).
    ArrayRecordEntry { dst: NodeId },
    /// Rule SPREAD-POS (`solve/record_entry.rs`): what the joined
    /// parameters of a spread call take from the spread value: every value
    /// but a token whose iteration reads it by index
    /// (`Model::spread_positional`), which is held back until it no longer
    /// qualifies (`settle_spread_other`).
    SpreadOther { dst: NodeId },
    /// Rule SPREAD-POS: the tokens of the spread value a call binds by
    /// position (an Array, an `arguments` object, a typed array); no
    /// primitive. A held token's positional read stays beside the join.
    SpreadPosSrc { dst: NodeId },
    /// Rule EE-ADD (node's `_addListener`, `builtins::program_events_add`):
    /// one part of the values a registration reads off an emitter.
    /// `events_part::MAP`: the `_events` maps the program may hold, every
    /// object or function token and marker, no ⊤ (the runtime-born map of
    /// an emitter, or an escaped value: no program state to model) and no
    /// primitive. `events_part::FN`: of `events[type]`, the values whose
    /// `typeof` is "function" (`builtins::surely_callable`, a callable
    /// Proxy). `events_part::LIST`: of `events[type]`, the other objects.
    /// ⊤ and markers pass `FN` and `LIST`. Per token (monotone).
    /// `events_part::PRIM`: the primitives of `_events` alone (rule EE-NEW).
    EventsPart { part: u8, dst: NodeId },
    /// Rule SPREAD-POS: the tokens of a call's spread node other than the
    /// call's own `spread-args` List (template `tm`, `SpreadPosArgs`): what
    /// reaches the node from elsewhere binds the join. Per token (monotone).
    SpreadForeign { tm: TmplId, dst: NodeId },
    /// Rule R-SPREAD-REST (`solve/rest_spread.rs`), on the rest node of a
    /// run bound by a call whose one spread is its last argument: index `j`
    /// of each rest array of the node holds what the call's argument
    /// position `n + j` holds, as a named parameter does under rule
    /// SPREAD-POS: of the tokens at `src` their read under the constant
    /// index `j + d` (`d` = the run's named parameters minus the call's
    /// plain arguments), and all of `joined` and `foreign` (values no
    /// position is known for). Indices below `-d` are plain arguments.
    /// `region`: the throw region of the positional reads.
    RestSpread {
        src: NodeId,
        joined: NodeId,
        foreign: NodeId,
        d: i32,
        region: NodeId,
    },
    /// R9READ6 rule T6: a local `x` where `typeof x === s` held, `s`
    /// "string", "number", "boolean" or "undefined": only its primitives
    /// of `mask` (the one type with that typeof result, ECMA-262 13.5.3)
    /// flow into `dst`; no object or function token (typeof gives
    /// "object" / "function"), but ⊤ and markers (unknown values, which
    /// may be of that type) pass. A rule of the program text, like
    /// `NotNullish`.
    TypeIs { mask: u16, dst: NodeId },
    /// A failed `x instanceof ArrayBuffer` (`shared`: `SharedArrayBuffer`)
    /// of the intrinsic binding: the values but the built-in buffer objects
    /// of that kind flow into `dst`. The compiled program answers the bare
    /// built-in name by the cell's buffer brand (perry-runtime
    /// `instanceof/static_dispatch.rs`), so a built-in buffer of the kind
    /// never takes the false side; every other value, ⊤ and every
    /// primitive pass. The binding's other values pass all (a `Guard`,
    /// `guard::NOT_BUFFER_CTOR`, on the read of the global).
    NotBuffer { shared: bool, dst: NodeId },
    /// Rule T7: `x !== Object.prototype` true of the intrinsic binding: the
    /// values but `ObjectProto` (the exact `%Object.prototype%`,
    /// `builtins::builtin_proto_value`) flow into `dst`; ⊤ and every
    /// primitive pass. The binding's other values pass all (a `Guard`,
    /// `guard::NOT_OBJECT_CTOR`, on the read of the global).
    NotObjectProto { dst: NodeId },
    /// Values that pass IsCallable, including a proxy once its target supplies [[Call]].
    CallableValues { dst: NodeId },
    /// Values accepted by the runtime stack formatter closure check.
    StackOverride { dst: NodeId },
    /// Rules NOT-ERROR, NOT-INSTANCE: `x instanceof C` false of the
    /// intrinsic binding of `C` (`ns`: `Error`, `Array` or `Date`): the
    /// values but the ones whose prototype chain surely reaches
    /// `%C.prototype%` (a native object of the family, an instance of a
    /// program class whose `extends` chain ends at the built-in `C` (for
    /// `Error` also a NativeError); `Model::not_instance_drops`) flow into
    /// `dst`; ⊤, a Proxy, a marker and every primitive pass. The compiled
    /// program answers the bare name by the native brand and by the class
    /// chain (perry-runtime `object/instanceof.rs`), OrdinaryHasInstance
    /// (ECMA-262 7.3.22). `hook` holds what `C[@@hasInstance]` may find: a
    /// value there lets every value through. The binding's other values
    /// pass all (a `Guard`, `guard::NOT_ERROR_CTOR` / `NOT_ARRAY_CTOR` /
    /// `NOT_DATE_CTOR`, on the read of the global).
    NotInstance {
        ns: &'static BuiltinNs,
        hook: NodeId,
        dst: NodeId,
    },
    /// Rule R-IDX-MEMBER (ECMA-262 23.1.3.17 Array.prototype.indexOf steps
    /// 9-10: an index is returned only when IsStrictlyEqual(searchElement,
    /// Get(O, Pk)); 23.1.3.16 includes: SameValueZero): `dst` holds the
    /// values of `src` that a read of an index of `arr` (`elems`) may give.
    /// On `src`, `arr`, `callee` and `elems`: it re-runs from each. Every
    /// value of `src` passes when `callee` (the `indexOf` / `includes` the
    /// receiver finds) may be anything but the intrinsic Array method, when
    /// `arr` may be a primitive (a String searches for a substring), and
    /// when an element may be any value.
    MemberOf {
        src: NodeId,
        arr: NodeId,
        callee: NodeId,
        elems: NodeId,
        dst: NodeId,
        includes: bool,
    },
    /// The pattern operand of the RegExp constructor as ECMA-262 22.2.4.1
    /// steps 4-6 convert it: an object with a [[RegExpMatcher]] slot gives
    /// its [[OriginalSource]] and [[OriginalFlags]] (no `source`/`flags`
    /// Get, no ToString). Every value but a token of the RegExp family
    /// (a literal's or a constructor's birth, the objects with that slot)
    /// flows into `dst`: other objects, ⊤, markers and every primitive.
    NotRegExp { dst: NodeId },
    /// A value given as a prototype (`__proto__` store, `setPrototypeOf`,
    /// `Object.create`): dst ⊇ the node's objects (⊤ included) and `null`.
    /// No other primitive is ever one: the `__proto__` setter ignores it
    /// (ECMA-262 B.2.2.1.2 step 4), `setPrototypeOf` and `Object.create`
    /// throw (20.1.2.23, 20.1.2.2).
    ProtoObjects { dst: NodeId },
    /// ToObject of the node's values (ECMA-262 7.1.18) for what is an
    /// object already: its object and function tokens, ⊤ and its markers
    /// flow into `dst`; no primitive does (ToObject never returns one). A
    /// primitive's wrapper is a separate `Guard` of the caller, one per
    /// kind (`guard::BOXED_NUM` .. `BOXED_OTHER`, `builtins::to_object_into`). A rule of the program text, like
    /// `NotNullish`.
    Objects { dst: NodeId },
    /// Rule TYPEOF-CALL: the objects `typeof x === "object"` (`function`
    /// false) or `"function"` (`function` true) leaves `x` (ECMA-262 13.5.3
    /// typeof table: an Object without [[Call]] is "object", one with
    /// [[Call]] "function"). "object" drops every token that is surely
    /// callable (`Model::typeof_function_tok`), "function" every token that
    /// is never callable (`builtins::never_callable`); ⊤, markers and a
    /// token of unknown kind flow into `dst`. No primitive does (the
    /// caller's `TypeIs` adds `null` under "object"). A rule of the program
    /// text, like `Objects`.
    TypeofObject { function: bool, dst: NodeId },
    /// HOSTSURF `is(slot, I)` and `stores(.., interface: I)`: the WebIDL
    /// conversion to interface type I (a platform object implementing I,
    /// else a TypeError). Only the host-born objects whose declared chain
    /// reaches `proto` (the atom of `I.prototype`; an interface inheriting
    /// from I included), ⊤ and markers flow into `dst`; no primitive, no
    /// Proxy (`host::effects::branded`). A program class instance flows
    /// once `super()` into the [[Construct]] of such an interface made it
    /// a platform object (HOSTCTOR, `host::construct::brand_slot`); no
    /// other program object does.
    Brand { proto: Atom, dst: NodeId },
    /// Every object token reaches a HARD operation.
    Hard { kind: Hard, reason: u32 },
    /// DECISIONS 242 (contract half): another unit's function reads `key`
    /// on the argument this node holds (`FnContract::reach_keys`): a miss
    /// site without a value (`Model::note_chain_miss` on every token).
    Miss { key: Key },
    /// `delete o.key`: E7 HARD on every object token; on ⊤ (which may be a
    /// builtin prototype) a write of `key` only.
    DeleteKey { key: Atom, reason: u32 },
    /// `key in o` (ECMA-262 13.10.1 HasProperty): no flow on an ordinary
    /// object; a Proxy runs its `has` trap (`solve/proxy.rs`). `idx`: the
    /// key value, or `NO_NODE` for a named key. `dst` (rule R-IN): the
    /// result, `true` once some value of `o` may have the key, `false`
    /// once some value may lack it (`NO_NODE`: no result, as the chain
    /// walk's and a `with` binding's).
    HasProp { key: Key, idx: NodeId, dst: NodeId },
    /// `Object.hasOwn(o, k)`, `o.hasOwnProperty(k)`, `propertyIsEnumerable`
    /// (ECMA-262 [[GetOwnProperty]], 10.1.5): the twin of `HasProp`. No
    /// flow on an ordinary object; a Proxy runs its
    /// `getOwnPropertyDescriptor` trap (`solve/proxy.rs`). `idx`: the key
    /// value, or `NO_NODE` for a named key.
    OwnProp { key: Key, idx: NodeId },
    /// Rule PXINV: a delete under a computed key (`delete o[k]`,
    /// `Reflect.deleteProperty`, an Array method's index delete), beside the
    /// operation's `Hard` E7: `idx` holds the key ToPropertyKey made. No
    /// flow on an ordinary object; a Proxy passes it to its
    /// `deleteProperty` trap (10.5.10).
    DeleteIdx { idx: NodeId, reason: u32 },
    /// Rule PXINV: an internal method of the node's objects whose result is
    /// a test, not a value (`MetaOp`): what the 10.5 invariant checks call
    /// on a Proxy's target, and `Object.isExtensible` / `isFrozen` /
    /// `isSealed`. No flow on an ordinary object (its own [[IsExtensible]],
    /// [[GetPrototypeOf]], [[OwnPropertyKeys]] run no code); a Proxy runs
    /// its trap and its own invariant checks (`solve/proxy.rs`).
    Meta { op: MetaOp, reason: u32 },
    /// `Object.defineProperty(o, key, desc)` with a constant key (FVA 4.3a).
    /// An accessor descriptor (`data` false) on a literal layout that does
    /// not hold `key` as data: the key becomes an accessor key (the getter
    /// and setter are installed by `Accessor`) and the layout gains it. On a
    /// prototype that has no method `key`, either descriptor: `key` is a key
    /// of the prototype that is no plain data slot (an accessor, or a value
    /// whose attributes are the descriptor's), as a class getter is; the
    /// value is stored by the caller. Any other token (a key it holds as
    /// data, a class instance, ⊤, a data descriptor on a literal): E5 HARD.
    /// `en`: the node of the descriptor's `enumerable` (`NO_NODE`: not
    /// known), for a member the prototype was born with
    /// (`Model::member_defs`).
    DefineKey {
        key: Atom,
        data: bool,
        reason: u32,
        en: NodeId,
    },
    /// `Object.defineProperties(o, map)`: the node holds the maps. A literal
    /// with exactly its birth keys defines each of them by the descriptor
    /// under it (`DefineDesc`); any other map defines its own values
    /// (`descs`) under a computed key: E5 HARD on `o`, the descriptors'
    /// values (`value`, a load of `descs`) stored under any key at `site`.
    /// Rule U8-OWN: an own computed key of the map is defined on `o` with
    /// `got` (the descriptors' `value`s, and what their getters return
    /// called with `this` = the objects of node `this`: `OwnCopy::Define`).
    DefineAll {
        o: NodeId,
        descs: NodeId,
        value: NodeId,
        site: SiteId,
        reason: u32,
        got: NodeId,
        this: NodeId,
    },
    /// Internal: the node holds the descriptors `defineProperties` defines
    /// `key` of `o` by. An accessor descriptor literal is a `DefineKey`
    /// accessor; any other descriptor is a data definition (its `value`
    /// stored under `key` at `site`); either installs its get/set.
    DefineDesc {
        o: NodeId,
        key: Atom,
        site: SiteId,
        reason: u32,
    },
    /// Every token gains keys after birth (computed store …).
    AddsKeys,
    /// Builtin protocol touch: what `proto` reads on every token. What the
    /// program code it runs throws completes the operation that asked for
    /// the touch, so it reaches that operation's `region`.
    Implicit {
        reason: u32,
        proto: Protocol,
        region: NodeId,
    },
    /// InstanceofOperator (13.10.2) with the node as its right-hand side:
    /// `GetMethod(C, @@hasInstance)` on every token, called with `arg`, the
    /// left-hand side value (`Call(instOfHandler, C, « V »)`).
    HasInstance { reason: u32, arg: NodeId },
    /// The node is the target of `bound`, a bound function the runtime may
    /// call with anything (`Protocol::Any`): the call is the target's
    /// [[Call]] (10.4.1.1). A class constructor throws a TypeError before
    /// its body runs (10.2.1 step 2); a bound target forwards the call;
    /// any other target is called with anything: `bound` escapes.
    BoundCall { reason: u32, bound: Tok },
    /// The node holds `Object.create` prototype arguments (E10).
    CreateProto { reason: u32 },
    /// The node is `ProtoNode(of)`: dst ⊇ the values of `key` on each
    /// prototype (and further up), shared by every receiver of `of`.
    /// `builtin` false: the builtin prototypes on the chain add nothing (an
    /// own key shadows them, DECISIONS 234).
    ChainUnion {
        key: Key,
        dst: NodeId,
        of: Tok,
        builtin: bool,
    },
    /// The node holds a value given as the prototype of an object (its
    /// `ProtoNode` is `protos`): a builtin prototype there may be any of
    /// them (`ObjectProto` collapses them), whose members the chain cannot
    /// name: the chain also holds an unknown prototype.
    ProtoGiven { protos: NodeId },
    /// The node holds a value given as the [[Prototype]] of class object
    /// `of` (or of ⊤): `of`'s `super()` runs a class held here as its
    /// parent, on an instance of `of`.
    ParentGiven { of: Tok },
    /// The node is `ProtoNode(t)`: dst ⊇ every prototype, transitively.
    ProtoClosure { dst: NodeId },
    /// The node is the prototype closure of receiver `origin`: builtin
    /// prototype methods (Object.prototype, native parents) run for it.
    ProtoMethods { origin: Tok, key: Key, call: CallId },
    /// The node is the prototype closure of `origin`: accessors of every
    /// holder on it run for a computed-key lookup with `origin` as `this`.
    /// `key` is the lookup's key: of known shape, a holder whose members
    /// it splits (`Model::shape_splits`) runs only the accessors it names.
    AnyAccessors {
        origin: Tok,
        key: Key,
        act: ChainAct,
    },
    /// The node is a copy source's unnamed-key field (`field_any`): once it
    /// holds a value the source has an own key the model does not name, a
    /// [[Set]] of some key on `target` (Object.assign, `spread_into`) at
    /// the copy's store site `site`. `index`: every key the node's values
    /// sit under is a canonical numeric name (the elements of an Array or
    /// a typed array, `Model::elems_apart`).
    UnnamedSet {
        target: Tok,
        site: SiteId,
        index: bool,
    },
    /// The node is the prototype closure of `origin`: an unknown (⊤)
    /// prototype may hold a setter, so the stored value and `origin` escape.
    StoreTopProto { origin: Tok, src: NodeId },
    /// Rule PXCHAIN: the node is the prototype closure of `of`, into which
    /// `origin` stores under `key` (an ordinary [[Set]]): a Proxy there
    /// runs its `set` trap with `origin` as the receiver
    /// (`Model::proxy_chain_set`) on the stores' value and throw nodes of
    /// (`origin`, `of`, `key`) (`Model::chain_set_made`: rule R-LAZY-DST
    /// makes them at the first Proxy); other links add nothing.
    ChainSet { origin: Tok, key: Key, of: Tok },
    /// Rule PXCHAIN: the node is the prototype closure of receiver
    /// `origin`: a Proxy there is passed `origin` as the receiver of the
    /// traps its chain operations run.
    ChainRecv { origin: Tok },
    /// Rule PXRECV: the node is a Proxy's target; the Proxy's forward
    /// target.[[Get]](P, Receiver) (10.5.8 step 6): `dst` ⊇ the value of
    /// `key` (`idx` `NO_NODE`) or of the key value `idx` read on each
    /// target, its getters run with `this` = `recv`, the original receiver.
    FwdLoad {
        key: Key,
        idx: NodeId,
        dst: NodeId,
        recv: Tok,
        /// The throw region of the access (ECMA-262 10.1.8.1 step 7: a getter
        /// the read runs completes the access; ACCREGION).
        region: NodeId,
    },
    /// Rule PXRECV: the node is a Proxy's target; the Proxy's forward
    /// target.[[Set]](P, V, Receiver) (10.5.9 step 6): the store of `src`
    /// under `key` into each target (a `Cons::Store`), its setters run with
    /// `this` = `recv` and a Proxy on its chain is passed `recv`.
    FwdStore {
        key: Key,
        src: NodeId,
        site: SiteId,
        region: NodeId,
        recv: Tok,
    },
    /// Rule PXDEFINE: [[DefineOwnProperty]] of `key` with a data descriptor
    /// whose [[Value]] is `value` on each object of the node, throwing into
    /// `region`. A Proxy runs its `defineProperty` trap and forwards to its
    /// target (10.5.6); on an ordinary object the definition is the store
    /// that made it (its own field), so the rule adds nothing there.
    DefineOwn {
        key: Key,
        value: NodeId,
        region: NodeId,
    },
    /// The node is `this`: continue a `super.key` lookup at `start` with
    /// each `this` token as the receiver.
    Super { start: Tok, key: Key, act: ChainAct },
    /// The node holds the prototypes of a `super` access's home object
    /// (its [[GetPrototypeOf]] at the access): continue the lookup at each
    /// (`Cons::Super`), with each token of `recv` as the receiver.
    SuperFrom {
        recv: NodeId,
        key: Key,
        act: ChainAct,
    },
    /// The node is the Receiver of `Reflect.get( target, key, receiver )`
    /// with a computed key (ECMA-262 28.1.5): for each receiver token `r`,
    /// target.[[Get]]( key, r ) (`Cons::FwdLoad` on `target` with key node
    /// `idx`). The key's values decide what it names, as at `o[k]`
    /// (DECISIONS 217), and a getter found runs with `this` = `r`.
    /// `region`: the throw region of the access, which a getter the read
    /// runs throws into (10.1.8.1 step 7; the `Cons::FwdLoad` it makes).
    ReflectRecv {
        target: NodeId,
        idx: NodeId,
        dst: NodeId,
        region: NodeId,
    },
    /// The node is `this` of a constructor of `class`: run the parent
    /// constructor chain for each instance (`super(...)`).
    SuperCtor { class: TmplId, call: CallId },
    /// A live constructor-prototype candidate runs on the same derived receiver.
    SuperCtorParent {
        class: TmplId,
        call: CallId,
        origin: Tok,
    },
    /// The node holds method closures installed on `recv` (literal methods):
    /// their `this` is `recv`.
    ThisFrom { recv: NodeId },
    /// A literal's own content: every token of template `tm` here gets
    /// `src` in field `key` (no store: a birth, as generation's direct
    /// field edges are). A summary's form of a literal born in its body;
    /// the node may also hold other values (a holder slot fed by an
    /// outer source), which the birth does not write.
    BirthField { key: Key, src: NodeId, tm: TmplId },
    /// The node holds getter/setter functions installed on the objects of
    /// `holder` under `key`.
    Accessor {
        holder: NodeId,
        key: Atom,
        setter: bool,
    },
    /// Internal: install accessor `f` on every token of the node.
    /// `f`: the accessor's callable token (a known body or opaque callback).
    /// `from`: the node that held `f` (`NO_NODE`: none), the source the
    /// census attributes an opaque accessor's ⊤ to.
    AccessorInstall {
        key: Atom,
        f: Tok,
        setter: bool,
        from: NodeId,
    },
    /// A direct Annex B runtime entry, dispatched per receiver token.
    AnnexBDefine { call: CallId, setter: bool },
    /// Install the runtime lazy stack accessor on a possible target.
    CaptureStack { call: CallId },
    /// Reflect an accessor descriptor after ToPropertyKey.
    AnnexBLookup { call: CallId, setter: bool },
    /// The node holds objects whose prototype set includes `src`'s values.
    ProtoFrom { src: NodeId },
    /// dst ⊇ prototypes of the node's objects (`Object.getPrototypeOf`), as
    /// values (`Model::proto_value`).
    ProtoOf { dst: NodeId },
    /// The node is `ProtoNode(t)`: dst ⊇ its prototypes as the runtime has
    /// them (DECISIONS 217): a literal's class prototype is its layout, no
    /// object; that layout's own prototypes stand in its place.
    ProtoValues { dst: NodeId },
    /// The node is the prototype closure of receiver `origin`, read or
    /// called under a key that names no intrinsic member and not
    /// `__proto__` (a number; DECISIONS 217): every program prototype's
    /// fields under any key, what a store into ⊤ wrote on an intrinsic one.
    PlainKey { origin: Tok, act: ChainAct },
    /// dst ⊇ the `next` method of each iterator in the node.
    IterNext { dst: NodeId },
    /// The node holds the source of `Array.from`: a program object whose
    /// `@@iterator` may be nullish is read as an array-like (ECMA-262
    /// 23.1.2.1 step 5: `length`, then each index), its elements into
    /// `dst`. Iteration is `Gen::iterate`'s.
    FromArrayLike { dst: NodeId },
    /// The node holds `Reflect.construct` new-targets (E11).
    NewTargetHard { reason: u32 },
    /// The node is the evaluated `extends` value of class `tm`, linked by
    /// name to a built-in parent whose summary `super()` runs: any value
    /// other than `expected`, the global object's declared constructor
    /// (⊤, a program-written global; `null` makes no instance: SuperCall
    /// throws before `this` exists, rule NULLPARENT), runs as the parent
    /// constructor with `this` = the instance: it escapes, and the instance
    /// escapes with hard E11. A program class among the values is modeled
    /// code: the instance is hard E11 and its chain takes that class's
    /// prototype object, and neither escapes.
    NativeParent {
        tm: TmplId,
        expected: Tok,
        reason: u32,
    },
    /// The node is the object of `o[idx]` with a computed key: dst ⊇ its
    /// elements/fields; the full keyed lookup (prototype chain, builtin
    /// members) runs only if `idx` can hold a non-number key (`IdxKey`).
    ///
    /// `kept`: gen proved the key below the length the Array held at a test
    /// of the walked code (`gen/in_bounds.rs`, the in-bounds read): the
    /// read of an Array of this unit that never shrinks is then of an
    /// element or a hole, never past the end (`Model::kept_read`).
    IdxLoad {
        idx: NodeId,
        dst: NodeId,
        shape: KeyShapeId,
        /// `o[k]` in `for (k in o)`, the loop's own key on the binding it
        /// iterates (`Gen::enum_read`): the key is one of `o`'s enumerable
        /// string keys, so on a built-in object (`Model::enum_free`) the
        /// read is what the program wrote there, never a built-in member.
        enumerable: bool,
        kept: bool,
        /// Rule R-B1-CONV: the read's value meets only a numeric operator
        /// (`Gen::conv_operand`): what it reads is held by nothing after
        /// the operator's ToPrimitive / ToNumeric (`Model::conv_reads`).
        conv: bool,
        /// The throw region of the access (ECMA-262 10.1.8.1 step 7: a getter
        /// the read runs completes the access; ACCREGION).
        region: NodeId,
    },
    /// The node is the key of `o[k]` for object token `obj`: a string,
    /// symbol or object key runs the full lookup. It is never taken to be
    /// `"__proto__"` (DECISIONS 217: no program reaches a prototype through
    /// an unknown string key; only the named forms read it).
    /// `obj` ⊤ with `prim`: the receiver's primitives of those kinds
    /// (`Cons::IdxLoad`'s primitive read, decided by the key's values).
    IdxKey {
        obj: Tok,
        /// The receiver (`obj` itself, or a Proxy's original receiver,
        /// `Cons::FwdLoad`): `this` of the getters the read runs.
        origin: Tok,
        prim: u16,
        dst: NodeId,
        shape: KeyShapeId,
        /// The throw region of the access (ECMA-262 10.1.8.1 step 7: a getter
        /// the read runs completes the access; ACCREGION).
        region: NodeId,
    },
    /// The past-the-end `undefined` of a computed-key read `o[key]` of
    /// program Array token `obj` (DESIGN-p4l1 §2.8, PR-C1). Watches both
    /// inputs: it sits on the key node and on `arr_len(obj)`. `dst` ⊇
    /// `undefined` once the read may be at or past the length: the length
    /// is ⊤, or the key may be anything but an integer Number in
    /// `[0, arr_len(obj).lo)`. Below the length the read is an element or a
    /// hole, which the read's own edges carry (`all_fields`, `hole`).
    ElemUndef { obj: Tok, key: NodeId, dst: NodeId },
    /// `IdxLoad` of a read that runs only after an own-property test of the
    /// same object and key (`gen/own_guard.rs`): a program object's own
    /// fields under the key (`IdxOwnKey`), never its prototype chain; any
    /// other value reads as `IdxLoad`. `OwnGate` adds the ordinary `IdxLoad`
    /// once the test may be something else.
    IdxOwnLoad {
        idx: NodeId,
        dst: NodeId,
        shape: KeyShapeId,
        /// As `IdxLoad`'s.
        enumerable: bool,
        /// The throw region of the access (ECMA-262 10.1.8.1 step 7: a getter
        /// the read runs completes the access; ACCREGION).
        region: NodeId,
    },
    /// The node is the key of an own-only read of object token `obj`
    /// (`IdxOwnLoad`): a primitive key reads `obj`'s own fields it may name;
    /// a token (an object, whose ToPropertyKey runs program code at the test
    /// and again at the read, or ⊤) runs the full lookup (`IdxKey`'s).
    IdxOwnKey {
        obj: Tok,
        dst: NodeId,
        shape: KeyShapeId,
        /// The throw region of the access (ECMA-262 10.1.8.1 step 7: a getter
        /// the read runs completes the access; ACCREGION).
        region: NodeId,
    },
    /// The body-derived own-test predicate: nonmatching callee values or
    /// replaceable builtin fields refute `dst` outside the value lattice. The same
    /// predicate serves direct guards and helper-body evidence.
    OwnTest { dst: NodeId, at: OwnGateAt },
    /// A refutation marker restores the ordinary read `obj[idx]`.
    OwnGate {
        obj: NodeId,
        idx: NodeId,
        dst: NodeId,
        shape: KeyShapeId,
        enumerable: bool,
        /// The read's throw region (`IdxOwnLoad::region`).
        region: NodeId,
    },
    /// The node is `ProtoNode(from)` on the chain of receiver `of` of an
    /// enumerable-key read (`IdxLoad` `enumerable`): dst ⊇ what the program
    /// wrote under `key` on each prototype, further up while the prototype
    /// has no enumerable built-in member (`Model::enum_link`, which needs
    /// `from` for the collapsed `ObjectProto`); any other prototype reads
    /// `key` in full.
    EnumChain {
        key: Key,
        dst: NodeId,
        of: Tok,
        from: Tok,
    },
    /// SKINROOT13: the node is the subject `S` of a same-key copy whose own
    /// read `S[k]` is an enumerable read (`Gen::enum_read`): dst ⊇ the
    /// enumerable properties of S's chain under `key`, as that read finds
    /// them (`Model::enum_read_key`); on a link the rule does not cover,
    /// the ordinary read of `key`.
    EnumLoad { key: Key, dst: NodeId },
    /// F-A (`Gen::path_watch`): the accessor functions a body site of a
    /// for-in over a path may run (a getter, or a setter for a store) on
    /// this node's values under `key`, into `probe`.
    ForInAcc {
        key: Key,
        setter: bool,
        probe: NodeId,
    },
    /// F-A: a value of this node that is ⊤ or also in `other` (with
    /// `other` `NO_NODE`: any value but a built-in function) opens the
    /// gate: `src` flows into `gate`, whose loads are the ordinary reads.
    ForInMeet {
        other: NodeId,
        src: NodeId,
        gate: NodeId,
    },
    /// The node is the receiver of `o[idx](...)` with a computed key: its
    /// objects' own and program members under a number key; the full
    /// method lookup only if `idx` can hold another key (`IdxKeyCall`).
    IdxMCall {
        idx: NodeId,
        call: CallId,
        shape: KeyShapeId,
    },
    /// The node is the key of `o[k](...)` for receiver token `obj`: a
    /// string, symbol or object key calls `Key::Any`'s methods.
    /// `obj` ⊤ with `prim`: the receiver's primitives of those kinds.
    IdxKeyCall {
        obj: Tok,
        prim: u16,
        call: CallId,
        shape: KeyShapeId,
    },
    /// The node is the value of a for-in body (FVA 4.3b, `gen/for_in.rs`):
    /// each body token runs per value of `obj` (`ForInKeys`), its runs bound
    /// through the template call `call` (one argument: the key).
    ForInBody {
        obj: NodeId,
        call: CallId,
        list: KeyList,
    },
    /// The node is the object for-in body `ft` iterates: a literal whose keys
    /// are exactly its birth keys runs the body once per key, that run's key
    /// parameter holding the one key (`Model::key_nodes`); any other value
    /// runs it once through `call`, with every key.
    ForInKeys {
        ft: Tok,
        call: CallId,
        list: KeyList,
    },
    /// The node is the key of `defineProperty(o, k, desc)` in a for-in body:
    /// a run's one key defines it as a constant key does (`DefineKey`);
    /// any other key is E5 HARD. `en`: as in `DefineKey`.
    DefineKeyed {
        o: NodeId,
        reason: u32,
        accessor: bool,
        en: NodeId,
    },
    /// DEL-KEY: the node is the key of `delete o[k]` (ECMA-262 13.5.1.2:
    /// [[Delete]] of the one own property ToPropertyKey(k) names, 10.1.10).
    /// A for-in run's one key, or a key that holds finitely many String
    /// constants only, deletes each by name (`DeleteKey`); any other key (an
    /// unbounded String, a Symbol, an object whose ToPropertyKey runs code)
    /// is E7 HARD on `o`, a delete under any key.
    ///
    /// ENUM-DEL: `enum_subject` when `o` is the subject of the for-in whose
    /// key `k` is (`for (k in s) delete s[k]`, `Gen::enum_delete_subject`):
    /// a key no constant names is then one the for-in yields for the object
    /// deleted from (`Cons::DeleteEnum` on `o`).
    DeleteKeyed {
        o: NodeId,
        reason: u32,
        enum_subject: bool,
    },
    /// ENUM-DEL: on the subject `s` of `for (k in s) delete s[k]`, for a key
    /// no constant names. Each object `t` of `s` loses a key the for-in
    /// yields for `t`: an enumerable own String key of `t` (ECMA-262
    /// 14.7.5.9 EnumerateObjectProperties; an inherited key names no own
    /// property of `t`, or one that shadows it, 10.1.10). The global object
    /// (whole program) loses the keys the realm installs enumerable
    /// (`builtins::global_enumerable_keys`), the keys the program wrote on
    /// it (its `enum_key` fields, as they appear) and its numeric keys, each
    /// by name (`Model::delete_global_key`); a write under a key no name
    /// lists (`Cons::DeleteEnumWhen`) makes it the E7 delete under any key.
    /// Any other object: E7 under any key, as `Cons::Hard`.
    DeleteEnum { reason: u32 },
    /// DEL-SYM-WALK: on `o` of `delete o[k]` whose key `k` holds Symbols
    /// only (`Model::delete_keyed`). ToPropertyKey of a Symbol is that
    /// Symbol (ECMA-262 7.1.19), and OrdinaryDelete (10.1.10) removes only
    /// the own property it names: a Symbol-keyed one. A for-in walk
    /// (14.7.5.9 EnumerateObjectProperties) and `Object.keys` (20.1.2.18,
    /// 7.3.23 EnumerableOwnProperties) yield String keys only, so the
    /// delete takes no key such a walk gives: each object of `o` is E7
    /// HARD under any Symbol key, as `Cons::Hard`, but keeps its enumerable
    /// reads (`Model::enum_kept`).
    DeleteSym { reason: u32 },
    /// ENUM-DEL: on a node of global object `t` whose value means the
    /// program wrote a key there: once it holds a value, the for-in delete
    /// of `t` deletes that key. `key: Some(a)`: the field of `a` (a store or
    /// a data definition of `a`; a read alone leaves it empty), the named
    /// delete of `a`. `None`: the node that collects the writes under keys
    /// no name lists (`Model::enum_key_watch`, a store into ⊤ there), the E7
    /// delete under any key on `t`.
    DeleteEnumWhen {
        t: Tok,
        key: Option<Atom>,
        reason: u32,
    },
    /// GLOBK3: `Object.defineProperty(o, k, d)` under a computed key `key`,
    /// on the nodes `o`, `key` and `set` (any of them growing decides
    /// again, `Model::define_computed_key`). The global object under a key
    /// proven never a Symbol, with no setter, defines one string-named
    /// global binding (ECMA-262 20.1.2.4, 10.1.6.3, 9.1.1.4): the
    /// descriptor's `value` and what a call of its `get` with `this` = the
    /// global object returns join the global's any-key field. Any other
    /// receiver or key: E5 HARD, a store of `value` under any key and the
    /// computed-key accessors, as before.
    /// `by_value`: a call of `Object.defineProperty` as a value, whose
    /// descriptor node `desc` is: a key of String constants defines each by
    /// name as the direct call does (`Cons::DefineDesc`). Of the direct call
    /// `desc` is the node of the descriptor's `enumerable` (`DefineAny::en`).
    DefineAnyKey {
        o: NodeId,
        key: NodeId,
        value: NodeId,
        get: NodeId,
        set: NodeId,
        /// The define's store site; an accessor define has none, and this is
        /// its reason (`Model::define_any`).
        at: u32,
        accessor: bool,
        /// `DefineAny::annexb`.
        annexb: bool,
        by_value: bool,
        desc: NodeId,
    },
    /// The node is the key of a store into `o` in a for-in body: a run's one
    /// key stores under that key; any other under the keys the loop's
    /// subject enumerates when `subj` is that subject's node (ENUM3,
    /// `Cons::EnumKeyStore`), else under `Key::Any`.
    StoreKeyed {
        o: NodeId,
        src: NodeId,
        site: SiteId,
        subj: NodeId,
        /// The throw region of the store (`Cons::Store::region`).
        region: NodeId,
        /// FORIN-SAMEKEY: the store is `D[k] = S[k]` with `S` the loop's
        /// subject (`Gen::same_key_copy`): the read `S[k]`'s shape and kind.
        copy: CopyKey,
    },
    /// ENUM3: on the subject `s` of `for (k in s)` (`from: None`) or on the
    /// prototype node of its chain link `from`: `o[k] = src` stores under
    /// each String key the for-in may yield (ECMA-262 14.7.5.9
    /// EnumerateObjectProperties, 14.7.5.10: the enumerable String keys of
    /// `s` and its chain), the names written on each link the ENUM1/ENUM2
    /// read rule covers (`Model::enum_key_store`), growing as fields
    /// appear; under any String key for any other value.
    EnumKeyStore {
        o: NodeId,
        src: NodeId,
        site: SiteId,
        from: Opt32,
        /// FORIN-SAMEKEY: a same-key copy (`Model::forin_copy_store`).
        /// The copy (`Cons::same_copy`): its fields side by side.
        idx: NodeId,
        gate: Opt32,
        origin: Opt32,
        shape: CopyShape,
    },
    /// ENUM3: on a link's any-key field (or what a store into ⊤ wrote on a
    /// built-in link): once it holds a value, a key no name lists may be
    /// enumerated, so `o[k] = src` stores under any String key.
    EnumKeyAny {
        o: NodeId,
        src: NodeId,
        site: SiteId,
    },
    /// The node is the key of a computed store `o[key] = src`: a key that
    /// may be a Number stores at an index (the element key), one that may be
    /// anything else (a string, a symbol, an object's ToPrimitive result)
    /// stores under `Key::Any`.
    StoreIndexed {
        o: NodeId,
        src: NodeId,
        site: SiteId,
        shape: KeyShapeId,
        /// The throw region of the store (`Cons::Store::region`).
        region: NodeId,
    },
    /// The node is the key of a definition whose descriptor's get (set) is
    /// `f`, on the objects of `holder`: a run's one key installs it under
    /// that key, any other under the computed-key star.
    AccessorKeyed {
        holder: NodeId,
        f: NodeId,
        setter: bool,
    },
    /// The node is a ToNumeric operand (`-`, `*`, `++`, unary `-`, ...):
    /// dst ⊇ the numeric kinds its values turn into (Number; BigInt for a
    /// BigInt; both for an object, whose ToPrimitive may return either).
    /// `other` is a binary operator's other operand (`NO_NODE`: a unary
    /// operator or an update): ECMA-262 13.15.3 throws for a BigInt beside
    /// a Number, so a BigInt result needs `other` to be one as well.
    Arith { dst: NodeId, other: NodeId },
    /// The node is an operand of a numeric operator whose result `dst`
    /// takes its integer interval from this rule (`range::eval`), the
    /// operand's interval beside `other`'s (`NO_NODE`: a unary operator).
    /// The kinds of `dst` stay `Arith`'s / `Plus`'s.
    Range {
        op: RangeOp,
        other: NodeId,
        dst: NodeId,
        /// The node is the right operand (`eval`'s second argument).
        right: bool,
    },
    /// The node holds Arrays an index store writes, with its index in
    /// `[lo, hi]`: each keeps its birth length only when that interval lies
    /// inside it (`Model::arr_len_index`).
    LenIndex { lo: i64, hi: i64 },
    /// Rule R-REST-LEN: the node is the rest local of a run, and a call
    /// bound to that run leaves between `lo` and `hi` arguments behind the
    /// formal parameters (ECMA-262 10.2.11, 8.6.3 BindingRestElement): each
    /// rest array the node holds may be that long (`Model::rest_len_join`).
    RestLen { lo: i64, hi: i64 },
    /// The node is token `t`'s length node (`Model::arr_len`), and `t` is
    /// permuted in place (`reverse`, `copyWithin`): once the length is not
    /// a point it is ⊤ (`Model::arr_len_permuted`).
    LenPermuted { t: Tok },
    /// The node is a source Array's length node, and token `out` is a copy
    /// of its indices (rule COPY-LEN, `slice()`, a default-species copy):
    /// the copy's length follows the source's later growth
    /// (`Model::arr_copy_len`).
    CopyLen { out: Tok },
    /// The node is an operand of `+`: `str` ⊇ String when the value may be
    /// a String (or an object, whose ToPrimitive may return one); `num` ⊇
    /// the numeric kinds of its other values (Number for a Number, Boolean,
    /// `null` or `undefined`; BigInt for a BigInt; both for an object).
    /// ECMA-262 13.15.3: after ToPrimitive a String operand concatenates,
    /// so the generation rule lets `num` reach the result only through a
    /// [`Cons::Guard`] with test [`guard::NOT_STR`] on the other operand.
    /// Rule M3: `other` is the other operand and `right` says this node is
    /// the right one; `str`'s string constants and known prefixes are the
    /// pair's (`Model::plus_strs`).
    /// Rule K7: the node is the receiver of `toLowerCase` / `toUpperCase`
    /// (ECMA-262 22.1.3.28 / .29, `upper`: `toUpperCase`): `dst` holds a
    /// String, the receiver's entries case-mapped (`Model::case_map_strs`).
    CaseMap { dst: NodeId, upper: bool },
    /// Rule R-HTML-WRAP: the node is the primitive String receiver `recv`
    /// of a call of `op`, or `arg`, the attribute value of a CreateHTML
    /// method (`NO_NODE`: the method has none, or the call passes none).
    /// `dst` holds the result for every String of `recv`
    /// (`Model::text_op`). The receiver's other values are not read: an
    /// object's own dispatch runs what it finds.
    TextOp {
        dst: NodeId,
        recv: NodeId,
        arg: NodeId,
        op: TextOp,
    },
    /// Rule CONSOLE-PCT: the node may be the first argument of a console
    /// method that formats (`builtins::console_args`). `js_util_format`
    /// parses a specifier only in a String first argument and only at a
    /// `%`: once the node may hold a String with `%`
    /// (`Model::may_hold_percent`), `agg`, which holds every argument a
    /// specifier may consume, takes `Protocol::Inspect` with `reason`.
    ConsoleFormat {
        reason: u32,
        agg: NodeId,
        region: NodeId,
    },
    /// Rule RT: the node is the input of an `exec` of the regex literal of
    /// tail `pat` (`Model::regexp_tails`): `rec`'s index slots of the
    /// derived groups hold the captures (`Model::capture_strs`).
    Captures { rec: Tok, pat: u32 },
    /// Rule OBJECT-TO-STRING: the node is what [[Get]] of key `key` (0
    /// `@@toPrimitive`, 1 `toString`, 2 `valueOf`, 3 `@@toStringTag`)
    /// finds on object `t`: anything but `undefined` (keys 0, 3) or
    /// `%Object.prototype.toString%` / `%Object.prototype.valueOf%` (keys
    /// 1, 2) makes ToString(`t`) any string (`Model::objtag_widen`).
    ObjTagProbe { t: Tok, key: u8 },
    /// Rule M6: the node is the receiver, search string or replacement of
    /// `String.prototype.replace` (22.1.3.19): `dst` holds a String, the
    /// one result of constants (`Model::replace_strs`).
    StrReplace {
        dst: NodeId,
        recv: NodeId,
        search: NodeId,
        repl: NodeId,
    },
    /// Rule R-SPLIT-CONST: the node is the receiver or the separator
    /// (`NO_NODE`: absent) of `String.prototype.split` (22.1.3.23): `dst`,
    /// the element slot of the result Array, holds the pieces of constants
    /// (`Model::split_strs`).
    StrSplit {
        dst: NodeId,
        recv: NodeId,
        sep: NodeId,
    },
    /// Rule M9: the node is the replacement (or the pattern or flags
    /// operand, or an own `exec`/flag field) of a `RegExp.prototype
    /// [@@replace]` call on `tok` (22.2.6.11): `dst` holds a String, an
    /// exclusion entry when `tok` is a global one-class pattern
    /// (`Model::class_replace_strs`).
    ClassReplace { dst: NodeId, tok: Tok, repl: NodeId },
    /// Rule KEY2a: the node is the receiver or search string of
    /// `String.prototype.indexOf` / `lastIndexOf` (22.1.3.9 / 22.1.3.12)
    /// called with no position: `dst` holds the Numbers StringIndexOf (the
    /// last match for `last`) gives on the constants, as an interval
    /// (`Model::str_index`); any Number otherwise.
    StrIndex {
        dst: NodeId,
        recv: NodeId,
        search: NodeId,
        last: bool,
    },
    /// Rule KEY2b: the node is the receiver, start or end (`NO_NODE`:
    /// absent) of `String.prototype.substring` (22.1.3.25): `dst` holds the
    /// substring of every constant over every clamped integer operand pair
    /// (`Model::str_substring`); any String otherwise.
    StrSubstring {
        dst: NodeId,
        recv: NodeId,
        start: NodeId,
        end: NodeId,
    },
    /// Rule R-STR-FINITE (i): the node is the receiver or the key of an
    /// index read `recv[key]` whose receiver may be a String (10.4.3.5
    /// StringGetOwnProperty): `dst` holds the code unit of every constant
    /// at the one constant index (`Model::str_at`); any one-unit String or
    /// `undefined` otherwise.
    StrAt {
        dst: NodeId,
        recv: NodeId,
        key: NodeId,
    },
    /// Rule M7: the node is the pattern operand of the `new RegExp(P)` that
    /// made `tok` (`Model::regexp_pattern`).
    RegExpPattern { tok: Tok },
    Plus {
        /// Direct sum operands in source order, independent of which side woke.
        nested: [bool; 2],
        /// Rule R-KEY-CONCAT: the sum is a computed member key (its value
        /// meets ToPropertyKey only, `Gen::key_sum`), or a direct operand
        /// of such a sum.
        key: bool,
        str: NodeId,
        num: NodeId,
        other: NodeId,
        right: bool,
    },
    /// The node is the only argument of `Array(x)` / `new Array(x)`: a Number
    /// is the length (the array has holes, no element), any other value is
    /// the one element (ECMA-262 Array). `dst` ⊇ its tokens and its
    /// non-number primitives.
    ArrayLenArg { dst: NodeId },
    /// The node holds the source of a typed array `ta`: a buffer or view
    /// there means `ta` shares (and so exposes) that buffer (B1).
    ShareBuffer { ta: Tok },
    /// Rule R-B1-CONV's watch on view `ta`, whose viewed buffer a converted
    /// read (`IdxLoad::conv`) took: the buffer meets ToPrimitive only
    /// (7.1.1, OrdinaryToPrimitive 7.1.1.1), so it is observed exactly when
    /// that protocol runs other code than the realm's
    /// `Object.prototype.valueOf` / `toString`. `look` = `NO_NODE`: the node
    /// holds what the protocol finds under `valueOf`, `toString` and
    /// `@@toPrimitive`; anything but those two natives or a primitive marks
    /// `ta` B1. Otherwise the node holds the viewed buffer: each of its
    /// objects has the getters under those keys and `@@toStringTag` (read
    /// by `Object.prototype.toString`, 20.1.3.6) looked up into `look`,
    /// and ⊤, a marker or a Proxy marks `ta` B1.
    ConvBufferWatch { ta: Tok, look: NodeId },
    /// The node holds the source of view `view`'s [[ViewedArrayBuffer]]
    /// (`VIEWED_BUFFER`). `share`: a view of the same memory (`subarray`,
    /// Buffer `slice`): the source view's buffer. Otherwise a constructor
    /// argument: an ArrayBuffer is the buffer (23.2.5.1.3, 25.3.2.1), any
    /// other value makes `fresh` (`None`: the birth throws).
    ViewedBuffer {
        view: Tok,
        fresh: Option<Tok>,
        share: bool,
    },
    /// The node holds the methods a lookup found on receiver `origin`:
    /// each runs with `origin` as `this` (the `this` half of `CallThis`,
    /// shared by every call site that looks the same key up on `origin`).
    ThisTo { origin: Tok },
    /// The node is call `call`'s callee relay (the union of the method
    /// nodes its receivers found): arguments and result bind once per
    /// (call, function) (the argument half of `CallThis`).
    CallArgs { call: CallId },
    /// The node is the result of run `run` (`Node::frame`), bound to
    /// `call`: the call's result takes each value, except that the family
    /// of the run's argument marker for a parameter is the caller's own
    /// argument there (DECISIONS 44 (b), `Model::ret_into`).
    RetInto { call: CallId, run: u32 },
    /// The node is argument `i` of `call`, bound to run `run`: each marker
    /// it gains is what the run's result returns of that parameter's marker
    /// family (DECISIONS 44 (b), `Model::arg_into`).
    ArgInto { call: CallId, run: u32, i: u32 },
    /// The node is the source of an object spread / `Object.assign` into
    /// the values of `into`: each source object copies its own keys, key
    /// by key, into each target (`Model::spread_into`), never through one
    /// any-key bucket.
    Spread { into: NodeId, site: SiteId },
    /// JSON-RT (`solve::json_rt`): the node's values, serialized by
    /// `JSON.stringify` at position `at` (`JSON_AT_*`) and parsed back, are
    /// what `dst` holds; `site` / `arr` are the parse site's `json` object
    /// and Array tokens.
    JsonCopy {
        dst: NodeId,
        site: Tok,
        arr: Tok,
        at: u8,
    },
    /// The node holds the targets of a spread from source token `src`; `from` is the node of the
    /// spread's source value (the census attributes a spread of ⊤ to it).
    SpreadFrom {
        src: Tok,
        site: SiteId,
        from: NodeId,
    },
    /// The node is an object literal: each of its objects has an own key
    /// of computed name (`key`: the node of the key's values) whose value
    /// is `val` (13.2.5.5: CreateDataPropertyOrThrow, no setter runs).
    /// U8-OWN: an accessor key's `val` is what its getter returns called
    /// with `this` = the objects of node `this` (`NO_NODE`: a data key); a
    /// copy of an object holding the key Gets it (7.3.25 step 4.c.ii.1,
    /// 20.1.2.1 step 3.a.iii.2.a), so the copy adds that object to `this`.
    /// `key` = `NO_NODE`: a key that may be `"__proto__"` (a props copy of
    /// such a key, `OwnCopy::Define`).
    OwnComputedKey {
        key: NodeId,
        val: NodeId,
        this: NodeId,
    },
    /// The node is the key of an own computed key of object `obj` whose Get
    /// returns `val` (an accessor's getter called with `this` = the objects
    /// of node `this`: `Cons::OwnComputedKey`): once it may be
    /// `"__proto__"`, `val` is a value of `obj`'s own `"__proto__"` key
    /// (`Model::own_proto_arrive`), which an `Object.assign` copy Sets on
    /// its target (20.1.2.1 step 3.a.iii.2.b, B.2.2.1.2) and a spread / props
    /// copy makes an own key of its target. A key that is never
    /// `"__proto__"` is copied as any key is.
    OwnProtoKey { obj: Tok, val: NodeId, this: NodeId },
    /// The node is a receiver of summarized function token `ft` at `call`
    /// (or of no call: `NO_NODE`): each value binds the instance of its
    /// layout (`Model::bind_layout`).
    ThisInst { call: CallId, ft: Tok },
    /// The node is the receiver of `call` into named native `f`
    /// (`f.call(x)`): each value runs the native with it as `this`
    /// (`Model::native_this`).
    NativeThis { call: CallId, f: Tok },
    /// FB-WALK-SITE: the node is a walk's (`Model::shared_act`) in the
    /// fallback: its first value makes the edges its sites wait for
    /// (`Model::walk_live`). It copies nothing itself.
    WalkLive,
    /// The node is a method node some call sites bound through: a builtin
    /// namespace value in it runs per (call, receiver) (`callee_sites`).
    BuiltinCallee,
    /// Rule PXCALL: the node is the target of Proxy `p`, which a program
    /// call or `new` has as its callee. ProxyCreate (10.5.14 step 7) gives
    /// `p` a [[Call]] (and [[Construct]]) only when its target is callable:
    /// a value here that may be callable gives `p` its [[Call]]
    /// (`Model::proxy_callable`); a non-callable one adds nothing (the
    /// call throws a TypeError, 7.3.14 Call step 2: no trap runs). Re-made
    /// as the node's tokens grow, never decided once.
    ProxyCallee { p: u32 },
    /// The node holds prototypes on a named-key accessor lookup's chain:
    /// `pass` ⊇ the holders the lookup passes through (and continues
    /// above), `stop` ⊇ the prototypes where a declared member ends it.
    /// Built once per (start, key), shared by every receiver below it.
    HolderStep {
        key: Key,
        pass: NodeId,
        stop: NodeId,
    },
    /// The node is a lookup's pass-holder set: accessors there run for
    /// `origin` (and later ones replay through `visits`); ⊤ there is an
    /// unknown prototype.
    VisitHolders {
        origin: Tok,
        key: Key,
        act: ChainAct,
    },
    /// The node is a lookup's stop-holder set: accessors there run.
    VisitStop {
        origin: Tok,
        key: Key,
        act: ChainAct,
    },
}

impl Cons {
    /// The throw region of a read: the member access's own region, which a
    /// getter the read runs throws into (ECMA-262 10.1.8.1 step 7, 7.3.14).
    pub fn read_region(&self) -> Option<NodeId> {
        match *self {
            Cons::Load { region, .. }
            | Cons::ExportsLoad { region, .. }
            | Cons::OwnValues { region, .. }
            | Cons::FwdLoad { region, .. }
            | Cons::ReflectRecv { region, .. }
            | Cons::IdxLoad { region, .. }
            | Cons::IdxKey { region, .. }
            | Cons::IdxOwnLoad { region, .. }
            | Cons::IdxOwnKey { region, .. }
            | Cons::OwnGate { region, .. } => Some(region),
            Cons::JsonOwn { reads, .. } => Some(reads),
            _ => None,
        }
    }

    /// The rule reads the key node's string constants (`Node::strs`): a
    /// pop where only they grew runs it (`Model::solve_fixpoint`). A rule
    /// that reads them and is missing here never sees a constant that
    /// arrives alone (a strs-only delta), whatever the worklist order: the
    /// keyed rules of a shared for-in run (`StoreKeyed`, `DefineKeyed`,
    /// `DeleteKeyed`, `AccessorKeyed`: one named rule per constant,
    /// `keyed_names`), a computed define's key (`DefineAnyKey`,
    /// `const_str_keys`), a computed call's key (`IdxKeyCall`,
    /// `key_entry_shapes`) and a declared arm's copy of its host's Strings
    /// (`DeclaredArm`).
    pub fn carries_strs(&self) -> bool {
        matches!(
            self,
            Cons::StoreIndexed { .. }
                | Cons::StoreKeyed { .. }
                | Cons::DefineKeyed { .. }
                | Cons::DeleteKeyed { .. }
                | Cons::MapKeyed { .. }
                | Cons::AccessorKeyed { .. }
                | Cons::DefineAnyKey { .. }
                | Cons::IdxKeyCall { .. }
                | Cons::DeclaredArm { .. }
                | Cons::Plus { .. }
                | Cons::IdxKey { .. }
                | Cons::DescriptorKey { .. }
                | Cons::CaseMap { .. }
                | Cons::TextOp { .. }
                | Cons::ConsoleFormat { .. }
                | Cons::Captures { .. }
                | Cons::StrReplace { .. }
                | Cons::StrSplit { .. }
                | Cons::StrIndex { .. }
                | Cons::StrSubstring { .. }
                | Cons::StrAt { .. }
                | Cons::Falsy { .. }
                | Cons::ClassReplace { .. }
                | Cons::RegExpPattern { .. }
                | Cons::RequireSpec { .. }
                | Cons::ImportSpec { .. }
                | Cons::Defined { .. }
                | Cons::NotNullish { .. }
                | Cons::FieldTruthy { .. }
                | Cons::Fulfil { .. }
                | Cons::IterSelf { .. }
                | Cons::NotBuffer { .. }
                | Cons::CallableValues { .. }
                | Cons::StackOverride { .. }
                | Cons::NotObjectProto { .. }
                | Cons::NotInstance { .. }
                | Cons::MemberOf { .. }
                | Cons::NotRegExp { .. }
                | Cons::ProtoObjects { .. }
                | Cons::NotNull { .. }
                | Cons::RecordEntry { .. }
                | Cons::ArrayRecordEntry { .. }
                | Cons::SpreadOther { .. }
                | Cons::SpreadPosSrc { .. }
                | Cons::EventsPart { .. }
                | Cons::SpreadForeign { .. }
                | Cons::TypeIs { .. }
                | Cons::NotUndefined { .. }
                | Cons::PrimEqual { .. }
                | Cons::PrimNoneOf { .. }
        )
    }

    /// Rule R-KEY-OBJECT: the rules attached to a computed key's node whose
    /// tokens are key values ToPropertyKey converts (ECMA-262 7.1.19).
    pub fn converts_key(&self) -> bool {
        matches!(
            self,
            Cons::IdxKey { .. }
                | Cons::IdxOwnKey { .. }
                | Cons::IdxKeyCall { .. }
                | Cons::StoreIndexed { .. }
                | Cons::DefineAnyKey { .. }
                | Cons::DeleteKeyed { .. }
        )
    }

    /// Rule R-KEY-OBJECT: is `n` the node whose values rule `self` takes
    /// through ToPropertyKey? `DefineAnyKey` sits on its receiver, its key
    /// and its accessor functions; ECMA-262 20.1.2.4
    /// Object.defineProperty ( O, P, Attributes ) step 2 and B.2.2.2 /
    /// B.2.2.3 __defineGetter__ / __defineSetter__ ( P, .. ) step 3 convert
    /// `P` alone: O is used as it is and the function is only tested for
    /// IsCallable. Every other such rule sits on its key node only.
    pub fn converts_key_at(&self, n: NodeId) -> bool {
        match *self {
            Cons::DefineAnyKey { key, .. } => n == key,
            _ => self.converts_key(),
        }
    }

    /// Negative control (`FactsConfig::sabotage` = `rerunlists`): the rules
    /// ORDERFIX1 added to `carries_strs` / `carries_range`, which the
    /// sabotage leaves out again (`tests::order_independence`).
    pub fn rerun_added(&self) -> bool {
        matches!(
            self,
            Cons::StoreKeyed { .. }
                | Cons::DefineKeyed { .. }
                | Cons::DeleteKeyed { .. }
                | Cons::AccessorKeyed { .. }
                | Cons::DefineAnyKey { .. }
                | Cons::DeclaredArm { .. }
                | Cons::GreaterThan { .. }
                | Cons::IntegerEqual { .. }
                | Cons::PrimEqual { .. }
                | Cons::TypeofValue { .. }
                | Cons::SameObject { .. }
        )
    }

    /// Rule SYM-ID: the rule reads its host's Symbol identities
    /// (`Node::syms`): a computed key's rules and the narrowing copies that
    /// pass them on. It re-runs when only they grow.
    pub fn carries_syms(&self) -> bool {
        self.carries_strs()
    }

    /// The rule delivers Numbers of its host with the host's interval
    /// (`model::range`), or decides on it: it re-runs when only that
    /// interval grows, so the interval it delivered keeps covering the
    /// host's and a comparison sees every Number its operands may hold
    /// (`GreaterThan`, `IntegerEqual`, `SameObject` read their operands'
    /// intervals; `DeclaredArm` copies its host's). `Plus` reads both
    /// operands' intervals for the text of a Number (`plus_strs`:
    /// `"s" + i` is `"s0"` while `i` is `[0,0]`, every `"s<digits>"` once
    /// it grows; `"_" + x` may hold `.` once `x` may be fractional).
    pub fn carries_range(&self) -> bool {
        matches!(
            self,
            Cons::Range { .. }
                | Cons::Plus { .. }
                | Cons::GreaterThan { .. }
                | Cons::IntegerEqual { .. }
                | Cons::PrimEqual { .. }
                | Cons::PrimNoneOf { .. }
                | Cons::TypeofValue { .. }
                | Cons::SameObject { .. }
                | Cons::DeclaredArm { .. }
                | Cons::StrIndex { .. }
                | Cons::StrSubstring { .. }
                | Cons::StrAt { .. }
                | Cons::LenPermuted { .. }
                | Cons::CopyLen { .. }
                | Cons::ElemUndef { .. }
                | Cons::StoreIndexed { .. }
                | Cons::RetInto { .. }
                | Cons::Defined { .. }
                | Cons::NotNullish { .. }
                | Cons::FieldTruthy { .. }
                | Cons::Fulfil { .. }
                | Cons::IterSelf { .. }
                | Cons::NotBuffer { .. }
                | Cons::CallableValues { .. }
                | Cons::StackOverride { .. }
                | Cons::NotObjectProto { .. }
                | Cons::NotInstance { .. }
                | Cons::MemberOf { .. }
                | Cons::NotRegExp { .. }
                | Cons::ProtoObjects { .. }
                | Cons::NotNull { .. }
                | Cons::RecordEntry { .. }
                | Cons::ArrayRecordEntry { .. }
                | Cons::SpreadOther { .. }
                | Cons::SpreadPosSrc { .. }
                | Cons::EventsPart { .. }
                | Cons::SpreadForeign { .. }
                | Cons::TypeIs { .. }
                | Cons::NotUndefined { .. }
                | Cons::Falsy { .. }
        )
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            Cons::Identity { .. } => "identity",
            Cons::Detached => "detached",
            Cons::Load { .. } => "load",
            Cons::ExportsLoad { .. } => "exports-load",
            Cons::ProtoKey { .. } => "protokey",
            Cons::OwnValues { .. } => "ownvalues",
            Cons::JsonOwn { .. } => "jsonown",
            Cons::MapEntryAt { .. } => "mapentryat",
            Cons::MapKeyed { .. } => "mapkeyed",
            Cons::OwnKeys { .. } => "ownkeys",
            Cons::OwnNames { .. } => "ownnames",
            Cons::OwnDescriptor { .. } => "owndescriptor",
            Cons::OwnDescs { .. } => "owndescs",
            Cons::IndexHole => "indexhole",
            Cons::IndexHoleIn { .. } => "indexholein",
            Cons::IndexKept => "indexkept",
            Cons::ClassBindingGet { .. } => "classbindingget",
            Cons::ClassBindingSet { .. } => "classbindingset",
            Cons::CjsPublish { .. } => "cjspublish",
            Cons::Store { .. } => "store",
            Cons::Call { .. } => "call",
            Cons::CallThis { .. } => "callthis",
            Cons::New { .. } => "new",
            Cons::NewProgram { .. } => "newprogram",
            Cons::FromArrayLike { .. } => "fromarraylike",
            Cons::ReflectNew { .. } => "reflectnew",
            Cons::ReflectNewTarget { .. } => "reflectnewtarget",
            Cons::NewNamed { .. } => "newnamed",
            Cons::MCall { .. } => "mcall",
            Cons::Chain { .. } => "chain",
            Cons::TopSink { .. } | Cons::RuntimeStore { .. } => "top",
            Cons::InterpRuns { .. } => "interpruns",
            Cons::Raise { .. } => "raise",
            Cons::HandRaise { .. } => "handraise",
            Cons::HandOver { .. } => "handover",
            Cons::OwnOnly { .. } => "ownonly",
            Cons::CallerValue { .. } => "callervalue",
            Cons::StoreOut { .. } => "storeout",
            Cons::ContractThis { .. } => "contractthis",
            Cons::OverrideThis { .. } => "overridethis",
            Cons::TopIfAny { .. } => "topifany",
            Cons::RequireSpec { .. } => "requirespec",
            Cons::ImportSpec { .. } => "importspec",
            Cons::TopIfTop { .. } => "topiftop",
            Cons::SameObject { .. } => "sameobject",
            Cons::IntegerEqual { .. } => "integerequal",
            Cons::PrimEqual { .. } => "primequal",
            Cons::PrimNoneOf { .. } => "primnoneof",
            Cons::TypeofValue { .. } => "typeofvalue",
            Cons::GreaterThan { .. } => "greaterthan",
            Cons::ProxyArmTarget { .. } => "proxyarmtarget",
            Cons::DeclaredArm { .. } => "declaredarm",
            Cons::Guard { .. } => "guard",
            Cons::Defined { .. } => "defined",
            Cons::NotNullish { .. } => "notnullish",
            Cons::FieldTruthy { .. } => "fieldtruthy",
            Cons::Fulfil { .. } => "fulfil",
            Cons::IterSelf { .. } => "iterself",
            Cons::Falsy { .. } => "falsy",
            Cons::NotUndefined { .. } => "notundefined",
            Cons::NotNull { .. } => "notnull",
            Cons::RecordEntry { .. } => "recordentry",
            Cons::ArrayRecordEntry { .. } => "arrayrecordentry",
            Cons::SpreadOther { .. } => "spreadother",
            Cons::SpreadPosSrc { .. } => "spreadpossrc",
            Cons::EventsPart { .. } => "eventspart",
            Cons::SpreadForeign { .. } => "spreadforeign",
            Cons::RestSpread { .. } => "restspread",
            Cons::TypeIs { .. } => "typeis",
            Cons::NotBuffer { .. } => "notbuffer",
            Cons::CallableValues { .. } => "callablevalues",
            Cons::StackOverride { .. } => "stackoverride",
            Cons::NotObjectProto { .. } => "notobjectproto",
            Cons::NotInstance { .. } => "notinstance",
            Cons::MemberOf { .. } => "memberof",
            Cons::NotRegExp { .. } => "notregexp",
            Cons::ProtoObjects { .. } => "protoobjects",
            Cons::Objects { .. } => "objects",
            Cons::TypeofObject { .. } => "typeofobject",
            Cons::Brand { .. } => "brand",
            Cons::Hard { .. } => "hard",
            Cons::Miss { .. } => "miss",
            Cons::DeleteKey { .. } => "deletekey",
            Cons::HasProp { .. } => "hasprop",
            Cons::OwnProp { .. } => "ownprop",
            Cons::DeleteIdx { .. } => "deleteidx",
            Cons::Meta { .. } => "meta",
            Cons::AddsKeys => "addskeys",
            Cons::DefineKey { .. } => "definekey",
            Cons::DefineAll { .. } => "defineall",
            Cons::DefineDesc { .. } => "definedesc",
            Cons::Implicit { .. } => "implicit",
            Cons::HasInstance { .. } => "hasinstance",
            Cons::BoundCall { .. } => "boundcall",
            Cons::CreateProto { .. } => "createproto",
            Cons::ChainUnion { .. } => "chainunion",
            Cons::EnumChain { .. } => "enumchain",
            Cons::EnumLoad { .. } => "enumload",
            Cons::ForInAcc { .. } => "forinacc",
            Cons::DescriptorKey { .. } => "descriptorkey",
            Cons::ForInMeet { .. } => "forinmeet",
            Cons::ProtoGiven { .. } => "protogiven",
            Cons::ParentGiven { .. } => "parentgiven",
            Cons::ProtoClosure { .. } => "protoclosure",
            Cons::ProtoMethods { .. } => "protomethods",
            Cons::AnyAccessors { .. } => "anyaccessors",
            Cons::UnnamedSet { .. } => "unnamedset",
            Cons::StoreTopProto { .. } => "storetopproto",
            Cons::ChainSet { .. } => "chainset",
            Cons::ChainRecv { .. } => "chainrecv",
            Cons::FwdLoad { .. } => "fwdload",
            Cons::FwdStore { .. } => "fwdstore",
            Cons::DefineOwn { .. } => "defineown",
            Cons::Super { .. } => "super",
            Cons::SuperFrom { .. } => "super-from",
            Cons::ReflectRecv { .. } => "reflect-recv",
            Cons::SuperCtor { .. } => "superctor",
            Cons::SuperCtorParent { .. } => "superctorparent",
            Cons::ThisFrom { .. } => "thisfrom",
            Cons::BirthField { .. } => "birthfield",
            Cons::Accessor { .. } => "accessor",
            Cons::AccessorInstall { .. } => "accinstall",
            Cons::CaptureStack { .. } => "capturestack",
            Cons::AnnexBDefine { .. } => "annexbdefine",
            Cons::AnnexBLookup { .. } => "annexblookup",
            Cons::ProtoFrom { .. } => "protofrom",
            Cons::ProtoOf { .. } => "protoof",
            Cons::ProtoValues { .. } => "protovalues",
            Cons::PlainKey { .. } => "plainkey",
            Cons::IterNext { .. } => "iternext",
            Cons::NewTargetHard { .. } => "newtargethard",
            Cons::NativeParent { .. } => "nativeparent",
            Cons::Arith { .. } => "arith",
            Cons::Range { .. } => "range",
            Cons::LenIndex { .. } => "lenindex",
            Cons::RestLen { .. } => "restlen",
            Cons::LenPermuted { .. } => "lenpermuted",
            Cons::CopyLen { .. } => "copylen",
            Cons::Plus { .. } => "plus",
            Cons::ArrayLenArg { .. } => "arraylenarg",
            Cons::CaseMap { .. } => "casemap",
            Cons::TextOp { .. } => "textop",
            Cons::ConsoleFormat { .. } => "consolefmt",
            Cons::IdxLoad { .. } => "idxload",
            Cons::IdxKey { .. } => "idxkey",
            Cons::ElemUndef { .. } => "elemundef",
            Cons::IdxOwnLoad { .. } => "idxownload",
            Cons::IdxOwnKey { .. } => "idxownkey",
            Cons::OwnGate { .. } => "owngate",
            Cons::OwnTest { .. } => "owntest",
            Cons::IdxMCall { .. } => "idxmcall",
            Cons::IdxKeyCall { .. } => "idxkeycall",
            Cons::ForInBody { .. } => "forinbody",
            Cons::ForInKeys { .. } => "forinkeys",
            Cons::DefineKeyed { .. } => "definekeyed",
            Cons::DeleteKeyed { .. } => "deletekeyed",
            Cons::DeleteEnum { .. } => "deleteenum",
            Cons::DeleteSym { .. } => "deletesym",
            Cons::DeleteEnumWhen { .. } => "deleteenumwhen",
            Cons::DefineAnyKey { .. } => "defineanykey",
            Cons::StoreKeyed { .. } => "storekeyed",
            Cons::EnumKeyStore { .. } => "enumkeystore",
            Cons::EnumKeyAny { .. } => "enumkeyany",
            Cons::StoreIndexed { .. } => "storeindexed",
            Cons::AccessorKeyed { .. } => "accessorkeyed",
            Cons::ShareBuffer { .. } => "sharebuffer",
            Cons::ConvBufferWatch { .. } => "convbufwatch",
            Cons::Captures { .. } => "captures",
            Cons::ObjTagProbe { .. } => "objtagprobe",
            Cons::StrReplace { .. } => "strreplace",
            Cons::StrSplit { .. } => "strsplit",
            Cons::StrIndex { .. } => "strindex",
            Cons::StrSubstring { .. } => "strsubstring",
            Cons::StrAt { .. } => "strat",
            Cons::ClassReplace { .. } => "classreplace",
            Cons::RegExpPattern { .. } => "regexppattern",
            Cons::ViewedBuffer { .. } => "viewedbuffer",
            Cons::ThisTo { .. } => "thisto",
            Cons::CallArgs { .. } => "callargs",
            Cons::RetInto { .. } => "retinto",
            Cons::ArgInto { .. } => "arginto",
            Cons::Spread { .. } => "spread",
            Cons::JsonCopy { .. } => "jsoncopy",
            Cons::SpreadFrom { .. } => "spreadfrom",
            Cons::OwnComputedKey { .. } => "owncomputedkey",
            Cons::OwnProtoKey { .. } => "ownprotokey",
            Cons::ThisInst { .. } => "thisinst",
            Cons::NativeThis { .. } => "nativethis",
            Cons::WalkLive => "walklive",
            Cons::BuiltinCallee => "builtincallee",
            Cons::ProxyCallee { .. } => "proxycallee",
            Cons::HolderStep { .. } => "holderstep",
            Cons::VisitHolders { .. } => "visitholders",
            Cons::VisitStop { .. } => "visitstop",
        }
    }

    /// Rule PXCLASS: what this operation does to a Proxy operand of its
    /// node (ECMA-262 10.5: a Proxy exotic object has [[ProxyHandler]] and
    /// [[ProxyTarget]] only; every other internal method is a trap or the
    /// forward). Exhaustive: a new rule must answer. `Model::proxy_apply`
    /// runs each rule's PX model; the rules it lists under PXESC take this
    /// answer.
    pub fn proxy_operand(&self) -> ProxyOperand {
        match self {
            // No internal method of the Proxy runs: it is an object with no internal
            // slots and no own fields, and the ordinary rule decides (`proxy_apply`'s
            // value arms: tests of the value, value relays, String folds).
            Cons::GreaterThan { .. }
            | Cons::IntegerEqual { .. }
            | Cons::PrimEqual { .. }
            | Cons::PrimNoneOf { .. }
            | Cons::TypeofValue { .. }
            | Cons::SameObject { .. }
            | Cons::ProxyArmTarget { .. }
            | Cons::DeclaredArm { .. }
            | Cons::Guard { .. }
            | Cons::Defined { .. }
            | Cons::NotNullish { .. }
            | Cons::NotUndefined { .. }
            | Cons::NotNull { .. }
            | Cons::RecordEntry { .. }
            | Cons::ArrayRecordEntry { .. }
            | Cons::SpreadOther { .. }
            | Cons::SpreadPosSrc { .. }
            | Cons::EventsPart { .. }
            | Cons::SpreadForeign { .. }
            | Cons::TypeIs { .. }
            | Cons::Falsy { .. }
            | Cons::Objects { .. }
            | Cons::TypeofObject { .. }
            | Cons::Brand { .. }
            | Cons::FieldTruthy { .. }
            | Cons::Range { .. }
            | Cons::Plus { .. }
            | Cons::Arith { .. }
            | Cons::ConsoleFormat { .. }
            | Cons::CaseMap { .. }
            | Cons::TextOp { .. }
            | Cons::StoreIndexed { .. }
            | Cons::ElemUndef { .. }
            | Cons::IdxKey { .. }
            | Cons::IdxKeyCall { .. }
            | Cons::IdxOwnKey { .. }
            | Cons::LenIndex { .. }
            | Cons::RestLen { .. }
            | Cons::LenPermuted { .. }
            | Cons::CopyLen { .. }
            | Cons::IndexHole
            | Cons::IndexHoleIn { .. }
            | Cons::IndexKept
            | Cons::ArrayLenArg { .. }
            | Cons::CallableValues { .. }
            | Cons::StackOverride { .. }
            | Cons::NotObjectProto { .. }
            | Cons::NotInstance { .. }
            | Cons::MemberOf { .. }
            | Cons::ObjTagProbe { .. }
            | Cons::TopIfAny { .. }
            | Cons::TopIfTop { .. }
            | Cons::ForInMeet { .. }
            | Cons::ThisInst { .. }
            | Cons::ProtoValues { .. }
            | Cons::CreateProto { .. }
            | Cons::ProtoObjects { .. }
            | Cons::ProtoGiven { .. }
            | Cons::ParentGiven { .. }
            | Cons::DefineAnyKey { .. }
            | Cons::DefineKeyed { .. }
            | Cons::DeleteKeyed { .. }
            | Cons::DeleteEnumWhen { .. }
            | Cons::SuperFrom { .. }
            | Cons::ReflectRecv { .. }
            | Cons::Super { .. }
            | Cons::StrIndex { .. }
            | Cons::StrSubstring { .. }
            | Cons::StrAt { .. }
            | Cons::StrReplace { .. }
            | Cons::StrSplit { .. }
            | Cons::ClassReplace { .. }
            | Cons::Captures { .. }
            | Cons::ArgInto { .. }
            | Cons::RetInto { .. }
            // Rule JSON-TOJSON: the Proxy as the value of `toJSON`: the rule only
            // asks whether it is callable; its [[Call]] is the touch's own call.
            | Cons::JsonOwn { .. }
            | Cons::UnnamedSet { .. } => ProxyOperand::Value,
            // No internal method of the Proxy runs, and the rule does nothing on it
            // (`proxy_apply`: InterpRuns holds the global object only; an
            // observation, a throw region; prototype-closure rules that read builtin
            // prototypes, holder accessors or ⊤; a literal's birth field; ENUM3's
            // any-key value watch, PXENUMV).
            Cons::InterpRuns { .. }
            | Cons::RestSpread { .. }
            | Cons::Identity { .. }
            | Cons::MapKeyed { .. }
            | Cons::Detached
            | Cons::WalkLive
            | Cons::Raise { .. }
            | Cons::HandRaise { .. }
            | Cons::ProtoMethods { .. }
            | Cons::AnyAccessors { .. }
            | Cons::StoreTopProto { .. }
            | Cons::ClassBindingGet { .. }
            | Cons::ClassBindingSet { .. }
            | Cons::BirthField { .. }
            | Cons::EnumKeyAny { .. } => ProxyOperand::Value,
            // Rule PX-VIEW: the argument of a TypedArray / DataView / Buffer.from
            // constructor. 23.2.5.1 step 6.b tests the argument's own internal slots
            // ([[TypedArrayName]], [[ArrayBufferData]]) without a trap; a Proxy has
            // neither (10.5: [[ProxyHandler]] and [[ProxyTarget]] only, never
            // forwarded), so it is the "other object" case: a fresh buffer
            // (`js_typed_array_new`: a Proxy cell is in neither registry). Its
            // @@iterator, "length" and index reads are the node's own Load rules.
            Cons::ViewedBuffer { .. } => ProxyOperand::Value,
            // Rule PX-VIEW: the same argument, tested for typed storage (B1): a Proxy
            // is none, as above.
            Cons::ShareBuffer { .. } => ProxyOperand::Value,
            // R-B1-CONV's watch: a Proxy there is no native, and marks.
            Cons::ConvBufferWatch { .. } => ProxyOperand::Value,
            // A failed `x instanceof ArrayBuffer`: perry-runtime answers it by the
            // buffer brand of the Proxy's target (`instanceof_dispatch` unwraps a Proxy
            // to its target, no trap), never by OrdinaryHasInstance; the ordinary rule
            // lets every non-buffer token through, a superset of that.
            Cons::NotBuffer { .. } => ProxyOperand::Value,
            // The callee value of an own-test predicate, tested by identity: a Proxy
            // is no own-test function and refutes; its call is the call rule's.
            Cons::OwnTest { .. } => ProxyOperand::Value,
            // A refutation marker: its replay adds the ordinary read on the object
            // node (`own_gate`), where a Proxy reaches the IdxLoad arm.
            Cons::OwnGate { .. } => ProxyOperand::Value,
            // Values a store puts into own instances, OwnOnly's receiver-rooted store
            // and StoreOut's contract store: value flows, no internal method of the
            // stored value runs. StoreOut's publication to the reader is the contract
            // check's (`publish_result`), as for every value of this unit.
            Cons::CallerValue { .. } | Cons::OwnOnly { .. } | Cons::StoreOut { .. } => {
                ProxyOperand::Value
            }
            // The `this` of a literal's method closures: a Proxy is no closure; its
            // [[Call]] (10.5.12) binds thisArg at each call (`bind_via`, `proxy_call`).
            Cons::ThisFrom { .. } => ProxyOperand::Value,
            // Template bookkeeping: a Proxy has no template; its keys are its
            // target's, which the forwarded store gives.
            Cons::AddsKeys => ProxyOperand::Value,
            // Rule PXTRAP: a Proxy key of a computed literal key that an `Object.assign`
            // copy may Set as "__proto__" (OwnProtoKey): ToPropertyKey ran where the key
            // was evaluated (the key node's Implicit ToPrimitive, the traps'
            // `proxy_to_primitive`); the ordinary rule takes any object key as one that
            // may be "__proto__" (`key_may_be_proto`). The object of an own computed key
            // (OwnComputedKey) records the key for a later copy of that object; a copy of
            // a Proxy source is its ownKeys / getOwnPropertyDescriptor / get traps
            // (`SpreadFrom`), so the record runs no internal method.
            Cons::DescriptorKey { .. } | Cons::OwnProtoKey { .. } | Cons::OwnComputedKey { .. } => {
                ProxyOperand::Value
            }
            // A for-in body's function values (ForInBody): the rule runs each Func token
            // per value of the subject; a Proxy is none (its [[Call]] is no body run).
            Cons::ForInBody { .. } => ProxyOperand::Value,
            // An internal method of the Proxy runs, its PX model in `proxy_apply`
            // (get/set/has/ownKeys/defineProperty/deleteProperty/getPrototypeOf/apply/
            // construct traps and their forwards, ToPrimitive through the get trap).
            Cons::Load { .. }
            | Cons::ExportsLoad { .. }
            | Cons::OwnValues { .. }
            | Cons::OwnKeys { .. }
            | Cons::OwnNames { .. }
            | Cons::OwnDescriptor { .. }
            | Cons::OwnDescs { .. }
            | Cons::Store { .. }
            | Cons::Call { .. }
            | Cons::CallThis { .. }
            | Cons::New { .. }
            | Cons::NewProgram { .. }
            | Cons::FromArrayLike { .. }
            | Cons::ReflectNew { .. }
            | Cons::ReflectNewTarget { .. }
            | Cons::MCall { .. }
            | Cons::Chain { .. }
            | Cons::TopSink { .. }
            | Cons::RuntimeStore { .. }
            | Cons::Hard { .. }
            | Cons::DeleteKey { .. }
            | Cons::HasProp { .. }
            | Cons::OwnProp { .. }
            | Cons::DeleteIdx { .. }
            | Cons::Meta { .. }
            | Cons::DefineKey { .. }
            | Cons::DefineAll { .. }
            | Cons::Implicit { .. }
            | Cons::HasInstance { .. }
            | Cons::ChainUnion { .. }
            | Cons::EnumChain { .. }
            | Cons::ProtoClosure { .. }
            | Cons::ChainSet { .. }
            | Cons::ChainRecv { .. }
            | Cons::FwdLoad { .. }
            | Cons::FwdStore { .. }
            | Cons::DefineOwn { .. }
            | Cons::AccessorInstall { .. }
            | Cons::ProtoFrom { .. }
            | Cons::ProtoOf { .. }
            | Cons::PlainKey { .. }
            | Cons::IterNext { .. }
            | Cons::NewTargetHard { .. }
            | Cons::IdxLoad { .. }
            | Cons::MapEntryAt { .. }
            | Cons::IdxOwnLoad { .. }
            | Cons::IdxMCall { .. }
            | Cons::ForInKeys { .. }
            | Cons::DeleteEnum { .. }
            | Cons::DeleteSym { .. }
            | Cons::ThisTo { .. }
            | Cons::CallArgs { .. }
            | Cons::Spread { .. }
            | Cons::JsonCopy { .. }
            | Cons::SpreadFrom { .. }
            | Cons::BuiltinCallee
            | Cons::ProxyCallee { .. }
            | Cons::HolderStep { .. } => ProxyOperand::Trap,
            // Rule PXTRAP: an internal method of the Proxy runs, modelled by the PX trap
            // arms in `proxy_apply`: Get( then ) (Fulfil); Get( prototype ) (ProtoKey);
            // ToPropertyDescriptor's has and get of the six fields (DefineDesc); the for-in
            // subject's [[Get]] (EnumLoad); [[Get]] / [[Set]] with Receiver `origin` of a
            // lookup through a Proxy holder (VisitHolders, VisitStop); the [[Call]] of a
            // Proxy getter / setter (Accessor); the traps a for-in body site runs
            // (ForInAcc); ToPropertyKey of a Proxy key, the key node's Implicit
            // ToPrimitive, then a store / install under any key (StoreKeyed,
            // AccessorKeyed); the enumeration traps of a Proxy for-in subject, then a
            // store under any String key (EnumKeyStore); Annex B define / lookup on a
            // Proxy `this` (AnnexBDefine: the defineProperty trap; AnnexBLookup: the
            // getOwnPropertyDescriptor and getPrototypeOf traps).
            Cons::Fulfil { .. }
            | Cons::IterSelf { .. }
            | Cons::ProtoKey { .. }
            | Cons::DefineDesc { .. }
            | Cons::EnumLoad { .. }
            | Cons::VisitHolders { .. }
            | Cons::VisitStop { .. }
            | Cons::Accessor { .. }
            | Cons::ForInAcc { .. }
            | Cons::StoreKeyed { .. }
            | Cons::AccessorKeyed { .. }
            | Cons::EnumKeyStore { .. }
            | Cons::CaptureStack { .. }
            | Cons::AnnexBDefine { .. }
            | Cons::AnnexBLookup { .. } => ProxyOperand::Trap,
            // An internal method of the Proxy runs and no PX model of it is built
            // yet: PXESC (the escape stands in for the trap). Get( prototype ) and
            // [[Construct]] of an `extends` value (NativeParent); IsRegExp and ToString (NotRegExp,
            // RegExpPattern); [[Construct]] (NewNamed, SuperCtor, SuperCtorParent); a
            // native on a Proxy `this` its model does not name (NativeThis; the models
            // that hold for a Proxy `this`, `Object.prototype`'s methods among them,
            // run in `proxy_apply`).
            // RequireSpec: perry-runtime's non-string specifier error
            // (ImportSpec: the fallback's ToString of the specifier)
            // (`describe_received_js`) reads `constructor` and its `name` through the
            // get trap. CjsPublish: `registerPathModule` reads `__perry_cjs_record`
            // and `exports` (`cjs_record_exports`: `js_object_get_field_by_name`, the
            // get trap on a Proxy).
            Cons::NotRegExp { .. }
            | Cons::RegExpPattern { .. }
            | Cons::NativeParent { .. }
            | Cons::NewNamed { .. }
            | Cons::SuperCtor { .. }
            | Cons::SuperCtorParent { .. }
            | Cons::NativeThis { .. }
            | Cons::RequireSpec { .. }
            | Cons::ImportSpec { .. }
            | Cons::CjsPublish { .. } => ProxyOperand::Trap,
            // The operand reaches code the solve does not see (a bound target called
            // with unknown arguments, another unit's method or constructor, another
            // unit's read): the escape is the rule.
            Cons::BoundCall { .. }
            | Cons::ContractThis { .. }
            | Cons::OverrideThis { .. }
            | Cons::HandOver { .. }
            | Cons::Miss { .. } => ProxyOperand::Contract,
        }
    }
}
