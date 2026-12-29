//! A native owner stores its property bags in its record: one bag per mutator
//! that published one. A bag holds only that mutator's JavaScript heap
//! references, so only that mutator reads, writes or scans it. Another thread
//! that sets a property on the same handle gets its own bag, as it did when the
//! bags lived in per-thread tables.
use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell, UnsafeCell};
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError};
use std::thread::ThreadId;

/// Property storage belonging to one native owner, one bag per mutator.
#[derive(Default)]
pub struct NativePropertyBag {
    bags: Vec<(ThreadId, u64)>,
}
impl NativePropertyBag {
    /// The current mutator's bag bits; zero when it has not published a bag.
    pub fn get(&self) -> Option<u64> {
        let me = std::thread::current().id();
        Some(
            self.bags
                .iter()
                .find(|(owner, _)| *owner == me)
                .map_or(0, |&(_, bits)| bits),
        )
    }
    /// Publish (or, with zero, drop) the current mutator's bag bits.
    pub fn set(&mut self, bits: u64) -> bool {
        let me = std::thread::current().id();
        match self.bags.iter().position(|(owner, _)| *owner == me) {
            Some(index) if bits == 0 => {
                self.bags.swap_remove(index);
            }
            Some(index) => self.bags[index].1 = bits,
            None if bits != 0 => self.bags.push((me, bits)),
            None => {}
        }
        true
    }
    /// Return this mutator's nonempty bag slot for GC tracing and rewriting.
    pub fn slot(&mut self) -> Option<&mut u64> {
        let me = std::thread::current().id();
        self.bags
            .iter_mut()
            .find(|(owner, bits)| *owner == me && *bits != 0)
            .map(|(_, bits)| bits)
    }
    /// Allocation ranges remain usable after the mutator's TLS has retired.
    pub fn clear_if(&mut self, mut freed: impl FnMut(usize) -> bool) {
        self.bags
            .retain(|&(_, bits)| !freed((bits & 0x0000_ffff_ffff_ffff) as usize));
    }
}
/// One registered native payload and its JavaScript property bags.
///
/// A registry map holds each cell behind an [`Arc`]. Lookups clone the `Arc`
/// and release the map's shard lock before any caller code runs, so a closure
/// may register, look up, take or drop handles (on any shard) without
/// deadlocking. The payload has its own reader/writer lock:
///
/// - [`with`](Self::with) borrows it shared and [`with_mut`](Self::with_mut)
///   exclusively; borrows on other threads wait for each other as they did
///   under the shard lock.
/// - On one thread, at any nesting depth (every borrow is recorded), a
///   shared borrow nested in a shared borrow of the same cell runs; any other nested borrow of the same cell (a shared one under an
///   exclusive one, an exclusive one under any) returns `None`, since Rust
///   cannot hand out that alias.
/// - [`remove`](Self::remove) waits for other threads' borrows, then moves the
///   payload out. Called on a thread that borrows the cell, it defers: the
///   cell moves to the registry's [`DeferredCells`], where root scans still
///   visit it, and the payload is dropped when that thread's outermost borrow
///   ends.
/// - Once removed, every later borrow returns `None`.
///
/// The property bags have their own mutex and never run caller code.
pub struct NativePayloadCell {
    type_id: TypeId,
    lock: RwLock<()>,
    /// Written only under `lock`'s write side, read under either side.
    payload: UnsafeCell<Option<Box<dyn Any + Send + Sync>>>,
    removed: AtomicBool,
    /// The thread (its [`thread_token`]) whose removal left the drop to the
    /// end of its outermost borrow; zero when none.
    deferred_by: AtomicUsize,
    /// Set by a deferred removal. That list holds the cell's last `Arc` until
    /// the outermost borrow ends: the map's is gone and the fast path holds none.
    deferred_in: OnceLock<&'static DeferredCells>,
    props: Mutex<NativePropertyBag>,
}

// SAFETY: `payload` is read under `lock` (or under a borrow the same thread
// already holds) and written only under its write side; the payload itself is
// `Send + Sync`.
unsafe impl Sync for NativePayloadCell {}

/// Cells a thread removed while borrowing them, per registry. Root scans visit
/// them beside the registered cells, so a collection inside the closure still
/// traces and rewrites the payload it reads.
pub struct DeferredCells {
    len: AtomicUsize,
    cells: Mutex<Vec<(i64, Arc<NativePayloadCell>)>>,
}

impl DeferredCells {
    /// An empty list, for a registry's `static`.
    pub const fn new() -> Self {
        Self {
            len: AtomicUsize::new(0),
            cells: Mutex::new(Vec::new()),
        }
    }

    /// The deferred cells with the ids they were registered under.
    pub fn snapshot(&self) -> Vec<(i64, Arc<NativePayloadCell>)> {
        if self.len.load(Ordering::Acquire) == 0 {
            return Vec::new();
        }
        lock_ignoring_poison(&self.cells).clone()
    }

    fn push(&self, id: i64, cell: Arc<NativePayloadCell>) {
        let mut cells = lock_ignoring_poison(&self.cells);
        cells.push((id, cell));
        self.len.store(cells.len(), Ordering::Release);
    }

    fn take(&self, cell: &NativePayloadCell) -> Option<Arc<NativePayloadCell>> {
        let mut cells = lock_ignoring_poison(&self.cells);
        let index = cells.iter().position(|(_, c)| std::ptr::eq(&**c, cell))?;
        let (_, cell) = cells.swap_remove(index);
        self.len.store(cells.len(), Ordering::Release);
        Some(cell)
    }
}

impl Default for DeferredCells {
    fn default() -> Self {
        Self::new()
    }
}

/// What [`NativePayloadCell::remove`] did with the payload.
pub enum PayloadRemoval {
    /// The payload, moved out; the caller drops or downcasts it.
    Taken(Box<dyn Any + Send + Sync>),
    /// This thread is borrowing the cell: the payload is dropped when its
    /// outermost borrow ends.
    Deferred,
    /// An earlier removal already took it.
    Gone,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Access {
    Shared,
    Exclusive,
}

/// Borrows one thread keeps inline; deeper nesting spills into a growable
/// list, so every borrow at any depth is recorded.
const INLINE_BORROWS: usize = 16;

/// The cells this thread is borrowing, innermost last: the cell's address with
/// the low bit set for an exclusive borrow. The first [`INLINE_BORROWS`] sit
/// in plain `Cell`s with no destructor, so the common access is a bare
/// thread-local load; the rest go to [`DEEP_BORROWS`].
struct BorrowStack {
    len: Cell<usize>,
    entries: [Cell<usize>; INLINE_BORROWS],
}

fn access_of(entry: usize) -> Access {
    if entry & 1 == 1 {
        Access::Exclusive
    } else {
        Access::Shared
    }
}

impl BorrowStack {
    fn held(&self, key: usize) -> Option<Access> {
        let len = self.len.get();
        let mut held = None;
        for entry in &self.entries[..len.min(INLINE_BORROWS)] {
            let entry = entry.get();
            if entry & !1 == key {
                if access_of(entry) == Access::Exclusive {
                    return Some(Access::Exclusive);
                }
                held = Some(Access::Shared);
            }
        }
        if len > INLINE_BORROWS {
            let deep = DEEP_BORROWS
                .try_with(|deep| {
                    let mut held = None;
                    for &entry in deep.borrow().iter() {
                        if entry & !1 == key {
                            if access_of(entry) == Access::Exclusive {
                                return Some(Access::Exclusive);
                            }
                            held = Some(Access::Shared);
                        }
                    }
                    held
                })
                .unwrap_or_else(|_| borrow_tracking_abort());
            if deep.is_some() {
                held = held.max(deep);
            }
        }
        held
    }

    /// Record a borrow. Every borrow is recorded at any depth; if the deep
    /// list is already torn down (thread exit) the process aborts rather than
    /// lose a record.
    fn push(&self, key: usize, access: Access) -> bool {
        let len = self.len.get();
        let entry = key | (access == Access::Exclusive) as usize;
        if len < INLINE_BORROWS {
            self.entries[len].set(entry);
        } else if DEEP_BORROWS
            .try_with(|deep| deep.borrow_mut().push(entry))
            .is_err()
        {
            borrow_tracking_abort();
        }
        self.len.set(len + 1);
        true
    }

    fn pop(&self) {
        let len = self.len.get() - 1;
        if len >= INLINE_BORROWS {
            let _ = DEEP_BORROWS.try_with(|deep| deep.borrow_mut().pop());
        }
        self.len.set(len);
    }
}

thread_local! {
    static BORROWS: BorrowStack = const {
        BorrowStack {
            len: Cell::new(0),
            entries: [const { Cell::new(0) }; INLINE_BORROWS],
        }
    };
    /// This thread's borrows past the first [`INLINE_BORROWS`], innermost last.
    static DEEP_BORROWS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// Stop the process: a GC scan reached a payload this thread is borrowing
/// (see [`NativePayloadCell::scan_mut`]), or this thread's borrows can no
/// longer be tracked exactly. Release builds too: continuing would alias a
/// live reference or let a borrow wait on itself.
#[cold]
fn scan_in_borrow_abort(what: &str) -> ! {
    eprintln!(
        "perry-ffi: PERRY_FFI_SCAN_IN_BORROW: {what}; a native handle closure \
         reached a garbage collection while borrowing the payload it scans"
    );
    std::process::abort()
}

#[cold]
fn borrow_tracking_abort() -> ! {
    eprintln!(
        "perry-ffi: PERRY_FFI_BORROW_TRACKING_LOST: a native handle borrow could not be \
         recorded (thread-locals torn down)"
    );
    std::process::abort()
}

/// Identifies the current thread while it lives; zero during TLS teardown.
fn thread_token() -> usize {
    BORROWS
        .try_with(|borrows| borrows as *const BorrowStack as usize)
        .unwrap_or(0)
}

/// The strongest access this thread holds on the cell at `key`.
fn held_here(key: usize) -> Option<Access> {
    BORROWS
        .try_with(|borrows| borrows.held(key))
        .unwrap_or_else(|_| borrow_tracking_abort())
}

/// One borrow of a cell by this thread; the outermost one on this thread also
/// owns the cell's lock guard. Dropped on unwind too.
struct Borrow<'a, G> {
    cell: &'a NativePayloadCell,
    guard: Option<G>,
    recorded: bool,
}

impl<'a, G> Borrow<'a, G> {
    /// Record a borrow whose lock was just taken.
    fn record(cell: &'a NativePayloadCell, access: Access, guard: G) -> Self {
        let recorded = BORROWS
            .try_with(|borrows| borrows.push(cell.key(), access))
            .unwrap_or_else(|_| borrow_tracking_abort());
        Self {
            cell,
            guard: Some(guard),
            recorded,
        }
    }

    /// Check this thread's hold on `cell` and record the new borrow in one
    /// thread-local access. `Err` when `allowed` refuses the current hold.
    fn enter(
        cell: &'a NativePayloadCell,
        access: Access,
        allowed: impl FnOnce(Option<Access>) -> bool,
        lock: impl FnOnce(Option<Access>) -> Option<G>,
    ) -> Option<Self> {
        let key = cell.key();
        let (held, recorded) = BORROWS
            .try_with(|borrows| {
                let held = borrows.held(key);
                if !allowed(held) {
                    return (Err(()), false);
                }
                (Ok(held), borrows.push(key, access))
            })
            .unwrap_or_else(|_| borrow_tracking_abort());
        let held = held.ok()?;
        Some(Self {
            cell,
            guard: lock(held),
            recorded,
        })
    }
}

impl<G> Drop for Borrow<'_, G> {
    fn drop(&mut self) {
        if self.recorded {
            let _ = BORROWS.try_with(BorrowStack::pop);
        }
        let Some(guard) = self.guard.take() else {
            return;
        };
        // The outermost borrow on this thread. While its lock is held the cell
        // is alive; a removal this thread deferred hands over its last `Arc`.
        let mut deferred = None;
        if self.cell.deferred_by.load(Ordering::Acquire) != 0 && !self.cell.borrowed_here() {
            let me = thread_token();
            if me != 0
                && self
                    .cell
                    .deferred_by
                    .compare_exchange(me, 0, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            {
                deferred = self
                    .cell
                    .deferred_in
                    .get()
                    .and_then(|list| list.take(self.cell));
            }
        }
        drop(guard);
        // From here the cell may be freed unless `deferred` holds it.
        if let Some(cell) = deferred {
            drop(cell.take_payload());
        }
    }
}

fn lock_ignoring_poison<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A non-blocking lock attempt: `Some` on success, poisoning ignored.
fn try_acquire<G>(result: Result<G, TryLockError<G>>) -> Option<G> {
    match result {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

impl NativePayloadCell {
    /// Wrap a native payload with initially empty property bags.
    pub fn new<T: Any + Send + Sync>(payload: T) -> Arc<Self> {
        Arc::new(Self {
            type_id: TypeId::of::<T>(),
            lock: RwLock::new(()),
            payload: UnsafeCell::new(Some(Box::new(payload))),
            removed: AtomicBool::new(false),
            deferred_by: AtomicUsize::new(0),
            deferred_in: OnceLock::new(),
            props: Mutex::new(NativePropertyBag::default()),
        })
    }

    fn key(&self) -> usize {
        self as *const Self as usize
    }

    /// Whether the payload was registered as a `T` (no lock taken).
    #[inline]
    pub fn is<T: Any>(&self) -> bool {
        self.type_id == TypeId::of::<T>()
    }

    /// The `TypeId` the payload was registered with.
    pub fn payload_type_id(&self) -> TypeId {
        self.type_id
    }

    /// Whether this thread is inside a borrow of this cell.
    pub fn borrowed_here(&self) -> bool {
        held_here(self.key()).is_some()
    }

    /// The payload as a `T`, if it is still there.
    ///
    /// # Safety
    /// The caller holds a borrow that keeps writers out, and the returned
    /// reference does not outlive it.
    unsafe fn payload_ref<T: Any>(&self) -> Option<&T> {
        unsafe { (*self.payload.get()).as_deref() }?.downcast_ref::<T>()
    }

    /// Run `f` on the payload as a `T`, if it is still there.
    ///
    /// # Safety
    /// The caller holds an exclusive borrow of this cell until this returns.
    unsafe fn map_payload_mut<T: Any, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        unsafe { (*self.payload.get()).as_deref_mut() }?
            .downcast_mut::<T>()
            .map(f)
    }

    fn read_lock(&self) -> RwLockReadGuard<'_, ()> {
        self.lock
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write_lock(&self) -> RwLockWriteGuard<'_, ()> {
        self.lock
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// [`with`](Self::with) for a cell found through a registry map: `entry`
    /// is the map's guard, released before `f` runs. When the cell's lock is
    /// free this takes no `Arc` reference.
    pub fn with_entry<G, T, R>(entry: G, f: impl FnOnce(&T) -> R) -> Option<R>
    where
        G: Deref<Target = Arc<Self>>,
        T: Any,
    {
        if !entry.is::<T>() {
            return None;
        }
        // SAFETY: the cell outlives this borrow without an `Arc` of ours:
        // freeing it needs its last `Arc`, and the map's goes to a remover,
        // which waits in `take_payload` for our lock; a removal on this thread
        // leaves an `Arc` in `DeferredCells` that the outermost borrow drops
        // after unlocking.
        let cell: &Self = unsafe { &*Arc::as_ptr(&entry) };
        let Some(guard) = try_acquire(cell.lock.try_read()) else {
            // Contended, or this thread holds it exclusively.
            let cell = Arc::clone(&entry);
            drop(entry);
            return cell.with(f);
        };
        drop(entry);
        // No writer anywhere, so this thread holds no exclusive borrow.
        let _borrow = Borrow::record(cell, Access::Shared, guard);
        if cell.removed.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: our read lock is held for the life of `_borrow`.
        unsafe { cell.payload_ref::<T>() }.map(f)
    }

    /// [`with_mut`](Self::with_mut) for a cell found through a registry map;
    /// see [`with_entry`](Self::with_entry).
    pub fn with_mut_entry<G, T, R>(entry: G, f: impl FnOnce(&mut T) -> R) -> Option<R>
    where
        G: Deref<Target = Arc<Self>>,
        T: Any,
    {
        if !entry.is::<T>() {
            return None;
        }
        // SAFETY: as `with_entry`.
        let cell: &Self = unsafe { &*Arc::as_ptr(&entry) };
        let Some(guard) = try_acquire(cell.lock.try_write()) else {
            // Contended, or this thread borrows it already.
            let cell = Arc::clone(&entry);
            drop(entry);
            return cell.with_mut(f);
        };
        drop(entry);
        // No other borrow anywhere, this thread's included.
        let _borrow = Borrow::record(cell, Access::Exclusive, guard);
        if cell.removed.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: our write lock is held for the life of `_borrow`.
        unsafe { cell.map_payload_mut(f) }
    }

    /// Run `f` on a shared borrow of the payload. `None` when it is not a `T`,
    /// was removed, or this thread holds it exclusively.
    pub fn with<T: Any, R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        if !self.is::<T>() {
            return None;
        }
        let _borrow = Borrow::enter(
            self,
            Access::Shared,
            |held| held != Some(Access::Exclusive),
            |held| held.is_none().then(|| self.read_lock()),
        )?;
        if self.removed.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: the read lock (ours or an outer one on this thread) is held
        // for the life of `_borrow`, which outlives `f`.
        unsafe { self.payload_ref::<T>() }.map(f)
    }

    /// Run `f` on an exclusive borrow of the payload. `None` when it is not a
    /// `T`, was removed, or this thread already borrows it.
    pub fn with_mut<T: Any, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        if !self.is::<T>() {
            return None;
        }
        let _borrow = Borrow::enter(
            self,
            Access::Exclusive,
            |held| held.is_none(),
            |_| Some(self.write_lock()),
        )?;
        if self.removed.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: the write lock is held for the life of `_borrow`.
        unsafe { self.map_payload_mut(f) }
    }

    /// Visit the payload exclusively for a GC root scan (which may rewrite its
    /// slots), waiting for other threads' borrows.
    ///
    /// Aborts the process when this thread is inside any borrow of the cell: a
    /// collection that started inside that handle's closure would alias the
    /// closure's reference, and a `&mut` is `noalias`, so the closure may keep
    /// a JS value in a register across the allocating call or delay a store
    /// past it. A rewrite under it would be lost: a use after free.
    pub fn scan_mut<T: Any, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        if !self.is::<T>() {
            return None;
        }
        if self.borrowed_here() {
            scan_in_borrow_abort("an exclusive GC scan inside a borrow of the same handle");
        }
        let _guard = self.write_lock();
        // SAFETY: the write lock excludes every other borrow, this thread's
        // included (checked above).
        unsafe { self.map_payload_mut(f) }
    }

    /// [`scan_mut`](Self::scan_mut) over the type-erased payload; aborts on the
    /// same condition.
    pub fn scan_any_mut<R>(&self, f: impl FnOnce(&mut (dyn Any + Send + Sync)) -> R) -> Option<R> {
        if self.borrowed_here() {
            scan_in_borrow_abort("an exclusive GC scan inside a borrow of the same handle");
        }
        let _guard = self.write_lock();
        // SAFETY: as `scan_mut`.
        unsafe { (*self.payload.get()).as_deref_mut() }.map(f)
    }

    /// Shared counterpart of [`scan_mut`](Self::scan_mut). Under a shared
    /// borrow of the cell on this thread it reads without relocking (shared
    /// references may alias); under an exclusive one it aborts, as
    /// [`scan_mut`](Self::scan_mut) does.
    pub fn scan<T: Any, R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        if !self.is::<T>() {
            return None;
        }
        let _guard = match held_here(self.key()) {
            Some(Access::Exclusive) => {
                scan_in_borrow_abort("a GC scan inside a mutable borrow of the same handle")
            }
            Some(Access::Shared) => None,
            None => Some(self.read_lock()),
        };
        // SAFETY: writers are kept out by our read lock or by this thread's
        // own shared borrow.
        unsafe { self.payload_ref::<T>() }.map(f)
    }

    /// A pointer to the payload for the legacy `'static` accessors. Stable
    /// until the payload is dropped by a removal; the caller sequences that.
    pub fn payload_ptr<T: Any>(&self) -> Option<*const T> {
        if !self.is::<T>() {
            return None;
        }
        let _guard = (!self.borrowed_here()).then(|| self.read_lock());
        // SAFETY: reading the slot under the read lock or this thread's borrow.
        unsafe { self.payload_ref::<T>() }.map(|payload| payload as *const T)
    }

    /// Mutable counterpart of [`payload_ptr`](Self::payload_ptr), taken
    /// under the write lock (waiting for other threads' borrows).
    pub fn payload_ptr_mut<T: Any>(&self) -> Option<*mut T> {
        if !self.is::<T>() {
            return None;
        }
        let _guard = (!self.borrowed_here()).then(|| self.write_lock());
        // SAFETY: the write lock, or this thread's own borrow, keeps other
        // threads out while the pointer is formed.
        unsafe { self.map_payload_mut(|payload| payload as *mut T) }
    }

    fn take_payload(&self) -> Option<Box<dyn Any + Send + Sync>> {
        let _guard = self.write_lock();
        // SAFETY: the write lock excludes every other borrow.
        unsafe { (*self.payload.get()).take() }
    }

    /// Remove the payload of the cell registered as `id`: later borrows see
    /// nothing. Waits for other threads' borrows; on a thread that borrows
    /// this cell itself, parks the cell in `deferred` and drops the payload at
    /// the end of that thread's outermost borrow.
    pub fn remove(self: &Arc<Self>, id: i64, deferred: &'static DeferredCells) -> PayloadRemoval {
        if self.removed.swap(true, Ordering::AcqRel) {
            return PayloadRemoval::Gone;
        }
        if self.borrowed_here() {
            let _ = self.deferred_in.set(deferred);
            deferred.push(id, Arc::clone(self));
            self.deferred_by.store(thread_token(), Ordering::Release);
            return PayloadRemoval::Deferred;
        }
        match self.take_payload() {
            Some(payload) => PayloadRemoval::Taken(payload),
            None => PayloadRemoval::Gone,
        }
    }

    /// Read the current mutator's property bag bits.
    pub fn props(&self) -> Option<u64> {
        self.lock_props().get()
    }

    /// Replace this mutator's bag bits.
    pub fn set_props(&self, bits: u64) -> bool {
        self.lock_props().set(bits)
    }

    /// Visit this mutator's nonempty bag slot (GC tracing and rewriting).
    pub fn with_props_slot<R>(&self, f: impl FnOnce(&mut u64) -> R) -> Option<R> {
        self.lock_props().slot().map(f)
    }

    /// Clear the bags whose allocations belong to the retiring mutator.
    pub fn clear_props_if(&self, freed: impl FnMut(usize) -> bool) {
        self.lock_props().clear_if(freed);
    }

    fn lock_props(&self) -> std::sync::MutexGuard<'_, NativePropertyBag> {
        self.props
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each mutator owns its own bag on a shared native owner: a second
    /// thread can publish a property bag without disturbing the first, and
    /// neither sees or scans the other's heap references.
    #[test]
    fn each_mutator_publishes_its_own_bag() {
        let mut bag = NativePropertyBag::default();
        assert_eq!(bag.get(), Some(0));
        assert!(bag.set(0x1000));
        assert_eq!(bag.get(), Some(0x1000));
        let bag = std::sync::Mutex::new(bag);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut bag = bag.lock().unwrap();
                assert_eq!(bag.get(), Some(0), "another mutator starts without a bag");
                assert!(bag.slot().is_none(), "nor may it scan the first one's");
                assert!(bag.set(0x2000), "another mutator may publish its own bag");
                assert_eq!(bag.get(), Some(0x2000));
                assert_eq!(bag.slot().map(|slot| *slot), Some(0x2000));
            });
        });
        let mut bag = bag.into_inner().unwrap();
        assert_eq!(bag.get(), Some(0x1000));
        assert_eq!(bag.slot().map(|slot| *slot), Some(0x1000));
        // The second mutator's arena retires: only its bag goes.
        bag.clear_if(|address| address == 0x2000);
        assert_eq!(bag.bags.len(), 1);
        assert!(bag.set(0));
        assert!(bag.bags.is_empty());
    }
}
