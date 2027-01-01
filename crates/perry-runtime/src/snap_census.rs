//! SNAP phase 1: what a build-time snapshot of module initialization would
//! image and what it would defer (`secret-tests/nightly/CW/SNAP_DESIGN_2026-10-30.md`).
//!
//! Two parts live here:
//!
//! - **Effect classes.** A runtime entry that observes or changes anything
//!   outside the JS heap says so at its definition with [`effect!`]:
//!   `target_fact` (a constant of the compile target), `host_read` (a value of
//!   the machine or the invocation) or `host_write` (changes the process or
//!   the world). An entry that reads and writes only the JS heap says
//!   `effect!(pure)`. The declaration is read twice: by the census runner at
//!   run time (the macro expands to a call of [`host`]), and from the source
//!   by the effect-class gate, which checks that every runtime entry codegen
//!   can call carries one (an entry without a class counts as host write).
//!   In the default archives [`host`] is an empty inline function, so the
//!   declaration compiles to nothing.
//!
//! - **The census runner** (`PERRY_SNAP_CENSUS=<out>`, instrumented runtime
//!   only): runs the program's module initialization up to the boundary
//!   (the entry body's start, or the first explicit `gc()`), with collection
//!   suppressed so an address names one object for the whole run, and records
//!   per init: its extent, how it was reached, its exclusive instruction
//!   count, its births, its host touches, and (with page protection over the
//!   GC reservation, the realm image and the module-global root slots) the
//!   exact words the deferred inits read and wrote and the first access of
//!   any other init that conflicts with them (design §2.3 rules 2-4). See
//!   `snap_census/runner.rs`.
//!
//! Every hook below is `#[inline(always)]` and empty without the
//! `perry_gc_instruments` cfg (and off Linux x86_64, where the runner's page
//! protection and single-step do not exist); with it, a hook that finds the
//! runner off costs one relaxed load.

/// The effect class of a runtime entry (design §2.2). `pure` has no value:
/// it is the absence of an effect.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Effect {
    /// A constant of the compile target (`process.platform`, `os.EOL`):
    /// the snapshot answers the target's value, the init stays imageable.
    TargetFact = 1,
    /// A value of the machine or the invocation (env, argv, cwd, tty, ids,
    /// default locale and time zone, clocks, randomness, fs reads): the
    /// reading init is deferred.
    HostRead = 2,
    /// A change of the process or the world (stdio, env writes, listeners,
    /// timers and ticks, exit code, fs/net/child process, workers): the
    /// writing init is deferred.
    HostWrite = 3,
}

/// Declare the effect class of the runtime entry this statement opens.
///
/// `effect!(pure)`, `effect!(target_fact, <what>)`, `effect!(host_read,
/// <what>)`, `effect!(host_write, <what>)`; `<what>` names the host state
/// (`env`, `argv`, `tty`, `clock`, ...) for the census report. The gate reads
/// this form from the source, so it is one statement at the top of the entry
/// body, never computed.
#[macro_export]
macro_rules! effect {
    (pure) => {};
    (target_fact, $what:ident) => {
        $crate::snap_census::host($crate::snap_census::Effect::TargetFact, stringify!($what))
    };
    (host_read, $what:ident) => {
        $crate::snap_census::host($crate::snap_census::Effect::HostRead, stringify!($what))
    };
    (host_write, $what:ident) => {
        $crate::snap_census::host($crate::snap_census::Effect::HostWrite, stringify!($what))
    };
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
#[path = "snap_census/runner.rs"]
mod runner;

/// The entry that declared `class` is running (see [`effect!`]).
#[inline(always)]
pub fn host(class: Effect, what: &'static str) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::host(class, what);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = (class, what);
}

/// Dynamic code is made: `kind` 0 = a `new Function` body, 1 = an eval
/// script. Counted per init (design §2.6: these cannot be image cells
/// until build-time compilation); `PERRY_SNAP_DYN=defer` makes them defer
/// the init (option (a), host write by kind).
#[inline(always)]
pub(crate) fn dyn_code(kind: u8) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::dyn_code(kind);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = kind;
}

/// The census runner is on and has not reached its boundary: collection
/// stays suppressed (see `gc::gc_unsuppress`).
#[inline(always)]
pub(crate) fn holds_collection() -> bool {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    return runner::holds_collection();
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    false
}

/// `object_meta_ensure` is about to store a fresh, all-zero record into the
/// owner's meta word `slot` (design §2.10.11: an empty install is
/// representation). Instrumented builds only.
#[cfg(perry_gc_instruments)]
#[inline(always)]
pub(crate) fn meta_install(slot: usize) {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::meta_install(slot);
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = slot;
}

/// The record `meta` now hangs off the owner's meta word `slot`: its words
/// are the owner's. Instrumented builds only.
#[cfg(perry_gc_instruments)]
#[inline(always)]
pub(crate) fn meta_installed(slot: usize, meta: usize) {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::meta_installed(slot, meta);
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = (slot, meta);
}

/// A classification mark (`ensure_meta_for_mark`) runs while this lives:
/// representation, not program state (design §2.10.11). Instrumented
/// builds only.
#[cfg(perry_gc_instruments)]
#[inline(always)]
pub(crate) fn representation() -> Representation {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if runner::on() && runner::representation(1) {
        return Representation { active: true };
    }
    Representation { active: false }
}

/// The scope [`representation`] opened: its end closes the representation
/// depth with the bookkeeping depth (R1 tells the two apart).
#[cfg(perry_gc_instruments)]
pub(crate) struct Representation {
    active: bool,
}

#[cfg(perry_gc_instruments)]
impl Drop for Representation {
    #[inline(always)]
    fn drop(&mut self) {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        if self.active {
            runner::representation(-1);
        }
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        let _ = self.active;
    }
}

/// A keyed operation on `obj` (a global lookup of key X, the add or store
/// of key K) names `key` for the scope's extent: on the realm global, the
/// census takes the global's shape word as the location of that key
/// (design §2.10.13); any other object is untouched. Census builds only.
#[cfg(perry_gc_instruments)]
#[inline(always)]
pub(crate) fn global_key<'a>(obj: usize, key: impl FnOnce() -> Option<&'a [u8]>) -> GlobalKey {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        return GlobalKey {
            prev: runner::global_key(obj, key),
        };
    }
    let _ = (obj, key);
    GlobalKey { prev: None }
}

#[cfg(perry_gc_instruments)]
pub(crate) struct GlobalKey {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    prev: Option<(u64, [u8; runner::GKEY_NAME], u8)>,
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    prev: Option<()>,
}

#[cfg(perry_gc_instruments)]
impl Drop for GlobalKey {
    #[inline(always)]
    fn drop(&mut self) {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        if let Some(prev) = self.prev.take() {
            runner::global_key_end(prev);
        }
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        let _ = self.prev;
    }
}

/// `cells` (an object's metadata record, its overflow table) now belong to
/// `obj`: the cells of a transparent object are transparent too.
#[inline(always)]
pub(crate) fn attached(obj: usize, cells: &[usize]) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::attached(obj, cells);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = (obj, cells);
}

/// Walk origins of an async module evaluation (async_module.rs): the walk
/// that first reached a record decides its reach (static order is not call
/// nesting there).
#[cfg(perry_gc_instruments)]
pub(crate) const WALK_ENTRY: u8 = 1;
#[cfg(perry_gc_instruments)]
pub(crate) const WALK_IMPORT: u8 = 2;
#[cfg(perry_gc_instruments)]
pub(crate) const WALK_REQUIRE: u8 = 3;

/// An async module walk of `origin` starts, rooted at the record `root`; the
/// previous origin and root return on drop.
#[cfg(perry_gc_instruments)]
pub(crate) fn walk_scope(origin: u8, root: usize) -> WalkScope {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    return WalkScope(runner::walk_origin(origin, root));
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    {
        let _ = (origin, root);
        WalkScope((0, 0))
    }
}

#[cfg(perry_gc_instruments)]
pub(crate) struct WalkScope((u8, usize));

#[cfg(perry_gc_instruments)]
impl Drop for WalkScope {
    fn drop(&mut self) {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        runner::walk_origin(self.0.0, self.0.1);
        // On the non-linux census configurations the walk stack is tracked
        // elsewhere; reading the tuple here keeps the fields live for Drop.
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        let _ = (self.0.0, self.0.1);
    }
}

/// A record leaves the walk stack with its final status for this walk:
/// EVALUATED, or `suspended` (ASYNC: it or a dependency is suspended).
#[cfg(perry_gc_instruments)]
pub(crate) fn record_settle(record: usize, suspended: bool) {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    runner::record_settle(record, suspended);
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = (record, suspended);
}

/// `new Worker` is called (before the thread starts).
#[inline(always)]
pub fn worker_spawn() {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::worker_spawn();
    }
}

/// The origin of the walk in progress (0: none).
#[cfg(perry_gc_instruments)]
pub(crate) fn walk_origin() -> u8 {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    return runner::walk_origin_now();
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    0
}

/// `js_async_module_entry` names the entry module's record.
#[cfg(perry_gc_instruments)]
pub(crate) fn entry_record(addr: usize) {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    runner::entry_record(addr);
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = addr;
}

/// An async module record's body starts; the caller closes it with
/// [`init_exit`].
#[cfg(perry_gc_instruments)]
pub(crate) fn record_enter(record: usize, body: usize, origin: u8) {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    runner::record_enter(record, body, origin);
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = (record, body, origin);
}

/// A module evaluation (`run_path_initializer`) starts: `addr` is its
/// evaluation body (a guarded module's `<prefix>__init_evaluate`, a path
/// module's initializer).
#[inline(always)]
pub(crate) fn init_enter(addr: usize) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    runner::init_enter(addr);
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = addr;
}

/// The evaluation [`init_enter`] opened returned; `threw` when it threw.
#[inline(always)]
pub(crate) fn init_exit(threw: bool) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::init_exit(threw);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = threw;
}

/// `js_run_module_init_catching` runs one part of the current evaluation
/// (its literal preparation, then its body).
#[inline(always)]
pub(crate) fn init_part() {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::init_part();
    }
}

/// A `require` of a path module is in progress (the next evaluation it
/// starts was reached by `require`, not by an import).
#[inline(always)]
pub(crate) fn require_scope() -> RequireScope {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::require_depth(1);
        return RequireScope { active: true };
    }
    RequireScope { active: false }
}

pub(crate) struct RequireScope {
    active: bool,
}

impl Drop for RequireScope {
    #[inline(always)]
    fn drop(&mut self) {
        #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
        if self.active {
            runner::require_depth(-1);
        }
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        let _ = self.active;
    }
}

/// The init a job enqueued now belongs to (0: none).
#[inline(always)]
// instrument entry; callers exist only under perry_gc_instruments
#[cfg_attr(not(perry_gc_instruments), allow(dead_code))]
pub(crate) fn job_owner() -> u32 {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        return runner::current_init();
    }
    0
}

/// A job owned by `owner` (from [`job_owner`] at its enqueue) starts.
#[inline(always)]
// instrument entry; callers exist only under perry_gc_instruments
#[cfg_attr(not(perry_gc_instruments), allow(dead_code))]
pub(crate) fn job_enter(owner: u32) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::job_enter(owner);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = owner;
}

/// The job [`job_enter`] opened is over.
#[inline(always)]
pub(crate) fn job_exit() {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::job_exit();
    }
}

/// An explicit `gc()`: the boundary marker of a census run. True when the
/// collection must not run (`PERRY_SNAP_RSET` keeps the heap in place).
#[inline(always)]
pub(crate) fn explicit_gc() -> bool {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        if runner::on() || runner::start_if_requested() {
            runner::boundary("gc");
        }
        return runner::skip_collection();
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    false
}

/// The census of the collection the boundary's `gc()` runs has finished.
#[inline(always)]
pub(crate) fn explicit_gc_done() {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    runner::after_boundary_collection();
}

/// A walkable object is live at the boundary collection's census.
#[inline(always)]
pub(crate) fn census_live(header: *const u8, obj_type: u8, size: usize) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    runner::census_live(header, obj_type, size);
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = (header, obj_type, size);
}

/// A born object was cut to `new_total` bytes in place (its tail became a
/// dead header): the census records the new size. Empty in default archives.
#[inline(always)]
pub(crate) fn resize(header: *const u8, new_total: usize) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::resize(header as usize, new_total);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = (header, new_total);
}

/// The census is on and logs every birth: a run of the page heap is one cell
/// (`pheap::alloc::open_run`) and the refill entry of compiled code opens none
/// (`js_pheap_refill`), so each birth comes through a runtime entry that knows
/// its size and logs it ([`birth`]). A constant false in default archives.
#[inline(always)]
pub(crate) fn logs_births() -> bool {
    #[cfg(all(
        test,
        perry_gc_instruments,
        target_os = "linux",
        target_arch = "x86_64"
    ))]
    if let Some(on) = runner::birth_tests::logs_births() {
        return on;
    }
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    return runner::on();
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    false
}

/// A cell of `size` bytes (header included, without the slack of its size
/// class) was handed out at `header`. Called before the header is written:
/// the words of the birth are its own from the first store on.
#[inline(always)]
pub(crate) fn birth(header: *const u8, size: usize) {
    #[cfg(all(
        test,
        perry_gc_instruments,
        target_os = "linux",
        target_arch = "x86_64"
    ))]
    if runner::birth_tests::log(header as usize, size) {
        return;
    }
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::birth(header as usize, size);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = (header, size);
}

/// The reservation mapped `[base, base + len)` (regions of a page heap).
/// Only the linux-x86_64 instrumented build records it (the reservation map
/// path that calls it is linux-only).
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
#[inline(always)]
pub(crate) fn region_mapped(base: usize, len: usize) {
    if runner::on() {
        runner::region_mapped(base, len);
    }
}

/// A module-global root slot was registered.
#[inline(always)]
pub(crate) fn global_root(slot: usize) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::global_root(slot);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = slot;
}

/// Runtime bookkeeping that reads JS state without the program observing it
/// (root registration verifies the word it registers): its accesses are not
/// the current init's.
#[inline(always)]
pub(crate) fn bookkeeping() -> Bookkeeping {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::bookkeeping_depth(1);
        return Bookkeeping { active: true };
    }
    Bookkeeping { active: false }
}

pub(crate) struct Bookkeeping {
    active: bool,
}

impl Drop for Bookkeeping {
    #[inline(always)]
    fn drop(&mut self) {
        #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
        if self.active {
            runner::bookkeeping_depth(-1);
        }
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        let _ = self.active;
    }
}

/// Runtime work that an init triggers but does not own (populating the
/// realm on first use): its births, accesses and host touches are the
/// runtime's (init 0), reported apart.
#[inline(always)]
pub(crate) fn runtime_scope() -> RuntimeScope {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::job_enter(0);
        return RuntimeScope { active: true };
    }
    RuntimeScope { active: false }
}

/// The fill of a cache of static data on its first use (a literal class's
/// keys, a regex literal site's matcher data): the same whichever init asks
/// first, so the census counts it as the runtime's, like [`runtime_scope`]
/// (design §2.10.20; `PERRY_SNAP_FIRSTUSE=0` leaves it the asking init's).
#[inline(always)]
pub(crate) fn first_use() -> RuntimeScope {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() && runner::first_use_on() {
        runner::job_enter(0);
        return RuntimeScope { active: true };
    }
    RuntimeScope { active: false }
}

/// The lazy birth and build of a realm intrinsic (the global object,
/// %Object%, a generator or iterator tower, %TypedArray%): the same
/// whichever init asks first, so the census counts it as the runtime's, like
/// [`runtime_scope`] (design §2.10.20; `PERRY_SNAP_REALM=0` leaves it the
/// asking init's). Outside census builds the scope is a unit value with no
/// drop, so the builders compile exactly as without it.
#[inline(always)]
pub(crate) fn realm_build() -> RealmScope {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() && runner::realm_on() {
        runner::job_enter(0);
        return RealmScope { active: true };
    }
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    return RealmScope { active: false };
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    RealmScope {}
}

/// The scope of [`realm_build`].
pub(crate) struct RealmScope {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    active: bool,
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
impl Drop for RealmScope {
    #[inline(always)]
    fn drop(&mut self) {
        if self.active {
            runner::job_exit();
        }
    }
}

pub(crate) struct RuntimeScope {
    active: bool,
}

impl Drop for RuntimeScope {
    #[inline(always)]
    fn drop(&mut self) {
        #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
        if self.active {
            runner::job_exit();
        }
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        let _ = self.active;
    }
}

/// Codegen calls this where the entry module's own body starts (after its
/// eager imports), in instrumented compiles only (`PERRY_SNAP_CENSUS` set
/// while compiling). The census boundary of an ESM entry.
/// The program evaluates its entry as a module (it has a worker): the
/// evaluation that starts next is the entry body (design §2.3). Emitted by
/// census compiles only, right before the entry module's `__init`.
#[cfg(perry_gc_instruments)]
#[unsafe(no_mangle)]
pub extern "C" fn js_snap_entry_module(worker: i32) {
    crate::effect!(pure);
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() || runner::start_if_requested() {
        runner::entry_module(worker != 0);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = worker;
}

/// The program's TLS slot ranges: census compiles call this first in `main`
/// with the addresses of the four page-aligned anchors the driver links
/// before and after the program objects (`.tdata` and `.tbss` each). Only
/// these pages are protected; runtime thread-locals stay outside them.
#[cfg(perry_gc_instruments)]
#[unsafe(no_mangle)]
pub extern "C" fn js_snap_tls_program(
    data_begin: *const u8,
    data_end: *const u8,
    bss_begin: *const u8,
    bss_end: *const u8,
) {
    crate::effect!(pure);
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    runner::tls_program(
        data_begin as usize,
        data_end as usize,
        bss_begin as usize,
        bss_end as usize,
    );
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = (data_begin, data_end, bss_begin, bss_end);
}

#[cfg(perry_gc_instruments)]
#[unsafe(no_mangle)]
pub extern "C" fn js_snap_entry_body() {
    crate::effect!(pure);
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() || runner::start_if_requested() {
        runner::entry_body();
    }
}

// ---------------------------------------------------------------------------
// SNAP3: env reads as startup-filled cells and one image guard (design
// §2.10). The three env funnels call these instead of declaring
// `host_read env`; an init that reads the env through them keeps its image
// and the runner records a cell or a guard member.
// ---------------------------------------------------------------------------

/// The env object (`process.env` as a value) was handed to the program:
/// `boxed` is its NaN-boxed bits. Taking it is not an observation; its words
/// in the image are `env_object` cells.
#[inline(always)]
// instrument entry; callers exist only under perry_gc_instruments
#[cfg_attr(not(perry_gc_instruments), allow(dead_code))]
pub(crate) fn env_object(boxed: f64) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::env_object(boxed.to_bits());
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = boxed;
}

/// The env object's storage is about to be populated (the birth-log mark for
/// [`env_storage_end`]).
#[inline(always)]
pub(crate) fn env_storage_begin() -> usize {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        return runner::births_len();
    }
    0
}

/// The env object `obj` was populated: what was born since `begin` (its key
/// and value strings, key lists, overflow) and the object's slots are the
/// env block's words. An init that reads or writes one enumerates or writes
/// the env (rule 1).
#[inline(always)]
pub(crate) fn env_storage_end(begin: usize, obj: usize) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::env_storage(begin, obj);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = (begin, obj);
}

/// One var read by name (`js_getenv`): `value` is its text and `ptr` the
/// string `js_getenv` returned (0 when the var is unset).
#[inline(always)]
pub(crate) fn env_var(name: &str, value: Option<&str>, ptr: usize) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::env_var(name, value, ptr);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = (name, value, ptr);
}

/// A presence test of one var (`"X" in env`, `hasOwnProperty`, `Reflect.has`).
#[inline(always)]
// instrument entry; callers exist only under perry_gc_instruments
#[cfg_attr(not(perry_gc_instruments), allow(dead_code))]
pub(crate) fn env_has(name: &str, present: bool) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::env_has(name, present);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = (name, present);
}

/// Codegen calls this right before a `process.env.X` / `process.env[k]`
/// read, in instrumented compiles only (`expr/snap_env_site.rs`): `kind` 1
/// when the read's value is stored straight into a module global, a
/// property, an element or a literal; 0 otherwise. Kept for the frame's
/// next `js_getenv`.
#[cfg(perry_gc_instruments)]
#[unsafe(no_mangle)]
pub extern "C" fn js_snap_env_site(kind: i32) {
    crate::effect!(pure);
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::env_site(kind);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = kind;
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
/// SNAP25 funnels: the runtime routine a native read is issued by. A census
/// row (and, through an lseek marker, the syscall companion) names the
/// innermost funnel open on its thread; the class follows from the funnel.
#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Funnel {
    ExecPath = 1,
    StackMaps = 2,
    StackBounds = 3,
    Parse = 4,
    Parallelism = 5,
    Gc = 6,
    ExecArgv = 7,
    StyleBit = 8,
    /// The exception/stack walker holds its lock (`eh_walker::locked_walker`):
    /// a native read here is the walker's own (its allocator's clock), and a
    /// stack capture would take the lock this thread already holds.
    Unwind = 9,
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) use runner::FunnelScope;

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
#[inline(always)]
pub(crate) fn funnel_enter(f: Funnel) -> runner::FunnelScope {
    runner::FunnelScope::enter(f as u8)
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
/// SNAPK2a: a host value (`process.argv`, `process.execPath`) is
/// materialized inside this scope (DESIGN27 §1.3).
pub(crate) struct HostValueScope(bool);

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
impl HostValueScope {
    #[inline(always)]
    pub(crate) fn enter(what: u8) -> Self {
        Self(runner::on() && runner::host_value_enter(what))
    }
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
impl Drop for HostValueScope {
    #[inline(always)]
    fn drop(&mut self) {
        if self.0 {
            runner::host_value_exit();
        }
    }
}

/// Open a host-value scope (1 argv, 2 execPath, 3 argv0) for the rest of the
/// enclosing block, in the instrumented Linux cohort only.
#[macro_export]
macro_rules! snap_host_value {
    ($what:expr_2021) => {
        #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
        let _snap_host_value = $crate::snap_census::HostValueScope::enter($what);
    };
}

/// Open a SNAP25 funnel for the rest of the enclosing block, in the
/// instrumented Linux cohort only; nothing in any other build.
#[macro_export]
macro_rules! snap_funnel {
    ($f:ident) => {
        #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
        let _snap_funnel = $crate::snap_census::funnel_enter($crate::snap_census::Funnel::$f);
    };
}

/// SNAPK2b `compare_literal` site (`expr/snap_compare_site.rs`, instrumented
/// compiles only): an equality compare `op` (0 `===`, 1 `!==`, 2 `==`,
/// 3 `!=`) of `left` and `right`; `literal` bit 0/1: that side is a string
/// literal.
#[cfg(perry_gc_instruments)]
#[unsafe(no_mangle)]
pub extern "C" fn js_snap_compare_literal(op: i32, left: f64, right: f64, literal: i32) {
    crate::effect!(pure);
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::compare_literal(op, left.to_bits(), right.to_bits(), literal);
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = (op, left, right, literal);
}

/// Codegen calls this right before a `process.argv` read, in instrumented
/// compiles only (`expr/snap_argv_site.rs`): `kind` 1 = the read is
/// `process.argv.length`, 2 = `process.argv[index]` with a constant index,
/// 0 = any other use (the whole array escapes). Kept for the next
/// `js_process_argv_value` on this thread.
#[cfg(perry_gc_instruments)]
#[unsafe(no_mangle)]
pub extern "C" fn js_snap_argv_site(kind: i32, index: i64) {
    crate::effect!(pure);
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::argv_site(kind, index);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = (kind, index);
}

/// SNAP25: one `process.argv` read at its finest grain (`argv.read` row).
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn argv_read(value: f64) {
    if runner::on() {
        runner::argv_read(value);
    }
}

/// SNAP25: a JS-reachable clock read (timer creation, `process.uptime`,
/// `console.time`, GC stats): a clock-class census input.
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn clock_input(operation: &str, value: u64) {
    if runner::c25() {
        record_input_value(operation, &value);
    }
}

/// SNAPK2b: the `stdout_style_bit` funnel computed `bit` (`tty`: forced or
/// fd 1 a tty; `depth`: getColorDepth).
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn style_bit(bit: bool, tty: bool, depth: u8) {
    runner::style_bit(bit, tty, depth);
}

/// SNAP25: every captured Error pc must lie in the executable text of an
/// EXEC (non-PIE) image (`stack.pc_check` row).
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn pc_check(pcs: &[usize], js_text: (usize, usize)) {
    if runner::c25() && runner::inputs_on() && runner::on_main_thread() {
        let (exec, lo, hi) = runner::exe_text();
        let out = pcs.iter().filter(|&&pc| pc < lo || pc >= hi).count();
        let _scope = runner::input_record::Scope::enter();
        runner::input_event(
            "stack.pc_check",
            format!(
                "exec={};out={out};n={};text={lo:x}-{hi:x}",
                exec as u8,
                pcs.len()
            ),
        );
        runner::runtime_pcs(pcs, js_text);
    }
}

/// Codegen calls this around a literal CommonJS require edge's init-guard
/// call, in instrumented compiles only (`cjsRequireEdge`): `on` 1 before, 0
/// after. The evaluation the guard starts was reached by `require` (a static
/// edge), not by `import()`: it is no member of a dynamic subgraph (design
/// §2.10.7). A missing mark costs precision, never soundness.
#[cfg(perry_gc_instruments)]
#[unsafe(no_mangle)]
pub extern "C" fn js_snap_require_edge(on: i32) {
    crate::effect!(pure);
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::require_edge(on != 0);
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    let _ = on;
}

/// The check run (`PERRY_SNAP_SKIP=<D file>`): true when the evaluation now
/// running is a member of D, whose body parts are skipped.
#[inline(always)]
pub(crate) fn skip_body() -> bool {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        return runner::skip_body();
    }
    false
}

/// The evaluation's emitted once guard, retained on its census init record.
#[cfg(perry_gc_instruments)]
#[inline(always)]
pub(crate) fn init_guard(addr: usize, guard: usize) {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if runner::on() {
        runner::init_guard(addr, guard);
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = (addr, guard);
}

// Values and calls are retained only by the Linux instrumented census.
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub use runner::input_record::Value as InputValue;

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub fn input_call<T: InputValue>(operation: &str, arguments: &str, call: impl FnOnce() -> T) -> T {
    if !runner::inputs_on() || !runner::on_main_thread() {
        return call();
    }
    let before_errno = unsafe { *libc::__errno_location() };
    let token = {
        let _scope = runner::input_record::Scope::enter();
        runner::input_event(operation, arguments.to_owned())
    };
    unsafe {
        *libc::__errno_location() = before_errno;
    }
    runner::input_scope(1);
    let result = call();
    let saved_errno = unsafe { *libc::__errno_location() };
    runner::input_scope(-1);
    {
        let _scope = runner::input_record::Scope::enter();
        runner::input_event("result", format!("{token}:{}", result.input_value()));
    }
    unsafe {
        *libc::__errno_location() = saved_errno;
    }
    result
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub fn runner_on_for_inputs() -> bool {
    runner::inputs_on() && runner::on_main_thread()
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub fn record_input_value<T: InputValue>(operation: &str, value: &T) {
    if runner::inputs_on() && runner::on_main_thread() {
        let _scope = runner::input_record::Scope::enter();
        runner::input_event(operation, value.input_value());
    }
}

/// Expand a stdlib observation only in the runtime's instruments cohort.
/// The empty production expansion needs no new stdlib build-script dependency.
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
#[macro_export]
macro_rules! census_inputs { ($($code:tt)*) => {{ $($code)* }}; }
#[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
#[macro_export]
macro_rules! census_inputs {
    ($($code:tt)*) => {};
}

/// Run a closure that reads an input of the host. The instruments cohort records its arguments
/// and its result under the name.
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
#[macro_export]
macro_rules! census_input_call {
    ($operation:literal, $arguments:expr, $call:expr) => {
        $crate::snap_census::input_call($operation, &format!("{:?}", $arguments), $call)
    };
}
#[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
#[macro_export]
macro_rules! census_input_call {
    ($operation:literal, $arguments:expr, $call:expr) => {
        ($call)()
    };
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn record_scope() -> impl Drop {
    runner::input_record::Scope::enter()
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
#[path = "snap_census/inventory.rs"]
mod inventory;
