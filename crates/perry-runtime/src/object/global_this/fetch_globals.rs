use super::*;

/// This thread's realm global, as the two entries see it. One thread-local
/// declaration (one slot), as before the realm had phases.
struct RealmCells {
    /// This thread's COMPLETE `globalThis`: every declared slot bound, or
    /// being bound by the population that is running. What
    /// [`js_get_global_this`] promises and reads. In a realm populated in one
    /// pass it is set from the global's allocation, exactly as it always was.
    ///
    /// The realm global is allocated in a *per-thread* arena, but
    /// `GLOBAL_THIS_PTR` (the GC-root slot) is a process-global static. A
    /// pointer published there by another, now-finished thread (the unit-test
    /// harness runs each test on its own thread; `perry/thread` workers have
    /// their own arenas) points into freed/reused memory: reading
    /// `globalThis.Array` through it returns `undefined`, or worse derefs an
    /// invalid header. Caching the global per thread means we only ever hand
    /// back a global this thread created, and never dereference another
    /// thread's pointer to "validate" it.
    whole: std::cell::Cell<u64>,
    /// 0 while this thread has no realm global. [`CORE_ONE_PASS`] once a
    /// realm populated in one pass exists (it has no core view: `whole` is
    /// its only pointer cell, and its one registered root). The global's
    /// tagged word from the allocation of a two-phase realm
    /// (`perry_abi::realm_phase`): what [`js_get_global_core`] reads.
    core: std::cell::Cell<u64>,
    /// Phase A is running alone on this thread (a two-phase realm's first
    /// touch through the core entry): its own readers of the global get the
    /// realm being built, as the population's readers always did, and do not
    /// start phase B from inside it.
    core_running: std::cell::Cell<bool>,
}

/// [`RealmCells::core`] of a realm populated in one pass.
const CORE_ONE_PASS: u64 = 1;

crate::perry_thread_local! {
    static THREAD_GLOBAL_THIS: RealmCells = const {
        RealmCells {
            whole: std::cell::Cell::new(0),
            core: std::cell::Cell::new(0),
            core_running: std::cell::Cell::new(false),
        }
    };
}

/// The program's realm mode, set by its compiled entry before anything can
/// touch a realm ([`js_realm_two_phase`]): bit 0, the realm global is
/// populated in two phases; bit 1, phase-B slots are born poisoned (check
/// mode). 0, the default: one pass, at the first touch.
static REALM_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
const REALM_MODE_TWO_PHASE: u8 = 1;
const REALM_MODE_POISON: u8 = 2;

#[cfg(test)]
crate::perry_thread_local! {
    /// Tests: THIS thread runs as a thread of a two-phase program
    /// ([`core_realm_for_test`]); the other test threads stay one-pass.
    static TEST_TWO_PHASE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// The two link-time hooks of the two-phase realm. The runtime defines both
// WEAK; a program compiled for a two-phase realm (the default) defines both strong
// in its entry module (`perry-codegen`, `codegen/entry.rs`), so which entry a
// runtime reader of a phase-A intrinsic calls is decided by the LINK: no mode
// is loaded and nothing is tested on any call, and a program that is not
// compiled for two phases does not link the two-phase path at all (nothing
// in it references `js_get_global_core` or the phase-B driver).

/// The realm global for a runtime reader of a phase-A intrinsic
/// (`%Function.prototype%`, `%RegExp.prototype%`, a lazy family's birth, a
/// by-name read of a core name). The default, linked when the program is not
/// compiled for two phases: the full entry, with its fast path here so that a
/// call costs what a call of [`js_get_global_this`] costs. A two-phase
/// program's definition is a jump to [`js_get_global_core`].
#[unsafe(no_mangle)]
#[linkage = "weak"]
#[inline(never)]
pub extern "C" fn perry_realm_core_entry() -> f64 {
    let mine = THREAD_GLOBAL_THIS.with(|c| c.whole.get());
    if mine != 0 {
        return f64::from_bits(mine);
    }
    js_get_global_this()
}

/// The full entry found a core-only realm: complete it. The default is never
/// reached (only a two-phase program makes a core-only realm, and it defines
/// this as a jump to [`js_realm_complete`]); it exists so that the one-pass
/// link does not hold the phase-B driver.
#[unsafe(no_mangle)]
#[linkage = "weak"]
#[inline(never)]
pub extern "C" fn perry_realm_complete() -> f64 {
    realm_complete_unlinked()
}

/// A reader asks for the intrinsic of builtin family `identity` (a
/// `BuiltinConstructorIdentity`) of a realm that is not complete. The
/// default does nothing (a realm populated in one pass is never incomplete);
/// a two-phase program defines it as a jump to [`js_realm_family_phase`].
#[unsafe(no_mangle)]
#[linkage = "weak"]
#[inline(never)]
pub extern "C" fn perry_realm_family_phase(_identity: u32) {}

/// Run phase B if it binds the family `identity`: the one point where the
/// runtime's internal births of a phase-B family (a `WeakMap`'s inherited
/// read, a typed array's prototype) complete the realm. Phase A's own asks
/// get the realm as it is (`js_realm_complete`).
// `.perry_tail.<name>` (Linux): the input sections, one per function, of the
// two-phase population: the phased copy of the rows, the core entry's first
// touch, the phase-B driver and their helpers. `.perry_tail_head.<name>`: the
// two small functions EVERY two-phase program runs once (the mode call, the
// core entry's slow half), placed last in the tail, in the window the start
// of the program's own text (its start run) already maps. Nothing a program compiled with
// the two-phase realm off links may carry one (the link check asserts that
// such a program has no tail section). The ELF link gathers it into one output section in front of
// the program's own text (`perry_codegen::function_order::JS_TEXT_LINK_RULE`),
// so the runtime text and the program text of a program whose realm is
// populated in one pass lie where they lie in a program compiled without
// the two-phase realm. A
// program compiled with the two-phase realm off references none of them and
// the link drops the section. Other object formats keep them in the text.
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail.js_realm_family_phase")
)]
#[unsafe(no_mangle)]
pub extern "C" fn js_realm_family_phase(identity: u32) {
    if identity == REALM_TYPED_ARRAY_BUILT_LATE {
        return super::typed_array::alias_to_string_late();
    }
    if crate::object::GLOBAL_THIS_BUILTIN_CONSTRUCTORS[identity as usize - 1].phase_b {
        js_get_global_this();
    }
}

/// Not a family (identities start at 1): `%TypedArray%` was built after the
/// realm's `Array`, which only a two-phase realm does. Sent through the same
/// hook as a family's phase, so a one-pass program links none of it.
const REALM_TYPED_ARRAY_BUILT_LATE: u32 = 0;

/// `%TypedArray%` was just built in a realm whose `Array` is already bound.
#[inline(always)]
pub(crate) fn realm_typed_array_built_late() {
    #[cfg(test)]
    if TEST_TWO_PHASE.with(|c| c.get()) {
        return js_realm_family_phase(REALM_TYPED_ARRAY_BUILT_LATE);
    }
    perry_realm_family_phase(REALM_TYPED_ARRAY_BUILT_LATE)
}

/// [`perry_realm_family_phase`] for the runtime's one caller.
#[inline(always)]
pub(crate) fn realm_family_phase(identity: crate::object::BuiltinConstructorIdentity) {
    #[cfg(test)]
    if TEST_TWO_PHASE.with(|c| c.get()) {
        return js_realm_family_phase(identity as u32);
    }
    perry_realm_family_phase(identity as u32)
}

#[cold]
#[inline(never)]
fn realm_complete_unlinked() -> ! {
    eprintln!(
        "perry: a core-only realm in a program whose entry was not compiled for a two-phase realm"
    );
    std::process::abort();
}

/// This thread's realm global for a runtime reader of a phase-A intrinsic:
/// the core of a two-phase realm, the realm otherwise. One call, chosen at
/// link time ([`perry_realm_core_entry`]).
#[inline(always)]
pub(crate) fn realm_core() -> f64 {
    #[cfg(test)]
    if TEST_TWO_PHASE.with(|c| c.get()) {
        return js_get_global_core();
    }
    perry_realm_core_entry()
}

/// A program compiled for a two-phase realm (the default) calls this once from its
/// entry, before its first module init: its compiled static reads of
/// phase-A names use the core entry, so the runtime may leave phase B for
/// later. `poison != 0` (check mode, `PERRY_VERIFY_FACTS=1`): a phase-B slot
/// holds `REALM_UNBOUND_POISON` until phase B binds it.
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail_head.js_realm_two_phase")
)]
#[unsafe(no_mangle)]
pub extern "C" fn js_realm_two_phase(poison: i32) {
    let mode = REALM_MODE_TWO_PHASE | if poison != 0 { REALM_MODE_POISON } else { 0 };
    REALM_MODE.store(mode, Ordering::Release);
}

/// A check-mode program read `value` from the realm global through a compiled
/// shape site whose receiver came from the core entry. The poison word there
/// means the site read a slot phase B had not bound: the compiler chose the
/// core entry for a name the runtime binds in phase B. Check-mode builds only;
/// a release build emits no call.
#[unsafe(no_mangle)]
pub extern "C" fn js_realm_check_global_read(value: f64) {
    if value.to_bits() == crate::codegen_abi::REALM_UNBOUND_POISON {
        realm_poison_seen("a compiled global read");
    }
}

/// Report a read of an unbound phase-B slot and exit with check mode's code.
#[cold]
#[inline(never)]
fn realm_poison_seen(reader: &str) -> ! {
    eprintln!(
        "PERRY_FALSE_PROOF realm-phase: {reader} saw a phase-B slot of the realm global before phase B bound it"
    );
    std::process::exit(86);
}

/// Tests: this thread's first touch of the realm as a two-phase program's
/// core entry makes it (phase A alone, phase-B slots poisoned), without the
/// process-wide mode other test threads would see.
#[cfg(test)]
pub(crate) fn core_realm_for_test() -> f64 {
    assert_eq!(THREAD_GLOBAL_THIS.with(|c| c.core.get()), 0);
    TEST_TWO_PHASE.with(|c| c.set(true));
    realm_setup(RealmPhases::Core, true)
}

/// Tests: this thread is a one-pass program again.
#[cfg(test)]
pub(crate) fn end_two_phase_for_test() {
    TEST_TWO_PHASE.with(|c| c.set(false));
}

/// Is THIS thread's realm complete: every declared slot of its global bound,
/// or being bound by the phase B that is running? The predicate of the cold
/// by-name readers; never materializes anything. In a realm populated in one
/// pass it is true from the global's allocation, exactly as
/// [`global_this_is_materialized`] is.
#[inline]
pub(crate) fn realm_is_complete() -> bool {
    THREAD_GLOBAL_THIS.with(|c| c.whole.get()) != 0
}

/// This thread's realm global as a tagged word, complete or not; 0 before it
/// exists. For identity questions only: never hand it to a reader of slots.
#[inline(always)]
fn thread_global_bits() -> u64 {
    THREAD_GLOBAL_THIS.with(|c| match c.whole.get() {
        0 => match c.core.get() {
            CORE_ONE_PASS => 0,
            core => core,
        },
        whole => whole,
    })
}

#[cfg(test)]
crate::perry_thread_local! {
    /// One-shot regression hook: collect after GC initialization but before
    /// the first `globalThis` allocation. This is the exact window in which a
    /// caller's by-value lookup key used to become stale.
    static TEST_COLLECT_BEFORE_GLOBAL_THIS_ALLOC: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn collect_before_global_this_alloc_for_test() {
    assert_eq!(
        THREAD_GLOBAL_THIS.with(|c| c.core.get()),
        0,
        "globalThis regression hook must be armed before first access"
    );
    TEST_COLLECT_BEFORE_GLOBAL_THIS_ALLOC.with(|c| c.set(true));
}

crate::perry_thread_local! {
    /// Module top-level `this` (Node-CJS `module.exports` stand-in) — a
    /// lazily-allocated plain object distinct from `globalThis`. See
    /// `Expr::ModuleTopThis`.
    static THREAD_MODULE_TOP_THIS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// `this` in module top-level code. Node runs files as CommonJS where
/// top-level `this` is `module.exports`: a fresh ordinary object, NOT the
/// global. One object per thread (Perry links the whole program into one
/// binary; the test corpus is single-module).
#[unsafe(no_mangle)]
pub extern "C" fn js_module_top_this() -> f64 {
    let cached = THREAD_MODULE_TOP_THIS.with(|c| c.get());
    if cached != 0 {
        return f64::from_bits(cached);
    }
    let obj = super::super::alloc::js_object_alloc(0, 0);
    let val = crate::value::js_nanbox_pointer(obj as i64);
    THREAD_MODULE_TOP_THIS.with(|c| c.set(val.to_bits()));
    // Keep it alive across GCs — the cell is a raw bits cache, not a scanned
    // root, so register the slot address as a global root once.
    let slot = THREAD_MODULE_TOP_THIS.with(|c| c.as_ptr() as usize);
    crate::gc::js_gc_register_global_root(slot as i64);
    val
}

/// The image's run ended (`perry_image_restart_v1`): the next run's module
/// top-level `this` is a fresh object of its realm. The cell's root
/// registration goes with the value; the next first use registers it again.
pub(crate) fn forget_module_top_this() {
    if THREAD_MODULE_TOP_THIS.with(|c| c.replace(0)) != 0 {
        let slot = THREAD_MODULE_TOP_THIS.with(|c| c.as_ptr() as usize);
        crate::gc::forget_global_roots_in(slot, slot + 8);
    }
}

/// Keepalive anchor: `js_module_top_this` is referenced only from
/// codegen-generated `.o` files, so the auto-optimize whole-program LLVM
/// rebuild would dead-strip it without this `#[used]` pin (see
/// project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_TOP_THIS: extern "C" fn() -> f64 = js_module_top_this;

/// Does THIS thread already own its `globalThis`?
///
/// Answers WITHOUT materializing it, which is the whole point:
/// [`js_get_global_this`] allocates the realm global and then runs
/// `populate_global_this_builtins`, and that population is ~5 ms of one-time
/// work (its own `[gc-globalthis-bootstrap]` diagnostic reports the figure).
/// A caller that only needs to know whether some address *is* one of the
/// realm's intrinsics must not pay that to be told "there are no intrinsics
/// yet" — see `array::prototype_addr::resolve_prototype_addr`, where forcing
/// it put the whole bootstrap on a program's first `setTimeout` (#10836).
///
/// `true` from the moment the global object is allocated, i.e. BEFORE
/// population finishes — deliberately, so a caller that runs *during*
/// population (the descriptor bookkeeping does) behaves exactly as it did
/// before this predicate existed.
pub(crate) fn global_this_is_materialized() -> bool {
    THREAD_GLOBAL_THIS.with(|c| c.core.get()) != 0
}

/// This thread's realm global's address, 0 before it exists: the census's
/// key-granular container (design §2.10.13). Census builds only; the only
/// reader is the linux-x86_64 census runner.
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn thread_realm_global_addr() -> usize {
    (thread_global_bits() & crate::value::POINTER_MASK) as usize
}

/// This thread's realm global (the whole global, or the core of a two-phase
/// realm), null while the thread has none: the realm whose setup bound every
/// lazy family's constructor, where `birth_lazy_family` births the family.
/// Not an entry: it never builds a realm and never completes one, and under
/// a native host it is still the runtime's realm, not the host's global that
/// [`js_get_global_this`] and the core entry answer. Off host it is the
/// object [`realm_core`] answers once the realm exists.
pub(crate) fn thread_realm_global() -> *mut ObjectHeader {
    (thread_global_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader
}

/// Whether `obj` is THIS thread's realm global, as opposed to the global of a
/// `vm` context or an eval realm that `populate_global_this_builtins` also
/// fills (each of those gets its own intrinsics).
pub(crate) fn is_thread_realm_global(obj: *mut ObjectHeader) -> bool {
    !obj.is_null() && thread_global_bits() == crate::value::js_nanbox_pointer(obj as i64).to_bits()
}

/// The phase-B driver: run the second phase of the population on this
/// thread's realm global (`populate::populate_realm_rest`), whose phase A has
/// finished. Everything that can see a phase-B slot comes through here first
/// (through [`js_get_global_this`]). Atomic for the program: no program code
/// runs inside it and no collection moves anything (a no-move window, as for
/// phase A), so no reference to a phase-B object exists before every one of
/// them is born, linked and sealed.
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail.complete_realm")
)]
#[cold]
#[inline(never)]
fn complete_realm() {
    let global = THREAD_GLOBAL_THIS.with(|c| c.core.get());
    debug_assert!(global > CORE_ONE_PASS && !THREAD_GLOBAL_THIS.with(|c| c.core_running.get()));
    // The same work whichever init asks first: the runtime's (SNAP §2.10.20).
    let _realm = crate::snap_census::realm_build();
    let window = crate::gc::GcSuppressScope::new();
    // Complete from here on: phase B's own readers see the realm it is
    // building, and none of them starts it again. The cell is a second copy
    // of the tagged word, registered (marked and rewritten) like the first.
    THREAD_GLOBAL_THIS.with(|c| c.whole.set(global));
    let cache_slot = THREAD_GLOBAL_THIS.with(|c| c.whole.as_ptr() as usize);
    crate::gc::js_gc_register_global_root(cache_slot as i64);
    populate_realm_rest(
        crate::value::js_nanbox_get_pointer(f64::from_bits(global)) as *mut ObjectHeader
    );
    drop(window);
    // Every declared slot is bound: the whole global binding slot (DYNP2
    // step 5 rule 1). No collection ran inside the window: the word is the
    // global's address.
    crate::agent_ptrs::publish_global_binding(
        true,
        crate::value::js_nanbox_get_pointer(f64::from_bits(
            THREAD_GLOBAL_THIS.with(|c| c.whole.get()),
        )) as *const ObjectHeader,
    );
}

/// The full entry asked for a two-phase realm whose core exists: run phase B,
/// unless the asker is phase A itself (the population reads the global it is
/// filling: it gets the realm as it is). Reached only through
/// [`perry_realm_complete`], which a two-phase program defines as a jump
/// here.
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail.js_realm_complete")
)]
#[unsafe(no_mangle)]
pub extern "C" fn js_realm_complete() -> f64 {
    if !THREAD_GLOBAL_THIS.with(|c| c.core_running.get()) {
        complete_realm();
        return f64::from_bits(THREAD_GLOBAL_THIS.with(|c| c.whole.get()));
    }
    f64::from_bits(THREAD_GLOBAL_THIS.with(|c| c.core.get()))
}

/// Issue #611: lazily allocate `globalThis` for computed global access.
///
/// The FULL entry: this thread's realm global with every declared slot
/// bound. Everything that can observe the global object as a value, a name
/// phase B binds, an undeclared name, or that stores to the global, gets it
/// from here.
// Never inlined into the runtime's own callers: one copy avoids ~0.9 KB of duplicated code.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn js_get_global_this() -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(global) = crate::object::host_global::current() {
        return global;
    }

    let mine = THREAD_GLOBAL_THIS.with(|c| c.whole.get());
    if mine != 0 {
        return f64::from_bits(mine);
    }
    global_this_first_touch()
}

/// The global Environment Record's binding object (ES GlobalEnv
/// [[ObjectRecord]].[[BindingObject]] = the realm's [[GlobalObject]]): the
/// receiver of identifier resolution through the global environment in the
/// runtime's unresolved-global read / optional read / update / strict
/// assign-existing entries, builtin-global value reads and the with-statement
/// global fallback. Under a native host it is the entered realm's global
/// object from `perry_host_global_object_install_v1` (HTML: the inner Window,
/// not the WindowProxy `globalThis` names); without that provider, or with no
/// realm entered, it is `globalThis`, the same object as before.
pub fn js_get_global_binding_object() -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(global) = crate::object::host_global::binding_object() {
        return global;
    }
    js_get_global_this()
}

/// [`js_get_global_this`] on a thread whose realm is not complete: its first
/// touch (the complete realm in one pass, every row in its declared place),
/// or a two-phase realm's core to complete. Out of line, so the entry itself
/// is the one load and compare with a leaf's frame: a large program calls it
/// 10^4 times while it starts. Listed in the default hot-text order.
#[inline(never)]
fn global_this_first_touch() -> f64 {
    if THREAD_GLOBAL_THIS.with(|c| c.core.get()) != 0 {
        #[cfg(test)]
        if TEST_TWO_PHASE.with(|c| c.get()) {
            return js_realm_complete();
        }
        return perry_realm_complete();
    }
    realm_setup(RealmPhases::Both, false)
}

/// The CORE entry: the same object as [`js_get_global_this`], with at least
/// phase A's slots bound (`perry_abi::realm_phase`). Its only callers:
/// a compiled static read of a `REALM_CORE_GLOBALS` name (the read's shape
/// site loads that name's slot and nothing else), and, through
/// [`realm_core`] and `array::realm_intrinsic_addr`,
/// the runtime's readers of a phase-A intrinsic
/// (`closure::shape::function_prototype_ptr_materialized`,
/// `regex::instance::intrinsic_prototype`, a lazy family's birth). The value
/// is never handed to program code as the global object.
///
/// Only a program compiled for a two-phase realm calls it; called in any
/// other program, it is the full entry.
#[unsafe(no_mangle)]
pub extern "C" fn js_get_global_core() -> f64 {
    // The core entry answers the same object as the full entry.
    #[cfg(feature = "native-host-objects")]
    if let Some(global) = crate::object::host_global::current() {
        return global;
    }
    let mine = THREAD_GLOBAL_THIS.with(|c| c.core.get());
    if mine > CORE_ONE_PASS {
        return f64::from_bits(mine);
    }
    realm_core_slow()
}

/// The slow half of the core entry: a realm that was populated in one pass
/// because its first touch was the full entry serves both entries, and the
/// core cell gets its own registered copy of the word here, once. Small, and in
/// the head of the tail section: a program that starts one-pass runs it once.
/// The other case, this thread's first touch of the realm, is
/// [`realm_core_first_touch`].
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail_head.realm_core_slow")
)]
#[inline(never)]
fn realm_core_slow() -> f64 {
    let whole = THREAD_GLOBAL_THIS.with(|c| c.whole.get());
    let mode = REALM_MODE.load(Ordering::Acquire);
    #[cfg(test)]
    let mode = if TEST_TWO_PHASE.with(|c| c.get()) {
        mode | REALM_MODE_TWO_PHASE
    } else {
        mode
    };
    if mode & REALM_MODE_TWO_PHASE == 0 {
        // Not a two-phase program (an object compiled for one, linked into
        // one that is not): the full entry.
        return js_get_global_this();
    }
    if whole != 0 {
        // A second copy of the realm's word, and a root of its own: the
        // global is promoted (moved once) at the first minor collection, and
        // every registered copy is rewritten then. An unregistered copy would
        // name the old address
        // (`node-suite/globals/realm-two-phase-global-first-gc.ts`).
        THREAD_GLOBAL_THIS.with(|c| {
            c.core.set(whole);
            crate::gc::js_gc_register_global_root(c.core.as_ptr() as i64);
        });
        return f64::from_bits(whole);
    }
    realm_core_first_touch(mode & REALM_MODE_POISON != 0)
}

/// This thread's first touch of the realm through the core entry: phase A
/// alone. Out of line and in the tail section (`.perry_tail`), so the
/// allocation and the population's driver are not in the text a program that
/// starts one-pass maps.
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".perry_tail.realm_core_first_touch")
)]
#[inline(never)]
fn realm_core_first_touch(poison: bool) -> f64 {
    realm_setup(RealmPhases::Core, poison)
}

/// Keepalive anchor: `js_get_global_core`, `js_realm_two_phase` and
/// `js_realm_check_global_read` are referenced only from codegen-generated
/// `.o` files (see `KEEP_JS_MODULE_TOP_THIS`).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_GET_GLOBAL_CORE: extern "C" fn() -> f64 = js_get_global_core;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_REALM_TWO_PHASE: extern "C" fn(i32) = js_realm_two_phase;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_REALM_CHECK_GLOBAL_READ: extern "C" fn(f64) = js_realm_check_global_read;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_REALM_COMPLETE: extern "C" fn() -> f64 = js_realm_complete;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_REALM_FAMILY_PHASE: extern "C" fn(u32) = js_realm_family_phase;

/// First access on this thread: allocate the realm global and populate it,
/// `phases` = `Both` (one pass, every row in its declared place) or `Core`
/// (phase A alone; [`complete_realm`] runs phase B on demand).
/// `poison` (check mode): a slot phase B binds is born holding the poison word.
/// Inlined into each entry: the one-pass instance is the body
/// `js_get_global_this` always had.
#[inline(always)]
fn realm_setup(phases: RealmPhases, poison: bool) -> f64 {
    // Register this thread's GC root scanners before the global exists, so the
    // global (and the `Array`/`Object` intrinsics it holds) is born under a live
    // root and survives later collections on this thread. Worker threads and the
    // unit-test harness never run `js_gc_init()`, so without this a collection
    // would reclaim the global mid-use, leaving a dangling intrinsic. No-op in
    // production (already initialized) and inside the GC tests' controlled scopes.
    crate::gc::ensure_gc_initialized();
    #[cfg(test)]
    if TEST_COLLECT_BEFORE_GLOBAL_THIS_ALLOC.with(|c| c.replace(false)) {
        let _ = crate::gc::gc_collect_minor();
    }
    // First access on this thread — allocate our own global.
    // The birth joins population's no-move window (`populate_global_this_builtins`):
    // the static layout's record is one allocation that can cross an arena
    // block, and no collection may run anywhere in the bootstrap.
    // The realm global is the runtime's, whichever init first asks for it:
    // its own birth as well as its population (SNAP census, design §2.10.20).
    let _realm = crate::snap_census::realm_build();
    let bootstrap_window = crate::gc::GcSuppressScope::new();
    let new_ptr = unsafe {
        crate::realm_decl! { birth crate::object::layout_desc::perry_alloc_layout(crate::object::runtime_layouts::GLOBAL_OBJECT::desc()); realm { "%Global%", kind = namespace, never_move = true, members = { globalThis = ref("%Global%"); global = ref("%Global%"), attrs = writable | enumerable | configurable; Array = ref(Array); Object = ref(Object); String = ref(String); Number = ref(Number); Boolean = ref(Boolean); Function = ref(Function); RegExp = ref(RegExp); Date = ref(Date); Error = ref(Error); TypeError = ref(TypeError); RangeError = ref(RangeError); SyntaxError = ref(SyntaxError); ReferenceError = ref(ReferenceError); EvalError = ref(EvalError); URIError = ref(URIError); AggregateError = ref(AggregateError); Symbol = ref(Symbol); Promise = ref(Promise); Map = ref(Map); Set = ref(Set); WeakMap = ref(WeakMap); WeakSet = ref(WeakSet); WeakRef = ref(WeakRef); Proxy = ref(Proxy); BigInt = ref(BigInt); Uint8Array = ref(Uint8Array); Int8Array = ref(Int8Array); Uint16Array = ref(Uint16Array); Int16Array = ref(Int16Array); Uint32Array = ref(Uint32Array); Int32Array = ref(Int32Array); Float16Array = ref(Float16Array); Float32Array = ref(Float32Array); Float64Array = ref(Float64Array); Uint8ClampedArray = ref(Uint8ClampedArray); BigInt64Array = ref(BigInt64Array); BigUint64Array = ref(BigUint64Array); ArrayBuffer = ref(ArrayBuffer); SharedArrayBuffer = ref(SharedArrayBuffer); DataView = ref(DataView); TextEncoder = ref(TextEncoder); TextDecoder = ref(TextDecoder); TextEncoderStream = ref(TextEncoderStream); TextDecoderStream = ref(TextDecoderStream); CompressionStream = ref(CompressionStream); DecompressionStream = ref(DecompressionStream); ReadableStream = ref(ReadableStream); ReadableStreamDefaultController = ref(ReadableStreamDefaultController); ReadableStreamDefaultReader = ref(ReadableStreamDefaultReader); ReadableByteStreamController = ref(ReadableByteStreamController); ReadableStreamBYOBReader = ref(ReadableStreamBYOBReader); ReadableStreamBYOBRequest = ref(ReadableStreamBYOBRequest); WritableStream = ref(WritableStream); WritableStreamDefaultController = ref(WritableStreamDefaultController); WritableStreamDefaultWriter = ref(WritableStreamDefaultWriter); TransformStream = ref(TransformStream); TransformStreamDefaultController = ref(TransformStreamDefaultController); Navigator = ref(Navigator); URL = ref(URL); URLSearchParams = ref(URLSearchParams); URLPattern = ref(URLPattern); AbortController = ref(AbortController); AbortSignal = ref(AbortSignal); EventTarget = ref(EventTarget); Crypto = ref(Crypto); CryptoKey = ref(CryptoKey); SubtleCrypto = ref(SubtleCrypto); Event = ref(Event); CustomEvent = ref(CustomEvent); MessageEvent = ref(MessageEvent); CloseEvent = ref(CloseEvent); ErrorEvent = ref(ErrorEvent); DOMException = ref(DOMException); FormData = ref(FormData); Blob = ref(Blob); File = ref(File); Headers = ref(Headers); Request = ref(Request); Response = ref(Response); MessageChannel = ref(MessageChannel); MessagePort = ref(MessagePort); BroadcastChannel = ref(BroadcastChannel); Storage = ref(Storage); localStorage = accessor(get = "localStorage.<get>", set = "localStorage.<set>"); sessionStorage = accessor(get = "sessionStorage.<get>", set = "sessionStorage.<set>"), attrs = enumerable | configurable; WebSocket = ref(WebSocket); FinalizationRegistry = ref(FinalizationRegistry); DisposableStack = ref(DisposableStack); AsyncDisposableStack = ref(AsyncDisposableStack); SuppressedError = ref(SuppressedError); Iterator = ref(Iterator); Buffer = ref(Buffer); eval = ref(eval); fetch = ref(fetch), attrs = writable | enumerable | configurable; structuredClone = ref(structuredClone), attrs = writable | enumerable | configurable; atob = ref(atob), attrs = writable | enumerable | configurable; btoa = ref(btoa), attrs = writable | enumerable | configurable; setTimeout = ref(setTimeout), attrs = writable | enumerable | configurable; clearTimeout = ref(clearTimeout), attrs = writable | enumerable | configurable; setInterval = ref(setInterval), attrs = writable | enumerable | configurable; clearInterval = ref(clearInterval), attrs = writable | enumerable | configurable; setImmediate = ref(setImmediate), attrs = writable | enumerable | configurable; clearImmediate = ref(clearImmediate), attrs = writable | enumerable | configurable; queueMicrotask = ref(queueMicrotask), attrs = writable | enumerable | configurable; gc = ref(gc); parseInt = ref(parseInt); parseFloat = ref(parseFloat); isNaN = ref(isNaN); isFinite = ref(isFinite); encodeURI = ref(encodeURI); decodeURI = ref(decodeURI); encodeURIComponent = ref(encodeURIComponent); decodeURIComponent = ref(decodeURIComponent); escape = ref(escape); unescape = ref(unescape); console = ref(console); process = ref(process); Math = ref(Math); JSON = ref(JSON); Reflect = ref(Reflect); Atomics = ref(Atomics); Intl = ref(Intl); WebAssembly = ref(WebAssembly); Temporal = ref(Temporal); performance = accessor(get = "performance.<get>", set = "performance.<set>"), attrs = enumerable | configurable; Performance = ref(Performance), attrs = writable | enumerable | configurable; PerformanceEntry = ref(PerformanceEntry), attrs = writable | enumerable | configurable; PerformanceMark = ref(PerformanceMark), attrs = writable | enumerable | configurable; PerformanceMeasure = ref(PerformanceMeasure), attrs = writable | enumerable | configurable; PerformanceObserver = ref(PerformanceObserver), attrs = writable | enumerable | configurable; PerformanceObserverEntryList = ref(PerformanceObserverEntryList), attrs = writable | enumerable | configurable; PerformanceResourceTiming = ref(PerformanceResourceTiming), attrs = writable | enumerable | configurable; crypto = accessor(get = "crypto.<get>"), attrs = enumerable | configurable; navigator = accessor(get = "navigator.<get>"), attrs = enumerable | configurable; NaN = NaN; Infinity = Infinity; undefined = undefined; }; } }
    } as i64;
    // Born on its static layout: every builtin key is declared, and
    // population fills the declared slots (each starts undefined).
    // SAFETY: just born, not yet reachable; GLOBAL_OBJECT's slots are inline.
    unsafe {
        let fields =
            crate::meta_slots_of!(crate::meta_obj_runtime_born!(new_ptr as *mut ObjectHeader));
        for slot in 0..crate::object::runtime_layouts::GLOBAL_OBJECT::SLOT_COUNT {
            // GC_STORE_AUDIT(INIT): unpublished record; undefined words have no managed edges.
            *fields.add(slot) = crate::value::TAG_UNDEFINED;
        }
    }
    if phases == RealmPhases::Core && poison {
        // Check mode: a slot phase B binds is born holding the poison word,
        // so a reader that skips phase B cannot take it for `undefined`.
        // SAFETY: as above; a declared key's slot is its layout position.
        unsafe {
            let fields =
                crate::meta_slots_of!(crate::meta_obj_runtime_born!(new_ptr as *mut ObjectHeader));
            for name in crate::codegen_abi::REALM_REST_NAMES.split_terminator(' ') {
                if let Some(slot) = crate::object::runtime_layouts::builtin_global_slot(name) {
                    // GC_STORE_AUDIT(INIT): unpublished record; an internal word, no managed edge.
                    *fields.add(slot) = crate::codegen_abi::REALM_UNBOUND_POISON;
                }
            }
        }
    }
    // A realm populated in one pass is complete from its allocation: the one
    // pointer cell, as always. Phase A alone publishes the core cell instead,
    // and the phase-B driver sets (and registers) the complete one.
    let cell: *const std::cell::Cell<u64> = THREAD_GLOBAL_THIS.with(|c| {
        if phases == RealmPhases::Both {
            c.core.set(CORE_ONE_PASS);
            &c.whole as *const std::cell::Cell<u64>
        } else {
            &c.core as *const std::cell::Cell<u64>
        }
    });
    // SAFETY: the thread-local's cell, live for the life of this thread.
    let cell = unsafe { &*cell };
    cell.set(crate::value::js_nanbox_pointer(new_ptr).to_bits());
    // The thread-local cache stores the tagged JSValue, independently of
    // GLOBAL_THIS_PTR's raw pointer field. Register its writable word so marking
    // uses that encoding and every copying collection rewrites the cache too.
    // Otherwise later js_get_global_this() calls could read the from-space
    // object after its overflow fields were rekeyed to the moved copy.
    let cache_slot = cell.as_ptr() as usize;
    crate::gc::js_gc_register_global_root(cache_slot as i64);
    // Publish to the process-global GC-root slot so this thread's collector marks
    // it (the unit-test harness runs tests sequentially, so the slot always holds
    // the running thread's global). `GLOBAL_THIS_READY` is toggled around
    // population so any concurrent reader spins until the field bag is complete.
    GLOBAL_THIS_READY.store(false, Ordering::Release);
    // GC_STORE_AUDIT(ROOT): GLOBAL_THIS_PTR is a mutable root visited by scan_object_cache_roots_mut.
    crate::gc::runtime_store_root_atomic_raw_i64(&GLOBAL_THIS_PTR, new_ptr, Ordering::Release);
    // Populate constructor values for `globalThis.Array` / `context.Array` style
    // reads without changing bare `new Array`.
    if phases == RealmPhases::Both {
        populate_global_this_builtins(new_ptr as *mut ObjectHeader);
    } else {
        THREAD_GLOBAL_THIS.with(|c| c.core_running.set(true));
        populate_realm_core(new_ptr as *mut ObjectHeader);
        THREAD_GLOBAL_THIS.with(|c| c.core_running.set(false));
    }
    drop(bootstrap_window);
    GLOBAL_THIS_READY.store(true, Ordering::Release);
    // #6982: population allocates heavily, so an evacuating minor may have moved
    // the singleton since `new_ptr` was taken. The registered root slot above is
    // rewritten to the forwarding address by the collector, so re-read it rather
    // than handing back the stale from-space pointer. (`GLOBAL_THIS_PTR` is
    // likewise rewritten by `scan_object_cache_roots_mut`.) Falling back to
    // `new_ptr` keeps the pre-existing behaviour if the cache was cleared.
    let current = cell.get();
    // The global binding object (DYNP2 step 5 rule 1): phase A's slots are
    // bound, and a realm populated in one pass is complete.
    let bound = if current != 0 {
        crate::value::js_nanbox_get_pointer(f64::from_bits(current)) as *const ObjectHeader
    } else {
        new_ptr as *const ObjectHeader
    };
    crate::agent_ptrs::publish_global_binding(false, bound);
    if phases == RealmPhases::Both {
        crate::agent_ptrs::publish_global_binding(true, bound);
    }
    if current != 0 {
        f64::from_bits(current)
    } else {
        crate::value::js_nanbox_pointer(new_ptr)
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_global_or_console_property_by_name(
    key: *const crate::StringHeader,
) -> f64 {
    if !key.is_null() {
        let key_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let key_len = (*key).byte_len as usize;
        let property_name =
            std::str::from_utf8(std::slice::from_raw_parts(key_ptr, key_len)).unwrap_or("");
        if is_native_module_callable_export("console", property_name) {
            return js_native_module_property_by_name(
                b"console".as_ptr(),
                "console".len(),
                key_ptr,
                key_len,
            );
        }
    }

    let global_box = js_get_global_this();
    let global = crate::value::JSValue::from_bits(global_box.to_bits());
    if global.is_pointer() {
        let obj = global.as_pointer::<ObjectHeader>() as *mut ObjectHeader;
        return js_object_get_field_by_name_f64(obj, key);
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

// Note: `navigator` (#2923) is installed on the singleton directly (see
// `populate_global_this_builtins`) rather than via this generic namespace
// loop because it needs its own field-populated object, not an empty stub.

/// No-op thunk used as the function body for most singleton globalThis
/// built-in constructor values. Lets `globalThis.Array` carry a real
/// ClosureHeader (so `typeof globalThis.Array === "function"`) without
/// implementing actual constructor dispatch through this path — bare
/// `new Array(n)` continues to flow through codegen's `lower_new` arm and
/// the runtime `js_array_alloc` machinery, so callers that follow the
/// usual `new <Ident>(...)` pattern are unaffected. Calling these
/// sentinels directly (e.g. `globalThis.Array(3)`) returns undefined —
/// best-effort no-op rather than throwing — and remains a known gap for
/// non-String call-form constructors after re-binding the global to a local.
// This function's address identifies builtin constructors across separately
// linked runtime and stdlib archives. Thin LTO must not replace each copy with
// a different unrelated undefined-returning thunk. Keep one external symbol
// and a distinct body, even when changes elsewhere alter LTO partitioning.
#[unsafe(no_mangle)]
#[inline(never)]
pub(crate) extern "C" fn global_this_builtin_noop_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    std::hint::black_box(global_this_builtin_noop_thunk as *const u8);
    super::generator::refuse_function_kind_constructor(closure as usize);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(crate) extern "C" fn global_this_date_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    let string = crate::date_hook_slots::js_date_to_string(crate::date_hook_slots::js_date_new());
    crate::value::js_nanbox_string(string as i64)
}

fn global_this_fetch_option(init: f64, name: &[u8]) -> f64 {
    let value = crate::value::JSValue::from_bits(init.to_bits());
    if !value.is_reference() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let raw = crate::value::js_nanbox_get_pointer(init);
    // A handle-backed init object — `new Response(body, otherResponse)`, which is
    // how `NextResponse.json(data, {status})` forwards its init through
    // `super(body, response)` — is a fetch-band handle id, not a heap
    // `ObjectHeader`. `is_valid_obj_ptr` rejects it, so `status` / `statusText` /
    // `headers` all read `undefined` and the new Response silently defaulted to
    // 200: every `NextResponse.json(x, {status:401})` route returned 200.
    // `js_object_get_field_by_name_f64` routes a handle through the handle
    // property dispatch (where Response `.status` etc. resolve), so hand it the
    // handle directly instead of bailing.
    if crate::value::addr_class::is_handle_band(raw as usize) {
        if raw == 0 {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        return js_object_get_field_by_name_f64(raw as *const ObjectHeader, key);
    }
    if raw < 0x10000 || !is_valid_obj_ptr(raw as *const u8) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    js_object_get_field_by_name_f64(raw as *const ObjectHeader, key)
}

fn global_this_fetch_option_string_ptr(init: f64, name: &[u8]) -> *const crate::StringHeader {
    let value = global_this_fetch_option(init, name);
    if matches!(
        value.to_bits(),
        crate::value::TAG_UNDEFINED | crate::value::TAG_NULL
    ) {
        return std::ptr::null();
    }
    crate::value::js_jsvalue_to_string(value)
}

fn global_this_headers_handle_from_value(value: f64) -> f64 {
    if matches!(
        value.to_bits(),
        crate::value::TAG_UNDEFINED | crate::value::TAG_NULL
    ) {
        return 0.0;
    }
    let headers = super::super::global_fetch::call_global_headers_new();
    if headers.to_bits() == crate::value::TAG_UNDEFINED {
        return 0.0;
    }
    super::super::global_fetch::call_global_headers_init_from_value(headers, value);
    headers
}

fn global_this_init_headers_handle(init: f64) -> f64 {
    global_this_headers_handle_from_value(global_this_fetch_option(init, b"headers"))
}

pub(crate) extern "C" fn global_this_blob_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    parts: f64,
    options: f64,
) -> f64 {
    // BlobPropertyBag in dictionary order: [[Get]] `endings`, `type`, then
    // `endings` is checked (node `lib/internal/blob.js`).
    let scope = crate::gc::RuntimeHandleScope::new();
    let parts = scope.root_nanbox_f64(parts);
    let options = scope.root_nanbox_f64(options);
    // The parts are converted and `options` checked before an option is read.
    let parts = scope.root_nanbox_f64(crate::object::blob_options::js_blob_prepare(
        parts.get_nanbox_f64(),
        options.get_nanbox_f64(),
    ));
    let endings = global_this_fetch_option(options.get_nanbox_f64(), b"endings");
    let endings = scope.root_nanbox_f64(endings);
    let type_value = global_this_fetch_option(options.get_nanbox_f64(), b"type");
    let type_value = scope.root_nanbox_f64(type_value);
    let native = crate::object::blob_options::js_blob_options_endings(endings.get_nanbox_f64());
    super::super::global_fetch::call_global_blob_new(
        parts.get_nanbox_f64(),
        type_value.get_nanbox_f64(),
        native,
    )
}

pub(crate) extern "C" fn global_this_file_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    parts: f64,
    name: f64,
    options: f64,
) -> f64 {
    // FilePropertyBag: [[Get]] `endings`, `type`, check `endings`, ToString
    // `type`, then [[Get]] `lastModified` (node `lib/internal/file.js` reads
    // it after the Blob constructor).
    let scope = crate::gc::RuntimeHandleScope::new();
    let parts = scope.root_nanbox_f64(parts);
    let name = scope.root_nanbox_f64(name);
    let options = scope.root_nanbox_f64(options);
    // The parts are converted and `options` checked before an option is read.
    let parts = scope.root_nanbox_f64(crate::object::blob_options::js_blob_prepare(
        parts.get_nanbox_f64(),
        options.get_nanbox_f64(),
    ));
    let endings = global_this_fetch_option(options.get_nanbox_f64(), b"endings");
    let endings = scope.root_nanbox_f64(endings);
    let type_value = global_this_fetch_option(options.get_nanbox_f64(), b"type");
    let type_value = scope.root_nanbox_f64(type_value);
    let native = crate::object::blob_options::js_blob_options_endings(endings.get_nanbox_f64());
    let type_value = crate::object::blob_options::js_blob_options_type(type_value.get_nanbox_f64());
    let type_value = scope.root_nanbox_f64(type_value);
    let last_modified = global_this_fetch_option(options.get_nanbox_f64(), b"lastModified");
    let last_modified = if last_modified.to_bits() == crate::value::TAG_UNDEFINED {
        f64::NAN
    } else {
        last_modified
    };
    super::super::global_fetch::call_global_file_new(
        parts.get_nanbox_f64(),
        name.get_nanbox_f64(),
        type_value.get_nanbox_f64(),
        last_modified,
        native,
    )
}

pub(crate) extern "C" fn global_this_headers_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    init: f64,
) -> f64 {
    let headers = super::super::global_fetch::call_global_headers_new();
    if headers.to_bits() == crate::value::TAG_UNDEFINED {
        return headers;
    }
    if init.to_bits() != crate::value::TAG_UNDEFINED {
        super::super::global_fetch::call_global_headers_init_from_value(headers, init);
    }
    headers
}

pub(crate) extern "C" fn global_this_response_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    body: f64,
    init: f64,
) -> f64 {
    // Route the body through the registered body-init helper (stdlib
    // `js_response_body_init_ptr`) so a binary body — Buffer / Uint8Array /
    // ArrayBuffer — copies its raw bytes instead of being stringified to a
    // zero-filled payload (#5435). String bodies fall back to the ordinary
    // coercion. Mirrors the Request thunk's body handling above.
    //
    // It runs last: it leaves part of the body in per-thread state that a
    // Response or Request built by one of init's getters would consume. The
    // body's `toString` still runs before those getters, as in node.
    let scope = crate::gc::RuntimeHandleScope::new();
    let init = scope.root_nanbox_f64(init);
    let body = super::super::global_fetch::call_global_body_convert(body);
    let body = scope.root_nanbox_f64(body);
    let status = global_this_fetch_option(init.get_nanbox_f64(), b"status");
    let status = if status.to_bits() == crate::value::TAG_UNDEFINED {
        0.0
    } else {
        status
    };
    let status = scope.root_nanbox_f64(status);
    let status_text = scope.root_string_ptr(global_this_fetch_option_string_ptr(
        init.get_nanbox_f64(),
        b"statusText",
    ));
    let headers = scope.root_nanbox_f64(global_this_init_headers_handle(init.get_nanbox_f64()));
    let body_ptr = if matches!(
        body.get_nanbox_f64().to_bits(),
        crate::value::TAG_UNDEFINED | crate::value::TAG_NULL
    ) {
        std::ptr::null()
    } else {
        super::super::global_fetch::call_global_body_init_ptr(body.get_nanbox_f64())
    };
    status_text.with_const_ptr(|text| {
        super::super::global_fetch::call_global_response_new(
            body_ptr,
            status.get_nanbox_f64(),
            text,
            headers.get_nanbox_f64(),
        )
    })
}

pub(crate) extern "C" fn global_this_request_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    input: f64,
    init: f64,
) -> f64 {
    super::super::global_fetch::call_global_request_new(input, init)
}

/// Resolve a NaN-boxed `this` value to a heap `ObjectHeader` pointer, or
/// `None` for a non-pointer / small-handle / null receiver.
unsafe fn subclass_this_object_ptr(this_box: f64) -> Option<*mut ObjectHeader> {
    let bits = this_box.to_bits();
    if (bits >> 48) != 0x7FFD {
        return None;
    }
    let raw = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if !crate::value::addr_class::is_plausible_heap_addr(raw) {
        return None;
    }
    Some(raw as *mut ObjectHeader)
}

/// Stash the id of a freshly-created native Web-Fetch handle (`handle_box` is
/// the NaN-boxed pointer-tagged value the Request/Response thunk returns) on a
/// subclass instance's `this` under `__perry_fetch_handle__`. Stored as a
/// pointer-tagged value so the collector traces its registry ownership.
pub(crate) unsafe fn attach_fetch_handle_to_this(this_box: f64, handle_box: f64) {
    if subclass_this_object_ptr(this_box).is_some() {
        crate::object::field_get_set::FETCH_SUBCLASS_EVER
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let scope = crate::gc::RuntimeHandleScope::new();
        let owner = scope.root_nanbox_f64(this_box);
        let _handle = scope.root_nanbox_f64(handle_box);
        // A private element, not a property: reflection never sees it.
        crate::object::field_get_set::fetch_subclass_handle_element(|e| {
            e.set(owner.get_nanbox_f64(), _handle.get_nanbox_f64())
        });
    }
}

/// Stash the NaN-boxed Temporal cell (`cell_box`, what a `Temporal.<Type>`
/// constructor thunk returns) on a `class X extends Temporal.<Type>` subclass
/// instance's `this` under `__perry_temporal_cell__`. Stored as a real
/// pointer-valued field so method/getter/instanceof dispatch can recover the
/// cell (`temporal_subclass_cell`) and GC keeps it alive. (#5587)
#[cfg(feature = "temporal")]
unsafe fn attach_temporal_cell_to_this(this_box: f64, cell_box: f64) {
    if let Some(obj) = subclass_this_object_ptr(this_box) {
        // #7795: arm the probe gate before the field exists, so no reader can
        // observe a stashed cell while the flag still says "never".
        crate::object::field_get_set::TEMPORAL_SUBCLASS_EVER
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let key = crate::string::js_string_from_bytes(
            crate::object::TEMPORAL_SUBCLASS_CELL_FIELD.as_ptr(),
            crate::object::TEMPORAL_SUBCLASS_CELL_FIELD.len() as u32,
        );
        crate::object::js_object_set_field_by_name(obj, key, cell_box);
    }
}

/// `class X extends Temporal.<Type>` super-call handling, shared by the two
/// `super()` lowerings: the flat-arg runtime-value dispatcher
/// (`js_fetch_or_value_super`, the non-spread `super(a, b)` path) and the
/// args-array `js_super_construct_apply` (the `super(...spread)` path). When
/// `parent_val` is a Temporal constructor, run it (Temporal ctors return a
/// fresh cell and never mutate their `this`) and stash the returned cell
/// on `this_box` so method / getter / instanceof dispatch can recover the
/// Temporal brand. Returns `true` when handled. (#5587)
#[cfg(feature = "temporal")]
pub(crate) unsafe fn temporal_subclass_super(
    parent_val: f64,
    this_box: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> bool {
    if super::temporal_ctor_kind(parent_val).is_none() {
        return false;
    }
    // Several Temporal constructors (`PlainDate`/`PlainTime`/`Instant`/…) are
    // `[[Construct]]`-only and throw "requires 'new'" when `new.target` is
    // undefined. Invoking the parent here IS a construct, so set `new.target`
    // to the parent ctor for the duration of the call (the cell it returns is
    // re-homed onto the subclass `this`; the exact new.target identity is not
    // observable to these native ctors beyond being defined). Restore after.
    // #9445: root `this_box` (consumed again below) across the parent
    // constructor call.
    let this_scope = crate::gc::RuntimeHandleScope::new();
    let this_h = this_scope.root_nanbox_f64(this_box);
    // #10490: the displaced `new.target` crosses the same call. Its save
    // also tells a landing pad what to put back if the call throws.
    let prev_nt = this_scope.root_new_target_save(crate::object::js_new_target_set(parent_val));
    crate::object::set_construct_callee(parent_val);
    let cell = crate::closure::native_call_value_this(
        parent_val,
        crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
        args_ptr,
        args_len,
    );
    crate::object::js_new_target_set(prev_nt.get_nanbox_f64());
    if crate::temporal::is_temporal_value(cell) {
        attach_temporal_cell_to_this(this_h.get_nanbox_f64(), cell);
    }
    true
}

/// `super(input, init)` for `class X extends Request`. Allocates the underlying
/// native Request handle and stashes it on `this`; inherited body methods /
/// property getters are forwarded to the handle at access time. Returns
/// `undefined` (the super-call value).
#[unsafe(no_mangle)]
pub extern "C" fn js_request_subclass_init(this_box: f64, input: f64, init: f64) -> f64 {
    unsafe { init_fetch_backed_receiver("Request", this_box, input, init) };
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `super(body, init)` for `class X extends Response`. Mirror of
/// `js_request_subclass_init` for the Response handle.
#[unsafe(no_mangle)]
pub extern "C" fn js_response_subclass_init(this_box: f64, body: f64, init: f64) -> f64 {
    unsafe { init_fetch_backed_receiver("Response", this_box, body, init) };
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `super(a, b)` of a WHATWG Fetch base (`Request`, `Response`, `Headers`,
/// `Blob`, `FormData`). Their values are registry handles, which carry neither a shape nor
/// a [[Prototype]] of their own, so a handle can never BE a subclass instance.
/// The receiver the derived `new` already allocated (its shape names the
/// subclass prototype) stays `this`: the base builds its native storage and
/// the receiver keeps it under the hidden backing field, which the inherited
/// getters, methods and `instanceof` read. Returns whether `name` is such a
/// base.
pub(crate) unsafe fn init_fetch_backed_receiver(
    name: &str,
    this_box: f64,
    arg0: f64,
    arg1: f64,
) -> bool {
    if name == "Headers" {
        // A Headers is an ordinary object: the receiver itself takes the list.
        super::super::global_fetch::call_global_headers_init_from_value(this_box, arg0);
        return true;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_box);
    let this = crate::closure::JsThis::UNDEFINED;
    let handle = match name {
        "Request" => global_this_request_thunk(std::ptr::null(), this, arg0, arg1),
        "Response" => global_this_response_thunk(std::ptr::null(), this, arg0, arg1),
        "Blob" => global_this_blob_thunk(std::ptr::null(), this, arg0, arg1),
        "FormData" => match crate::object::fetch_prototypes::new_form_data() {
            Some(form) => form,
            None => return false,
        },
        _ => return false,
    };
    attach_fetch_handle_to_this(this_h.get_nanbox_f64(), handle);
    true
}

// The two shims above are reached only from codegen-emitted IR (the
// `Expr::SuperCall` Request/Response arm); pin them so the auto-optimize
// bitcode rebuild's dead-strip can't drop them (see
// project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_REQUEST_SUBCLASS_INIT: extern "C" fn(f64, f64, f64) -> f64 =
    js_request_subclass_init;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_RESPONSE_SUBCLASS_INIT: extern "C" fn(f64, f64, f64) -> f64 =
    js_response_subclass_init;

/// #5657: native builtin constructors that REJECT being called as a plain
/// function (`X is not a function` / `Constructor X requires 'new'`). A
/// `class D extends <one of these> {}` must NOT run the parent as a function in
/// `super()` — Perry can't give the instance the builtin's internal slots, so
/// `super()` is a best-effort no-op (the instance is already allocated with the
/// correct dynamic-parent prototype chain, so `instanceof` holds). This is the
/// VALUE-based companion to codegen's name-based guard
/// (`crate::expr::is_other_builtin_constructor_name` in
/// `perry-codegen/src/expr/this_super_call.rs`); the two lists must stay in
/// lockstep. Resolving by value (not textual name) also catches aliased parents
/// — `const AB = ArrayBuffer; class X extends AB {}` — which the name guard
/// can't see. `Request`/`Response` (native fetch-handle attach) and the `Error`
/// family (callable error thunk) are deliberately EXCLUDED: they keep their
/// dispatch.
fn is_uncallable_builtin_super_parent(name: &str) -> bool {
    matches!(
        name,
        "Map"
            | "Set"
            | "WeakMap"
            | "WeakSet"
            | "Array"
            | "ArrayBuffer"
            | "SharedArrayBuffer"
            | "DataView"
            | "Boolean"
            | "Number"
            | "String"
            | "Date"
            | "RegExp"
            | "Promise"
            | "Function"
            | "BigInt"
            | "Symbol"
            | "Object"
            | "Int8Array"
            | "Uint8Array"
            | "Uint8ClampedArray"
            | "Int16Array"
            | "Uint16Array"
            | "Int32Array"
            | "Uint32Array"
            | "Float16Array"
            | "Float32Array"
            | "Float64Array"
            | "BigInt64Array"
            | "BigUint64Array"
    )
}

fn is_uncallable_builtin_super_parent_class_id(class_id: u32) -> bool {
    if class_id == 0 {
        return false;
    }
    const NAMES: &[&str] = &[
        "Map",
        "Set",
        "WeakMap",
        "WeakSet",
        "Array",
        "ArrayBuffer",
        "DataView",
        "Boolean",
        "Number",
        "String",
        "Date",
        "RegExp",
        "Promise",
        "Function",
        "BigInt",
        "Symbol",
        "Object",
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
    NAMES
        .iter()
        .any(|name| super::super::instanceof::global_builtin_constructor_class_id(name) == class_id)
}

/// `super(...)` for `class X extends <runtime-value constructor>` where the
/// parent expression is an alias of the global `Request`/`Response` constructor
/// — e.g. `@hono/node-server`'s `class Request extends GlobalRequest` with
/// `GlobalRequest = global.Request`. The textual parent name is the alias
/// ("GlobalRequest"), not "Request", so codegen can't statically route it;
/// instead every runtime-value `super()` dispatches through here. When
/// `parent_val` resolves to the Request/Response constructor we allocate the
/// native handle and stash it on `this` (so inherited body methods work);
/// otherwise we fall back to an ordinary value call with `this` passed,
/// preserving the prior behavior for every other
/// runtime-value parent (Effect's `Data.Class`, etc.).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C-unwind" fn js_fetch_or_value_super(
    parent_val: f64,
    this_box: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let new_target_scope = crate::gc::RuntimeHandleScope::new();
    let _new_target = crate::object::SuperNewTargetScope::bind(&new_target_scope, this_box);

    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    // `extends null` is valid at ClassDefinitionEvaluation time, but its
    // derived constructor has no super-constructor to invoke.  An explicit or
    // synthesized `super()` therefore throws TypeError.
    if crate::value::JSValue::from_bits(parent_val.to_bits()).is_null() {
        crate::object::object_ops::throw_object_type_error(
            b"Super constructor null is not a constructor",
        );
    }
    // A bound parent constructs its target with the bound arguments first
    // (BoundFunctionExoticObjects.[[Construct]]): its bound `this` plays no
    // part, so the target takes the super call on this same receiver. The
    // active `new.target` becomes the target only where it is the bound
    // function itself (`Reflect.construct(S, [], B)`); `_new_target` restores
    // it on return.
    let active_new_target = crate::object::js_new_target_get();
    if let Some((target, args, new_target)) =
        super::super::class_registry::unwrap_bound_construct_chain(
            parent_val,
            args_ptr,
            args_len,
            active_new_target,
        )
    {
        crate::object::js_new_target_set(new_target);
        return js_fetch_or_value_super(target, this_box, args.as_ptr(), args.len());
    }
    // A dynamic parent that resolved to a ClassRef (INT32-tagged) is a
    // real registered Perry class — `class X extends _mod.default`
    // where the default export is a user class (Next.js
    // `NextNodeServer extends base-server`'s default `Server`). A
    // ClassRef is NaN-tagged, so `js_native_call_value` below would
    // early-return `undefined` (it treats NaN as not callable) and the
    // base constructor would never run — parent `this.<field> = …`
    // writes (e.g. `this.nextConfig = opts`) would be lost. Invoke the
    // class constructor directly on `this` instead.
    if let Some(parent_cid) = crate::object::class_value::class_value_id(parent_val) {
        if let Some(obj) = subclass_this_object_ptr(this_box) {
            return super::super::class_constructors::run_class_constructor_on_this_flat(
                parent_cid, obj as i64, args_ptr, args_len,
            );
        }
        // A ClassRef is NaN-tagged and is NEVER callable via
        // `js_native_call_value` (it early-returns `undefined`). Return
        // here unconditionally — whether or not a constructor was found
        // and run — instead of falling through to the closure-dispatch
        // path below, which would (a) silently produce `undefined` and
        // (b) skip the `parent_closure_in_chain` recovery that only
        // applies to closure/object parents, not a ClassRef.
        return undef;
    }
    // #6530: the parent can be a per-evaluation CLASS OBJECT — what a
    // capture-carrying class statement materializes as (bundled zod's
    // `class ZodEffects extends ZodType` where ZodType captures module
    // helpers, registered via `js_register_class_parent_dynamic`).
    // Dispatching it through `js_native_call_value` below hits that
    // helper's class-object arm, which CONSTRUCTS a fresh parent
    // instance — and this super leg drops the result, so the parent
    // constructor never ran on `this` and every base-ctor field
    // (zod's `_def`, the bound methods) stayed undefined. Route
    // through the same flat constructor-on-`this` dispatch as the
    // ClassRef arm above, using the template class id stamped on the
    // class object at `js_object_alloc` time.
    if super::super::class_registry::is_class_object_value(parent_val) {
        let p = (parent_val.to_bits() & crate::value::POINTER_MASK) as usize;
        if super::super::class_registry::is_class_object_ptr(p as *const u8) {
            let parent_cid =
                crate::object::object_member_class_id(p as *const crate::object::ObjectHeader);
            if parent_cid != 0
                && let Some(obj) = subclass_this_object_ptr(this_box)
            {
                // A fresh class object's constructor environment
                // is per evaluation. Replaying by class id alone
                // consults the template-wide declaration snapshot
                // and drops captured values such as a factory's
                // `tag`. Use the class-object replay path so this
                // exact parent's `__perry_ctor_caps` supplies its
                // synthesized capture params.
                return super::super::class_constructors::replay_class_object_constructor(
                    parent_val, parent_cid, obj, args_ptr, args_len,
                );
            }
            return undef;
        }
    }

    // Resolve each candidate once. Ordinary parents must not pay a second
    // closure/header probe or repeat the dynamic-parent registry lookup just
    // because native net constructors now carry an immutable class fact.
    let parent_missing = crate::value::JSValue::from_bits(parent_val.to_bits()).is_undefined();
    let native_parent =
        super::super::native_module::bound_native_parent(parent_val).or_else(|| {
            if !parent_missing {
                return None;
            }
            let obj = subclass_this_object_ptr(this_box)?;
            super::super::native_module::bound_native_parent(
                crate::object::class_registry::js_get_dynamic_parent_value(
                    crate::object::object_member_class_id(obj),
                ),
            )
        });
    let bound_native_parent = match native_parent {
        Some(super::super::native_module::BoundNativeParent::NativeClass(class)) => {
            let options = if args_len > 0 && !args_ptr.is_null() {
                *args_ptr
            } else {
                undef
            };
            let callback = if args_len > 1 && !args_ptr.is_null() {
                *args_ptr.add(1)
            } else {
                undef
            };
            super::super::native_module_dispatch::js_net_subclass_init(
                this_box,
                options,
                callback,
                u32::from(class == crate::native_class_ids::NET_SERVER),
            );
            return undef;
        }
        Some(super::super::native_module::BoundNativeParent::Export(module, method)) => {
            Some((module, method))
        }
        None => None,
    };
    if let Some((module, method)) = bound_native_parent.as_ref()
        && super::super::native_module::normalize_native_module_alias(module.as_str()) == "events"
    {
        let options = if args_len != 0 && !args_ptr.is_null() {
            *args_ptr
        } else {
            undef
        };
        match method.as_str() {
            "EventEmitter" => {
                return crate::stream_hooks::js_event_emitter_subclass_init(this_box, options);
            }
            "EventEmitterAsyncResource" => {
                return crate::stream_hooks::js_event_emitter_async_resource_subclass_init(
                    this_box, options,
                );
            }
            _ => {}
        }
    }
    if bound_native_parent
        .as_ref()
        .is_some_and(|(module, method)| {
            super::super::native_module::normalize_native_module_alias(module.as_str()) == "wasi"
                && method.as_str() == "WASI"
        })
    {
        let arg0 = if args_len >= 1 && !args_ptr.is_null() {
            *args_ptr
        } else {
            undef
        };
        crate::wasi_hook_slots::js_wasi_init_subclass(this_box, arg0);
        return undef;
    }
    // #10453: `class X extends AsyncResource` threw "Class constructor
    // AsyncResource cannot be invoked without 'new'" for every heritage
    // shape EXCEPT a bare `import { AsyncResource } from "node:async_hooks"`
    // — the only shape `canonical_native_parent_name` recognizes statically
    // (`crates/perry-hir/src/lower_decl/class_decl.rs`), which routes to the
    // dedicated `js_async_resource_subclass_init` codegen
    // (`crates/perry-codegen/src/expr/this_super_call.rs`). A local alias
    // (`const Alias = AsyncResource`), a namespace member
    // (`ah.AsyncResource`), and a CJS destructured
    // `require('node:async_hooks')` all resolve `parent_val` to the exact
    // same bound-native-export value the canonical import does, but HIR
    // lowering can't see that statically for those shapes, so `super()` fell
    // through to the ordinary value-super dispatch below — a plain CALL of
    // the bound export, which `AsyncResource` throws on by design when
    // invoked without `new` (`nm_dispatch_async_hooks`). Recognize the value
    // here instead, exactly as the WASI arm above does, and run the same
    // native-backing init the canonical path uses.
    if bound_native_parent
        .as_ref()
        .is_some_and(|(module, method)| {
            super::super::native_module::normalize_native_module_alias(module.as_str())
                == "async_hooks"
                && method.as_str() == "AsyncResource"
        })
    {
        let type_value = if args_len >= 1 && !args_ptr.is_null() {
            *args_ptr
        } else {
            undef
        };
        let options = if args_len >= 2 && !args_ptr.is_null() {
            *args_ptr.add(1)
        } else {
            undef
        };
        crate::async_hook_slots::js_async_resource_subclass_init(this_box, type_value, options);
        return undef;
    }
    // #10625: `class X extends AsyncLocalStorage` reached indirectly (local
    // alias, namespace member, CJS destructured `require()`) hits the same gap
    // #10453/#10621 fixed for AsyncResource: only the canonical bare
    // `import { AsyncLocalStorage } from "node:async_hooks"` binding is
    // recognized statically at HIR-lowering time
    // (`crates/perry-hir/src/lower_decl/class_decl.rs`), which routes to
    // perry-stdlib's `js_async_local_storage_subclass_init` via a
    // codegen-declared extern symbol
    // (`crates/perry-codegen/src/expr/this_super_call.rs`). Every other
    // heritage shape resolves `parent_val` to the identical bound native
    // export here, but this crate cannot call that stdlib helper directly —
    // perry-runtime cannot depend on perry-stdlib, where the helper (and the
    // `Handle` registry backing it) live — so route through the registration
    // hook perry-stdlib installs at startup instead, exactly like the WASI arm
    // above.
    if bound_native_parent
        .as_ref()
        .is_some_and(|(module, method)| {
            super::super::native_module::normalize_native_module_alias(module.as_str())
                == "async_hooks"
                && method.as_str() == "AsyncLocalStorage"
        })
    {
        let ptr = crate::value::JS_NATIVE_ASYNC_LOCAL_STORAGE_SUBCLASS_INIT
            .load(std::sync::atomic::Ordering::SeqCst);
        if !ptr.is_null() {
            let dispatch: crate::value::JsNativeAsyncLocalStorageSubclassInitFn =
                std::mem::transmute(ptr);
            return dispatch(this_box);
        }
    }
    // `class X extends v8.Serializer` (and the other codec classes): the
    // export throws when it is called, and its state goes onto the receiver.
    if let Some((module, method)) = bound_native_parent.as_ref()
        && module == "v8"
        && crate::object::nm_v8_subclass_init(method, this_box, args_ptr, args_len)
    {
        return undef;
    }
    // `class C extends Gzip` (any native module constructor whose state the
    // instance carries): the state is attached to the receiver, the receiver
    // is not replaced. The ordinary dispatch below constructed a FRESH native
    // instance on the base prototype, which `super()` then bound as `this`, so
    // the instance lost the subclass prototype and its overrides. Ask the
    // native side for the constructor's in-place form first: the same
    // `js_zlib_<codec>_init(owner, opts)` the static lowering emits when it can
    // see the base, so an implicit constructor, an explicit `super(...args)`
    // and a dynamic heritage all build the one instance. An export with no
    // in-place form answers undefined and keeps the paths below.
    if let Some((module, method)) = bound_native_parent.as_ref()
        && subclass_this_object_ptr(this_box).is_some()
    {
        let module = super::super::native_module::normalize_native_module_alias(module.as_str());
        let options = if args_len >= 1 && !args_ptr.is_null() {
            *args_ptr
        } else {
            undef
        };
        // Who owns the constructor answers the in-place init: the
        // runtime's own natives run their init here (installed or not:
        // the hook below is filled only by the zlib features and a
        // runtime-only link never fills it); every other export asks the
        // hook. A second runtime-owned native gets its own arm.
        let initialized = match (module, method.as_str()) {
            // `class X extends AssertionError`: node declares
            // `class AssertionError extends Error`, so `super(options)`
            // initializes the derived receiver.
            ("assert" | "assert/strict", "AssertionError") => {
                super::super::assert::js_assert_assertion_error_init_receiver(this_box, options)
            }
            ("assert" | "assert/strict", "Assert") => {
                super::super::assert::js_assert_assert_init_receiver(this_box, options)
            }
            _ => {
                let ptr =
                    crate::value::JS_NATIVE_SUBCLASS_INIT.load(std::sync::atomic::Ordering::SeqCst);
                if ptr.is_null() {
                    undef
                } else {
                    let init: crate::value::JsNativeSubclassInitFn = std::mem::transmute(ptr);
                    init(
                        module.as_ptr(),
                        module.len(),
                        method.as_ptr(),
                        method.len(),
                        this_box,
                        args_ptr,
                        args_len,
                    )
                }
            }
        };
        if !crate::value::JSValue::from_bits(initialized.to_bits()).is_undefined() {
            return undef;
        }
    }
    // #10448: `class X extends Transform` (and Readable/Writable/Duplex)
    // never called the subclass's `_transform`/`_write`/`_read` override
    // unless the heritage was a shape `is_genuine_node_stream_parent`
    // recognizes statically (`crates/perry-hir/src/lower_decl/class_decl.rs`)
    // — a local alias (`const Alias = Transform`), a namespace member reached
    // through a CJS destructured `require('stream')`, or an indirect
    // subclass all fell through to the ordinary-call dispatch below,
    // which invokes the bound `stream` export as a plain constructor and
    // drops the result — `this` stayed an empty object, so `write()` threw
    // `ERR_METHOD_NOT_IMPLEMENTED`. Recognize the resolved bound-export
    // value here, exactly as the WASI arm above does, and run the same
    // runtime shim the static `extends Transform` path already uses
    // (`js_node_stream_*_subclass_init`, `crates/perry-codegen/src/expr/write_barrier.rs`'s
    // `lower_node_stream_super_init`), so every heritage shape installs the
    // override onto `this` identically.
    //
    // #10798: `Stream` (the legacy `node:stream` base that `Readable` and
    // friends themselves derive from) is a DIFFERENT shape than
    // `PassThrough`: it carries no hidden per-instance state at all — in
    // Node it is literally `EventEmitter` plus a `pipe()` prototype method
    // (`lib/internal/streams/legacy.js`: `Stream(opts) { EventEmitter.call(this,
    // opts); }`), so there is no `_readableState`/`_transform`-shaped field
    // that needs pre-seeding, and no `js_node_stream_stream_subclass_init`
    // is needed (there isn't one, and adding one would duplicate
    // `js_event_emitter_subclass_init` for no reason). `canonical_native_parent_name`
    // does not list `Stream` either, so — unlike Readable/Writable/Duplex/
    // Transform, which have a fast STATIC path for a plain `import` and only
    // fall here for the aliased/namespace/CJS-destructured shapes — every
    // `extends Stream` heritage shape (bare ident, namespace member,
    // destructured CJS `require`) already reaches this dynamic dispatch
    // uniformly. Reuse the existing EventEmitter shim rather than adding a
    // stream-specific one: it installs the identical `.on`/`.emit`/`.once`/…
    // surface Stream needs, and `pipe()` resolves through the ordinary
    // prototype chain once the parent edge is wired (unaffected by this
    // arm). `Stream` IS a real constructor with a usable prototype in
    // Perry's runtime (`bound_native_callable_export_value("stream",
    // "Stream")`, #10430's `new Stream()` fix), so — unlike `PassThrough` —
    // this one-line dispatch arm is not a no-op.
    if let Some((module, method)) = bound_native_parent.as_ref()
        && super::super::native_module::normalize_native_module_alias(module.as_str()) == "stream"
    {
        let opts = if args_len >= 1 && !args_ptr.is_null() {
            *args_ptr
        } else {
            undef
        };
        if crate::object::native_this_alias::run_node_stream_subclass_init(
            method.as_str(),
            this_box,
            opts,
        ) {
            return undef;
        }
    }
    // #10454: `class X extends http.ServerResponse` — `ServerResponse` is a
    // handle factory, not an initializer of `this`, so the ordinary dispatch
    // below built a handle and dropped it. Construct it and alias `this` to
    // the handle, exactly as `ServerResponse.call(this, req)` does.
    if let Some((module, method)) = bound_native_parent.as_ref() {
        let args: &[f64] = if args_ptr.is_null() || args_len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(args_ptr, args_len)
        };
        if crate::object::native_this_alias::construct_aliased_native_class(
            module, method, this_box, args,
        )
        .is_some()
        {
            return undef;
        }
    }
    // These two classes throw when they are called. What they construct becomes
    // `this`, as the handle that a call of the other crypto classes returns does.
    if let Some((module, method)) = bound_native_parent.as_ref()
        && super::super::native_module::normalize_native_module_alias(module.as_str()) == "crypto"
        && matches!(method.as_str(), "KeyObject" | "X509Certificate")
    {
        // An export read by its name constructs by itself: the program need
        // not have installed the module's constructors.
        let instance =
            super::super::native_module::static_export_construct(parent_val, args_ptr, args_len)
                .or_else(|| {
                    crate::object::nm_ctor_lookup("crypto")
                        .and_then(|construct| construct("crypto", method, args_ptr, args_len))
                });
        if let Some(instance) = instance {
            return instance;
        }
    }
    // `class X extends Temporal.<Type>` (non-spread `super(a, b)`): a Temporal
    // constructor returns a fresh NaN-boxed cell and does NOT mutate its
    // `this`, so the ordinary dispatch below would drop that cell and
    // leave the subclass instance an empty object with no Temporal brand. Stash
    // the cell on `this` instead. The native ctor never calls the subclass
    // constructor, so `called`-counter invariants hold. (#5587)
    //
    // `parent_val` can arrive stale/undefined for an aliased heritage
    // (`const D = Temporal.Duration; class X extends D`) when codegen re-evaluates
    // the extends expression in constructor scope — exactly the case the
    // Request/Response branch below recovers via the decl-time stash. Mirror that:
    // when the immediate value isn't a Temporal ctor, fall back to the parent
    // value recorded against this instance's class id at declaration time.
    {
        let temporal_parent = if super::temporal_ctor_kind(parent_val).is_some() {
            parent_val
        } else if parent_missing {
            subclass_this_object_ptr(this_box)
                .map(|obj| {
                    crate::object::class_registry::js_get_dynamic_parent_value(
                        crate::object::object_member_class_id(obj),
                    )
                })
                .unwrap_or(parent_val)
        } else {
            parent_val
        };
        if crate::temporal::hooked::subclass_super(temporal_parent, this_box, args_ptr, args_len) {
            return undef;
        }
    }
    // `class X extends Intl.<Ctor>` (`super(locales, options)`): an Intl service
    // constructor returns a fresh branded object and throws "requires 'new'"
    // when `new.target` is undefined, so — like Temporal — recognize the parent
    // and construct it with `new.target` set, re-homing the instance's brand +
    // methods onto `this`. `parent_val` can arrive stale for an aliased heritage
    // (`const L = Intl.Locale; class X extends L`); recover the decl-time parent.
    // Behind `intl-namespace`: with the feature off no Intl constructor value
    // exists, so this probe can never match — and skipping it keeps this
    // always-live construct path from pinning the Intl web.
    {
        let intl_parent = if crate::intl::hooked::is_intl_constructor_value(parent_val) {
            parent_val
        } else if parent_missing {
            subclass_this_object_ptr(this_box)
                .map(|obj| {
                    crate::object::class_registry::js_get_dynamic_parent_value(
                        crate::object::object_member_class_id(obj),
                    )
                })
                .unwrap_or(parent_val)
        } else {
            parent_val
        };
        if crate::intl::hooked::intl_subclass_super(intl_parent, this_box, args_ptr, args_len) {
            return undef;
        }
    }
    // #6469: `class X extends Error` lowered with a DYNAMIC parent edge (the
    // shape a module-top `class Y extends Error {}` takes when its extends
    // value routes through the dynamic-parent registry): the parent value is
    // the global Error-family constructor. The ordinary value-super dispatch
    // below invokes it as a plain call, which builds a FRESH error cell and
    // drops it — `this` never receives `message`, so every subclass
    // instance constructed through this path printed "An error has occurred".
    // Apply the spec default Error-init directly on `this`, mirroring the
    // static-`new` arm (#573, `lower_call/new.rs`) and the standalone-ctor arm
    // (`codegen/method.rs`). The helper carries the spec's "If message is not
    // undefined" guard.
    {
        let err_parent = super::super::class_registry::identify_global_builtin_constructor(
            parent_val,
        )
        .or_else(|| {
            if !parent_missing {
                return None;
            }
            let obj = subclass_this_object_ptr(this_box)?;
            let cid = crate::object::object_member_class_id(obj);
            let stash = crate::object::class_registry::js_get_dynamic_parent_value(cid);
            super::super::class_registry::identify_global_builtin_constructor(stash)
        });
        if err_parent
            .filter(|k| {
                matches!(
                    *k,
                    "Error"
                        | "TypeError"
                        | "RangeError"
                        | "ReferenceError"
                        | "SyntaxError"
                        | "URIError"
                        | "EvalError"
                        | "AggregateError"
                )
            })
            .is_some()
        {
            let msg = if !args_ptr.is_null() && args_len >= 1 {
                *args_ptr
            } else {
                undef
            };
            let options = if !args_ptr.is_null() && args_len >= 2 {
                *args_ptr.add(1)
            } else {
                undef
            };
            crate::object::class_constructors::js_error_subclass_default_init_with_options(
                this_box, msg, options,
            );
            return undef;
        }
    }
    // Resolve the parent constructor kind from the value first. When the
    // `extends` expression is an alias of `global.Request`/`global.Response`
    // (`@hono/node-server`'s `class Request extends GlobalRequest`), the alias
    // var can lower to a constructor-scope local that reads `undefined` at
    // super-time, so `identify_global_builtin_constructor(parent_val)` returns
    // `None`. Fall back to the fetch-parent kind registered against the
    // instance's class at module init (via `js_register_class_parent_dynamic`,
    // where the alias resolved correctly) so the native handle still attaches.
    // A parent value that resolves to a USER constructor (ClassRef, class
    // object, or closure) must take the value-super dispatch below — its own
    // constructor body has to run on `this` (and its own `super()` leg will
    // attach the native handle when it reaches the builtin). The chain-walk
    // fallback exists ONLY for a stale/unresolvable alias of the builtin
    // itself; letting it preempt a live user parent skipped every
    // intermediate constructor in `class Hint extends NextRequest extends
    // Request` — Next.js middleware's NextRequestHint lost the parent's
    // symbol-keyed internal state (`this[INTERNALS]`), so `request.nextUrl`
    // threw on every request.
    let parent_is_user_ctor = crate::closure::is_closure_bits(parent_val.to_bits())
        || super::super::class_registry::is_class_object_value(parent_val);
    let kind = super::super::class_registry::identify_global_builtin_constructor(parent_val)
        .or_else(|| {
            if parent_is_user_ctor || !parent_missing {
                return None;
            }
            let obj = subclass_this_object_ptr(this_box)?;
            match super::super::class_registry::fetch_parent_kind_in_chain(
                crate::object::object_member_class_id(obj),
            ) {
                Some(1) => Some("Request"),
                Some(2) => Some("Response"),
                _ => None,
            }
        });
    // These bases initialize the existing derived receiver's own symbol
    // properties; replacing it would lose derived fields and prototype identity.
    match kind {
        Some("EventTarget") => {
            return crate::event_target_hook_slots::js_event_target_subclass_init(this_box, 0);
        }
        Some("AbortController") => {
            return crate::event_target_hook_slots::js_event_target_subclass_init(this_box, 1);
        }
        Some("AbortSignal") => {
            return crate::event_target_hook_slots::js_event_target_subclass_init(this_box, 2);
        }
        Some("Event") | Some("CustomEvent") => {
            let arg0 = if args_len > 0 { *args_ptr } else { undef };
            let arg1 = if args_len > 1 {
                *args_ptr.add(1)
            } else {
                undef
            };
            return crate::event_target_hook_slots::js_event_subclass_init(
                this_box,
                arg0,
                arg1,
                args_len as u32,
                u32::from(kind == Some("CustomEvent")),
            );
        }
        // `class W extends WritableStreamDefaultWriter` (or a reader): the
        // derived receiver holds the reader/writer the constructor steps
        // acquire on the stream argument; its prototype stays the subclass's.
        Some(
            name @ ("ReadableStreamDefaultReader"
            | "ReadableStreamBYOBReader"
            | "WritableStreamDefaultWriter"),
        ) => {
            if let (Some(identity), Some(_)) = (
                crate::object::BuiltinConstructorIdentity::for_name(name),
                subclass_this_object_ptr(this_box),
            ) {
                let args = if args_len == 0 || args_ptr.is_null() {
                    &[][..]
                } else {
                    std::slice::from_raw_parts(args_ptr, args_len)
                };
                crate::object::class_registry::construct_stream_family(identity, args, this_box);
                return undef;
            }
        }
        // The stream controllers have no constructor steps: `super()` throws.
        Some(
            "ReadableStreamDefaultController"
            | "ReadableByteStreamController"
            | "ReadableStreamBYOBRequest"
            | "WritableStreamDefaultController"
            | "TransformStreamDefaultController",
        ) => {
            return crate::error::js_throw_illegal_constructor_type_error();
        }
        Some("DOMException") => {
            let arg0 = if args_len > 0 { *args_ptr } else { undef };
            let arg1 = if args_len > 1 {
                *args_ptr.add(1)
            } else {
                undef
            };
            return crate::event_target_hook_slots::js_dom_exception_subclass_init(
                this_box, arg0, arg1,
            );
        }
        _ => {}
    }
    // A native builtin base that cannot be called as a function still has to
    // perform its [[Construct]] work for `super()`. Construct it with the
    // current subclass as newTarget so the result carries the builtin's real
    // internal slots while inheriting from the subclass prototype.
    if let Some(name) = kind
        && is_uncallable_builtin_super_parent(name)
    {
        let Some(obj) = subclass_this_object_ptr(this_box) else {
            return undef;
        };
        let cid = crate::object::object_member_class_id(obj);
        if cid == 0 {
            return undef;
        }
        // A per-evaluation class object is its own newTarget. Collapsing it
        // to the shared template ClassRef loses that evaluation's
        // prototype and private brand when the builtin allocates a
        // replacement receiver (#9503). Static/inlined construction does
        // not always publish the runtime cell, so retain the ClassRef
        // fallback when no matching dynamic newTarget is active.
        let active_new_target = crate::object::js_new_target_get();
        let active_matches =
            super::super::class_registry::js_value_is_constructor(active_new_target);
        let new_target = if active_matches {
            active_new_target
        } else {
            crate::object::class_constructor_ref_value(cid)
        };
        return crate::object::js_new_function_construct_with_new_target(
            parent_val, args_ptr, args_len, new_target,
        );
    }
    match kind {
        Some(name @ ("Request" | "Response" | "Headers" | "Blob" | "FormData")) => {
            let arg0 = if args_len >= 1 && !args_ptr.is_null() {
                *args_ptr
            } else {
                undef
            };
            let arg1 = if args_len >= 2 && !args_ptr.is_null() {
                *args_ptr.add(1)
            } else {
                undef
            };
            init_fetch_backed_receiver(name, this_box, arg0, arg1);
            undef
        }
        _ => {
            // `class PQ extends t {}` nested inside another function (webpack/
            // ncc inner modules — next/dist/compiled/p-queue extending
            // eventemitter3): HIR lowers the heritage Ident at class-DECL
            // scope, but codegen re-emits that expression inside the
            // constructor, where the captured slot index is unrelated, so
            // `parent_val` arrives stale (undefined). The decl-site
            // `js_register_class_parent_dynamic` call DID see the live value
            // and recorded it in CLASS_PARENT_CLOSURES — prefer that
            // registration whenever `parent_val` isn't actually callable, so
            // the parent function body still runs with `this` bound (sets
            // `this._events` etc.). A valid closure / class-object parent
            // value keeps the existing direct-dispatch path untouched.
            let mut callee = parent_val;
            let bits = parent_val.to_bits();
            const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
            let usable = crate::closure::is_closure_bits(bits);
            if !usable
                && parent_missing
                && let Some(obj) = subclass_this_object_ptr(this_box)
            {
                let cid = crate::object::object_member_class_id(obj);
                if let Some(addr) = super::super::class_registry::parent_closure_in_chain(cid) {
                    callee = f64::from_bits(POINTER_TAG | addr as u64);
                } else if let Some(parent_cid) = crate::object::get_parent_class_id(cid)
                    && parent_cid != 0
                    && !is_uncallable_builtin_super_parent_class_id(parent_cid)
                {
                    return super::super::class_constructors::run_class_constructor_on_this_flat(
                        parent_cid, obj as i64, args_ptr, args_len,
                    );
                }
            }
            crate::object::set_construct_callee(callee);
            crate::closure::native_call_value_this(
                callee,
                crate::closure::JsThis::from_f64(this_box),
                args_ptr,
                args_len,
            )
        }
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_FETCH_OR_VALUE_SUPER: unsafe extern "C-unwind" fn(
    f64,
    f64,
    *const f64,
    usize,
) -> f64 = js_fetch_or_value_super;

pub(crate) extern "C" fn global_this_response_error_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    super::super::global_fetch::call_global_response_static_error()
}

pub(crate) extern "C" fn global_this_response_json_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    init: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let init = scope.root_nanbox_f64(init);
    let status = global_this_fetch_option(init.get_nanbox_f64(), b"status");
    let status = if status.to_bits() == crate::value::TAG_UNDEFINED {
        0.0
    } else {
        status
    };
    let status = scope.root_nanbox_f64(status);
    let status_text = scope.root_string_ptr(global_this_fetch_option_string_ptr(
        init.get_nanbox_f64(),
        b"statusText",
    ));
    let headers = global_this_init_headers_handle(init.get_nanbox_f64());
    status_text.with_const_ptr(|text| {
        super::super::global_fetch::call_global_response_static_json(
            value.get_nanbox_f64(),
            status.get_nanbox_f64(),
            text,
            headers,
        )
    })
}

pub(crate) extern "C" fn global_this_response_redirect_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    url: f64,
    status: f64,
) -> f64 {
    let url_ptr = crate::value::js_jsvalue_to_string(url) as *const crate::StringHeader;
    let status = if status.to_bits() == crate::value::TAG_UNDEFINED {
        302.0
    } else {
        status
    };
    super::super::global_fetch::call_global_response_static_redirect(url_ptr, status)
}

pub(crate) extern "C" fn global_this_eval_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    source: f64,
) -> f64 {
    let entered = crate::text_rule::enter();
    // PerformEval step: "If Type(x) is not String, return x." A non-string
    // argument (number, boolean, null, undefined, or a String/Number/Boolean
    // *wrapper object*) is returned unchanged — eval does not evaluate it. This
    // must run before any ToString coercion. (test262
    // language/eval-code/indirect/non-string-{object,primitive})
    if !crate::value::JSValue::from_bits(source.to_bits()).is_any_string() {
        return source;
    }
    let source = crate::builtins::js_string_coerce(source);
    let Some(body) = (unsafe { super::super::has_own_helpers::str_from_string_header(source) })
    else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    match normalize_eval_this_body(body).as_deref() {
        Some("this" | "globalThis") => js_get_global_this(),
        Some("typeof this") => {
            let s = b"object";
            let ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            crate::value::js_nanbox_string(ptr as i64)
        }
        // The script evaluator (the JS parser and everything behind it) is
        // reached through a slot the `dyn-eval` install fills, so a program
        // that never evaluates source does not link it (see
        // `crate::feature_hooks`). Without it this answers `undefined`, as a
        // build compiled without `dyn-eval` always has.
        _ => {
            entered.check_eval(body);
            match GLOBAL_EVAL.get() {
                Some(eval) => eval(body),
                None => f64::from_bits(crate::value::TAG_UNDEFINED),
            }
        }
    }
}

/// Is `value` the `eval` of the realm?
pub(crate) fn is_global_eval(value: f64) -> bool {
    let value = crate::JSValue::from_bits(value.to_bits());
    value.is_pointer()
        && std::ptr::eq(
            crate::closure::get_valid_func_ptr(value.as_pointer()),
            global_this_eval_thunk as *const u8,
        )
}

/// Indirect `globalThis.eval(source)` of a body the fast paths above did not
/// answer; filled by the `dyn-eval` install.
static GLOBAL_EVAL: crate::feature_hooks::Hook<fn(&str) -> f64> =
    crate::feature_hooks::Hook::empty();

#[cfg(feature = "dyn-eval")]
fn global_eval_script(body: &str) -> f64 {
    let body = body.to_string();
    let scope = crate::gc::RuntimeHandleScope::new();
    let global = scope.root_nanbox_f64(js_get_global_this());
    let lexical = scope.root_nanbox_f64(crate::dyn_eval::script_environment(
        global.get_nanbox_f64(),
        &[],
    ));
    crate::dyn_eval::eval_script_in(
        &body,
        global.get_nanbox_f64(),
        global.get_nanbox_f64(),
        lexical.get_nanbox_f64(),
    )
}

#[cfg(feature = "dyn-eval")]
pub(crate) fn install_global_eval() {
    GLOBAL_EVAL.set(global_eval_script);
}

#[cfg(test)]
mod dynamic_super_new_target_tests {
    use super::*;

    extern "C" fn read_new_target(
        _closure: *const crate::ClosureHeader,
        _this: crate::closure::JsThis,
    ) -> f64 {
        crate::object::js_new_target_get()
    }

    #[test]
    fn dynamic_super_publishes_and_restores_new_target() {
        unsafe {
            let scope = crate::gc::RuntimeHandleScope::new();
            let instance = scope.root_raw_mut_ptr(crate::object::js_object_alloc(61_147, 0));
            let parent = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
                crate::fn_info!(read_new_target, 0),
                0,
            ));
            let previous = scope.root_nanbox_f64(crate::object::js_new_target_set(f64::from_bits(
                crate::value::TAG_UNDEFINED,
            )));
            let parent_value = parent.with_const_ptr(|parent: *const crate::ClosureHeader| {
                crate::value::js_nanbox_pointer(parent as i64)
            });
            let instance_value = instance.with_const_ptr(|instance: *const ObjectHeader| {
                crate::value::js_nanbox_pointer(instance as i64)
            });
            let result = js_fetch_or_value_super(parent_value, instance_value, std::ptr::null(), 0);
            let restored = crate::object::js_new_target_set(previous.get_nanbox_f64());
            assert_eq!(restored.to_bits(), crate::value::TAG_UNDEFINED);
            assert_eq!(
                result.to_bits(),
                crate::object::class_constructor_ref_value(61_147).to_bits()
            );
        }
    }

    #[test]
    fn dynamic_super_preserves_an_explicit_new_target() {
        unsafe {
            let scope = crate::gc::RuntimeHandleScope::new();
            let instance = scope.root_raw_mut_ptr(crate::object::js_object_alloc(61_147, 0));
            let parent = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
                crate::fn_info!(read_new_target, 0),
                0,
            ));
            let explicit = crate::object::class_constructor_ref_value(61_148);
            let previous = scope.root_nanbox_f64(crate::object::js_new_target_set(explicit));
            let parent_value = parent.with_const_ptr(|parent: *const crate::ClosureHeader| {
                crate::value::js_nanbox_pointer(parent as i64)
            });
            let instance_value = instance.with_const_ptr(|instance: *const ObjectHeader| {
                crate::value::js_nanbox_pointer(instance as i64)
            });
            let result = js_fetch_or_value_super(parent_value, instance_value, std::ptr::null(), 0);
            let restored = crate::object::js_new_target_set(previous.get_nanbox_f64());
            assert_eq!(restored.to_bits(), explicit.to_bits());
            assert_eq!(result.to_bits(), explicit.to_bits());
        }
    }
}
