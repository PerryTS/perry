//! The memoized `Array.prototype` / `Object.prototype` / `Function.prototype`
//! addresses (#6981, #10497), **one set per thread** (#7988).
//!
//! Three `usize` cells and the algebra over them: lazy resolution from
//! `globalThis`, healing through the GC forwarding chain, and the registered
//! root scanner that lets a relocating cycle rewrite them.
//!
//! Split out of `indexing.rs` because it is one subject with one invariant —
//! *every cell an accessor reads is a cell the collector rewrites* — and that
//! invariant is easiest to keep true when the cells, the accessors and the
//! scanner are the only things in the file (and it kept `indexing.rs` under
//! `scripts/check/check_file_size.sh`'s 2000-line cap).
//!
//! # Why the cells are PER-THREAD (#7988)
//!
//! Both cells hold a **raw address of an object in a thread-local arena**, and
//! the realm they name is per-thread: `js_get_global_this` bootstraps
//! `THREAD_GLOBAL_THIS` once *per thread*, so every `perry/thread` agent has
//! its own `Array.prototype` and its own `Object.prototype` in its own heap.
//! When the cells were process-global `AtomicUsize` statics they missed only
//! once *per process*, so the first thread to touch either intrinsic decided
//! the value for every other agent, with three consequences:
//!
//!   1. **Wrong identity.** [`object_prototype_addr_matches`] on agent B
//!      compared B's objects against *A's* `Object.prototype`, so B's own
//!      intrinsic was never recognised. `array_oob_prototype_get`'s hole/OOB
//!      fallbacks and the typed-feedback guards that consult it silently took
//!      the other branch on every thread but the first — B's
//!      `Object.prototype[7] = v` never even flipped `OBJECT_PROTO_HAS_INDEX`,
//!      because the write hook's "is this the prototype?" test compared against
//!      a foreign address.
//!   2. **Unattributed dereference.** [`heal_prototype_addr`] reads the cached
//!      address's `GcHeader` from *any* thread, and `note_array_index_write`
//!      calls it on every indexed array write. A's collector can sweep or move
//!      that object, and A's arena blocks are `dealloc`'d at thread exit, so
//!      the read was on memory the reading thread had no claim to.
//!   3. **Cross-thread root rewrite.** [`scan_prototype_addr_cache_roots_mut`]
//!      is registered per thread and *writes* the cell with **its own**
//!      to-space address, so agent B's collector could overwrite a cell naming
//!      A's heap with a B-heap address.
//!
//! All three are structural once the storage is per-thread: a cell only ever
//! holds an address this thread allocated, healed by this thread's forwarding
//! chain and rewritten by this thread's collector.
//!
//! # Why a thread-local is affordable here
//!
//! [`crate::perry_thread_local`] is not `std::thread_local!`: the address of
//! the value lands in this thread's [`crate::tls_hot::HotTls`] cache, which on
//! Apple aarch64 is reached with an `mrs` plus two loads that LLVM CSEs across
//! the enclosing function — not the out-of-line `_tlv_get_addr` call that made
//! "Darwin has no local-exec TLS" the recorded objection to this fix (#7955).
//! Both intrinsics share ONE declaration (an array indexed by
//! [`ARRAY_PROTO_CACHE`] / [`OBJECT_PROTO_CACHE`]) so a function that consults
//! both — `array_oob_prototype_get` does — pays one resolution, not two.

use std::cell::Cell;

/// How many intrinsic prototype addresses one realm memoizes.
///
/// This is the length of BOTH the per-thread cell array and the builtin-name
/// table below, and the root scanner iterates the cell array itself, so
/// "a cell an accessor reads that the collector never rewrites" — the #6981
/// defect — is not representable. Adding a third memoized intrinsic address
/// means bumping this and adding a row to [`PROTOTYPE_ADDR_BUILTINS`]; it is
/// then covered by both halves automatically.
const PROTOTYPE_ADDR_CACHE_COUNT: usize = crate::tls_hot::INLINE_PROTOTYPE_ADDR_ROWS;

/// Row index of the `Array.prototype` cell.
const ARRAY_PROTO_CACHE: usize = 0;
/// Row index of the `Object.prototype` cell.
const OBJECT_PROTO_CACHE: usize = 1;
/// Row index of the `Function.prototype` cell (#10497).
const FUNCTION_PROTO_CACHE: usize = 2;
/// Row indices of the primitive wrappers' prototypes (#11910): the method
/// call site asks whether a primitive receiver's chain holds a getter.
const STRING_PROTO_CACHE: usize = 3;
const NUMBER_PROTO_CACHE: usize = 4;
const BOOLEAN_PROTO_CACHE: usize = 5;

/// **THIS THREAD's** lazily-memoized intrinsic prototype addresses, indexed
/// by [`ARRAY_PROTO_CACHE`] / [`OBJECT_PROTO_CACHE`]. `usize::MAX` marks a
/// row as not-yet-computed.
///
/// Row 0 is `Array.prototype`. An out-of-bounds element read on an ordinary
/// array must fall through to `Array.prototype[index]` (ECMA-262
/// OrdinaryGet → prototype chain), but in real code nobody adds numeric
/// indices to `Array.prototype`, so the hot OOB path stays one load until
/// the (rare) write flips `ARRAY_PROTO_HAS_INDEX`.
///
/// Row 1 is `Object.prototype`: a numeric index installed there
/// (`Object.prototype[2] = 2`, or a defineProperty accessor) shows through
/// array HOLES and OOB reads (chain: arr → Array.prototype →
/// Object.prototype; test262 concat/S15.4.4.4_A3_T3). Consulted by the
/// typed-feedback guards and the hole/OOB read fallbacks.
///
/// Row 2 is `Function.prototype` (#10497). The universal method dispatcher's
/// own-override check asks `js_object_has_own`, which asks "is this receiver
/// %Function.prototype%?" on every dispatched call, so the answer is memoized instead of
/// looked up by name on `globalThis.Function` (#11464). The identity is fixed per realm:
/// `Function.prototype` is installed `{writable:false, configurable:false}`
/// (`populate_global_this_builtins`), and mutating the object — adding or
/// replacing `call`/`apply`/`bind`, `Object.setPrototypeOf` on it or on any
/// function — changes its KEYS, never which object it is. Those keys are still
/// read through the ordinary property path by every caller; only the identity
/// is memoized. The row is primed at the end of `populate_global_this_builtins`
/// ([`prime_prototype_addr_cache`]), so a later `globalThis.Function = X`
/// (writable per spec) cannot make it name `X.prototype`: it always names the
/// realm's intrinsic, which is what every caller means by %Function.prototype%.
///
/// ***THESE ARE RAW ADDRESSES OF MOVABLE OBJECTS*** (#6981).
/// `Array.prototype` relocates two different ways, and BOTH leave the cache
/// pointing at a `GC_FLAG_FORWARDED` stub while every reader resolves its
/// own receiver through `clean_arr_ptr` (which follows forwarding):
///
///   1. `js_array_grow` — an indexed write past the dense capacity
///      (`Array.prototype[300] = v`) reallocates and forwards the old head;
///   2. the copying young-gen minor — it evacuates the prototype and
///      forwards.
///
/// A stale cache is not merely a wrong value: `array_oob_prototype_get`'s
/// self-recursion guard is `proto != receiver`, and after a move those are
/// two different addresses **for the same object**, so the guard stops
/// firing and `js_array_get_f64` ⇄ `array_oob_prototype_get` recurse until
/// the stack guard page (SIGSEGV, "excessive recursion"). Hence the two
/// defences below: [`memoized_prototype_addr`] resolves the forwarding
/// chain and self-heals, and [`scan_prototype_addr_cache_roots_mut`] lets
/// the collector rewrite the slot so the address stays live even once the
/// from-space stub is recycled.
///
/// The rows live INLINE in this thread's [`crate::tls_hot::HotTls`]: they are
/// consulted on every indexed array write, and a generic hot slot cost one
/// more dependent load than the value itself.
#[inline(always)]
/// This thread's `Object.prototype` cell (the collector rewrites it; it holds
/// `usize::MAX` until resolved), for the unknown-receiver probe, which reads
/// it through the agent's shape directory instead of a thread-local access.
pub(crate) fn object_prototype_cell() -> *const usize {
    prototype_addrs()[OBJECT_PROTO_CACHE].as_ptr()
}

fn prototype_addrs() -> &'static [Cell<usize>; PROTOTYPE_ADDR_CACHE_COUNT] {
    &crate::tls_hot::hot().prototype_addrs
}

/// The `globalThis` builtin whose `.prototype` fills each row of
/// [`PROTOTYPE_ADDRS`], in the same order.
///
/// The pairing is POSITIONAL rather than two hand-written accessors so that the
/// second fact a reader has to trust — "each accessor resolves the builtin its
/// cell is named for" — is established by construction instead of by a test
/// that has to mutate a process-global to observe it (#7955).
static PROTOTYPE_ADDR_BUILTINS: [crate::object::BuiltinConstructorIdentity;
    PROTOTYPE_ADDR_CACHE_COUNT] = [
    crate::object::BuiltinConstructorIdentity::Array,
    crate::object::BuiltinConstructorIdentity::Object,
    crate::object::BuiltinConstructorIdentity::Function,
    crate::object::BuiltinConstructorIdentity::String,
    crate::object::BuiltinConstructorIdentity::Number,
    crate::object::BuiltinConstructorIdentity::Boolean,
];

/// How many intrinsic entries a realm has: one per builtin declaration
/// (`BuiltinConstructorIdentity`, 1-based).
const INTRINSIC_ENTRY_COUNT: usize = crate::object::GLOBAL_THIS_BUILTIN_CONSTRUCTORS.len();

/// The realm's [[Intrinsics]] for builtin prototypes: `%Date.prototype%`,
/// `%TypeError.prototype%`, `%Set.prototype%`, … — the object each family's
/// instances inherit from, recorded when the realm binds `globalThis.<Name>`
/// (`populate_global_this_builtins`). A later `globalThis.<Name> = X` replaces
/// the writable binding only; every "what does this builtin inherit from"
/// question is answered here, never through that binding.
///
/// The same entry holds the family's original constructor (`%Date%`,
/// `%Array%`, …): every "is this the builtin itself" question
/// (`C === %Promise%`, `Array.prototype`'s own `constructor`) and every
/// inherited `<instance>.constructor` answer reads it, never the binding.
///
/// One entry per [`crate::object::BuiltinConstructorIdentity`], all-zero
/// (unrecorded) at birth, so it lives in the zero-filled
/// [`crate::state::RuntimeState`] and costs nothing before the realm exists.
/// The cells hold raw addresses of movable objects and follow the same
/// algebra as the hot rows above: healed through the forwarding chain on
/// read, rewritten by [`scan_prototype_addr_cache_roots_mut`].
pub(crate) struct RealmIntrinsics {
    entries: [IntrinsicEntry; INTRINSIC_ENTRY_COUNT],
    /// The restricted `callee` accessor pair of every strict arguments object
    /// (CreateUnmappedArgumentsObject: %ThrowTypeError% as getter and setter),
    /// born with the first one. Same cell algebra as the entries.
    restricted_callee_pair: Cell<usize>,
    /// %Array.prototype.values% (slot 2 of every arguments object), noted
    /// when Array.prototype installs it.
    array_values: Cell<usize>,
    /// %Array.prototype.toString%: made by whichever of Array's birth and
    /// `%TypedArray%.prototype`'s build comes first, since the latter owns
    /// the same function object (ECMA-262 §23.2.3.33) before Array is born.
    array_to_string: Cell<usize>,
    /// The realm's original namespace objects (`%Temporal%`,
    /// `%WebAssembly%`, …), one per `GLOBAL_THIS_BUILTIN_NAMESPACES` row,
    /// recorded once when the realm binds `globalThis.<Name>`. A later
    /// `globalThis.<Name> = X` replaces the writable binding only; the
    /// runtime's own "the builtin namespace" questions read these. Same cell
    /// algebra as the entries.
    namespaces: [Cell<usize>; NAMESPACE_ENTRY_COUNT],
    /// The realm's original global functions (`%parseFloat%`,
    /// `%parseInt%`, ...), one per `GLOBAL_THIS_BUILTIN_FUNCTIONS` row,
    /// recorded when the thread's realm binds them: a family born later
    /// (`Number.parseFloat`) reads the intrinsic, never the writable
    /// binding. Same cell algebra as the entries.
    functions: [Cell<usize>; FUNCTION_ENTRY_COUNT],
}

/// How many global-function intrinsics a realm has.
const FUNCTION_ENTRY_COUNT: usize = crate::object::GLOBAL_THIS_BUILTIN_FUNCTIONS.len();

fn function_cell(name: &str) -> Option<&'static Cell<usize>> {
    let index = crate::object::GLOBAL_THIS_BUILTIN_FUNCTIONS
        .iter()
        .position(|listed| *listed == name)?;
    Some(&crate::state::state().realm_intrinsics.functions[index])
}

/// Record this realm's original global function `name` (its address).
pub(crate) fn note_realm_function(name: &str, addr: usize) {
    if let Some(cell) = function_cell(name) {
        if addr != 0 && cell.get() == 0 {
            cell.set(addr);
        }
    }
}

/// This realm's original global function `name` as a value, `undefined`
/// before the realm binds it. Never reads the (writable) global binding.
pub(crate) fn realm_function_value(name: &str) -> f64 {
    let addr = match function_cell(name) {
        Some(cell) => match cell.get() {
            0 => 0,
            addr => heal_prototype_addr(cell, addr),
        },
        None => 0,
    };
    if addr == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    crate::value::js_nanbox_pointer(addr as i64)
}

/// How many namespace intrinsics a realm has: one per global namespace row.
const NAMESPACE_ENTRY_COUNT: usize = crate::object::GLOBAL_THIS_BUILTIN_NAMESPACES.len();

fn namespace_cell(name: &str) -> Option<&'static Cell<usize>> {
    let index = crate::object::GLOBAL_THIS_BUILTIN_NAMESPACES
        .iter()
        .position(|listed| *listed == name)?;
    Some(&crate::state::state().realm_intrinsics.namespaces[index])
}

/// Record this realm's original namespace object `name` (its address). The
/// first realm populated on a thread owns the cells, as it owns the entries
/// ([`note_realm_intrinsic`]). No-op for a name that is no global namespace.
pub(crate) fn note_realm_namespace(name: &str, addr: usize) {
    let Some(cell) = namespace_cell(name) else {
        return;
    };
    if addr != 0 && cell.get() == 0 {
        cell.set(addr);
    }
}

/// Is the object at `addr` one of this realm's original namespace objects?
pub(crate) fn is_realm_namespace(addr: usize) -> bool {
    let cells = &crate::state::state().realm_intrinsics.namespaces;
    cells.iter().any(|cell| match cell.get() {
        0 => false,
        noted => heal_prototype_addr(cell, noted) == addr,
    })
}

/// This realm's original namespace object `name` as a value (`%Temporal%`),
/// `undefined` before the realm binds it or for a name that is no global
/// namespace. Never reads the (writable) global binding.
pub(crate) fn realm_namespace_value(name: &str) -> f64 {
    let addr = match namespace_cell(name) {
        Some(cell) => match cell.get() {
            0 => 0,
            addr => heal_prototype_addr(cell, addr),
        },
        None => 0,
    };
    if addr == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    crate::value::js_nanbox_pointer(addr as i64)
}

/// This realm's %Array.prototype.values%, 0 before Array.prototype is built.
pub(crate) fn realm_array_values_addr() -> usize {
    let cell = &crate::state::state().realm_intrinsics.array_values;
    match cell.get() {
        0 => 0,
        addr => heal_prototype_addr(cell, addr),
    }
}

/// [`realm_array_values_addr`] in line, for a birth that stores it on every
/// call (the arguments object's slot 2): the same cell and the same heal,
/// with the forwarding resolution out of line.
#[inline(always)]
pub(crate) fn realm_array_values_addr_inline() -> usize {
    let cell = &crate::state::state().realm_intrinsics.array_values;
    match cell.get() {
        0 => 0,
        addr if unforwarded_prototype_addr(addr) => addr,
        addr => heal_prototype_addr(cell, addr),
    }
}

/// Is this realm's %Array.prototype.values% not built yet? (The bare cell
/// read: no healing, nothing to move.)
#[inline]
pub(crate) fn realm_array_values_unbuilt() -> bool {
    crate::state::state().realm_intrinsics.array_values.get() == 0
}

/// Record this realm's %Array.prototype.values%: a birth of the thread's
/// realm only ([`RealmBirthScope`]). Another realm's Array birth would
/// otherwise name its function in the thread's cell, and the thread's
/// arguments objects would take it (and, before the thread's Array is
/// born, skip that birth).
pub(crate) fn note_realm_array_values(addr: usize) {
    if !birth_writes_thread_entries() {
        return;
    }
    crate::state::state()
        .realm_intrinsics
        .array_values
        .set(addr);
}

/// This thread realm's %Array.prototype.toString%, 0 before either owner
/// has made it.
pub(crate) fn realm_array_to_string_addr() -> usize {
    let cell = &crate::state::state().realm_intrinsics.array_to_string;
    match cell.get() {
        0 => 0,
        addr => heal_prototype_addr(cell, addr),
    }
}

/// Record this realm's %Array.prototype.toString%: a birth of the thread's
/// realm only, as [`note_realm_array_values`].
pub(crate) fn note_realm_array_to_string(addr: usize) {
    if birth_writes_thread_entries() {
        crate::state::state()
            .realm_intrinsics
            .array_to_string
            .set(addr);
    }
}

/// This realm's restricted-`callee` accessor pair, 0 before the first strict
/// arguments object is born.
pub(crate) fn realm_restricted_callee_pair_addr() -> usize {
    let cell = &crate::state::state()
        .realm_intrinsics
        .restricted_callee_pair;
    match cell.get() {
        0 => 0,
        addr => heal_prototype_addr(cell, addr),
    }
}

/// Record this realm's restricted-`callee` accessor pair (0 resets it).
pub(crate) fn note_realm_restricted_callee_pair(addr: usize) {
    crate::state::state()
        .realm_intrinsics
        .restricted_callee_pair
        .set(addr);
}

/// One builtin's realm intrinsics: its constructor, its prototype and, for
/// a runtime family that declares one, the layout its instances are born on.
struct IntrinsicEntry {
    prototype: Cell<usize>,
    constructor: Cell<usize>,
    /// The ShapeId of the family's declared instance layout, minted from its
    /// key list when the family's prototype is created (0: none declared).
    /// A pointer-free word: the shape record is held for the agent's life.
    instance_layout: Cell<u32>,
}

fn intrinsic_entry(identity: crate::object::BuiltinConstructorIdentity) -> &'static IntrinsicEntry {
    &crate::state::state().realm_intrinsics.entries[identity as usize - 1]
}

/// Record this realm's intrinsic prototype and constructor of `identity`
/// (either may be 0: a builtin without a prototype object). The first realm
/// populated on a thread owns the entries, as it owns the hot rows
/// ([`prime_prototype_addr_cache`]).
pub(crate) fn note_realm_intrinsic(
    identity: crate::object::BuiltinConstructorIdentity,
    prototype: usize,
    constructor: usize,
) {
    let entry = intrinsic_entry(identity);
    if prototype != 0 && entry.prototype.get() == 0 {
        entry.prototype.set(prototype);
        crate::object::typed_array_chain::cells::note_kind_prototype(identity, prototype);
    }
    if constructor != 0 && entry.constructor.get() == 0 {
        entry.constructor.set(constructor);
    }
}

crate::perry_thread_local! {
    /// Set while a family birth of a realm other than the thread's (a `vm`
    /// context, or a realm populated before the thread's own) is running.
    static FOREIGN_REALM_BIRTH: Cell<bool> = const { Cell::new(false) };
}

/// The realm of the family birth running on this thread, for the noters a
/// birth reaches without its realm global in hand (the instance layout a
/// prototype's member install declares, %Array.prototype.values%): only a
/// birth of the thread's own realm writes the thread's entries (R-V, the
/// same `is_thread_realm_global` gate as [`note_realm_intrinsic`]'s
/// callers). Restores the enclosing birth's realm when it drops: a birth of
/// one realm can birth a family of the other.
pub(crate) struct RealmBirthScope {
    outer: bool,
}

impl RealmBirthScope {
    pub(crate) fn enter(thread_realm: bool) -> Self {
        RealmBirthScope {
            outer: FOREIGN_REALM_BIRTH.with(|c| c.replace(!thread_realm)),
        }
    }

    /// Keep the current realm: restore it when this drops, whatever the
    /// births inside set (a trapped population's guard).
    pub(crate) fn keep() -> Self {
        RealmBirthScope {
            outer: FOREIGN_REALM_BIRTH.with(Cell::get),
        }
    }
}

impl Drop for RealmBirthScope {
    fn drop(&mut self) {
        FOREIGN_REALM_BIRTH.with(|c| c.set(self.outer));
    }
}

/// Does the family birth running on this thread (if any) write the thread's
/// entries? True outside every birth.
#[inline]
pub(crate) fn birth_writes_thread_entries() -> bool {
    !FOREIGN_REALM_BIRTH.with(Cell::get)
}

/// Declare the instance layout `word` of family `identity`, whose prototype
/// `prototype` is being created. Only a birth of the thread's realm declares
/// it, once (the prototype and constructor cells' rule); `false`, storing
/// nothing, for any other realm's prototype. A realm populated before the
/// thread's own family is born would otherwise name its prototype in the
/// thread's layout: the thread's birth would then skip its own, and every
/// thread instance would inherit from the other realm's prototype and keep
/// that realm alive.
pub(crate) fn note_realm_instance_layout(
    identity: crate::object::BuiltinConstructorIdentity,
    prototype: usize,
    word: u32,
) -> bool {
    if !birth_writes_thread_entries() {
        return false;
    }
    let entry = intrinsic_entry(identity);
    let owner = entry.prototype.get();
    if entry.instance_layout.get() != 0 || (owner != 0 && owner != prototype) {
        return false;
    }
    entry.instance_layout.set(word);
    true
}

/// The thread's birth of `identity` unwound before it published the
/// family's prototype: forget what it noted on the way, so the next ask
/// births the family whole and nothing names the abandoned prototype. A
/// published family keeps everything.
///
/// - Its declared instance layout: the entry's word, and the external
///   carrier mark that kept the layout's descriptor alive (a full trace now
///   retires it; no receiver carries it).
/// - Array's %Array.prototype.values%.
/// - The identity words of `unwritten_serials` (0 = none), the family's
///   reserved serials whose word was unwritten when the birth began: the
///   birth named the abandoned prototype (Array's: its holder of named
///   properties) there first, and a written word is never named again
///   (`name_first_realm_prototype`). Zeroing one is a plain store of a
///   non-pointer: the word is a root only while it names an object (the
///   young log skips it, a full trace reaches it through carriers only),
///   and no receiver of the abandoned prototype survives the unwind.
pub(crate) fn forget_unpublished_birth(
    identity: crate::object::BuiltinConstructorIdentity,
    unwritten_serials: &[u64],
) {
    let entry = intrinsic_entry(identity);
    if entry.prototype.get() != 0 {
        return;
    }
    let layout = entry.instance_layout.get();
    if layout != 0 {
        entry.instance_layout.set(0);
        // SAFETY: an id this agent's shape table minted.
        unsafe { crate::object::shapes::release_external_carrier_of_word(layout) };
    }
    if identity == crate::object::BuiltinConstructorIdentity::Array {
        crate::state::state().realm_intrinsics.array_values.set(0);
    }
    for &serial in unwritten_serials {
        if serial != 0 && crate::object::shapes::identity_prototype_word(serial) != 0 {
            crate::object::shapes::write_identity_word(serial, 0);
        }
    }
}

/// The declared instance layout of family `identity` in this realm, 0 while
/// the family has not been created.
#[inline]
pub(crate) fn realm_instance_layout(identity: crate::object::BuiltinConstructorIdentity) -> u32 {
    intrinsic_entry(identity).instance_layout.get()
}

/// This realm's intrinsic prototype of `identity`, or 0 when the realm has
/// none (a builtin not yet bound while the realm is being populated). Builds
/// the realm when this thread has none yet, exactly as the `globalThis`
/// read it replaces did.
// Its own function with the materialize point inlined into it, as it was
// before the realm had phases: its callers (`builtin_prototype_value` and the
// prototype resolvers, which a large program calls 10^5 times at start-up)
// stay small enough to be inlined where their name is a constant, and pay one
// call with one argument.
#[inline(never)]
pub(crate) fn intrinsic_prototype_addr(
    identity: crate::object::BuiltinConstructorIdentity,
) -> usize {
    realm_intrinsic_addr_inline(&intrinsic_entry(identity).prototype, identity, true)
}

/// This realm's intrinsic prototype of `identity` if the realm has bound it,
/// else 0. Never builds the realm: a prototype that was never born cannot
/// have been written either (the per-call `dv.get*` guard asks exactly that).
#[inline(always)]
pub(crate) fn intrinsic_prototype_addr_if_bound(
    identity: crate::object::BuiltinConstructorIdentity,
) -> usize {
    let cell = &intrinsic_entry(identity).prototype;
    match cell.get() {
        0 => 0,
        addr => heal_prototype_addr(cell, addr),
    }
}

/// This realm's original constructor of `identity` (`%Promise%`, …), or 0
/// while the realm is being populated, under the same rule as
/// [`intrinsic_prototype_addr`].
pub(crate) fn intrinsic_constructor_addr(
    identity: crate::object::BuiltinConstructorIdentity,
) -> usize {
    realm_intrinsic_addr(&intrinsic_entry(identity).constructor, identity, false)
}

/// This realm's original constructor of `identity` if the realm has bound
/// it, else 0. Never builds the realm.
#[inline]
pub(crate) fn intrinsic_constructor_addr_if_bound(
    identity: crate::object::BuiltinConstructorIdentity,
) -> usize {
    let cell = &intrinsic_entry(identity).constructor;
    match cell.get() {
        0 => 0,
        addr => heal_prototype_addr(cell, addr),
    }
}

/// This realm's original constructor and prototype of `identity`, each 0
/// while unbound: [`intrinsic_constructor_addr_if_bound`] and
/// [`intrinsic_prototype_addr_if_bound`] from one entry read. Never builds
/// the realm.
#[inline]
pub(crate) fn intrinsic_pair_addr_if_bound(
    identity: crate::object::BuiltinConstructorIdentity,
) -> (usize, usize) {
    let entry = intrinsic_entry(identity);
    let read = |cell: &Cell<usize>| match cell.get() {
        0 => 0,
        addr => heal_prototype_addr(cell, addr),
    };
    (read(&entry.constructor), read(&entry.prototype))
}

/// The one materialize point of the realm's intrinsics: builds the realm when
/// this thread has none yet, then births a `lazy` family
/// (`BuiltinConstructorDeclaration::lazy`) whose prototype is asked for
/// (`prototype`) the first time. Every reader that may build goes through
/// here; the `_if_bound` readers never build (an unborn family was never
/// written either).
///
/// Two-phase realm (`perry_abi::realm_phase`): an unbound entry while the
/// realm is not complete is a family whose phase has not run. A phase-A
/// family needs the core; a phase-B family (`realm_rest_global`) the complete
/// realm, so this is the point that runs phase B for every internal birth of
/// one (a `WeakMap`'s inherited read, a `WeakRef`'s `constructor`). The name
/// is looked at only in that state: with the realm complete, as from its
/// allocation in a realm populated in one pass, the test is the one load it
/// was.
#[inline(never)]
fn realm_intrinsic_addr(
    cell: &Cell<usize>,
    identity: crate::object::BuiltinConstructorIdentity,
    prototype: bool,
) -> usize {
    realm_intrinsic_addr_inline(cell, identity, prototype)
}

/// [`realm_intrinsic_addr`], inlined into [`intrinsic_prototype_addr`]. The
/// bound entry and the entry of a complete realm cost what they cost before
/// the realm had phases; everything a two-phase realm adds is behind
/// [`realm_intrinsic_incomplete`].
#[inline(always)]
fn realm_intrinsic_addr_inline(
    cell: &Cell<usize>,
    identity: crate::object::BuiltinConstructorIdentity,
    prototype: bool,
) -> usize {
    let mut addr = cell.get();
    if addr == 0 && !crate::object::realm_is_complete() {
        addr = realm_intrinsic_incomplete(cell, identity);
    }
    if addr == 0 {
        if prototype && identity.declaration().lazy {
            crate::object::birth_lazy_family(identity);
            addr = cell.get();
        }
        if addr == 0 {
            return 0;
        }
    }
    heal_prototype_addr(cell, addr)
}

/// An unbound entry of a realm that is not complete: this thread's first
/// touch of the realm (through the entry the link chose: the full entry
/// unless the program is two-phase), then, for a two-phase realm's core only,
/// phase B if it binds the family. Out of line (once per thread in a
/// one-pass program); listed in the default hot-text order.
#[inline(never)]
fn realm_intrinsic_incomplete(
    cell: &Cell<usize>,
    identity: crate::object::BuiltinConstructorIdentity,
) -> usize {
    let mut addr = 0;
    if !crate::object::global_this_is_materialized() {
        // A family with its own birth point is born alone; any other first
        // touch builds the realm.
        if !crate::object::birth_without_realm_global(identity) {
            crate::object::realm_core();
        }
        addr = cell.get();
    }
    if addr == 0 && !crate::object::realm_is_complete() {
        crate::object::realm_family_phase(identity);
        addr = cell.get();
    }
    addr
}

/// GC root scanner for this thread's memoized prototype addresses (#6981).
///
/// The cells hold raw addresses of movable objects, so a relocating cycle must
/// REWRITE them exactly like the other address-holding side tables
/// (`CLASS_PROTOTYPE_OBJECTS`, …). Forwarding-chain
/// healing alone is not sufficient: once the from-space stub is swept and its
/// block recycled the `GC_FLAG_FORWARDED` bit is gone, and the cache would then
/// name an unrelated live object. Both intrinsics are reachable from
/// `globalThis`, so the marking half of this visit is redundant; the rewriting
/// half is the point.
///
/// #7988: the scanner runs on the collecting thread and now visits **that
/// thread's** cells. Before the storage was per-thread it wrote the collecting
/// thread's to-space address into a cell that could be naming another agent's
/// heap.
pub fn scan_prototype_addr_cache_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    for cell in prototype_addrs() {
        rewrite_prototype_addr_slot(cell, visitor);
    }
    for entry in &crate::state::state().realm_intrinsics.entries {
        rewrite_prototype_addr_slot(&entry.prototype, visitor);
        rewrite_prototype_addr_slot(&entry.constructor, visitor);
    }
    rewrite_prototype_addr_slot(
        &crate::state::state()
            .realm_intrinsics
            .restricted_callee_pair,
        visitor,
    );
    rewrite_prototype_addr_slot(
        &crate::state::state().realm_intrinsics.array_values,
        visitor,
    );
    rewrite_prototype_addr_slot(
        &crate::state::state().realm_intrinsics.array_to_string,
        visitor,
    );
    for cell in &crate::state::state().realm_intrinsics.namespaces {
        rewrite_prototype_addr_slot(cell, visitor);
    }
    for cell in &crate::state::state().realm_intrinsics.functions {
        rewrite_prototype_addr_slot(cell, visitor);
    }
    for cell in crate::object::typed_array_chain::cells::cells() {
        rewrite_prototype_addr_slot(cell, visitor);
    }
}

/// The per-cell half of [`scan_prototype_addr_cache_roots_mut`].
///
/// Split out so the #6981 rewrite algebra can be exercised on a cell the test
/// owns privately: driving it through the realm's real intrinsics made the
/// assertion depend on no other libtest thread touching them meanwhile, which
/// is the #7955 flake.
fn rewrite_prototype_addr_slot(
    cache: &Cell<usize>,
    visitor: &mut crate::gc::RuntimeRootVisitor<'_>,
) {
    let cached = cache.get();
    if cached == usize::MAX || cached == 0 {
        return;
    }
    let mut addr = cached;
    if visitor.visit_usize_slot(&mut addr) {
        // GC_STORE_AUDIT(ROOT): this IS the collector's root-rewrite of a
        // registered side-table slot, running inside a root scan with the
        // mutator stopped. `visit_usize_slot` returns true only when it
        // relocated the object, and the value written is the visitor's own
        // to-space address — barriering it would push an edge into the
        // remembered set that this very cycle is rebuilding.
        cache.set(addr);
    }
}

/// Read a memoized prototype address, resolving it through the GC forwarding
/// chain. `None` means "not resolved yet" — the caller must run the
/// `globalThis` bootstrap.
#[inline]
fn memoized_prototype_addr(cache: &Cell<usize>) -> Option<usize> {
    let cached = cache.get();
    (cached != usize::MAX).then(|| heal_prototype_addr(cache, cached))
}

/// Re-read a memoized prototype address through the GC forwarding chain and
/// write the healed address back, so every caller compares (and dereferences)
/// the object's CURRENT location. See the [`PROTOTYPE_ADDRS`] doc for why an
/// unresolved cache is a hang, not just a wrong answer (#6981).
///
/// `note_array_index_write` calls this on every indexed array write until the
/// prototype is polluted, so the not-forwarded case must stay call-free: the
/// `try_read_gc_header` probe is `#[inline(always)]` and reduces to two range
/// compares plus one load of a `gc_flags` byte at a fixed, permanently-hot
/// address. It also classifies the address band before dereferencing, so the
/// not-yet-resolved sentinel (`usize::MAX`) and any non-heap value fall
/// straight through.
///
/// #7988: the address is always one THIS thread allocated, so the header read has an owner.
/// It must not land on another agent's arena block, which may be swept, moved, or
/// `dealloc`'d at that thread's exit.
#[inline]
fn heal_prototype_addr(cache: &Cell<usize>, cached: usize) -> usize {
    if unforwarded_prototype_addr(cached) {
        return cached;
    }
    let resolved = crate::value::resolve_forwarding(cached);
    if resolved != cached {
        cache.set(resolved);
    }
    resolved
}

/// Does a memoized intrinsic address name an object that has not moved (no
/// forwarding header, or no readable header at all)?
#[inline(always)]
fn unforwarded_prototype_addr(cached: usize) -> bool {
    unsafe {
        !crate::value::addr_class::try_read_gc_header(cached)
            .is_some_and(|header| header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0)
    }
}

/// Resolve one row of [`PROTOTYPE_ADDRS`]: the memoized address if this thread
/// already knows it (healed through any forwarding chain), otherwise the
/// `globalThis` bootstrap, memoized.
#[inline]
fn resolve_prototype_addr(slot: usize) -> usize {
    if let Some(addr) = memoized_prototype_addr(&prototype_addrs()[slot]) {
        return addr;
    }
    // #10836: the bootstrap below reads `globalThis.Array` / `globalThis.Object`,
    // and that read MATERIALIZES the realm global when this thread has none —
    // allocating the singleton and running `populate_global_this_builtins`, which
    // its own `[gc-globalthis-bootstrap]` diagnostic measures at ~5 ms. Before the
    // realm global exists, Array.prototype and Function.prototype have not been
    // allocated, and %Object.prototype% (which can exist without the realm
    // global) memoized its row when it was built, so an unmemoized row here
    // means NO address can be the intrinsic and the honest answer is already known:
    // "not resolved" (0), which every caller of these accessors handles because
    // `bootstrap_prototype_addr` can return it anyway.
    //
    // The check lives in the INLINED half on purpose. `note_array_index_write`
    // consults `array_prototype_addr()` on every indexed array write and the cell
    // stays unresolved for as long as the program has no `globalThis`, so putting
    // it behind the `#[inline(never)]` cold call would trade a one-off 5 ms for an
    // out-of-line call per write. Here it is one thread-local load and a branch,
    // and only on the path that was about to make a cold call regardless.
    //
    // The predicate is TRUE from the moment the global object is allocated, i.e.
    // during population as well as after it, so a caller that runs inside
    // `populate_global_this_builtins` (the descriptor bookkeeping does) reaches
    // the bootstrap exactly as it did before.
    if !crate::object::global_this_is_materialized() {
        return 0;
    }
    bootstrap_prototype_addr(slot)
}

/// The cold half of [`resolve_prototype_addr`]: derive the intrinsic's address
/// from THIS thread's `globalThis` and memoize it.
///
/// Out of line so the hot arm — `note_array_index_write` on every indexed array
/// write — is a slot load, a compare and a branch, with the whole `globalThis`
/// walk off the fast path.
#[cold]
#[inline(never)]
fn bootstrap_prototype_addr(slot: usize) -> usize {
    if slot == OBJECT_PROTO_CACHE {
        // %Object.prototype% is built on its own (`ensure_object_intrinsics`),
        // which memoizes this row itself; 0 only while that build is running.
        let (_, proto) = crate::object::ensure_object_intrinsics();
        return proto as usize;
    }
    // The realm's intrinsic, never `globalThis.<Name>.prototype`: user code
    // may have replaced that writable binding before this row's first use.
    let addr = intrinsic_prototype_addr(PROTOTYPE_ADDR_BUILTINS[slot]);
    // Don't poison the cache with 0: while the realm is being populated the
    // intrinsic may not be recorded yet. Re-derive until it resolves.
    if addr != 0 {
        prototype_addrs()[slot].set(addr);
    }
    addr
}

pub(crate) fn array_prototype_addr_if_resolved() -> usize {
    memoized_prototype_addr(&prototype_addrs()[ARRAY_PROTO_CACHE]).unwrap_or(0)
}

pub(crate) fn array_prototype_addr() -> usize {
    resolve_prototype_addr(ARRAY_PROTO_CACHE)
}

pub(crate) fn object_prototype_addr() -> usize {
    let addr = resolve_prototype_addr(OBJECT_PROTO_CACHE);
    if addr != 0
        && crate::object::OBJECT_INTRINSIC_PTR.load(std::sync::atomic::Ordering::Acquire) == 0
    {
        let (_, complete) = crate::object::ensure_object_intrinsics();
        return complete as usize;
    }
    addr
}

/// Complete `%Object.prototype%` if this thread has ALREADY memoized it, else
/// 0 — never returns the shape-only sentinel and never bootstraps. For a
/// caller that may itself be reached from the
/// bootstrap's `globalThis.Object` read: the inherited-read cache's walk runs
/// under `js_object_get_field_by_name`, which that bootstrap calls, so asking
/// [`object_prototype_addr`] from there recurses until the stack overflows.
/// The memo is primed at the end of `populate_global_this_builtins`, so after
/// startup this answers exactly what `object_prototype_addr` does.
pub(crate) fn object_prototype_addr_if_resolved() -> usize {
    if crate::object::OBJECT_INTRINSIC_PTR.load(std::sync::atomic::Ordering::Acquire) == 0 {
        return 0;
    }
    memoized_prototype_addr(&prototype_addrs()[OBJECT_PROTO_CACHE]).unwrap_or(0)
}

/// Drop the memoized root for the shape-only Object.prototype sentinel before
/// the complete intrinsic replaces it. Called only under the intrinsic
/// builder's no-move window.
pub(crate) fn forget_object_prototype_intrinsic() {
    prototype_addrs()[OBJECT_PROTO_CACHE].set(usize::MAX);
}

/// The prototype a primitive's property read starts at (`%String.prototype%`,
/// `%Number.prototype%`, `%Boolean.prototype%`), or 0 while this thread
/// has no `globalThis`. `value` is a NaN-boxed primitive; any other kind
/// (a symbol, a bigint, an object) answers 0. The rows are primed while the
/// realm still owns its original constructor bindings, so reassignment before
/// the first primitive read cannot change the intrinsic prototype identity.
pub(crate) fn primitive_wrapper_prototype_addr(value: f64) -> usize {
    primitive_wrapper_row(value).map_or(0, resolve_prototype_addr)
}

/// [`primitive_wrapper_prototype_addr`] if the family is born, else 0: never
/// births it.
pub(crate) fn primitive_wrapper_prototype_addr_if_resolved(value: f64) -> usize {
    primitive_wrapper_row(value)
        .and_then(|slot| memoized_prototype_addr(&prototype_addrs()[slot]))
        .unwrap_or(0)
}

#[inline]
fn primitive_wrapper_row(value: f64) -> Option<usize> {
    let v = crate::value::JSValue::from_bits(value.to_bits());
    if v.is_number() {
        Some(NUMBER_PROTO_CACHE)
    } else if v.is_any_string() {
        Some(STRING_PROTO_CACHE)
    } else if v.is_bool() {
        Some(BOOLEAN_PROTO_CACHE)
    } else {
        None
    }
}

/// Memoize THIS realm's `%Object.prototype%` the moment it is built, so the
/// store path's "is this Object.prototype?" check answers for it even before
/// the realm global exists (the class prototype chain reaches it first).
pub(crate) fn note_object_prototype_intrinsic(addr: usize) {
    prototype_addrs()[OBJECT_PROTO_CACHE].set(addr);
}

/// Bind THIS thread's `Array.prototype` row to a host-published realm's
/// `%Array.prototype%` (`perry_host_realm_publish_pristine_v1`).
#[cfg(feature = "native-host-objects")]
pub(crate) fn note_array_prototype_intrinsic(addr: usize) {
    prototype_addrs()[ARRAY_PROTO_CACHE].set(addr);
}

/// The host realm whose `%Object.prototype%` / `%Array.prototype%` these
/// rows named has ended: both rows are unresolved again
/// (`perry_host_realm_end_v1`).
#[cfg(feature = "native-host-objects")]
pub(crate) fn forget_host_realm_prototype_rows() {
    prototype_addrs()[OBJECT_PROTO_CACHE].set(usize::MAX);
    prototype_addrs()[ARRAY_PROTO_CACHE].set(usize::MAX);
}

/// **This realm's** `%Function.prototype%` address, or 0 while this thread
/// has no `globalThis` yet (no intrinsic exists, so nothing can be it). See
/// the row-2 note on [`prototype_addrs`] (#10497).
#[inline]
pub(crate) fn function_prototype_addr() -> usize {
    resolve_prototype_addr(FUNCTION_PROTO_CACHE)
}

/// Memoize every row from THIS thread's freshly populated `globalThis`.
///
/// Called once, at the end of `populate_global_this_builtins`, while every
/// `globalThis.<Builtin>` still names its intrinsic. Lazy resolution alone
/// would memoize whatever `globalThis.Function` holds at the FIRST query, and
/// user code may have reassigned that global by then; priming pins the
/// intrinsic. A row that cannot resolve yet stays unresolved and keeps its
/// lazy fallback, exactly as before.
pub(crate) fn prime_prototype_addr_cache() {
    // Every constructor and its prototype already exists in this realm.
    // Capture all seven intrinsic identities before user code can replace a
    // global binding, including before its first primitive property read.
    // A lazy family not born yet keeps its row unresolved: its birth notes
    // it ([`note_prototype_addr_row`]); priming it here would birth it.
    for slot in 0..PROTOTYPE_ADDR_CACHE_COUNT {
        if prototype_addrs()[slot].get() == usize::MAX
            && (slot == OBJECT_PROTO_CACHE
                || intrinsic_prototype_addr_if_bound(PROTOTYPE_ADDR_BUILTINS[slot]) != 0)
        {
            bootstrap_prototype_addr(slot);
        }
    }
}

/// The family `identity` of this thread's realm was just born with
/// prototype `addr`: memoize its row, if it has one, so the identity readers
/// (`array_prototype_addr_if_resolved`) answer for it from now on.
pub(crate) fn note_prototype_addr_row(
    identity: crate::object::BuiltinConstructorIdentity,
    addr: usize,
) {
    if addr == 0 {
        return;
    }
    if let Some(slot) = PROTOTYPE_ADDR_BUILTINS
        .iter()
        .position(|row| *row == identity)
    {
        if prototype_addrs()[slot].get() == usize::MAX {
            prototype_addrs()[slot].set(addr);
        }
    }
}

/// `true` when `addr` is **this realm's** canonical `Object.prototype` (cheap:
/// one slot load + compare; lazily computes the address on first use).
/// `#[inline]`: the object-field set funnel calls this on every store, and
/// without the hint a small growth of that caller made LLVM outline it.
#[inline]
pub(crate) fn object_prototype_addr_matches(addr: usize) -> bool {
    // Identity-only users may compare against the shape sentinel without
    // making it observable and without materializing method closures.
    addr != 0 && addr == resolve_prototype_addr(OBJECT_PROTO_CACHE)
}

/// Test-only handle on the shipped wiring, for the read-only assertion in
/// `gc::tests::runtime_roots::prototype_addr_cache`. Returns each accessor's
/// row index paired with the `globalThis` builtin that row bootstraps from.
/// The mutating #6981 cases run on cells they own; nothing hands out a writable
/// reference to the realm's real intrinsic cells (#7955).
#[cfg(test)]
pub(crate) fn test_prototype_addr_cache_wiring() -> [(usize, &'static [u8]); 6] {
    [
        (
            ARRAY_PROTO_CACHE,
            PROTOTYPE_ADDR_BUILTINS[ARRAY_PROTO_CACHE].name().as_bytes(),
        ),
        (
            OBJECT_PROTO_CACHE,
            PROTOTYPE_ADDR_BUILTINS[OBJECT_PROTO_CACHE]
                .name()
                .as_bytes(),
        ),
        (
            FUNCTION_PROTO_CACHE,
            PROTOTYPE_ADDR_BUILTINS[FUNCTION_PROTO_CACHE]
                .name()
                .as_bytes(),
        ),
        (
            STRING_PROTO_CACHE,
            PROTOTYPE_ADDR_BUILTINS[STRING_PROTO_CACHE]
                .name()
                .as_bytes(),
        ),
        (
            NUMBER_PROTO_CACHE,
            PROTOTYPE_ADDR_BUILTINS[NUMBER_PROTO_CACHE]
                .name()
                .as_bytes(),
        ),
        (
            BOOLEAN_PROTO_CACHE,
            PROTOTYPE_ADDR_BUILTINS[BOOLEAN_PROTO_CACHE]
                .name()
                .as_bytes(),
        ),
    ]
}

/// Number of cells this thread owns — i.e. how many
/// [`scan_prototype_addr_cache_roots_mut`] visits. Read by the wiring test so
/// "the scanner visits every cell an accessor can index" is asserted rather
/// than assumed.
#[cfg(test)]
pub(crate) fn test_prototype_addr_cell_count() -> usize {
    prototype_addrs().len()
}

/// The two halves of the #6981 defences, exported so the tests can drive them
/// on a private cell instead of this thread's real ones (#7955).
#[cfg(test)]
pub(crate) fn test_memoized_prototype_addr(cache: &Cell<usize>) -> Option<usize> {
    memoized_prototype_addr(cache)
}

#[cfg(test)]
pub(crate) fn test_rewrite_prototype_addr_slot(
    cache: &Cell<usize>,
    visitor: &mut crate::gc::RuntimeRootVisitor<'_>,
) {
    rewrite_prototype_addr_slot(cache, visitor)
}
