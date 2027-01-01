//! Runtime handles on targets whose collector scans the thread stack.
//!
//! Objects never move, and the collector scans the whole thread stack and the
//! callee-saved registers conservatively, the runtime's own Rust frames
//! included. A value in a local is therefore already a root: the scope is a
//! zero-sized type, rooting is the identity, and a handle is the value itself.
//!
//! What the scan does not reach is memory on the Rust heap. The forms that
//! hold a run-time count of values ([`RootedSlice`], the iterator of
//! `root_nanbox_u64_slice_iter`) keep their buffer named on the thread's
//! handle stack (`RuntimeHandleSlot::HandleVec`), which the runtime-handle
//! root scanner visits; `StackRoots` and `NewTargetSave`
//! store on that stack directly. A buffer of values that a caller handed over
//! may be on the Rust heap: [`RuntimeHandleScope::hold_buffer`] names it there.
//!
//! A handle roots its value until it is dropped, read again or not: a caller
//! may go on with memory that only the value owns (a byte store, a native
//! payload), or with a weak reference to it. The drop of a handle is therefore
//! a use of its word. It is no instruction, but the compiler keeps the word in
//! a register or a stack slot up to there.
//!
//! A handle owns its word: a copy made with [`RuntimeHandle::dup`] does not
//! see a later `set_*` on the original. Handles are neither `Copy` nor
//! `Clone`, so every second handle to one value is a visible `dup`.

use super::*;
use std::cell::Cell;

pub struct RuntimeHandleScope {
    _private: (),
}

#[inline(always)]
fn value_handle<'scope>(word: u64) -> RuntimeHandle<'scope> {
    #[cfg(any(test, feature = "gc-test-hooks", feature = "pheap-audit"))]
    live_words::add(word);
    RuntimeHandle {
        word: Cell::new(word),
        _scope: PhantomData,
    }
}

impl RuntimeHandleScope {
    /// Borrow the binding's existing dispatch scope without owning its exit.
    /// # Safety
    /// base names a live FFI scope on this thread; the view cannot outlive it.
    pub(crate) unsafe fn borrow_ffi(base: usize) -> std::mem::ManuallyDrop<Self> {
        assert!(base <= runtime_handle_stack().len());
        std::mem::ManuallyDrop::new(Self { _private: () })
    }

    /// The value of an existing handle-stack entry (an FFI root, a
    /// `StackRoots` entry). The handle is a copy: a `set_*` on it does not
    /// reach the entry.
    /// # Safety
    /// index names a live NaN-box entry of this thread's handle stack.
    pub(crate) unsafe fn ffi_nanbox_handle(&self, index: usize) -> RuntimeHandle<'_> {
        match runtime_handle_stack().get(index) {
            Some(RuntimeHandleSlot::Nanbox(bits)) => value_handle(bits),
            _ => handle_kind_mismatch("NaN-boxed value"),
        }
    }

    #[inline(always)]
    pub fn new() -> Self {
        Self { _private: () }
    }

    /// Save the `new.target` value a call displaces on the handle stack,
    /// where the landing pad that truncates past it finds it
    /// (`runtime_handle_stack_restore_to`). The save ends when the returned
    /// guard is dropped.
    #[inline]
    pub(crate) fn root_new_target_save(&self, previous: f64) -> NewTargetSave<'_> {
        let index =
            runtime_handle_stack().push(RuntimeHandleSlot::NewTargetSave(previous.to_bits()));
        NewTargetSave {
            index,
            previous: previous.to_bits(),
            _scope: PhantomData,
        }
    }

    #[inline(always)]
    pub fn root_nanbox_f64<'scope>(&'scope self, value: f64) -> RuntimeHandle<'scope> {
        value_handle(value.to_bits())
    }

    #[inline(never)]
    pub fn root_nanbox_f64_slice<'scope>(&'scope self, values: &[f64]) -> RootedSlice<'scope> {
        RootedSlice::of_words(values.iter().map(|value| value.to_bits()))
    }

    /// A handle holding the cell's current value. The cell itself must be in
    /// memory the collector scans (the stack) or traces.
    ///
    /// # Safety
    /// The cell is initialized.
    #[inline(always)]
    pub(crate) unsafe fn root_nanbox_cell(
        &self,
        cell: &std::cell::UnsafeCell<f64>,
    ) -> RuntimeHandle<'_> {
        value_handle(unsafe { (*cell.get()).to_bits() })
    }

    /// Name a buffer of values for the life of the guard, if the collector
    /// does not scan the memory it lies in. The buffer of a compiled caller
    /// and a local array are on the thread stack: for them this is one compare.
    /// A `Vec` of the runtime is not. The collector reads the words when it
    /// runs, so a value stored into the buffer later is rooted too.
    ///
    /// # Safety
    /// `first` is null or names `len` initialized words that stay allocated
    /// until the guard is dropped.
    #[inline(always)]
    pub(crate) unsafe fn hold_buffer(&self, first: *const f64, len: usize) -> HeldBuffer<'_> {
        #[cfg(test)]
        let scanned = !crate::pheap::scan::test_visits_handles();
        // A test crate decides at the collection, not here (`gc::testing::rooted_only`).
        #[cfg(not(test))]
        let scanned = cfg!(not(feature = "gc-test-hooks"));
        if len == 0 || (scanned && crate::pheap::scan::on_this_stack(first as usize)) {
            return HeldBuffer {
                address: 0,
                len: 0,
                index: 0,
                _scope: PhantomData,
            };
        }
        self.hold_heap_buffer(first as usize, len)
    }

    #[inline(never)]
    fn hold_heap_buffer(&self, address: usize, len: usize) -> HeldBuffer<'_> {
        let len = u32::try_from(len).expect("a buffer of values holds under 2^32 words");
        if address == 0 {
            return HeldBuffer {
                address,
                len,
                index: 0,
                _scope: PhantomData,
            };
        }
        let index = runtime_handle_stack().push(RuntimeHandleSlot::HandleCells(address, len));
        HeldBuffer {
            address,
            len,
            index,
            _scope: PhantomData,
        }
    }

    /// [`Self::hold_buffer`] of the runtime's own argument cells.
    ///
    /// # Safety
    /// The cells are initialized.
    #[inline(always)]
    pub(crate) unsafe fn root_cells<'scope>(
        &'scope self,
        cells: &'scope [std::cell::UnsafeCell<f64>],
    ) -> HeldBuffer<'scope> {
        unsafe { self.hold_buffer(cells.as_ptr().cast(), cells.len()) }
    }

    #[inline(always)]
    pub fn root_nanbox_u64<'scope>(&'scope self, bits: u64) -> RuntimeHandle<'scope> {
        value_handle(bits)
    }

    /// Root every word immediately, then read its current value when the
    /// iterator is consumed.
    pub fn root_nanbox_u64_slice_iter<'scope>(
        &'scope self,
        values: &[u64],
    ) -> impl ExactSizeIterator<Item = u64> + 'scope + use<'scope> {
        let rooted: RootedSlice<'scope> = RootedSlice::of_words(values.iter().copied());
        (0..rooted.len()).map(move |index| rooted[index].get_nanbox_u64())
    }

    #[inline(never)]
    pub fn refreshed_nanbox_f64_slice(handles: &[RuntimeHandle<'_>]) -> Vec<f64> {
        handles.iter().map(RuntimeHandle::get_nanbox_f64).collect()
    }

    #[inline(always)]
    pub fn root_raw_mut_ptr<'scope, T>(&'scope self, ptr: *mut T) -> RuntimeHandle<'scope> {
        value_handle(ptr as usize as u64)
    }

    #[inline(always)]
    pub fn root_raw_const_ptr<'scope, T>(&'scope self, ptr: *const T) -> RuntimeHandle<'scope> {
        value_handle(ptr as usize as u64)
    }

    #[inline(always)]
    pub fn root_string_ptr<'scope>(
        &'scope self,
        ptr: *const crate::StringHeader,
    ) -> RuntimeHandle<'scope> {
        value_handle(ptr as usize as u64)
    }

    #[inline(always)]
    pub fn root_bigint_ptr<'scope, T>(&'scope self, ptr: *const T) -> RuntimeHandle<'scope> {
        value_handle(ptr as usize as u64)
    }

    #[cfg(test)]
    pub(crate) fn active_len_for_tests() -> usize {
        runtime_handle_stack().len()
    }

    #[cfg(test)]
    pub(crate) fn capacity_for_tests() -> usize {
        runtime_handle_stack().capacity()
    }
}

impl Default for RuntimeHandleScope {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

/// A displaced `new.target` value, saved on the handle stack until this guard
/// is dropped.
pub struct NewTargetSave<'scope> {
    index: usize,
    previous: u64,
    _scope: PhantomData<&'scope RuntimeHandleScope>,
}

impl NewTargetSave<'_> {
    #[inline]
    pub fn get_nanbox_f64(&self) -> f64 {
        f64::from_bits(self.previous)
    }
}

impl Drop for NewTargetSave<'_> {
    #[inline]
    fn drop(&mut self) {
        let stack = runtime_handle_stack();
        if stack.len() > self.index {
            stack.truncate(self.index);
        }
    }
}

/// Names a buffer of values on the handle stack until it is dropped
/// ([`RuntimeHandleScope::hold_buffer`]).
#[must_use = "the buffer is named until this guard is dropped"]
pub struct HeldBuffer<'scope> {
    /// 0: nothing is named.
    address: usize,
    len: u32,
    index: usize,
    _scope: PhantomData<&'scope RuntimeHandleScope>,
}

impl Drop for HeldBuffer<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        if self.address != 0 {
            retire(
                self.index,
                RuntimeHandleSlot::HandleCells(self.address, self.len),
            );
        }
    }
}

/// One value rooted until this is dropped, for a function that roots it on its
/// caller's behalf. It must stay in a local.
#[must_use = "the value is rooted until this is dropped"]
pub struct PinnedValue(#[allow(dead_code)] RuntimeHandle<'static>);

impl PinnedValue {
    #[inline(always)]
    pub fn new(value: f64) -> Self {
        Self(value_handle(value.to_bits()))
    }
}

/// [`PinnedValue`] for a run-time count of values. It must stay in a local.
#[must_use = "the values are rooted until this is dropped"]
pub struct PinnedValues {
    #[allow(dead_code)]
    first: [RuntimeHandle<'static>; 4],
    #[allow(dead_code)]
    rest: Option<RootedSlice<'static>>,
}

impl PinnedValues {
    pub fn new(values: impl IntoIterator<Item = f64>) -> Self {
        let mut values = values.into_iter().map(f64::to_bits);
        let first = std::array::from_fn(|_| value_handle(values.next().unwrap_or(0)));
        let rest = values.next().map(|fifth| {
            let mut rest = RootedSlice::new();
            rest.push(value_handle(fifth));
            for word in values {
                rest.push(value_handle(word));
            }
            rest
        });
        Self { first, rest }
    }
}

/// End the entry `slot` at `index`. A landing pad may already have truncated
/// it (and a later push may have reused its index): retire the entry only
/// while it still names the owner's buffer, then pop what is vacant on top.
#[inline(never)]
fn retire(index: usize, slot: RuntimeHandleSlot) {
    let stack = runtime_handle_stack();
    if stack.get(index) == Some(slot) {
        stack.set(index, RuntimeHandleSlot::Vacant);
    }
    while let Some(top) = stack.len().checked_sub(1) {
        if stack.get(top) != Some(RuntimeHandleSlot::Vacant) {
            break;
        }
        stack.truncate(top);
    }
}

/// A run-time count of rooted values. The handles live in one buffer on the
/// Rust heap; a `HandleVec` entry of the handle stack names the buffer's
/// owner, and the runtime-handle scanner visits every word of it. Dereferences
/// to the handles. A list of a call without arguments stays empty: it has
/// neither a buffer nor an entry.
#[must_use = "the values are rooted until the slice is dropped"]
pub struct RootedSlice<'scope> {
    cells: Option<Box<Vec<RuntimeHandle<'scope>>>>,
    index: usize,
}

impl<'scope> RootedSlice<'scope> {
    fn publish(cells: Vec<RuntimeHandle<'scope>>) -> Self {
        let cells = Box::new(cells);
        let address = &raw const *cells as usize;
        let index = runtime_handle_stack().push(RuntimeHandleSlot::HandleVec(address));
        let cells = Some(cells);
        Self { cells, index }
    }

    #[inline(always)]
    const fn unpublished() -> Self {
        Self {
            cells: None,
            index: 0,
        }
    }

    pub(super) fn of_words(words: impl ExactSizeIterator<Item = u64>) -> Self {
        if words.len() == 0 {
            return Self::unpublished();
        }
        Self::publish(words.map(value_handle).collect())
    }

    pub fn new() -> Self {
        Self::publish(Vec::new())
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self::publish(Vec::with_capacity(capacity))
    }

    #[inline]
    fn cells_mut(&mut self) -> &mut Vec<RuntimeHandle<'scope>> {
        if self.cells.is_none() {
            *self = Self::new();
        }
        self.cells.as_mut().expect("the slice was just published")
    }

    #[inline]
    pub fn push(&mut self, handle: RuntimeHandle<'scope>) {
        self.cells_mut().push(handle);
    }

    #[inline]
    pub fn pop(&mut self) -> Option<RuntimeHandle<'scope>> {
        self.cells_mut().pop()
    }

    #[inline]
    pub fn clear(&mut self) {
        self.cells_mut().clear();
    }

    #[inline]
    pub fn remove(&mut self, index: usize) -> RuntimeHandle<'scope> {
        self.cells_mut().remove(index)
    }

    #[inline]
    pub fn truncate(&mut self, len: usize) {
        self.cells_mut().truncate(len);
    }
}

impl Default for RootedSlice<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'scope> FromIterator<RuntimeHandle<'scope>> for RootedSlice<'scope> {
    fn from_iter<I: IntoIterator<Item = RuntimeHandle<'scope>>>(iter: I) -> Self {
        let iter = iter.into_iter();
        if iter.size_hint().1 == Some(0) {
            return Self::unpublished();
        }
        // The iterator may allocate between two items: the buffer is
        // published first and filled in place.
        let mut rooted = Self::new();
        for handle in iter {
            rooted.push(handle);
        }
        rooted
    }
}

impl<'scope> std::ops::Deref for RootedSlice<'scope> {
    type Target = [RuntimeHandle<'scope>];

    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        self.cells.as_deref().map_or(&[], Vec::as_slice)
    }
}

impl<'a, 'scope> IntoIterator for &'a RootedSlice<'scope> {
    type Item = &'a RuntimeHandle<'scope>;
    type IntoIter = std::slice::Iter<'a, RuntimeHandle<'scope>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Drop for RootedSlice<'_> {
    #[inline]
    fn drop(&mut self) {
        if let Some(cells) = &self.cells {
            let address = &raw const **cells as usize;
            retire(self.index, RuntimeHandleSlot::HandleVec(address));
        }
    }
}

/// The scanner's visit of one `HandleVec` entry.
pub(super) fn visit_rooted_cells(address: usize, visitor: &mut RuntimeRootVisitor<'_>) {
    // SAFETY: the entry is retired before its buffer's owner is freed.
    let cells = unsafe { &*(address as *const Vec<RuntimeHandle<'static>>) };
    for cell in cells.iter() {
        #[cfg(feature = "pheap-audit")]
        crate::pheap::audit::held::slot(cell.word.as_ptr() as usize, cell.word.get());
        visitor.visit_held_word(cell.word.get());
    }
}

/// The scanner's visit of one `HandleCells` entry.
pub(super) fn visit_held_cells(address: usize, len: u32, visitor: &mut RuntimeRootVisitor<'_>) {
    for index in 0..len as usize {
        // SAFETY: the entry is retired before the buffer is freed.
        let word = unsafe { (address as *const u64).add(index).read() };
        #[cfg(feature = "pheap-audit")]
        crate::pheap::audit::held::slot(address + 8 * index, word);
        visitor.visit_held_word(word);
    }
}

#[repr(transparent)]
#[must_use = "a handle roots its value until it is dropped"]
pub struct RuntimeHandle<'scope> {
    pub(super) word: Cell<u64>,
    pub(super) _scope: PhantomData<&'scope RuntimeHandleScope>,
}

impl Drop for RuntimeHandle<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        #[cfg(any(test, feature = "gc-test-hooks", feature = "pheap-audit"))]
        live_words::remove(self.word.get());
        // SAFETY: no instruction; the operand only keeps the word live.
        unsafe {
            std::arch::asm!(
                "/* {0} */",
                in(reg) self.word.get(),
                options(nomem, nostack, preserves_flags)
            );
        }
    }
}

impl<'scope> RuntimeHandle<'scope> {
    /// The handle of one word, for an owner that names its own storage.
    #[inline(always)]
    pub(in crate::gc) fn of_word(word: u64) -> Self {
        value_handle(word)
    }

    #[inline(always)]
    fn store(&self, word: u64) {
        #[cfg(any(test, feature = "gc-test-hooks", feature = "pheap-audit"))]
        {
            live_words::remove(self.word.get());
            live_words::add(word);
        }
        self.word.set(word);
    }

    /// A second handle holding the same value. It does not follow a later
    /// `set_*` on this one.
    #[inline(always)]
    pub fn dup(&self) -> Self {
        value_handle(self.word.get())
    }

    /// This handle, after a copy of it went onto `keep`: for a handle that
    /// goes into a Rust-heap container, which the stack scan does not read.
    #[inline(always)]
    pub fn held(self, keep: &mut RootedSlice<'scope>) -> Self {
        keep.push(self.dup());
        self
    }

    #[inline(always)]
    pub fn with_mut_ptr<T, R>(&self, f: impl FnOnce(*mut T) -> R) -> R {
        f(self.get_raw_mut_ptr::<T>())
    }

    #[inline(always)]
    pub fn with_const_ptr<T, R>(&self, f: impl FnOnce(*const T) -> R) -> R {
        f(self.get_raw_const_ptr::<T>())
    }

    /// # Safety
    /// The handle holds a live string header.
    #[inline]
    pub unsafe fn with_string_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        let ptr = self.get_raw_const_ptr::<crate::StringHeader>();
        let bytes = unsafe {
            std::slice::from_raw_parts(crate::string::string_data(ptr), (*ptr).byte_len as usize)
        };
        f(bytes)
    }

    #[inline(always)]
    pub fn across_mut<T, R>(&self, f: impl FnOnce() -> R) -> (R, *mut T) {
        let result = f();
        (result, self.get_raw_mut_ptr::<T>())
    }

    #[inline(always)]
    pub fn across_const<T, R>(&self, f: impl FnOnce() -> R) -> (R, *const T) {
        let result = f();
        (result, self.get_raw_const_ptr::<T>())
    }

    #[inline(always)]
    pub fn across_nanbox<R>(&self, f: impl FnOnce() -> R) -> (R, f64) {
        let result = f();
        (result, self.get_nanbox_f64())
    }

    #[inline(always)]
    pub fn get_nanbox_f64(&self) -> f64 {
        f64::from_bits(self.word.get())
    }

    #[inline(always)]
    pub(crate) fn into_nanbox_f64(self) -> f64 {
        f64::from_bits(self.word.get())
    }

    #[inline(always)]
    pub fn get_nanbox_u64(&self) -> u64 {
        self.word.get()
    }

    #[inline(always)]
    pub fn set_nanbox_f64(&self, value: f64) {
        self.store(value.to_bits());
    }

    #[inline(always)]
    pub fn set_nanbox_u64(&self, bits: u64) {
        self.store(bits);
    }

    #[inline(always)]
    pub fn get_raw_mut_ptr<T>(&self) -> *mut T {
        self.word.get() as usize as *mut T
    }

    #[inline(always)]
    pub fn set_raw_mut_ptr<T>(&self, ptr: *mut T) {
        self.store(ptr as usize as u64);
    }

    #[inline(always)]
    pub fn get_raw_const_ptr<T>(&self) -> *const T {
        self.word.get() as usize as *const T
    }

    #[inline(always)]
    pub fn set_raw_const_ptr<T>(&self, ptr: *const T) {
        self.store(ptr as usize as u64);
    }
}

/// The words of this thread's live handles, for the unit tests whose
/// collections read no stack word (`pheap::scan::test_visits_handles`), here
/// and in the crates that test with `gc-test-hooks`.
///
/// Those tests assert that an object dies once nothing names it, which a scan
/// of the stack cannot promise: it also finds stale words. A handle is a stack
/// word, so for them the runtime-handle scanner visits this list instead: a
/// handle roots its value from its creation to its drop, wherever it lies. A
/// test that must show a handle is found where the program keeps it calls
/// `test_force_scan`.
#[cfg(any(test, feature = "gc-test-hooks", feature = "pheap-audit"))]
pub(super) mod live_words {
    #[cfg(any(test, feature = "gc-test-hooks"))]
    use super::RuntimeRootVisitor;
    use std::cell::RefCell;

    /// One entry per live handle; handles die mostly newest first.
    ///
    /// A plain static: a handle may be made before this thread's hot cache is
    /// published and must not publish it, and it may be dropped by a
    /// thread-local's destructor, so the list has none.
    #[thread_local]
    static WORDS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };

    pub(super) fn add(word: u64) {
        WORDS.borrow_mut().push(word);
    }

    pub(super) fn remove(word: u64) {
        let mut words = WORDS.borrow_mut();
        if let Some(at) = words.iter().rposition(|live| *live == word) {
            words.swap_remove(at);
        }
    }

    /// The words of the live handles, for `pheap::audit::held`.
    #[cfg(feature = "pheap-audit")]
    pub(in crate::gc::roots::runtime_handles) fn each(f: &mut dyn FnMut(u64)) -> usize {
        for index in 0..WORDS.borrow().len() {
            let word = WORDS.borrow()[index];
            f(word);
        }
        WORDS.borrow().as_ptr() as usize
    }

    #[cfg(any(test, feature = "gc-test-hooks"))]
    pub(in crate::gc::roots::runtime_handles) fn visit(visitor: &mut RuntimeRootVisitor<'_>) {
        if !crate::pheap::scan::test_visits_handles() || crate::pheap::scan::handles_dropped() {
            return;
        }
        let words = WORDS.borrow().clone();
        for word in words {
            visitor.visit_held_word(word);
        }
    }
}
