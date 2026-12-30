//! Per-image class registries (#8546).
//!
//! Every class-id-keyed table that codegen populates at module init —
//! declarations, static methods and accessors, constructors, parent edges, names,
//! `.length`s, the `extends Error` / `DataView` / typed-array marks, the
//! `Symbol.hasInstance` / `Symbol.toStringTag` hooks — is per image, never a
//! process-global `static`. Class ids are assigned by codegen from a small
//! sequential counter, so they identify a class *within one compiled image*
//! and nothing else. A host that dlopens several application images into one
//! process (Coop hosts each deployment on its own dedicated Perry thread) has N
//! images registering the SAME ids with DIFFERENT `func_ptr`s — each image's
//! own code addresses — into one table. `HashMap::insert` is last-writer-wins,
//! so every class of every earlier image would dispatch into the last image's code.
//!
//! No write order over a shared table can work: first-wins for methods only
//! leaves every vtable a mix of two images; first-owner for every entry point
//! leaves later images unable to initialise at all (they both write and read
//! these tables during their own init). The tables have to be per image.
//!
//! # The model
//!
//! An **image** is one compiled program's worth of class metadata,
//! [`ClassImageTables`]. A thread resolves its image in this order:
//!
//! 1. the image installed in its own thread-local slot, if any;
//! 2. otherwise the process's **primary** image — the first image ever
//!    created in the process.
//!
//! Installation happens at exactly three points:
//!
//! * [`enter_current_thread_image`], called from `js_gc_init`, which codegen
//!   emits as the first runtime call of both an executable's `main` and a
//!   library's `perry_module_init` — i.e. on whichever thread runs an image's
//!   module init, before any class is registered. The first thread to enter
//!   creates the primary image and owns it; every later thread that enters
//!   gets a fresh, private image. A host loading three applications on three
//!   threads therefore gets three images, and a plain executable gets one.
//!   Idempotent per thread.
//! * [`adopt_image`], on a `perry/thread` worker (`spawn`, `parallelMap`,
//!   `parallelFilter`) and a `worker_threads` Worker, with the handle its
//!   spawner captured via [`current_image_handle`]. Those threads never run
//!   module init (the closure body is all they execute — see `thread.rs`), so
//!   they must SHARE their spawner's tables rather than start empty.
//! * Nothing else. A thread that neither entered nor adopted — a pump running
//!   JS on the primary heap's behalf (Android's UI thread firing timers via
//!   `nativePumpTick`), a reactor thread, a libtest thread — reads and writes
//!   the primary image.
//!
//! Why not key by `AgentId` or by thread: `CURRENT_AGENT` defaults to
//! `PRIMARY_AGENT` and a host's app thread is a plain `std::thread::spawn`
//! that never claims an agent, so agent-keying hands every hosted app one
//! table (#8528 hit the same wall). Pure thread-keying breaks the pump threads
//! and the `perry/thread` workers above, which run JS that dispatches through
//! these tables without ever running init.
//!
//! # Call sites
//!
//! Each table is a `static` [`ImageTable`] handle whose `read()` / `write()`
//! resolve the calling thread's image and lock that image's `RwLock`, returning the
//! ordinary guard types. The guards are `!Send`, so a reference into an image
//! cannot leave the thread that resolved it (see [`current`]).
//!
//! The `RegistryLatch`es that gate the slow paths (`HAS_INSTANCE_LATCH`,
//! `GENERIC_ORIGIN_LATCH`, …) stay process-global on
//! purpose: a latch armed by ANY image only ever costs another image the slow
//! path, never a wrong answer.

use crate::fast_hash::{PtrHashMap, PtrHashSet};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LockResult, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::thread::ThreadId;

/// Number of class ids covered by the dense parent table (`parent_dense`).
/// See `object/class_meta_registry.rs` for why the hot parent-edge read is an
/// indexed load rather than a locked hash probe.
pub(crate) const PARENT_DENSE_CAP: usize = 1 << 16;

/// class_id -> { name -> (func_ptr, param_count, has_rest) } for static methods.
///
/// OUTER map takes the fast pointer hasher (see `ClassImageTables`); the
/// INNER map is a [`StaticNameMap`], keyed by member name.
/// (body func_ptr, param_count, has_rest, closure-convention entry or 0).
pub type StaticMethodTable = PtrHashMap<u32, StaticNameMap<(usize, u32, bool, usize)>>;
/// class_id -> { name -> accessor halves (and the setter's `.length`) } for
/// static accessors.
/// Outer map fast-hashed, inner map a [`StaticNameMap`] — see above.
pub type StaticAccessorTable = PtrHashMap<u32, StaticNameMap<super::class_registry::AccessorDecl>>;
/// A class's static members by name. The names come from program source, so
/// the map keeps a randomly keyed, flood-resistant hasher: `ahash::RandomState`,
/// the runtime's hasher for untrusted string keys (as in `json::parser`), in
/// place of std's slower SipHash. A static call that misses its site guard
/// probes this map once per class on the parent chain.
pub type StaticNameMap<V> = HashMap<Vec<u8>, V, crate::fast_hash::AHashState>;
/// `(class_id, is_static, property_name) -> source-order token` for declared
/// string-keyed methods and accessors. The token is the member function's HIR
/// id, which is allocated while walking the class body and therefore orders
/// entries across the otherwise separate method/getter/setter registries.
pub type StringMemberOrderTable = HashMap<(u32, bool, Vec<u8>), u32>;

// Borrow the existing composite key without constructing a temporary Vec for
// every comparison in class reflection. Both views hash the same tuple of
// class identity, static/instance partition and exact property-name bytes.
trait StringMemberOrderKey {
    fn parts(&self) -> (u32, bool, &[u8]);
}

impl StringMemberOrderKey for (u32, bool, Vec<u8>) {
    fn parts(&self) -> (u32, bool, &[u8]) {
        (self.0, self.1, &self.2)
    }
}

impl StringMemberOrderKey for (u32, bool, &[u8]) {
    fn parts(&self) -> (u32, bool, &[u8]) {
        (self.0, self.1, self.2)
    }
}

impl std::hash::Hash for dyn StringMemberOrderKey + '_ {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.parts(), state);
    }
}

impl PartialEq for dyn StringMemberOrderKey + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for dyn StringMemberOrderKey + '_ {}

impl<'a> std::borrow::Borrow<dyn StringMemberOrderKey + 'a> for (u32, bool, Vec<u8>) {
    fn borrow(&self) -> &(dyn StringMemberOrderKey + 'a) {
        self
    }
}

pub(crate) fn string_member_order(
    orders: &StringMemberOrderTable,
    class_id: u32,
    is_static: bool,
    name: &[u8],
) -> Option<u32> {
    let key = (class_id, is_static, name);
    orders.get(&key as &dyn StringMemberOrderKey).copied()
}

/// class_id -> (ctor func_ptr, total param count, signature capture count).
pub type ConstructorTable = PtrHashMap<u32, (usize, u32, u32)>;
/// class_id -> (has_synthetic_arguments, has_rest, parameters before the first
/// trailing array) for a registered constructor.
pub type ConstructorFlagTable = PtrHashMap<u32, (bool, bool, Option<u32>)>;

/// A table that the first class to register fills.
pub type Registered<T> = RwLock<Option<T>>;

/// One compiled image's class metadata: every class-id-keyed table module init
/// writes. Field docs live on the `static` handles that select them.
///
/// # Hasher choice
///
/// The class-id-keyed tables use [`PtrHashMap`] / [`PtrHashSet`]
/// (`PtrHasher`: one multiply plus an avalanche step) rather than std's
/// SipHash. A class id is minted by codegen from a small sequential counter
/// (`perry-hir::lower::context`), so it is a dense process-internal integer
/// and never external input — hash-flooding resistance buys nothing, exactly
/// as for the pointer-keyed registries in [`crate::fast_hash`]. `PtrHasher`'s
/// `write_u32` override (#8125) keeps a bare `u32` key on the single-multiply
/// path, and its avalanche spreads a dense sequential run across buckets.
///
/// Iteration order is not observable for any of these: nothing in the tree
/// iterates them (only `get` / `insert` / `contains`). The `String`-keyed
/// INNER maps of [`StaticMethodTable`] / [`StaticAccessorTable`] keep a
/// randomly keyed hasher ([`StaticNameMap`]), and the `(u32, Vec<u8>)`-keyed
/// `method_bind_lengths` pair below keeps the default randomized hasher: their
/// keys are JS-supplied member names. The inner maps are enumerated on paths
/// that
/// reach user-visible output, so no caller may rely on their order.
pub struct ClassImageTables {
    layout_image: OnceLock<crate::codegen_abi::PerryLayoutImageV1>,
    pub(crate) declarations: RwLock<super::class_registry::declarations::ClassDeclarationIndex>,
    pub(crate) static_methods: RwLock<Option<StaticMethodTable>>,
    pub(crate) static_accessors: RwLock<Option<StaticAccessorTable>>,
    pub(crate) string_member_orders: RwLock<Option<StringMemberOrderTable>>,
    pub(crate) method_bind_lengths: Registered<HashMap<(u32, Vec<u8>), u32>>,
    pub(crate) static_method_bind_lengths: Registered<HashMap<(u32, Vec<u8>), u32>>,
    pub(crate) registered_class_ids: RwLock<Option<PtrHashSet<u32>>>,
    pub(crate) parents: RwLock<Option<PtrHashMap<u32, u32>>>,
    /// `parent + 1` for every registered edge whose child id is
    /// `< PARENT_DENSE_CAP`; `0` means "no edge". The ONLY copy of those
    /// edges: `parents` holds just the children outside the window (#11502).
    /// Allocated zeroed per image (256 KiB of address space) on the first
    /// edge registration, so only the pages holding a registered child ever
    /// become resident. Images that never register an in-window parent edge
    /// answer absent reads without allocating it. Once published, the backing
    /// allocation never moves or changes size.
    pub(crate) parent_dense: OnceLock<Box<[AtomicU32]>>,
    pub(crate) fetch_parent_kind: RwLock<Option<PtrHashMap<u32, u8>>>,
    pub(crate) generic_origin: RwLock<Option<PtrHashMap<u32, u32>>>,
    pub(crate) extends_error: RwLock<Option<PtrHashSet<u32>>>,
    pub(crate) has_instance: RwLock<Option<PtrHashMap<u32, usize>>>,
    pub(crate) to_string_tag: RwLock<Option<PtrHashMap<u32, usize>>>,
    pub(crate) constructors: RwLock<Option<ConstructorTable>>,
    pub(crate) constructor_flags: RwLock<Option<ConstructorFlagTable>>,
    pub(crate) extends_data_view: RwLock<Option<PtrHashSet<u32>>>,
    pub(crate) extends_typed_array: RwLock<Option<PtrHashSet<u32>>>,
    pub(crate) names: RwLock<Option<PtrHashMap<u32, String>>>,
    pub(crate) lengths: RwLock<Option<PtrHashMap<u32, u32>>>,
}

impl ClassImageTables {
    fn new() -> Self {
        Self {
            layout_image: OnceLock::new(),
            declarations: RwLock::new(Default::default()),
            static_methods: RwLock::new(None),
            static_accessors: RwLock::new(None),
            string_member_orders: RwLock::new(None),
            method_bind_lengths: RwLock::new(None),
            static_method_bind_lengths: RwLock::new(None),
            registered_class_ids: RwLock::new(None),
            parents: RwLock::new(None),
            parent_dense: OnceLock::new(),
            fetch_parent_kind: RwLock::new(None),
            generic_origin: RwLock::new(None),
            extends_error: RwLock::new(None),
            has_instance: RwLock::new(None),
            to_string_tag: RwLock::new(None),
            constructors: RwLock::new(None),
            constructor_flags: RwLock::new(None),
            extends_data_view: RwLock::new(None),
            extends_typed_array: RwLock::new(None),
            names: RwLock::new(None),
            lengths: RwLock::new(None),
        }
    }
}

/// An owning handle to one image's tables, for handing a spawner's image to
/// the thread it spawns ([`current_image_handle`] → [`adopt_image`]). Opaque:
/// the tables are only ever reached through the `static` [`ImageTable`]
/// handles on the thread that holds the image.
#[derive(Clone)]
pub struct ClassImageHandle(Arc<ClassImageTables>);

/// The first image created in this process, and the thread that created it.
/// Never dropped: it is what every thread without an image of its own reads.
struct PrimaryImage {
    tables: Arc<ClassImageTables>,
    owner: ThreadId,
}

static PRIMARY_IMAGE: OnceLock<PrimaryImage> = OnceLock::new();

crate::perry_thread_local! {
    /// This thread's image, once installed by [`enter_current_thread_image`]
    /// or [`adopt_image`]. Set at most once per thread — `current` hands out
    /// references whose validity rests on the slot never being replaced.
    static CURRENT_IMAGE: OnceCell<Arc<ClassImageTables>> = OnceCell::new();
}

fn primary() -> &'static PrimaryImage {
    crate::once_init::get_or_init(&PRIMARY_IMAGE, || PrimaryImage {
        tables: Arc::new(ClassImageTables::new()),
        owner: std::thread::current().id(),
    })
}

/// The calling thread's image: its own if one is installed, else the primary.
///
/// The returned reference is valid for the life of the calling thread, not
/// for `'static`: this thread's `Arc` is set once, never replaced, and dropped
/// only in this thread's TLS teardown. Every value derived from it — the
/// `RwLock` guards [`ImageTable::read`] / [`ImageTable::write`] return — is
/// `!Send`, so nothing can carry it to a thread that outlives this one. During
/// TLS teardown `try_with` fails and the primary (never dropped) answers, so a
/// destructor that still consults class metadata reads a live table.
#[inline]
fn current() -> &'static ClassImageTables {
    match CURRENT_IMAGE.try_with(|slot| slot.get().map(Arc::as_ptr)) {
        // SAFETY: see the doc comment — the pointee is owned by this thread's
        // `OnceCell<Arc<_>>`, which is never replaced and outlives every
        // (`!Send`) borrow taken from it on this thread.
        Ok(Some(tables)) => unsafe { &*tables },
        _ => &primary().tables,
    }
}

/// Give the calling thread its own image, unless it already has one.
///
/// Called from `js_gc_init`, i.e. at the top of every `main` /
/// `perry_module_init`, on the thread about to run that image's module init.
/// The first thread to enter creates and owns the primary image (so a thread
/// that touched class metadata before its `js_gc_init` — through the primary
/// fallback — keeps what it wrote); every later thread gets a fresh image.
pub fn enter_current_thread_image() {
    let _ = CURRENT_IMAGE.try_with(|slot| {
        if slot.get().is_some() {
            return;
        }
        let me = std::thread::current().id();
        let primary = primary();
        let tables = if primary.owner == me {
            Arc::clone(&primary.tables)
        } else {
            Arc::new(ClassImageTables::new())
        };
        let _ = slot.set(tables);
    });
}

/// The image the calling thread resolves to, as a handle a spawned thread can
/// [`adopt_image`] before it runs any JS.
pub fn current_image_handle() -> ClassImageHandle {
    let own = CURRENT_IMAGE
        .try_with(|slot| slot.get().cloned())
        .ok()
        .flatten();
    ClassImageHandle(own.unwrap_or_else(|| Arc::clone(&primary().tables)))
}

/// Make the calling thread share `handle`'s tables. Must run before the
/// thread's first class-metadata access; a thread that already has an image
/// keeps it (so a `worker_threads` Worker that adopted its parent's image and
/// then re-runs module init through `js_gc_init` stays on the shared tables).
pub fn adopt_image(handle: ClassImageHandle) {
    let _ = CURRENT_IMAGE.try_with(|slot| {
        let _ = slot.set(handle.0);
    });
}

/// Does the calling thread run the process's primary image?
#[inline]
fn runs_primary_image() -> bool {
    match CURRENT_IMAGE.try_with(|slot| slot.get().map(Arc::as_ptr)) {
        Ok(Some(own)) => PRIMARY_IMAGE
            .get()
            .is_some_and(|primary| Arc::as_ptr(&primary.tables) == own),
        // No image of its own (or TLS teardown): the thread resolves to the
        // primary, exactly as `current` does.
        _ => true,
    }
}

/// The calling thread's view of a runtime-crate memo static: the static
/// itself for the primary image, null (no memo) for any other image.
///
/// A LayoutWord read by process-shared runtime state must denote one shape
/// in the whole process. Native rows (below the catalog's N) do, and dynamic
/// rows do (process-unique chunks). An image's static rows N..S-1 do NOT:
/// each image's compiler assigns them to its own layouts, and the ordinals are
/// compile-time constants of that image's guards, birth images and family
/// ranges, so no image can be given a range disjoint from images it never
/// sees. A runtime-crate memo static (`runtime_state_key!`) is shared by all
/// images of a #8546 host, so it is the primary image's storage: an agent of
/// another image takes the stateless probe and the complete read instead
/// (correct, without the memo's chain answers). Compiled site memos live in
/// their image's own data and need no such rule. Cost on the primary image:
/// this thread-local read and one pointer compare per memo-backed runtime
/// fixed-key access; no table, epoch or validity bit.
#[doc(hidden)]
#[inline]
pub fn process_shared_memo<T>(memo: &'static T) -> *mut T {
    if runs_primary_image() {
        memo as *const T as *mut T
    } else {
        std::ptr::null_mut()
    }
}

/// Identity of the image the calling thread currently resolves to.
pub fn current_image_id() -> usize {
    current() as *const ClassImageTables as usize
}

/// A `static` handle selecting one table out of the calling thread's image.
///
/// `read()` / `write()` return the plain `std::sync::RwLock` guards, so a call
/// site written against the former process-global `static RwLock<..>` compiles
/// unchanged.
pub struct ImageTable<T: 'static> {
    select: fn(&ClassImageTables) -> &T,
}

impl<T: 'static> ImageTable<T> {
    pub const fn new(select: fn(&ClassImageTables) -> &T) -> Self {
        Self { select }
    }
}

impl<T: 'static> ImageTable<RwLock<T>> {
    /// Shared-lock this table in the calling thread's image.
    #[inline]
    pub fn read(&'static self) -> LockResult<RwLockReadGuard<'static, T>> {
        (self.select)(current()).read()
    }

    /// Exclusive-lock this table in the calling thread's image.
    #[inline]
    pub fn write(&'static self) -> LockResult<RwLockWriteGuard<'static, T>> {
        (self.select)(current()).write()
    }

    /// Non-blocking shared lock (debug checks of who holds the guard).
    #[cfg(any(test, debug_assertions))]
    #[inline]
    pub fn try_read(&'static self) -> std::sync::TryLockResult<RwLockReadGuard<'static, T>> {
        (self.select)(current()).try_read()
    }
}

/// An acquire load from the calling image's dense parent table, if allocated.
/// `idx` must be `< PARENT_DENSE_CAP`.
#[inline]
pub(crate) fn parent_dense_load(idx: usize) -> u32 {
    current()
        .parent_dense
        .get()
        .map_or(0, |table| table[idx].load(Ordering::Acquire))
}

/// Publish one biased parent edge into the calling image's dense table.
/// `idx` must be `< PARENT_DENSE_CAP`.
#[inline]
pub(crate) fn parent_dense_store(idx: usize, biased_parent: u32) {
    current()
        .parent_dense
        .get_or_init(|| zeroed_atomic_table(PARENT_DENSE_CAP))[idx]
        .store(biased_parent, Ordering::Release);
}

/// A `len`-slot table of `AtomicU32`s, every slot `0`, obtained from the
/// allocator's zeroed path rather than written element by element (#11502).
/// A fresh zeroed allocation is backed by the OS's shared zero page, so a
/// slot that is never stored to never costs a resident page: a program with
/// one `extends` touches one 4 KiB page of `parent_dense`, not all 64 of them.
fn zeroed_atomic_table(len: usize) -> Box<[AtomicU32]> {
    // SAFETY: `AtomicU32` has the same size and bit validity as `u32`, so the
    // all-zero bit pattern is a valid `AtomicU32::new(0)` in every slot.
    unsafe { Box::<[AtomicU32]>::new_zeroed_slice(len).assume_init() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    #[test]
    fn descriptor_roles_are_image_local_and_adopted_by_workers() {
        use crate::object::class_registry::declarations::{
            ClassDeclaration, class_declaration, js_register_class_declaration,
        };
        const CID: u32 = 0x32a0_0005;
        static ANON: ClassDeclaration = ClassDeclaration::anonymous();
        static DECLARED: ClassDeclaration = ClassDeclaration::native(&[]);
        let barrier = Arc::new(Barrier::new(2));
        let applications: Vec<_> = [false, true]
            .into_iter()
            .map(|declared| {
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    enter_current_thread_image();
                    unsafe {
                        js_register_class_declaration(CID, if declared { &DECLARED } else { &ANON })
                    };
                    let image = current_image_handle();
                    let identity = current_image_id();
                    barrier.wait();
                    let d = class_declaration(CID).unwrap();
                    assert_eq!(d.is_declared(), declared);
                    assert_eq!(d.is_anonymous(), !declared);
                    let address = d as *const ClassDeclaration as usize;
                    let child = std::thread::spawn(move || {
                        adopt_image(image);
                        let d = class_declaration(CID).unwrap();
                        assert_eq!(d.is_declared(), declared);
                        assert_eq!(d.is_anonymous(), !declared);
                        (current_image_id(), d as *const ClassDeclaration as usize)
                    })
                    .join()
                    .unwrap();
                    assert_eq!(
                        child,
                        (identity, address),
                        "worker must adopt the same descriptor owner"
                    );
                    identity
                })
            })
            .collect();
        let ids: Vec<_> = applications
            .into_iter()
            .map(|a| a.join().unwrap())
            .collect();
        assert_ne!(
            ids[0], ids[1],
            "distinct application images must stay distinct"
        );
    }

    #[test]
    fn absent_parent_reads_do_not_allocate_the_dense_table() {
        let image = ClassImageHandle(Arc::new(ClassImageTables::new()));
        std::thread::spawn(move || {
            adopt_image(image);
            for index in [0, 1, 1000, PARENT_DENSE_CAP - 1] {
                assert_eq!(parent_dense_load(index), 0);
            }
            assert!(current().parent_dense.get().is_none());
            // A first registration after reads publishes a real edge and
            // leaves every other slot absent, including the boundary slots.
            parent_dense_store(1000, 1);
            assert_eq!(parent_dense_load(1000), 1);
            assert_eq!(parent_dense_load(0), 0);
            assert_eq!(parent_dense_load(PARENT_DENSE_CAP - 1), 0);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn concurrent_first_parent_registrations_share_one_image_table() {
        let image = ClassImageHandle(Arc::new(ClassImageTables::new()));
        let barrier = Arc::new(Barrier::new(4));
        let workers: Vec<_> = (0..4)
            .map(|index| {
                let image = image.clone();
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    adopt_image(image);
                    barrier.wait();
                    parent_dense_store(index, (index + 1) as u32);
                    barrier.wait();
                    for other in 0..4 {
                        assert_eq!(parent_dense_load(other), (other + 1) as u32);
                    }
                    current().parent_dense.get().unwrap().as_ptr() as usize
                })
            })
            .collect();
        let tables: Vec<_> = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect();
        assert!(tables.iter().all(|table| *table == tables[0]));
    }

    /// Register `method` on `class_id` the way codegen's module-init prelude
    /// does, with `func_ptr` standing in for the image's code address.
    unsafe fn register_method(class_id: u32, method: &str, func_ptr: usize) {
        crate::object::class_registry::js_register_class_method(
            class_id as i64,
            method.as_ptr(),
            method.len() as i64,
            func_ptr as i64,
            1,
            0,
            0,
        );
    }

    /// The `func_ptr` dynamic dispatch would call for `class_id.method()`.
    fn dispatch_target(class_id: u32, method: &str) -> Option<usize> {
        crate::object::class_method_slot_target(class_id, method).map(|(ptr, ..)| ptr)
    }

    /// #8546 — two application images register the SAME class id with
    /// DIFFERENT method addresses, each on its own thread. Both registrations
    /// complete before either thread looks up, so under a shared table the
    /// last writer wins and one thread dispatches into the other image's
    /// code. Each thread must see only its own image's `func_ptr`.
    #[test]
    fn two_application_threads_keep_their_own_class_vtables() {
        const TWO_IMAGES_CLASS_ID: u32 = 0x7d01_8546;
        const METHOD: &str = "m";
        let both_registered = Arc::new(Barrier::new(2));

        let application = |func_ptr: usize, barrier: Arc<Barrier>| {
            std::thread::spawn(move || {
                // What `js_gc_init` does at the top of `perry_module_init`.
                enter_current_thread_image();
                unsafe { register_method(TWO_IMAGES_CLASS_ID, METHOD, func_ptr) };
                barrier.wait();
                (
                    current_image_id(),
                    dispatch_target(TWO_IMAGES_CLASS_ID, METHOD),
                )
            })
        };

        let a = application(0x1000, Arc::clone(&both_registered));
        let b = application(0x2000, both_registered);
        let (a_image, a_target) = a.join().expect("application A panicked");
        let (b_image, b_target) = b.join().expect("application B panicked");

        assert_eq!(
            a_target,
            Some(0x1000),
            "application A dispatches `m` into the other image's code"
        );
        assert_eq!(
            b_target,
            Some(0x2000),
            "application B dispatches `m` into the other image's code"
        );
        assert_ne!(
            a_image, b_image,
            "two entered application threads must hold distinct images"
        );
    }

    /// A `perry/thread` worker never runs module init, so it must adopt its
    /// spawner's image: the spawner's registrations are visible to it, and its
    /// own registrations flow back — while a second application stays out of
    /// reach of both.
    #[test]
    fn a_spawned_worker_shares_its_spawners_image() {
        const SHARED_IMAGE_CLASS_ID: u32 = 0x7d02_8546;
        let (spawner_sees, worker_sees, worker_image, spawner_image) = std::thread::spawn(|| {
            enter_current_thread_image();
            unsafe { register_method(SHARED_IMAGE_CLASS_ID, "spawner", 0x11) };
            let handle = current_image_handle();
            let worker = std::thread::spawn(move || {
                adopt_image(handle);
                unsafe { register_method(SHARED_IMAGE_CLASS_ID, "worker", 0x22) };
                (
                    dispatch_target(SHARED_IMAGE_CLASS_ID, "spawner"),
                    current_image_id(),
                )
            })
            .join()
            .expect("worker panicked");
            (
                dispatch_target(SHARED_IMAGE_CLASS_ID, "worker"),
                worker.0,
                worker.1,
                current_image_id(),
            )
        })
        .join()
        .expect("spawner panicked");

        assert_eq!(
            worker_image, spawner_image,
            "the worker adopted a different image"
        );
        assert_eq!(
            worker_sees,
            Some(0x11),
            "the worker cannot see its spawner's classes"
        );
        assert_eq!(
            spawner_sees,
            Some(0x22),
            "the spawner cannot see its worker's classes"
        );

        // And an unrelated application thread sees neither.
        let other = std::thread::spawn(|| {
            enter_current_thread_image();
            (
                dispatch_target(SHARED_IMAGE_CLASS_ID, "spawner"),
                dispatch_target(SHARED_IMAGE_CLASS_ID, "worker"),
            )
        })
        .join()
        .expect("other application panicked");
        assert_eq!(
            other,
            (None, None),
            "a second application sees the first's classes"
        );
    }

    /// A thread that neither entered nor adopted an image — a pump thread
    /// firing JS on the primary heap's behalf — reads the primary image, which
    /// is where a thread that never called `js_gc_init` also writes.
    #[test]
    fn a_thread_without_an_image_uses_the_primary() {
        const PRIMARY_IMAGE_CLASS_ID: u32 = 0x7d03_8546;
        // The libtest thread has not entered an image; its write lands in the
        // primary.
        unsafe { register_method(PRIMARY_IMAGE_CLASS_ID, "pump", 0x33) };
        let seen = std::thread::spawn(|| dispatch_target(PRIMARY_IMAGE_CLASS_ID, "pump"))
            .join()
            .expect("pump thread panicked");
        assert_eq!(
            seen,
            Some(0x33),
            "a pump thread must read the primary image"
        );

        // Entering is idempotent: a thread that already resolves to some image
        // keeps it, so a second `js_gc_init` on the same thread is harmless.
        let (before, after) = std::thread::spawn(|| {
            enter_current_thread_image();
            let before = current_image_id();
            enter_current_thread_image();
            (before, current_image_id())
        })
        .join()
        .expect("re-entering thread panicked");
        assert_eq!(before, after, "re-entering replaced the thread's image");
    }
}

pub(crate) fn bind_layout_image(image: crate::codegen_abi::PerryLayoutImageV1) {
    // SAFETY: the entry's header names its program's table; `valid` tests
    // the pointer before reading through it.
    assert!(unsafe { image.valid() }, "invalid layout image ABI/range");
    let table = unsafe { &*image.program };
    if table.lazy_count != 0 {
        super::proto_validity::reserve_image_prototype_serials(table.prototype_serial_end);
    }
    // The first initialization stores `image`; only a repeated one compares.
    let mut stored = false;
    let bound = current().layout_image.get_or_init(|| {
        stored = true;
        image
    });
    // A native host links several separately compiled images into one agent;
    // only the application image owns program rows (`--native-dynamic-layouts`
    // for the others). A catalog-only image bakes no program row or family
    // word, so it runs against whatever image the agent was bound to.
    #[cfg(feature = "native-host-objects")]
    if is_catalog_only_image(image) {
        return;
    }
    assert!(
        stored || *bound == image,
        "repeated module initialization changed the layout image (a host must bind the program's image with js_gc_init_with_layouts(&perry_program_layout_image_v1) before js_gc_init or any runtime state)"
    );
    // R-CLASS-DECL-IMAGE: the image's declaration index starts as the
    // program's declaration array (workers that share this image share it).
    if stored {
        super::class_registry::declarations::install_image_declarations(table);
    }
}
/// The runtime's empty program table under its exported name
/// (`perry_abi::EMPTY_PROGRAM_TABLE_SYMBOL`): what an image compiled with
/// dynamic layouts names instead of a seed unit of its own.
#[used]
#[unsafe(export_name = "perry_empty_program_table")]
pub static PERRY_EMPTY_PROGRAM_TABLE: crate::codegen_abi::PerryProgramTableV1 =
    crate::codegen_abi::PerryProgramTableV1::EMPTY;

/// A catalog-only image: the runtime's own header facts and a program table
/// with no seeds and no lazy span (the runtime's image, or an image compiled
/// with dynamic layouts, whatever table address it names).
#[cfg(feature = "native-host-objects")]
pub(crate) fn is_catalog_only_image(image: crate::codegen_abi::PerryLayoutImageV1) -> bool {
    let runtime = runtime_layout_image();
    if image.abi_version != runtime.abi_version
        || image.static_rows != runtime.static_rows
        || image.family_first != runtime.family_first
        || image.family_count != runtime.family_count
        || image.program.is_null()
    {
        return false;
    }
    // SAFETY: a non-null program word names a program table (checked by
    // `valid` before any caller binds the image).
    let table = unsafe { &*image.program };
    table.count == 0 && table.lazy_count == 0
}

pub(crate) fn layout_image() -> crate::codegen_abi::PerryLayoutImageV1 {
    *current().layout_image.get_or_init(runtime_layout_image)
}

/// The layout image this agent's shape slab was built from, published by
/// [`publish_agent_layout_image`] when the slab is created. Hot word tests
/// (family range, static prefix) read it with one thread-pointer-relative
/// load instead of resolving the thread's image tables; before the agent has
/// a slab it is the runtime's own image, which [`layout_image`] answers too.
#[thread_local]
static AGENT_LAYOUT_IMAGE: AgentLayoutImage = std::cell::Cell::new(runtime_layout_image());

type AgentLayoutImage = std::cell::Cell<crate::codegen_abi::PerryLayoutImageV1>;

/// [`AGENT_LAYOUT_IMAGE`] on this thread, without a TLV call on Darwin
/// ([`crate::native_tls_addr`]).
#[inline(always)]
fn agent_layout_image_cell() -> &'static AgentLayoutImage {
    let addr = crate::native_tls_addr!(AGENT_LAYOUT_IMAGE, AgentLayoutImage, |hot| hot
        .agent_layout_image);
    // SAFETY: this thread's const-initialised, non-dropping static (or the
    // cache's copy of its address), valid for the thread's life.
    unsafe { &*addr }
}

/// [`AGENT_LAYOUT_IMAGE`]'s address on this thread, for `HotTls::fill`.
pub(crate) fn agent_layout_image_hot_addr() -> *mut u8 {
    std::ptr::addr_of!(AGENT_LAYOUT_IMAGE) as *mut u8
}

/// [`AGENT_LAYOUT_IMAGE`]: this agent's bound layout image.
#[inline(always)]
pub(crate) fn agent_layout_image() -> crate::codegen_abi::PerryLayoutImageV1 {
    agent_layout_image_cell().get()
}

/// Publish the image an agent's slab was built from (`ShapeSlab::new_agent`).
pub(crate) fn publish_agent_layout_image(image: crate::codegen_abi::PerryLayoutImageV1) {
    agent_layout_image_cell().set(image);
}

pub(crate) const fn runtime_layout_image() -> crate::codegen_abi::PerryLayoutImageV1 {
    #[cfg(test)]
    {
        crate::codegen_abi::PerryLayoutImageV1 {
            static_rows: 4096,
            // Unit fixtures occupy the program rows after the native prefix.
            // Their checked records still decide actual family membership.
            family_count: 4096 - crate::codegen_abi::PerryLayoutImageV1::RUNTIME.family_first,
            ..crate::codegen_abi::PerryLayoutImageV1::RUNTIME
        }
    }
    #[cfg(not(test))]
    {
        crate::codegen_abi::PerryLayoutImageV1::RUNTIME
    }
}

#[cfg(test)]
#[path = "multi_image_memo_tests.rs"]
mod multi_image_memo_tests;

/// Logical size of this agent's class tables: every filled table's row count
/// (image run capture; a word diff cannot see heap growth behind the pointer).
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub(crate) fn snap_image_table_sizes() -> [usize; crate::snap_image::format::CLASS_TABLE_COUNT] {
    macro_rules! n {
        ($f:expr_2021) => {
            $f.read()
                .unwrap_or_else(|p| p.into_inner())
                .as_ref()
                .map_or(0, |m| m.len())
        };
    }
    let t = current();
    let decls = t
        .declarations
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .snap_image_len();
    let dense = t.parent_dense.get().map_or(0, |d| {
        d.iter().filter(|x| x.load(Ordering::Relaxed) != 0).count()
    });
    [
        decls,
        dense,
        n!(t.static_methods),
        n!(t.static_accessors),
        n!(t.string_member_orders),
        n!(t.method_bind_lengths),
        n!(t.static_method_bind_lengths),
        n!(t.registered_class_ids),
        n!(t.parents),
        n!(t.fetch_parent_kind),
        n!(t.generic_origin),
        n!(t.extends_error),
        n!(t.has_instance),
        n!(t.to_string_tag),
        n!(t.constructors),
        n!(t.constructor_flags),
        n!(t.extends_data_view),
        n!(t.extends_typed_array),
        n!(t.names),
        n!(t.lengths),
    ]
}

#[cfg(all(test, feature = "native-host-objects"))]
mod catalog_only_image_tests {
    use super::*;
    use crate::codegen_abi::{PerryLayoutImageV1, PerryProgramTableV1};

    /// An image compiled with dynamic layouts names the runtime's exported
    /// empty table; it is catalog-only like the runtime's own image. A table
    /// with seeds or a lazy span, or other header facts, is a program image.
    #[test]
    fn a_dynamic_layout_image_naming_the_exported_empty_table_is_catalog_only() {
        let runtime = runtime_layout_image();
        assert!(is_catalog_only_image(runtime));
        let dynamic = PerryLayoutImageV1 {
            program: &PERRY_EMPTY_PROGRAM_TABLE,
            ..runtime
        };
        assert!(unsafe { dynamic.valid() });
        assert!(is_catalog_only_image(dynamic));
        let seeded: &'static PerryProgramTableV1 = Box::leak(Box::new(PerryProgramTableV1 {
            count: 1,
            ..PerryProgramTableV1::EMPTY
        }));
        assert!(!is_catalog_only_image(PerryLayoutImageV1 {
            program: seeded,
            ..runtime
        }));
        assert!(!is_catalog_only_image(PerryLayoutImageV1 {
            family_count: runtime.family_count + 1,
            ..dynamic
        }));
        assert!(!is_catalog_only_image(PerryLayoutImageV1 {
            program: std::ptr::null(),
            ..runtime
        }));
    }
}
