//! Byte access over the current Buffer and TypedArray layouts.
//!
//! A borrow must end before allocation, JS, or a safepoint. Pins are owned by
//! the creating thread; native work can use the address, but completion must
//! release the pin on that thread. No placement policy lives in this module.
use crate::value::JSValue;
use std::marker::PhantomData;
use std::ptr::NonNull;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotBytes {
    Foreign,
    Detached,
    Frozen,
    UnstableForeign,
}

/// An allocation-free, callback-free scope. The invariant lifetime prevents
/// a Rust borrow from escaping `no_gc`. Mutable access additionally requires
/// exclusive access to the byte span (including all aliased JS views).
pub struct NoGc<'s>(PhantomData<&'s mut &'s ()>);
#[cfg(any(debug_assertions, test))]
thread_local! { static NO_GC_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }

pub fn no_gc<R>(f: impl for<'s> FnOnce(&'s NoGc<'s>) -> R) -> R {
    #[cfg(any(debug_assertions, test))]
    struct Guard;
    #[cfg(any(debug_assertions, test))]
    impl Drop for Guard {
        fn drop(&mut self) {
            scope_leave();
        }
    }
    #[cfg(any(debug_assertions, test))]
    let _guard = {
        scope_enter();
        Guard
    };
    f(&NoGc(PhantomData))
}

pub(crate) fn scope_enter() {
    #[cfg(any(debug_assertions, test))]
    NO_GC_DEPTH.with(|n| n.set(n.get() + 1));
}
pub(crate) fn scope_leave() {
    #[cfg(any(debug_assertions, test))]
    NO_GC_DEPTH.with(|n| n.set(n.get() - 1));
}

#[cfg(test)]
pub(crate) fn sabotage(fault: &str) -> bool {
    std::env::var("PERRY_B1_SABOTAGE").ok().as_deref() == Some(fault)
}

#[cfg(test)]
thread_local! { static TEST_NATIVE_COPY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
#[cfg(test)]
pub(crate) struct NativeCopyTestGuard(bool);
#[cfg(test)]
pub(crate) fn native_copy_fixture() -> bool {
    TEST_NATIVE_COPY.with(|c| c.get())
}
#[cfg(test)]
impl NativeCopyTestGuard {
    pub(crate) fn new() -> Self {
        Self(TEST_NATIVE_COPY.with(|c| c.replace(true)))
    }
}
#[cfg(test)]
impl Drop for NativeCopyTestGuard {
    fn drop(&mut self) {
        TEST_NATIVE_COPY.with(|c| c.set(self.0));
    }
}

pub(crate) fn assert_allocation_allowed() {
    #[cfg(test)]
    if sabotage("no_gc_assert") {
        return;
    }
    #[cfg(any(debug_assertions, test))]
    NO_GC_DEPTH.with(|n| assert_eq!(n.get(), 0, "allocation inside bytes::no_gc"));
}

#[cfg(test)]
pub(crate) fn b4_sabotage(fault: &str) -> bool {
    std::env::var("PERRY_B4_SABOTAGE").ok().as_deref() == Some(fault)
}

// OS decommit advice may retain readable bytes (MADV_FREE_REUSABLE on macOS).
// Observe the release attempt itself in pin-lifetime tests, without relying on
// whether the kernel has reclaimed the pages yet. Absent from production.
#[cfg(test)]
thread_local! {
    pub(crate) static TEST_INLINE_DECOMMITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) struct Span {
    pub ptr: *mut u8,
    pub len: usize,
    pub owner: usize,
}

pub(crate) fn span(value: f64, writable: bool) -> Result<Span, NotBytes> {
    let value = JSValue::from_bits(value.to_bits());
    if !value.is_pointer() {
        return Err(NotBytes::Foreign);
    }
    let addr = value.as_pointer::<u8>() as usize;
    if super::header::byte_cell_type(addr).is_none() {
        return Err(NotBytes::Foreign);
    }
    admitted_span(addr, writable)
}

/// [`span`] of a cell the caller has admitted.
#[inline]
pub(crate) fn span_of_cell(
    cell: &crate::byte_cell_support::TypedArrayCell,
) -> Result<Span, NotBytes> {
    admitted_span(cell.addr(), false)
}

#[inline]
fn admitted_span(addr: usize, writable: bool) -> Result<Span, NotBytes> {
    let owner = unsafe { super::store::owner(addr) };
    #[cfg(test)]
    let skip_owner_check = b4_sabotage("owner_check");
    #[cfg(not(test))]
    let skip_owner_check = false;
    // The owner of an admitted cell is alive: its header is read as it is.
    let detached = unsafe { (*super::store::header(owner))._reserved & super::DETACHED != 0 };
    if !skip_owner_check && (detached || unsafe { super::store::out_of_bounds(addr) }) {
        return Err(NotBytes::Detached);
    }
    let len = unsafe { super::store::length(addr) * super::store::element_size(addr) };
    let ptr = unsafe { super::store::data(addr) };
    if writable {
        let h = unsafe { &*crate::gc::header_from_trusted_user_ptr(addr as *const u8) };
        if h._reserved & crate::gc::OBJ_FLAG_FROZEN != 0 {
            return Err(NotBytes::Frozen);
        }
    }
    #[cfg(test)]
    let ptr = if sabotage("view_window") && owner != addr && super::is_registered_buffer(owner) {
        unsafe { super::store::data(owner) }
    } else {
        ptr
    };
    Ok(Span {
        // Empty reserved owners still have a stable address for future growth.
        // Only a truly null external zero-length store needs a slice sentinel.
        ptr: if ptr.is_null() {
            NonNull::<u8>::dangling().as_ptr()
        } else {
            ptr
        },
        len,
        owner,
    })
}

pub fn bytes<'s>(value: f64, _: &'s NoGc<'s>) -> Result<&'s [u8], NotBytes> {
    let span = span(value, false)?;
    Ok(unsafe { std::slice::from_raw_parts(span.ptr, span.len) })
}

/// # Safety
/// No other reference or JS view may access these bytes during the borrow.
pub unsafe fn bytes_mut<'s>(value: f64, _: &'s NoGc<'s>) -> Result<&'s mut [u8], NotBytes> {
    let span = span(value, true)?;
    Ok(std::slice::from_raw_parts_mut(span.ptr, span.len))
}

// Bits 9..13 hold up to 31 nested byte pins. Bit 14 is detached state for
// byte-family cells (unused by NativeArena owners). Bit 15
// preserves a pre-existing permanent GC pin. Nested byte pins share the owner;
// overflow uses the owner bag; the header count never wraps.
const PIN_ONE: u16 = 1 << 9;
const PIN_MASK: u16 = 0x3e00;
const WAS_PINNED: u16 = 0x8000;

pub(crate) fn has_pins(owner: usize) -> bool {
    unsafe {
        (*crate::gc::header_from_trusted_user_ptr(owner as *const u8))._reserved & PIN_MASK != 0
    }
}

/// A rooted owner and stable byte address. Release on the creating thread.
///
/// Host heap (feature `external-gc`, a host collector installed): Perry adds
/// no root for a lease. The roots of a host heap are the statepoint stack
/// maps, the module globals, the registered scanners and the class-value
/// directory, nothing else. The host keeps the lease owner (the JS value
/// passed to `pin`) alive itself for the whole lease, for example with a
/// persistent handle taken before the pin and dropped after the release.
/// The owner's header pin count is not used on a host heap.
/// Engine-owned foreign spans without a retain protocol can only be borrowed.
/// The pointer may be used by native work while the owning thread runs JS;
/// native code is responsible for synchronising accesses to shared bytes.
pub struct Pinned {
    pub(crate) ptr: *mut u8,
    pub(crate) len: usize,
    owner: usize,
    thread: std::thread::ThreadId,
    _not_send: PhantomData<std::rc::Rc<()>>,
}
impl Pinned {
    pub fn as_ptr(&self) -> *const u8 {
        self.ptr
    }
    pub fn as_mut_ptr(&self) -> *mut u8 {
        self.ptr
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Leases the bytes of `value`. On a host heap the caller keeps `value`
/// alive until the `Pinned` is dropped (see [`Pinned`]).
pub fn pin(value: f64) -> Result<Pinned, NotBytes> {
    pin_access(value, true)
}

fn pin_access(value: f64, writable: bool) -> Result<Pinned, NotBytes> {
    let span = span(value, writable)?;
    // Process-global SAB blocks are permanently rooted and never freed. Their
    // headers are shared between agents and must remain read-only. Recording
    // per-thread pin counts there would introduce a cross-thread data race.
    let owner_header =
        unsafe { crate::gc::header_from_trusted_user_ptr(span.owner as *const u8).cast_mut() };
    let process_shared =
        unsafe { (*owner_header).obj_type == crate::gc::GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER }
            && crate::shared_sab::is_shared_block(span.owner);
    #[cfg(test)]
    let process_shared = process_shared && !sabotage("shared_pin_write");
    if process_shared {
        return Ok(Pinned {
            ptr: span.ptr,
            len: span.len,
            // Zero denotes the existing immortal process owner; no mutable
            // GC custody or detach deferral is needed for this placement.
            owner: 0,
            thread: std::thread::current().id(),
            _not_send: PhantomData,
        });
    }
    // Rooting a wrapper cannot retain memory that an external engine can
    // reallocate. Refuse that guarantee until its owner has a retain protocol.
    if super::is_foreign_backed_buffer(span.owner)
        && !super::header::has_owned_backing(span.owner)
        && !super::is_shared_array_buffer(span.owner)
    {
        return Err(NotBytes::UnstableForeign);
    }

    unsafe {
        let h = owner_header;
        if (*h)._reserved & PIN_MASK == PIN_MASK {
            #[cfg(test)]
            if b4_sabotage("pin_overflow") {
                return Err(NotBytes::UnstableForeign);
            }
            let overflow =
                super::store::bag_get(span.owner, super::store::PIN_OVERFLOW_KEY).unwrap_or(0.0);
            super::store::bag_set(
                span.owner,
                super::store::PIN_OVERFLOW_KEY,
                overflow + 1.0,
                true,
            );
            return Ok(Pinned {
                ptr: span.ptr,
                len: span.len,
                owner: span.owner,
                thread: std::thread::current().id(),
                _not_send: PhantomData,
            });
        }
        #[cfg(feature = "external-gc")]
        let standalone_pin = !crate::gc::host_active();
        #[cfg(not(feature = "external-gc"))]
        let standalone_pin = true;
        if !has_pins(span.owner) && standalone_pin {
            if (*h).gc_flags & crate::gc::GC_FLAG_PINNED != 0 {
                (*h)._reserved |= WAS_PINNED;
            }
            // All CURRENT byte owners are old-arena, malloc, or shared. B6
            // must externalize young inline owners before enabling young births.
            #[cfg(test)]
            if !sabotage("owner_root") {
                crate::gc::pin_object_non_young(h);
            }
            #[cfg(not(test))]
            crate::gc::pin_object_non_young(h);
        }
        (*h)._reserved += PIN_ONE;
    }
    Ok(Pinned {
        ptr: span.ptr,
        len: span.len,
        owner: span.owner,
        thread: std::thread::current().id(),
        _not_send: PhantomData,
    })
}

/// Read bytes across runtime allocation. Borrowed engine memory is copied
/// inside an allocation-free scope because it has no native retain protocol.
pub(crate) enum ReadLease {
    Pinned(Pinned),
    Snapshot(Vec<u8>),
}

impl ReadLease {
    /// Node Buffer conversions observe an empty byte sequence after detach.
    pub(super) fn buffer_or_empty(value: f64) -> Self {
        match Self::new(value) {
            Ok(bytes) => bytes,
            Err(NotBytes::Detached) => Self::Snapshot(Vec::new()),
            Err(_) => super::store::invalid_view(),
        }
    }

    pub(crate) fn new(value: f64) -> Result<Self, NotBytes> {
        match pin_access(value, false) {
            Ok(pin) => Ok(Self::Pinned(pin)),
            Err(NotBytes::UnstableForeign) => {
                no_gc(|scope| bytes(value, scope).map(|bytes| Self::Snapshot(bytes.to_vec())))
            }
            Err(error) => Err(error),
        }
    }
}

impl std::ops::Deref for ReadLease {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Pinned(pin) => unsafe { std::slice::from_raw_parts(pin.as_ptr(), pin.len()) },
            Self::Snapshot(bytes) => bytes,
        }
    }
}
impl Drop for Pinned {
    fn drop(&mut self) {
        assert_eq!(
            self.thread,
            std::thread::current().id(),
            "byte pin released on another thread"
        );
        if self.owner == 0 {
            return;
        }
        unsafe {
            let h = crate::gc::header_from_trusted_user_ptr(self.owner as *const u8).cast_mut();
            assert!(has_pins(self.owner));
            let overflow =
                super::store::bag_get(self.owner, super::store::PIN_OVERFLOW_KEY).unwrap_or(0.0);
            if overflow > 0.0 {
                super::store::bag_set(
                    self.owner,
                    super::store::PIN_OVERFLOW_KEY,
                    overflow - 1.0,
                    true,
                );
                return;
            }
            (*h)._reserved -= PIN_ONE;
            if !has_pins(self.owner) {
                if (*h)._reserved & WAS_PINNED == 0 {
                    crate::gc::unpin_object(h);
                }
                (*h)._reserved &= !WAS_PINNED;
                if super::is_detached_buffer(self.owner) {
                    drop(super::header::take_owned_backing(self.owner));
                    if (*h)._reserved & crate::codegen_abi::BYTES_OUT_OF_LINE == 0 {
                        let capacity = (*h).size as usize
                            - crate::gc::GC_HEADER_SIZE
                            - crate::codegen_abi::BYTES_STORE;
                        super::detach::decommit_payload_pages(
                            super::store::owner_data(self.owner),
                            capacity,
                        );
                    }
                }
                if (*h).obj_type == crate::gc::GC_TYPE_NATIVE_ARENA_OWNER {
                    crate::native_arena::release_disposed_bytes(
                        self.owner as *mut crate::native_arena::NativeArenaOwnerHeader,
                    );
                }
            }
        }
    }
}

#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub enum Brand {
    Buffer = 0,
    Uint8Array = 1,
    ArrayBuffer = 2,
    DataView = 3,
    SharedArrayBuffer = 4,
}
pub enum Init {
    Zero,
    Uninit,
    /// An uninitialized destination for a Node Buffer copying factory.
    PoolCopy,
    AdoptVec(Vec<u8>),
}

impl Brand {
    pub(crate) fn cell_type(self) -> u8 {
        match self {
            Self::SharedArrayBuffer => crate::gc::GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER,
            Self::Buffer => crate::gc::GC_TYPE_BUFFER,
            Self::Uint8Array => crate::gc::GC_TYPE_BUFFER_UINT8ARRAY,
            Self::ArrayBuffer | Self::DataView => crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER,
        }
    }
}

fn allocate(brand: Brand, len: usize, init: Init) -> f64 {
    let len = u32::try_from(len).unwrap_or_else(|_| {
        crate::typedarray_hook_slots::throw_range_error(b"Invalid buffer size")
    });
    let init = match init {
        Init::Zero => super::store::Init::Zero,
        Init::Uninit => super::store::Init::Uninit,
        Init::PoolCopy => super::store::Init::PoolCopy,
        Init::AdoptVec(body) => super::store::Init::AdoptVec(body),
    };
    let mut ptr = super::store::store_alloc(brand.cell_type(), len, init);
    if matches!(brand, Brand::DataView) {
        ptr = super::store::new_view(
            crate::gc::GC_TYPE_BUFFER_DATA_VIEW,
            ptr as usize,
            0,
            len,
            false,
        );
    }
    crate::value::js_nanbox_pointer(ptr as i64)
}

pub fn new_bytes(brand: Brand, len: usize, init: Init) -> (f64, Pinned) {
    let value = allocate(brand, len, init);
    (value, pin(value).expect("fresh bytes must be pinnable"))
}

/// Typed allocation through the same retained-byte capability. `length` is
/// an element count; consumers access the result as bytes within `no_gc`.
pub(crate) fn new_typed_bytes(kind: u8, length: u32) -> (f64, Pinned) {
    let ptr = crate::typedarray_hook_slots::typed_array_alloc(kind, length);
    let value = crate::value::js_nanbox_pointer(ptr as i64);
    (
        value,
        pin(value).unwrap_or_else(|error| unsafe {
            panic!("fresh typed bytes must be pinnable: {error:?}; kind={kind} length={length} type={} flags={} cell_len={} capacity={}",
                (*super::store::header(ptr as usize)).obj_type,
                (*super::store::header(ptr as usize))._reserved, super::store::length(ptr as usize), super::store::capacity(ptr as usize))
        }),
    )
}

pub(crate) fn copy_typed_range(
    input: f64,
    start: usize,
    length: usize,
    reverse: bool,
) -> Result<f64, NotBytes> {
    copy_typed_range_inner(input, start, length, reverse, |_| {})
}

fn copy_typed_range_inner(
    input: f64,
    start: usize,
    length: usize,
    reverse: bool,
    after_allocation: impl FnOnce(f64),
) -> Result<f64, NotBytes> {
    let handles = crate::gc::RuntimeHandleScope::new();
    #[cfg(test)]
    let root = (!b4_sabotage("typed_copy_root")).then(|| handles.root_nanbox_f64(input));
    #[cfg(not(test))]
    let root = Some(handles.root_nanbox_f64(input));
    let current = || root.as_ref().map_or(input, |root| root.get_nanbox_f64());
    let addr = JSValue::from_bits(current().to_bits());
    if !addr.is_pointer() {
        return Err(NotBytes::Foreign);
    }
    let kind =
        crate::typedarray_hook_slots::lookup_typed_array_kind(addr.as_pointer::<u8>() as usize)
            .ok_or(NotBytes::Foreign)?;
    let shared = crate::typedarray_hook_slots::typed_array_has_shared_backing(
        addr.as_pointer::<crate::typedarray_hook_slots::TypedArrayHeader>(),
    );
    let size = crate::typedarray_hook_slots::elem_size_for_kind(kind);
    let source_len = no_gc(|scope| bytes(current(), scope).map(|bytes| bytes.len() / size))?;
    let start = start.min(source_len);
    let length = length.min(source_len - start);
    let (output, pin) = new_typed_bytes(kind, length as u32);
    after_allocation(current());
    no_gc(|scope| {
        if shared {
            let source = span(current(), false)?;
            for i in 0..length {
                let index = start + if reverse { length - 1 - i } else { i };
                #[cfg(test)]
                let index = if b4_sabotage("shared_lane_copy") {
                    0
                } else {
                    index
                };
                unsafe {
                    crate::typedarray_hook_slots::copy_shared_lane(
                        source.ptr.add(index * size),
                        pin.as_mut_ptr().add(i * size),
                        size,
                        scope,
                    );
                }
            }
            return Ok(output);
        }
        let source = bytes(current(), scope)?;
        let source = &source[start * size..(start + length) * size];
        let dest = unsafe { std::slice::from_raw_parts_mut(pin.as_mut_ptr(), pin.len()) };
        if reverse {
            for (dest, source) in dest
                .chunks_exact_mut(size)
                .zip(source.chunks_exact(size).rev())
            {
                dest.copy_from_slice(source);
            }
        } else {
            dest.copy_from_slice(source);
        }
        Ok(output)
    })
}

#[cfg(test)]
pub(crate) fn copy_typed_range_with_collection(
    input: f64,
    start: usize,
    length: usize,
    reverse: bool,
    collect: impl FnOnce(f64),
) -> Result<f64, NotBytes> {
    copy_typed_range_inner(input, start, length, reverse, collect)
}

pub fn from_slice(brand: Brand, input: &[u8]) -> f64 {
    let ptr = super::store::store_alloc(
        brand.cell_type(),
        input.len().try_into().expect("byte length"),
        super::store::Init::Copy(input),
    );
    let value = if matches!(brand, Brand::DataView) {
        let view = super::store::new_view(
            crate::gc::GC_TYPE_BUFFER_DATA_VIEW,
            ptr as usize,
            0,
            input.len() as u32,
            false,
        );
        crate::value::js_nanbox_pointer(view as i64)
    } else {
        crate::value::js_nanbox_pointer(ptr as i64)
    };
    #[cfg(test)]
    if sabotage("inline_copy") {
        unsafe {
            super::store::sabotage_inline_copy(value, input);
        }
        return value;
    }
    value
}

/// Copy a byte value into a new store. Root the input before allocating;
/// resolve its span after allocation so no derived pointer crosses GC.
pub fn copy_value(brand: Brand, input: f64) -> Result<f64, NotBytes> {
    copy_value_inner(brand, input, 0, usize::MAX, Init::Uninit, |_| {})
}

/// Copy a clamped byte range without retaining an interior pointer across
/// destination allocation. The source and the destination remain retained
/// until the callback-free copy has finished.
pub(crate) fn copy_range(
    brand: Brand,
    input: f64,
    start: usize,
    length: usize,
) -> Result<f64, NotBytes> {
    copy_value_inner(brand, input, start, length, Init::PoolCopy, |_| {})
}

fn copy_value_inner(
    brand: Brand,
    input: f64,
    start: usize,
    length: usize,
    init: Init,
    after_allocation: impl FnOnce(f64),
) -> Result<f64, NotBytes> {
    let handles = crate::gc::RuntimeHandleScope::new();
    #[cfg(test)]
    let root = (!b4_sabotage("copy_root")).then(|| handles.root_nanbox_f64(input));
    #[cfg(not(test))]
    let root = Some(handles.root_nanbox_f64(input));
    let current = || root.as_ref().map_or(input, |root| root.get_nanbox_f64());
    let source_len = no_gc(|scope| bytes(current(), scope).map(<[u8]>::len))?;
    let start = start.min(source_len);
    let len = length.min(source_len - start);
    let (output, pin) = new_bytes(brand, len, init);
    let output = handles.root_nanbox_f64(output);
    after_allocation(current());
    no_gc(|scope| {
        let source = bytes(current(), scope)?;
        unsafe { std::slice::from_raw_parts_mut(pin.as_mut_ptr(), pin.len()) }
            .copy_from_slice(&source[start..start + len]);
        Ok(output.get_nanbox_f64())
    })
}

#[cfg(test)]
pub(crate) fn copy_with_collection(
    brand: Brand,
    input: f64,
    collect: impl FnOnce(f64),
) -> Result<f64, NotBytes> {
    copy_value_inner(brand, input, 0, usize::MAX, Init::Uninit, collect)
}

#[cfg(test)]
pub(crate) fn copy_range_with_collection(
    brand: Brand,
    input: f64,
    start: usize,
    length: usize,
    collect: impl FnOnce(f64),
) -> Result<f64, NotBytes> {
    copy_value_inner(brand, input, start, length, Init::PoolCopy, collect)
}

/// Copy bytes into a JS Buffer value.
pub(crate) fn buffer_from_slice(bytes: &[u8]) -> f64 {
    from_slice(Brand::Buffer, bytes)
}
