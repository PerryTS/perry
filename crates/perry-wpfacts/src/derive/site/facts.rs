use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Verdict {
    /// `length` of receivers that are each an Array exotic object or a
    /// primitive String: an own data property that is never configurable
    /// (ECMA-262 10.4.2, 10.4.3), so neither a delete, `defineProperty`
    /// nor a prototype makes it an accessor or removes it.
    OwnLength,
    /// A member read or method call whose receivers are all of one builtin
    /// family (primitive Strings, Array exotic objects, collections of one
    /// kind, or RegExp objects), whose intrinsic prototype chain defines the key, while no
    /// receiver holds the key as an own property and the program writes
    /// the key onto no builtin prototype, neither itself nor through ⊤
    /// (`native_member`): the read/call names that intrinsic member.
    /// Interpreted code writes no prototype member (owner rule 2026-11-29).
    NativeMember,
    /// HOSTSURF §2.3 (`host::verdict`): a provider's method called, or its
    /// data member read, on host receivers that all resolve the key to the
    /// same holder and member, written by no program store; `nullable`:
    /// `null`/`undefined` beside them (the operation's TypeError).
    HostMember {
        nullable: bool,
    },
    /// The same for a provider accessor's getter (a read).
    HostGet {
        nullable: bool,
    },
    /// The same for a provider accessor's setter (a store).
    HostSet {
        nullable: bool,
    },
    T0Mono,
    T0Set,
    /// Proven in the typed body behind the entry guard on the receiver
    /// binding (design §11.4); the generic body keeps the site.
    E0,
    /// A read or call no value reaches: the receiver's (a value call's
    /// callee's) node holds no value and no primitive at the fixpoint, and
    /// none of its nodes left a value out (`dropped`). The solve is an
    /// inclusion over-approximation of every evaluation, and a function
    /// unknown code can enter holds ⊤ in its parameters and receiver
    /// (`escape_fn_params`), so an empty node means the expression never
    /// produces a value: the site is never reached (ECMA-262 13.3.2: the
    /// member access evaluates its base first). Names no slot or body.
    Dead,
    /// A named read whose receivers are each a prefix-stable fact unit with
    /// no accessor, no [[Prototype]] write (`super_relink`: no `__proto__`
    /// store, no computed store whose key may be `__proto__`), no escape and
    /// no hard operation, whose prototype chain is proven not to hold the
    /// key (the `absent_key` walk over the chain): OrdinaryGet (ECMA-262
    /// 10.1.8.1) finds the key as an own data property, one of the values
    /// stored under it, or reaches the chain's end and gives `undefined`.
    /// Also over an Array exotic object (`array_absent`) and over String,
    /// Number and Boolean primitives (`prim_absent`: GetV's wrapper, 7.3.2)
    /// whose families' chains lack a key nothing writes there
    /// (`family_absent`); `undefined`/`null` beside the primitives are
    /// named as their TypeError arm (the read's own type dispatch).
    OwnDataOrAbsent,
    /// A member read or method call whose receiver node holds only
    /// `undefined` and/or `null` (no object token but closed markers, no ⊤,
    /// no other primitive) and left no value out (`dropped`): evaluating the
    /// member access evaluates its base, then GetValue's ToObject throws a
    /// TypeError before any property lookup (ECMA-262 13.3.2.1, 6.2.5.5,
    /// 7.1.18; for a call 13.3.6.1 throws before the arguments are
    /// evaluated). The site runs (unlike Dead) and names no slot or body.
    Throws,
    /// R9READ6: a read or call whose receivers mix kinds (program class
    /// instances, Arrays and typed arrays, String / Number / Boolean
    /// primitives), each decided by the proof its own kind has alone: an
    /// own data slot, a constant prototype member, an absent key
    /// (`undefined`), the intrinsic member of its builtin family
    /// (`native_arm`), one of a closed set of bodies, or, for a call, the
    /// TypeError of calling `undefined` where its chain lacks the key
    /// (7.3.14). The operation's own type dispatch (7.3.2 GetV, 7.1.18
    /// ToObject, 10.1.8.1 OrdinaryGet) tells the kinds apart at run time.
    /// Count-only: no consumer lowers it (codegen keeps the generic path,
    /// no quiet read, no check-mode claim).
    PerKind,
    /// A value call whose callee set is exactly one builtin function object
    /// (one `BuiltinFn` token, nothing else, no ⊤, no primitive): the call
    /// is that intrinsic's [[Call]] (ECMA-262 7.3.13 Call, 10.3.1). A program
    /// store of another value onto the member it was read from adds that
    /// value to the callee node. Only while no unknown code exists
    /// (`!realm_held`): unknown code holds the realm (9.3) and may replace
    /// the member (the intrinsics' members are writable, 10.4.1 / 17), a
    /// write the solve does not replay into the read (`realm_hold_tok`).
    /// Whole-program solves only. `receivers` names the intrinsic.
    IntrinsicCall,
    /// A named read whose receivers are all module namespace exotic objects
    /// of the program's own modules, under a name each module exports
    /// itself (`ns_own`) or one `export *` resolves to (`resolve_export`,
    /// ResolveExport 16.2.1.6.3: never ambiguous): [[Get]] gives the export
    /// binding's current value, `GetBindingValue` of the module's binding
    /// (ECMA-262 10.4.6.8). No code writes a namespace ([[Set]] 10.4.6.9 and
    /// [[DefineOwnProperty]] 10.4.6.6 change nothing, [[Prototype]] is null
    /// and fixed, 10.4.6.1-2), unknown code holding it included: exact under
    /// a held realm. The claim is the binding, not a value: an `export let`
    /// its module reassigns is read live.
    NsExport,
    /// ACCSITE1 P2: a named read (the GetValue of a compound too) whose key,
    /// on every receiver, OrdinaryGet (ECMA-262 10.1.8.1) finds as ONE
    /// accessor property of a program prototype, the same getter function
    /// for all: no receiver can own the key (no birth key, no store, no
    /// computed store, no own accessor), no data property and no other
    /// definition of it sits on the chain before that holder, no prototype
    /// on the way is escaped or hard. The read is [[Call]] of the getter
    /// with `this` = the receiver (`targets`).
    AccessorGet,
    /// The same for a named store: OrdinarySet (10.1.9.2) finds the
    /// accessor and calls its one setter with the receiver (`targets`).
    AccessorSet,
    /// A named store whose receivers are program class instances that lack
    /// the key and whose chains lack it (`absent_key`): OrdinarySet creates
    /// an own data property (10.1.9.2 step 2.c-e). Unproven in round one
    /// (owner D1): no direct lowering exists.
    AddsKey,
    /// R9BIRTH4 (owner 2026-11-15): a named store whose receiver set is ONE
    /// program object, a class's prototype object or its class constructor
    /// (`known_object_store`), where OrdinarySet (ECMA-262 10.1.9.2) adds
    /// or overwrites an own data property of that object: no accessor of the
    /// key on it or its chain, no builtin member of the key on the chain,
    /// never frozen, sealed, non-extensible, given a defined key, relinked or
    /// held by unknown code. Counted proven in its own column ("known-object
    /// stores"); the emitted store stays the generic one.
    KnownObjectStore,
    /// PROXY3 (owner 2026-11-16: trap sites count as proven, in their own
    /// column): a read, call or named store whose receivers are all Proxy
    /// objects of `new Proxy( t, h )` that the solver modeled
    /// (`solve/proxy.rs`): the operation calls the trap read
    /// from the program handler `h` with `this = h` and the spec arguments
    /// (ECMA-262 10.5.8 [[Get]], 10.5.9 [[Set]]), or forwards to `t`, and
    /// both are in the solve. The emitted operation stays the generic one
    /// (the runtime's Proxy dispatch).
    ProxyTrap,
    No(String),
}

/// ACCSITE1 D2: the access a site record names; one record for every
/// member access, no separate store table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Access {
    /// A read, or a call (`is_call`).
    #[default]
    Read,
    /// A named store `o.k = v` or a compound's PutValue (13.15.2-3);
    /// `strict`: a failed [[Set]] throws (10.1.9, 13.15.2 PutValue step 5.d).
    /// `uint_value`: the stored value is a Number literal that is an integer
    /// in 0 ..= 2^32 - 1 (R9STORE6: `ArraySetLength` runs no user code).
    Set { strict: bool, uint_value: bool },
    /// A compound's GetValue (13.15.3 step 2), at the store's offset.
    UpdateGet,
}

impl Access {
    /// A store site or a compound's read: the "stores" column.
    pub fn is_store(self) -> bool {
        !matches!(self, Access::Read)
    }
}

#[derive(Clone, Debug)]
pub struct SiteFacts {
    /// Observational solve identity. Never read by a proof or digest.
    pub(crate) diagnostic_unit: Option<String>,
    /// Observational: per function copy holding the site, its verdict.
    pub(crate) diagnostic_copies: Vec<(String, Verdict)>,
    pub module: u32,
    pub byte_offset: u32,
    pub key: String,
    pub is_call: bool,
    pub access: Access,
    pub receivers: Vec<String>,
    /// The unguarded solved values, before a verdict's entry-guard refinement.
    pub receiver_values: Vec<ReceiverValue>,
    pub receiver_prims: u16,
    pub top: bool,
    pub verdict: Verdict,
    /// The shared method-call elision and its optional exact-route proof.
    pub(crate) method_call: Option<dispatch::MethodCallCertificate>,
    /// The audited named builtin route, including its runtime protocols.
    pub(crate) builtin_dispatch: bool,
    /// MATHB1: a call whose receiver (a member call) or callee (a value
    /// call) names a builtin namespace member: is the callee exactly the
    /// original builtin ([`namespace_callee`])? `None`: no namespace member.
    pub intrinsic_callee: Option<IntrinsicCallee>,
    /// HASOWN7: a named read whose evaluation runs no code and completes
    /// normally at every copy ([`super::super::pure_read`]): reading it
    /// only for its effects may be left out.
    pub pure_read: bool,
    /// R-KNOWN-READ: the one value the read gives (`super::super::known_read`).
    pub known_read: Option<KnownRead>,
    /// MAPMIXED R-KIND-ARM ([`super::map_arm`]): a call whose every heap
    /// receiver of a cell kind other than an ordinary object is a realm-born
    /// Map on which the member is the intrinsic one; the ordinary objects
    /// beside are program objects allocated as ordinary cells.
    pub(crate) map_arm: bool,
    pub fixed_shape: bool,
    /// A call site: the bodies its callee set holds (every body, sorted;
    /// empty when the set holds anything that is not a body).
    pub targets: Vec<String>,
    /// The HIR identity `(module, function id)` of each body in `targets`,
    /// sorted (`field_read_calls`).
    pub target_fns: Vec<(u32, u32)>,
    /// ONCHG2: a `T0Mono` / `T0Set` call whose callee set is only compiled
    /// closures and function declarations: each as a plain body codegen can
    /// call through the loaded function object (`bindings::BodyRef`), sorted.
    /// Empty when a body in `targets` is a method, a body without a HIR id
    /// or the set is no set of bodies.
    pub target_bodies: Vec<crate::bindings::BodyRef>,
    /// R-PROTO-CALL: the one body a `T0Mono` / `T0Set` call runs whose method
    /// every receiver finds on its prototype chain (`super::proto_call`). The
    /// receiver may also be `undefined` / `null`, never another primitive.
    pub proto_body: Option<crate::bindings::BodyRef>,
    /// A `T0Mono` / `T0Set` call whose every receiver resolves the key to the
    /// one method its class (or an ancestor) declares under it: no own value,
    /// no write to a prototype on the way. The receiver's class alone then
    /// names the body (`closed_methods`).
    pub closed_methods: bool,
    /// A `closed_methods` call whose every receiver is a class instance: per
    /// receiver class id, the holder class and the body the key resolves to,
    /// sorted by class id, one entry per class (`closed_methods.rs`). Empty
    /// otherwise. A switch on the receiver's class id calls these bodies.
    /// These are not all the receiver classes where `class_absent` has some.
    pub class_targets: Vec<crate::derive::ClassTarget>,
    /// R-ABSENT-ARM: beside `class_targets`, the receiver class ids whose
    /// instances lack the key on themselves and their whole chain for their
    /// life (sorted): the call throws a TypeError there after its arguments.
    /// Only with `class_targets`, never with `closed_methods`; no class id is
    /// in both. A `PerKind` call has targets only beside these.
    pub class_absent: Vec<u32>,
    /// `AccessorGet` / `AccessorSet`: the program class id whose prototype
    /// holds the one accessor function in `targets` (the class template its
    /// `this` belongs to). Codegen calls that class's accessor directly.
    /// A `T0Mono` / `T0Set` call whose callee set is one body: the class whose method it is (its
    /// `this` template's class); codegen calls that body directly with the
    /// receiver as `this` (ECMA-262 13.3.6.2, 7.3.14 Call).
    pub holder_class: Option<u32>,
    /// DECISIONS 225: the bodies holding the site, in its module (HIR
    /// function id, and for a synthetic context its name; `Model::act_key`).
    pub bodies: Vec<(u32, String)>,
}

/// DESIGN-native-dispatch §2: the dispatcher obligation of a named member
/// call: Get-then-Call of `key` on every receiver the solve gives the site,
/// unguarded (an entry guard's refinement is no linker proof).
#[derive(Clone, Copy, Debug)]
pub struct DispatchObligation<'a> {
    pub key: &'a str,
    pub receivers: &'a [ReceiverValue],
    pub prims: u16,
    /// A HIR-specialized member op: its variant (`None`: a named site).
    pub op: Option<&'a str>,
    /// A namespace member op: the namespace, a direct call.
    pub namespace: Option<&'a str>,
    /// The op's fallback edge into the dispatcher can be taken
    /// ([`crate::MemberOpFacts::redispatch`]); named calls require a
    /// certificate for the actual lowering, including every failed guard.
    pub redispatch: bool,
}
