//! Runtime handle scopes on wasm32, which cannot scan its stack: every handle
//! is a slot of the thread's handle stack.

use super::super::held_list::HeldList;
use super::*;

/// Scoped owner for transient runtime handles.
///
/// Handles are mutable GC roots for values that live only in a runtime
/// helper's local variables while that helper may allocate. Dropping the
/// scope removes every handle created from it. A throw that abandons the
/// scope's frame skips the drop; the catching landing pad truncates the stack
/// to the height its frame read when it entered its handler scope
/// (`js_eh_handle_height`, `crate::exception`). Handles carry no frame mark:
/// a push is a slot write and a length bump.
pub struct RuntimeHandleScope {
    pub(super) base: usize,
    pub(super) stack: StackRef,
}

impl RuntimeHandleScope {
    /// Borrow the binding's existing dispatch scope without owning its exit.
    /// # Safety
    /// base names a live FFI scope on this thread; the view cannot outlive it.
    pub(crate) unsafe fn borrow_ffi(base: usize) -> std::mem::ManuallyDrop<Self> {
        let stack = runtime_handle_stack();
        assert!(base <= stack.len());
        std::mem::ManuallyDrop::new(Self { base, stack })
    }

    /// View an existing FFI root instead of pushing the same value twice.
    /// # Safety
    /// index belongs to the live borrowed FFI scope and holds a NaN-box slot.
    pub(crate) unsafe fn ffi_nanbox_handle(&self, index: usize) -> RuntimeHandle<'_> {
        assert!(
            index >= self.base
                && matches!(self.stack.get(index), Some(RuntimeHandleSlot::Nanbox(_)))
        );
        RuntimeHandle {
            index,
            stack: self.stack,
            _scope: PhantomData,
        }
    }
    #[inline]
    pub fn new() -> Self {
        let stack = runtime_handle_stack();
        Self {
            base: stack.len(),
            stack,
        }
    }

    #[inline(always)]
    pub(super) fn push<'scope>(&'scope self, slot: RuntimeHandleSlot) -> RuntimeHandle<'scope> {
        let index = self.stack.push(slot);
        RuntimeHandle {
            index,
            stack: self.stack,
            _scope: PhantomData,
        }
    }

    /// Root the `new.target` value a call displaces (`previous`, read
    /// before the caller published its own target). Read it back with
    /// `get_nanbox_f64` to restore the cell after the call returns; if the
    /// call throws instead, the landing pad that truncates past this handle
    /// puts it back (`runtime_handle_stack_restore_to`).
    #[inline]
    pub(crate) fn root_new_target_save(&self, previous: f64) -> RuntimeHandle<'_> {
        self.push(RuntimeHandleSlot::NewTargetSave(previous.to_bits()))
    }

    #[inline]
    pub fn root_nanbox_f64<'scope>(&'scope self, value: f64) -> RuntimeHandle<'scope> {
        self.push(RuntimeHandleSlot::Nanbox(value.to_bits()))
    }

    // Argument-vector save/restore is one shared operation. Its allocation
    // and handle-publishing loop must not expand in each protocol caller.
    #[inline(never)]
    pub fn root_nanbox_f64_slice<'scope>(
        &'scope self,
        values: &[f64],
    ) -> Vec<RuntimeHandle<'scope>> {
        values
            .iter()
            .map(|value| self.root_nanbox_f64(*value))
            .collect()
    }

    /// Root a stable native argument cell through the existing runtime-handle
    /// scanner, which rewrites the original buffer during moving collection.
    ///
    /// # Safety
    /// The cell must remain allocated until this scope is dropped or restored
    /// by a landing pad. Do not read a copied pointer across a call.
    pub(crate) unsafe fn root_nanbox_cell(
        &self,
        cell: &std::cell::UnsafeCell<f64>,
    ) -> RuntimeHandle<'_> {
        self.push(RuntimeHandleSlot::NanboxCell(cell.get() as usize))
    }

    #[inline]
    pub fn root_nanbox_u64<'scope>(&'scope self, bits: u64) -> RuntimeHandle<'scope> {
        self.push(RuntimeHandleSlot::Nanbox(bits))
    }

    /// Root every word immediately, then read its current value when the
    /// iterator is consumed. Stable stack indices survive handle-stack growth
    /// and moving collection without allocating temporary handle/value vectors.
    pub fn root_nanbox_u64_slice_iter<'scope>(
        &'scope self,
        values: &[u64],
    ) -> impl ExactSizeIterator<Item = u64> + 'scope + use<'scope> {
        let start = self.stack.len();
        for &bits in values {
            self.root_nanbox_u64(bits);
        }
        (start..start + values.len()).map(move |index| {
            RuntimeHandle {
                index,
                stack: self.stack,
                _scope: PhantomData,
            }
            .get_nanbox_u64()
        })
    }

    #[inline(never)]
    pub fn refreshed_nanbox_f64_slice(handles: &[RuntimeHandle<'_>]) -> Vec<f64> {
        handles.iter().map(RuntimeHandle::get_nanbox_f64).collect()
    }

    #[inline(always)]
    pub fn root_raw_mut_ptr<'scope, T>(&'scope self, ptr: *mut T) -> RuntimeHandle<'scope> {
        self.push(RuntimeHandleSlot::RawPointer(ptr as usize))
    }

    #[inline]
    pub fn root_raw_const_ptr<'scope, T>(&'scope self, ptr: *const T) -> RuntimeHandle<'scope> {
        self.push(RuntimeHandleSlot::RawPointer(ptr as usize))
    }

    pub fn root_string_ptr<'scope>(
        &'scope self,
        ptr: *const crate::StringHeader,
    ) -> RuntimeHandle<'scope> {
        self.push(RuntimeHandleSlot::RawString(ptr as usize))
    }

    pub fn root_bigint_ptr<'scope, T>(&'scope self, ptr: *const T) -> RuntimeHandle<'scope> {
        self.push(RuntimeHandleSlot::RawBigInt(ptr as usize))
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
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for RuntimeHandleScope {
    #[inline]
    fn drop(&mut self) {
        self.stack.truncate(self.base);
    }
}

#[derive(Clone, Copy)]
pub struct RuntimeHandle<'scope> {
    pub(super) index: usize,
    pub(super) stack: StackRef,
    pub(super) _scope: PhantomData<&'scope RuntimeHandleScope>,
}

/// The two failure paths every handle accessor carries. Out of line and
/// `#[cold]` so the accessors stay small enough for the inliner: a formatted
/// `expect`/`panic!` expanded inline is most of each accessor's estimated
/// size, and it was enough to keep `get_nanbox_u64` / `root_nanbox_f64` out of
/// line in the release build — they showed up as 4.3 % and 3.0 % of a
/// promise-heavy program's leaf samples purely as call frames.
// Encode the three raw tags in the discriminant, rather than storing a
// separate u64 tag alongside every payload (24 -> 16 bytes on 64-bit hosts).
const _: () = assert!(std::mem::size_of::<RuntimeHandleSlot>() == 16);

impl<'scope> RuntimeHandle<'scope> {
    #[inline(always)]
    pub(super) fn with_slot<R>(&self, f: impl FnOnce(RuntimeHandleSlot) -> R) -> R {
        let slot = match self.stack.get(self.index) {
            Some(slot) => slot,
            None => handle_used_after_scope(),
        };
        f(slot)
    }

    #[inline]
    pub(super) fn with_slot_mut<R>(&self, f: impl FnOnce(&mut RuntimeHandleSlot) -> R) -> R {
        let mut slot = self.with_slot(|slot| slot);
        let result = f(&mut slot);
        self.stack.set(self.index, slot);
        result
    }

    /// Pass the handle's current mutable pointer to `f` without exposing a
    /// bare handle read at the call site.
    ///
    /// This is the argument-position companion to [`Self::across_mut`]. Use it
    /// when a rooted pointer must be handed directly to a non-allocating
    /// operation or to a runtime entry point that establishes its own root
    /// before it can allocate. The callback must not retain the pointer: this
    /// method scopes the raw value, but it cannot keep that value current if a
    /// collection moves the allocation while `f` is running. Use
    /// [`Self::across_mut`] when the caller needs a post-collection address.
    #[inline(always)]
    pub fn with_mut_ptr<T, R>(&self, f: impl FnOnce(*mut T) -> R) -> R {
        f(self.get_raw_mut_ptr::<T>())
    }

    /// `with_mut_ptr` for a `*const` argument. See its safety contract.
    #[inline]
    pub fn with_const_ptr<T, R>(&self, f: impl FnOnce(*const T) -> R) -> R {
        f(self.get_raw_const_ptr::<T>())
    }

    /// Re-read a rooted string's current payload and pass it to a
    /// non-allocating callback.
    ///
    /// Call this again after every operation that may allocate or poll the
    /// collector. A copying collection refreshes this handle's slot, and this
    /// method derives the slice from that refreshed address on every call. Do
    /// not retain the slice or allocate inside `f`; use
    /// [`crate::string::OwnedStringBytes::copy_from_header`] when the bytes must
    /// cross a collection point. `string_copy_range` and the byte-range loop in
    /// `string/split.rs` are the reference patterns: keep offsets, perform the
    /// allocating operation, then re-read the rooted source before touching
    /// its payload.
    ///
    /// # Safety
    ///
    /// This handle must have been created by
    /// [`RuntimeHandleScope::root_string_ptr`] from a live, initialized,
    /// non-null [`crate::StringHeader`]. `f` must not invoke an operation that
    /// can move or free the string while its payload slice is borrowed.
    #[inline]
    pub unsafe fn with_string_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        let ptr = self.with_slot(|slot| match slot {
            RuntimeHandleSlot::RawString(addr) => addr as *const crate::StringHeader,
            _ => handle_kind_mismatch("rooted string pointer"),
        });
        let bytes = unsafe {
            std::slice::from_raw_parts(crate::string::string_data(ptr), (*ptr).byte_len as usize)
        };
        f(bytes)
    }

    /// Run `f` — which may allocate, and therefore may MOVE the object this
    /// handle roots — and return its result together with the object's
    /// **post-collection** address.
    ///
    /// # Why this exists
    ///
    /// `docs/src/internals/gc-rooting-invariant.md` states the rule, and the
    /// second half is the half that keeps getting dropped:
    ///
    /// > A value read out of a root and held in a register across a call is not
    /// > rooted. It is a copy, and the collector cannot see copies.
    ///
    /// A `RuntimeHandleScope` gives an object *liveness*: the collector marks it
    /// and rewrites the slot. It does nothing about a raw pointer already read
    /// out of that slot. Every bug in the #7341 quarantine sweep that was fixed
    /// by rooting had rooting **already** — what was missing was ordering the
    /// re-read relative to the collection point:
    ///
    /// ```ignore
    /// let obj = obj_h.get_raw_mut_ptr::<ObjectHeader>();
    /// let found = class_instance_has_method(class_id, "size");  // ALLOCATES
    /// crate::object::object_live_slot_count(obj)                                        // from-space
    /// ```
    ///
    /// The defect is not a missing root. It is that `obj` is still *nameable*
    /// after the call. This combinator removes that: the pre-call address is
    /// never bound, so there is nothing stale to reach for.
    ///
    /// ```ignore
    /// let (found, obj) = obj_h.across_mut::<ObjectHeader, _>(
    ///     || class_instance_has_method(class_id, "size"),
    /// );
    /// crate::object::object_live_slot_count(obj)                                        // post-collection
    /// ```
    ///
    /// # What it does NOT do
    ///
    /// It is not a proof. It cannot stop you reading the pointer *before* the
    /// call and holding that copy yourself — Rust has no effect system to mark
    /// "this call may allocate", so no signature can reject that. What it does
    /// is make the correct shape shorter than the incorrect one and give the
    /// ratchet in `scripts/raw_handle_debt.py` something to count down.
    #[inline]
    pub fn across_mut<T, R>(&self, f: impl FnOnce() -> R) -> (R, *mut T) {
        let result = f();
        (result, self.get_raw_mut_ptr::<T>())
    }

    /// `across_mut` for a `*const` receiver. See its docs.
    #[inline]
    pub fn across_const<T, R>(&self, f: impl FnOnce() -> R) -> (R, *const T) {
        let result = f();
        (result, self.get_raw_const_ptr::<T>())
    }

    /// `across_mut` for a NaN-boxed value.
    #[inline]
    pub fn across_nanbox<R>(&self, f: impl FnOnce() -> R) -> (R, f64) {
        let result = f();
        (result, self.get_nanbox_f64())
    }

    #[inline]
    pub fn get_nanbox_f64(&self) -> f64 {
        f64::from_bits(self.get_nanbox_u64())
    }

    /// Read a handle consumed by an owned iterator or optional-root mapping.
    /// The enclosing scope continues to own the root slot.
    #[inline]
    pub(crate) fn into_nanbox_f64(self) -> f64 {
        self.get_nanbox_f64()
    }

    #[inline]
    pub fn get_nanbox_u64(&self) -> u64 {
        self.with_slot(|slot| match slot {
            RuntimeHandleSlot::Nanbox(bits) | RuntimeHandleSlot::NewTargetSave(bits) => bits,
            RuntimeHandleSlot::NanboxCell(address) => unsafe { (address as *const u64).read() },
            _ => handle_kind_mismatch("NaN-boxed value"),
        })
    }

    pub fn set_nanbox_f64(&self, value: f64) {
        self.set_nanbox_u64(value.to_bits());
    }

    #[inline]
    pub fn set_nanbox_u64(&self, bits: u64) {
        self.with_slot_mut(|slot| match slot {
            RuntimeHandleSlot::Nanbox(current) => *current = bits,
            RuntimeHandleSlot::NanboxCell(address) => unsafe { (*address as *mut u64).write(bits) },
            _ => handle_kind_mismatch("NaN-boxed value"),
        });
    }

    #[inline(always)]
    pub fn get_raw_mut_ptr<T>(&self) -> *mut T {
        self.with_slot(|slot| match slot {
            RuntimeHandleSlot::RawPointer(addr)
            | RuntimeHandleSlot::RawString(addr)
            | RuntimeHandleSlot::RawBigInt(addr) => addr as *mut T,
            _ => handle_kind_mismatch("raw pointer"),
        })
    }

    pub fn set_raw_mut_ptr<T>(&self, ptr: *mut T) {
        self.set_raw_const_ptr(ptr.cast_const());
    }

    #[inline]
    pub fn get_raw_const_ptr<T>(&self) -> *const T {
        self.with_slot(|slot| match slot {
            RuntimeHandleSlot::RawPointer(addr)
            | RuntimeHandleSlot::RawString(addr)
            | RuntimeHandleSlot::RawBigInt(addr) => addr as *const T,
            _ => handle_kind_mismatch("raw pointer"),
        })
    }

    pub fn set_raw_const_ptr<T>(&self, ptr: *const T) {
        self.with_slot_mut(|slot| match slot {
            RuntimeHandleSlot::RawPointer(addr)
            | RuntimeHandleSlot::RawString(addr)
            | RuntimeHandleSlot::RawBigInt(addr) => *addr = ptr as usize,
            _ => handle_kind_mismatch("raw pointer"),
        });
    }
}

/// Visit a copy, then commit a relocation to its indexed slot. No reference
/// into the growable buffer crosses a visitor call; the legacy Copy visitor
/// may invoke arbitrary callbacks. Non-rewriting visits must not overwrite a
/// value changed by such a callback.

/// What `root_nanbox_f64_slice` answers.
pub type RootedSlice<'scope> = Vec<RuntimeHandle<'scope>>;
/// What `root_new_target_save` answers.
pub type NewTargetSave<'scope> = RuntimeHandle<'scope>;

impl RuntimeHandle<'_> {
    /// A second handle to the same slot.
    #[inline(always)]
    pub fn dup(&self) -> Self {
        *self
    }
}

impl<'scope> RuntimeHandle<'scope> {
    /// This handle, after a copy of it went onto `keep` (the native build
    /// names heap-held handles there; here the copy is the same slot).
    #[inline(always)]
    pub fn held(self, keep: &mut RootedSlice<'scope>) -> Self {
        keep.push(self);
        self
    }
}

/// What `hold_buffer` and `root_cells` answer. The cells of `root_cells` are
/// handles of the scope, which owns those roots.
#[must_use = "the buffer is named until this guard is dropped"]
pub struct HeldBuffer<'scope> {
    _lent: Option<HeldList>,
    _scope: PhantomData<&'scope RuntimeHandleScope>,
}

impl RuntimeHandleScope {
    /// Name a buffer of values for the life of the guard, if it is not on the
    /// linear-memory stack, which the scan reads. A value stored into it later
    /// is rooted too.
    ///
    /// # Safety
    /// `first` is null or names `len` initialized words that stay allocated
    /// until the guard is dropped.
    #[inline]
    pub(crate) unsafe fn hold_buffer(&self, first: *const f64, len: usize) -> HeldBuffer<'_> {
        let scanned = first.is_null() || crate::pheap::scan::on_this_stack(first as usize);
        HeldBuffer {
            // SAFETY: as this function's.
            _lent: (len != 0 && !scanned).then(|| unsafe { HeldList::over(first.cast(), len) }),
            _scope: PhantomData,
        }
    }

    /// Root every cell in place until the scope ends.
    ///
    /// # Safety
    /// The cells are initialized and outlive the scope.
    pub(crate) unsafe fn root_cells<'scope>(
        &'scope self,
        cells: &'scope [std::cell::UnsafeCell<f64>],
    ) -> HeldBuffer<'scope> {
        for cell in cells {
            unsafe { self.root_nanbox_cell(cell) };
        }
        HeldBuffer {
            _lent: None,
            _scope: PhantomData,
        }
    }
}

/// One value rooted until this is dropped. A list, not a scope: it leaves the
/// function that made it, whose own scope would take a handle with it.
#[must_use = "the value is rooted until this is dropped"]
pub struct PinnedValue(#[allow(dead_code)] HeldList);

impl PinnedValue {
    pub fn new(value: f64) -> Self {
        let mut held = HeldList::with_capacity(1);
        held.push(value.to_bits());
        Self(held)
    }
}

/// [`PinnedValue`] for a run-time count of values.
#[must_use = "the values are rooted until this is dropped"]
pub struct PinnedValues(#[allow(dead_code)] HeldList);

impl PinnedValues {
    pub fn new(values: impl IntoIterator<Item = f64>) -> Self {
        let mut held = HeldList::new();
        for value in values {
            held.push(value.to_bits());
        }
        Self(held)
    }
}
