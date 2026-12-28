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
//! handle stack (`RuntimeHandleSlot::NanboxVec`), which the runtime-handle
//! root scanner visits; `StackRoots` and `NewTargetSave`
//! store on that stack directly.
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

/// A run-time count of rooted values. The handles live in one buffer on the
/// Rust heap; a `NanboxVec` entry of the handle stack names the buffer's
/// owner, and the runtime-handle scanner visits every word of it. Dereferences
/// to the handles.
pub struct RootedSlice<'scope> {
    cells: Box<Vec<RuntimeHandle<'scope>>>,
    index: usize,
}

impl<'scope> RootedSlice<'scope> {
    fn publish(cells: Vec<RuntimeHandle<'scope>>) -> Self {
        let cells = Box::new(cells);
        let address = &raw const *cells as usize;
        let index = runtime_handle_stack().push(RuntimeHandleSlot::NanboxVec(address));
        Self { cells, index }
    }

    pub(super) fn of_words(words: impl Iterator<Item = u64>) -> Self {
        Self::publish(words.map(value_handle).collect())
    }

    pub fn new() -> Self {
        Self::publish(Vec::new())
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self::publish(Vec::with_capacity(capacity))
    }

    #[inline]
    pub fn push(&mut self, handle: RuntimeHandle<'scope>) {
        self.cells.push(handle);
    }

    #[inline]
    pub fn pop(&mut self) -> Option<RuntimeHandle<'scope>> {
        self.cells.pop()
    }

    #[inline]
    pub fn clear(&mut self) {
        self.cells.clear();
    }

    #[inline]
    pub fn remove(&mut self, index: usize) -> RuntimeHandle<'scope> {
        self.cells.remove(index)
    }

    #[inline]
    pub fn truncate(&mut self, len: usize) {
        self.cells.truncate(len);
    }
}

impl Default for RootedSlice<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'scope> FromIterator<RuntimeHandle<'scope>> for RootedSlice<'scope> {
    fn from_iter<I: IntoIterator<Item = RuntimeHandle<'scope>>>(iter: I) -> Self {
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
        &self.cells
    }
}

impl<'a, 'scope> IntoIterator for &'a RootedSlice<'scope> {
    type Item = &'a RuntimeHandle<'scope>;
    type IntoIter = std::slice::Iter<'a, RuntimeHandle<'scope>>;

    fn into_iter(self) -> Self::IntoIter {
        self.cells.iter()
    }
}

impl Drop for RootedSlice<'_> {
    fn drop(&mut self) {
        // A landing pad may already have truncated this entry (and a later
        // push may have reused its index): retire the entry only while it
        // still names this buffer, then pop what is vacant on top.
        let stack = runtime_handle_stack();
        let address = &raw const *self.cells as usize;
        if stack.get(self.index) == Some(RuntimeHandleSlot::NanboxVec(address)) {
            stack.set(self.index, RuntimeHandleSlot::Vacant);
        }
        while let Some(top) = stack.len().checked_sub(1) {
            if stack.get(top) != Some(RuntimeHandleSlot::Vacant) {
                break;
            }
            stack.truncate(top);
        }
    }
}

/// The scanner's visit of one `NanboxVec` entry.
pub(super) fn visit_rooted_cells(address: usize, visitor: &mut RuntimeRootVisitor<'_>) {
    // SAFETY: the entry is retired before its buffer's owner is freed.
    let cells = unsafe { &*(address as *const Vec<RuntimeHandle<'static>>) };
    for cell in cells.iter() {
        // SAFETY: a `Cell<u64>` is one initialized word.
        visitor.visit_nanbox_u64_slot(unsafe { &mut *cell.word.as_ptr() });
    }
}

#[repr(transparent)]
pub struct RuntimeHandle<'scope> {
    pub(super) word: Cell<u64>,
    pub(super) _scope: PhantomData<&'scope RuntimeHandleScope>,
}

impl<'scope> RuntimeHandle<'scope> {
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
        self.word.set(value.to_bits());
    }

    #[inline(always)]
    pub fn set_nanbox_u64(&self, bits: u64) {
        self.word.set(bits);
    }

    #[inline(always)]
    pub fn get_raw_mut_ptr<T>(&self) -> *mut T {
        self.word.get() as usize as *mut T
    }

    #[inline(always)]
    pub fn set_raw_mut_ptr<T>(&self, ptr: *mut T) {
        self.word.set(ptr as usize as u64);
    }

    #[inline(always)]
    pub fn get_raw_const_ptr<T>(&self) -> *const T {
        self.word.get() as usize as *const T
    }

    #[inline(always)]
    pub fn set_raw_const_ptr<T>(&self, ptr: *const T) {
        self.word.set(ptr as usize as u64);
    }
}
