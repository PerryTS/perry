/// Reserved class id for `instanceof Uint8Array` (a plain `Uint8Array` or a
/// Node `Buffer`, which is a `Uint8Array` subclass).
pub const BUFFER_TYPE_ID: u32 = 0xFFFF0004;

/// Reserved class id for `instanceof Buffer` (#11239): Node Buffers only, not
/// a plain `Uint8Array`. Keep in sync with codegen's `lower_instanceof` map.
pub const NODE_BUFFER_CLASS_ID: u32 = 0xFFFF000C;

pub use super::BufferHeader;

#[inline]
pub(crate) fn buffer_payload_size(capacity: usize) -> usize {
    std::mem::size_of::<BufferHeader>() + capacity
}

// # Which flavor a `BufferHeader` cell is (#10694)
//
// The brand is the cell's GC type byte: `GC_TYPE_BUFFER` for a Node `Buffer`
// (what `buffer_alloc` births) and one `GC_TYPE_BUFFER_*` per other flavor
// (`gc/types.rs`, contiguous block). Every recognizer below is the header
// load the runtime's other brand probes already do, plus a compare.
//
// The type byte is born with the cell, travels with it across threads, and dies with it,
// so it needs no address-keyed side table, latch, death prune, thread-exit hook or ABA
// argument.
use crate::gc::{
    GC_HEADER_SIZE, GC_TYPE_BUFFER_ARRAY_BUFFER, GC_TYPE_BUFFER_CRYPTO_KEY,
    GC_TYPE_BUFFER_DATA_VIEW, GC_TYPE_BUFFER_SECRET_KEY, GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER,
    GcHeader, is_buffer_family_type, is_uint8array_buffer_type,
};
use std::cell::RefCell;
#[cfg(test)]
use std::sync::OnceLock;

crate::perry_thread_local! {
    /// Native backing bytes owned by this thread's ArrayBuffer-family cells
    /// (Node's `arrayBuffers`; key material excluded). Kept where an owner is
    /// born, re-backed or gives its backing up, so `process.memoryUsage()`
    /// reads one number instead of walking the heap.
    static ARRAY_BUFFER_BACKING_BYTES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Bytes of native backing currently owned by ArrayBuffer-family cells born
/// on this thread (see [`ARRAY_BUFFER_BACKING_BYTES`]).
pub(crate) fn array_buffer_backing_bytes() -> u64 {
    ARRAY_BUFFER_BACKING_BYTES.with(std::cell::Cell::get)
}

fn note_array_buffer_backing(brand: u8, added: usize, removed: usize) {
    if matches!(brand, GC_TYPE_BUFFER_SECRET_KEY | GC_TYPE_BUFFER_CRYPTO_KEY) {
        return;
    }
    ARRAY_BUFFER_BACKING_BYTES.with(|bytes| {
        bytes.set(
            bytes
                .get()
                .saturating_sub(removed as u64)
                .saturating_add(added as u64),
        )
    });
}

/// Candidate address of a word offered to a byte-cell probe: a POINTER_TAG
/// payload or a legacy untagged raw pointer, classified by TAG before any
/// header is read. Every other tag (a double such as a numeric fd, INT32, SSO
/// and heap strings, handles, singletons) is a primitive whose low 48 bits
/// are not an address; stripping its tag and probing the remainder read a
/// header at an arbitrary address (fs.appendFileSync(fd, ..) segfault). A bare
/// top-16-clear word is also what a denormal double looks like, so it is an
/// address only when Perry's memory owns its header word (this thread's
/// allocator, any thread's arena region, or a process-global
/// SharedArrayBuffer block) — proven before the header is read.
#[inline]
pub(crate) fn byte_word_address(bits: u64) -> Option<usize> {
    if bits < crate::value::addr_class::HANDLE_BAND_MAX as u64 {
        return None;
    }
    if (bits & crate::value::TAG_MASK) == crate::value::POINTER_TAG {
        return Some((bits & crate::value::POINTER_MASK) as usize);
    }
    if (bits >> 48) != 0 {
        return None;
    }
    let addr = bits as usize;
    raw_byte_word_is_owned(addr).then_some(addr)
}

#[cold]
fn raw_byte_word_is_owned(addr: usize) -> bool {
    unsafe { crate::value::addr_class::try_read_tracked_gc_header(addr) }.is_some()
        || addr
            .checked_sub(GC_HEADER_SIZE)
            .is_some_and(|header| crate::arena::region_contains(header, GC_HEADER_SIZE))
        || crate::shared_sab::is_shared_sab(addr)
}

/// The full GC type of the byte cell at `addr` (Buffer, Uint8Array, the
/// %TypedArray% kinds, ArrayBuffer, SharedArrayBuffer, DataView, key objects;
/// owners and views), or `None` when `addr` is not one.
///
/// This is the one admission every runtime byte-cell recognizer goes through.
/// A receiver word reaching the runtime need not be a GC cell: a
/// pointer-tagged native value (a RegExp, a host object) can point just past
/// a word that starts with a byte-family type byte, and a view's `link` or an
/// owner's bag read from such a word follows garbage. So the plain header load
/// only decides the negative, and any other type byte answers `None` with one
/// load. A byte-family type byte is confirmed by the allocator
/// ([`byte_cell_is_owned`]) before anything reads the cell.
#[inline(always)]
pub(crate) fn byte_cell_type(addr: usize) -> Option<u8> {
    let obj_type = unsafe { crate::value::addr_class::try_read_gc_header(addr) }?.obj_type;
    if !crate::gc::is_byte_family_type(obj_type) {
        return None;
    }
    byte_cell_is_owned(addr, obj_type).then_some(obj_type)
}

/// A byte cell [`byte_cell_type`] admitted: the address of a live GC byte
/// cell and the full type byte the allocator proof confirmed.
///
/// The fields are private to this module and [`ByteCell::admit`] is the one
/// constructor, so holding a `ByteCell` IS the proof: a helper that takes one
/// reads the cell without asking the allocator again. It is not `Copy`: a
/// caller that runs user code or may collect hands the witness to
/// `TypedArrayCell::across`, which admits the refreshed address again, so no
/// witness names a cell across such a point.
pub(crate) struct ByteCell {
    addr: usize,
    obj_type: u8,
}

impl ByteCell {
    /// The admission ([`byte_cell_type`]): `None` for any word that is not a
    /// byte cell the allocator vouches for.
    #[inline(always)]
    pub(crate) fn admit(addr: usize) -> Option<ByteCell> {
        Some(ByteCell {
            addr,
            obj_type: byte_cell_type(addr)?,
        })
    }

    /// [`ByteCell::admit`] for a word that may be any JS value: classified by
    /// tag first ([`byte_word_address`]), then admitted.
    #[inline]
    pub(crate) fn of_word(bits: u64) -> Option<ByteCell> {
        ByteCell::admit(byte_word_address(bits)?)
    }

    #[inline(always)]
    pub(crate) fn addr(&self) -> usize {
        self.addr
    }

    /// The admitted full type byte (brand, view bit and family).
    #[inline(always)]
    pub(crate) fn obj_type(&self) -> u8 {
        self.obj_type
    }
}

/// The ownership proof behind [`byte_cell_type`]: `addr` is a GC cell whose
/// header names exactly `obj_type`, or a process-global SharedArrayBuffer
/// block. For a caller that already loaded `obj_type` from a plain header read
/// of a word that may not be a GC cell.
///
/// Every byte cell is an old-arena cell. Linux proves it through the one
/// reservation descriptor regardless of its allocating thread. The caller
/// must still hold the cell lifetime; classification is not a payload pin.
/// Other targets retain their existing tracked-header and region proof.
///
/// Out of line: [`byte_cell_type`] is inlined into every generic receiver
/// probe (`lookup_typed_array_kind` on each dynamic index get and set,
/// `is_registered_buffer`), and only a byte-family type byte reaches the
/// proof. Inlined there, the proof grows those probes past LLVM's inlining
/// budget, so every non-byte receiver pays an out-of-line call.
#[inline(never)]
pub(crate) fn byte_cell_is_owned(addr: usize, obj_type: u8) -> bool {
    #[cfg(test)]
    BYTE_CELL_PROOFS.with(|c| c.set(c.get() + 1));
    #[cfg(feature = "external-gc")]
    if crate::gc::host_active() {
        return crate::gc::host_header(addr).is_some_and(|header| {
            let header = unsafe { header.as_ref() };
            header.obj_type == obj_type
                && header.size as usize >= GC_HEADER_SIZE + std::mem::size_of::<BufferHeader>()
        });
    }
    #[cfg(test)]
    if byte_cell_proof_sabotaged() {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        byte_cell_in_any_region(addr, obj_type) || byte_cell_in_image(addr, obj_type)
    }
    #[cfg(not(target_os = "linux"))]
    {
        byte_cell_in_image(addr, obj_type)
            || (crate::gc::gc_type_is_known(obj_type)
                && unsafe {
                    crate::value::addr_class::try_read_tracked_gc_header_of_type(addr, obj_type)
                }
                .is_some())
            || byte_cell_in_any_region(addr, obj_type)
    }
}

/// A byte cell of the program image (a CTEVAL-imaged `Uint8Array`): codegen
/// laid it out in the program_image section with a well-formed image header of this
/// type. Asked only after the allocator proofs fail.
#[cold]
#[inline(never)]
fn byte_cell_in_image(addr: usize, obj_type: u8) -> bool {
    crate::value::addr_class::program_image::contains(addr)
        // SAFETY: a range-checked, validated image cell header.
        && unsafe { crate::value::addr_class::program_image::header(addr) }
            .is_some_and(|h| unsafe { h.as_ref() }.obj_type == obj_type)
}

/// The process-wide arm of [`byte_cell_is_owned`]: a cell of another thread's
/// arena (its header and extent inside one live region, arena-flagged, of the
/// type the caller read), or a process-global SharedArrayBuffer block.
#[cfg_attr(not(target_os = "linux"), cold)]
#[cfg_attr(not(target_os = "linux"), inline(never))]
#[cfg_attr(target_os = "linux", inline)]
fn byte_cell_in_any_region(addr: usize, obj_type: u8) -> bool {
    if obj_type == GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER && crate::shared_sab::is_shared_sab(addr) {
        return true;
    }
    #[cfg(test)]
    if super::super::bytes::b4_sabotage("byte_cell_region") {
        return false;
    }
    let Some(header_addr) = addr.checked_sub(GC_HEADER_SIZE) else {
        return false;
    };
    if !header_addr.is_multiple_of(std::mem::align_of::<GcHeader>()) {
        return false;
    }
    // "a cell slot of a live region" from the descriptor
    // and the page geometry; the generation is not asked.
    // The reservation answers for the page heap on every target (and for
    // every block on Linux); a block outside it is in the registry.
    let region_end = crate::arena::region_cell_extent_end(header_addr);
    match region_end {
        Some(region_end) => {
            if header_addr + GC_HEADER_SIZE > region_end {
                return false;
            }
        }
        None => {
            if !crate::arena::region_block_contains(header_addr, GC_HEADER_SIZE) {
                return false;
            }
        }
    }
    // SAFETY: allocator provenance plus the caller's live-cell capability.
    // Descriptor classification itself does not prevent concurrent owner death.
    let header = unsafe { &*(header_addr as *const GcHeader) };
    let valid = header.obj_type == obj_type
        && header.gc_flags & crate::gc::GC_FLAG_ARENA != 0
        && header.size as usize >= GC_HEADER_SIZE;
    valid
        && match region_end {
            Some(region_end) => header_addr
                .checked_add(header.size as usize)
                .is_some_and(|end| end <= region_end),
            None => crate::arena::region_block_contains(header_addr, header.size as usize),
        }
}

#[cfg(test)]
thread_local! {
    static BYTE_CELL_PROOFS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many times this thread asked [`byte_cell_is_owned`]: the count the
/// R-ONE-PROBE tests hold at one per generic element operation.
#[cfg(test)]
pub(crate) fn test_byte_cell_proofs() -> u64 {
    BYTE_CELL_PROOFS.with(|c| c.get())
}

/// `PERRY_B4_SABOTAGE=byte_cell_proof` admits every byte-family type byte
/// without the allocator proof; `byte_cell_admission_tests` must go red.
#[cfg(test)]
fn byte_cell_proof_sabotaged() -> bool {
    static SABOTAGED: OnceLock<bool> = OnceLock::new();
    *SABOTAGED.get_or_init(|| super::super::bytes::b4_sabotage("byte_cell_proof"))
}

/// The buffer-family GC type of the cell at `addr` with the view bit cleared,
/// or `None` when `addr` is not a `BufferHeader` cell ([`byte_cell_type`]).
#[inline(always)]
pub(crate) fn buffer_family_type(addr: usize) -> Option<u8> {
    let obj_type = byte_cell_type(addr)?;
    if !is_buffer_family_type(obj_type) {
        return None;
    }
    Some(obj_type & !crate::codegen_abi::BYTES_TYPE_VIEW)
}

/// [`buffer_family_type`] for a word that may not be an address at all, or may
/// name unmapped memory (a receiver decoded from arbitrary bits, #7531 /
/// #8067): the allocator proves ownership BEFORE the header is read. The
/// recognizers above assume what every other header probe in the runtime
/// assumes — a real cell or bits the magnitude/alignment gate rejects — and a
/// caller that cannot promise that uses this instead. Not for hot paths.
pub(crate) fn buffer_family_type_owned(addr: usize) -> Option<u8> {
    let obj_type = match unsafe { crate::value::addr_class::try_read_tracked_gc_header(addr) } {
        Some(header) => unsafe { header.as_ref() }.obj_type,
        None if crate::shared_sab::is_shared_sab(addr) => GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER,
        None => return None,
    };
    is_buffer_family_type(obj_type).then_some(obj_type & !crate::codegen_abi::BYTES_TYPE_VIEW)
}

/// Allocator-proven ownership of `addr`'s header: a tracked arena/malloc GC
/// allocation, or a process-global SharedArrayBuffer block.
#[cold]
#[inline(never)]
pub(crate) fn header_is_owned(addr: usize) -> bool {
    unsafe { crate::value::addr_class::try_read_tracked_gc_header(addr) }.is_some()
        || crate::shared_sab::is_shared_sab(addr)
}

#[inline]
pub fn is_array_buffer(addr: usize) -> bool {
    buffer_family_type(addr) == Some(GC_TYPE_BUFFER_ARRAY_BUFFER)
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct ResizableInfo {
    /// `[[ArrayBufferMaxByteLength]]` — also the payload's reserved capacity.
    pub max_byte_length: u32,
}

/// Resizability is an owner-header fact; capacity reserves maxByteLength.
pub(crate) fn set_resizable(addr: usize, _info: ResizableInfo) {
    unsafe {
        (*super::super::store::header(addr))._reserved |= crate::codegen_abi::BYTES_RESIZABLE;
    }
}

#[inline]
pub(crate) fn resizable_info(addr: usize) -> Option<ResizableInfo> {
    unsafe {
        let owner = super::super::store::owner(addr);
        if (*super::super::store::header(owner))._reserved & crate::codegen_abi::BYTES_RESIZABLE
            == 0
        {
            return None;
        }
        let cell = &*(owner as *const BufferHeader);
        Some(ResizableInfo {
            max_byte_length: cell.capacity,
        })
    }
}

#[inline]
pub fn resizable_max_byte_length(addr: usize) -> Option<u32> {
    resizable_info(addr).map(|i| i.max_byte_length)
}

/// A thread-local or process-global `SharedArrayBuffer` — both carry the brand.
#[inline]
pub fn is_shared_array_buffer(addr: usize) -> bool {
    buffer_family_type(addr) == Some(GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER)
}

#[inline]
pub fn is_any_array_buffer(addr: usize) -> bool {
    matches!(
        buffer_family_type(addr),
        Some(GC_TYPE_BUFFER_ARRAY_BUFFER | GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER)
    )
}

#[inline]
pub fn is_data_view(addr: usize) -> bool {
    buffer_family_type(addr) == Some(GC_TYPE_BUFFER_DATA_VIEW)
}

/// A freshly allocated buffer cell at `addr`. The brand is already in its
/// header (`buffer_alloc` births a Node `Buffer`); this only clears what a
/// previous occupant of the address could have left in the attribute tables
/// (belt and suspenders: the finalize hook drops them when a cell dies).
pub fn register_buffer(_ptr: *const BufferHeader) {
    // A fresh cell at a reused address must never inherit the previous
    // occupant's inline-admission entry (#9342).
}

/// The small-buffer size boundary other modules quote.
pub const SMALL_BUF_THRESHOLD: u32 = 256;

/// Always false: no buffer lives at a heap-plausible address without a `GcHeader`.
pub(crate) fn is_small_buf_slab_addr(_addr: usize) -> bool {
    false
}

/// Is `addr` a `BufferHeader` cell of any flavor — a Node `Buffer`, a
/// `Uint8Array`, an `ArrayBuffer`, a `SharedArrayBuffer` (thread-local or
/// process-global), a `DataView` or a key object? The byte-cell admission
/// ([`byte_cell_type`]); there is no registry behind it.
#[inline]
pub fn is_registered_buffer(addr: usize) -> bool {
    buffer_family_type(addr).is_some()
}

/// A byte cell proven by its allocator ([`byte_cell_type`]). Generic object
/// paths ask this of every receiver; any other type byte answers in one load.
#[inline]
pub(crate) fn is_owned_byte_cell(addr: usize) -> bool {
    byte_cell_type(addr).is_some()
}

/// Is `addr` the storage of a plain `Uint8Array`, not of a Node `Buffer`? Reached from `typedarray_props::typed_array_owner_kind` for every
/// untyped element access: one header load and a compare.
#[inline]
pub fn is_uint8array_buffer(addr: usize) -> bool {
    buffer_family_type(addr).is_some_and(is_uint8array_buffer_type)
}

/// Materialize one real ArrayBuffer view, retained by the owner's shaped bag.
pub fn ensure_buffer_ab_alias(addr: usize) -> usize {
    if addr == 0 {
        return 0;
    }
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let owner = super::super::store::owner(addr);
        let ty = (*super::super::store::header(owner)).obj_type;
        if ty == GC_TYPE_BUFFER_ARRAY_BUFFER || ty == GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER {
            return owner;
        }
        if let Some(value) =
            super::super::store::bag_get(owner, super::super::store::ARRAY_BUFFER_KEY)
        {
            return crate::value::JSValue::from_bits(value.to_bits()).as_pointer::<u8>() as usize;
        }
        let view = super::super::store::new_view(GC_TYPE_BUFFER_ARRAY_BUFFER, owner, 0, 0, true);
        super::super::store::bag_set(
            owner,
            super::super::store::ARRAY_BUFFER_KEY,
            crate::value::js_nanbox_pointer(view as i64),
            true,
        );
        view as usize
    }
}

pub fn buffer_backing_array_buffer(buf: usize) -> usize {
    let backing = super::super::view::backing_of(buf);
    ensure_buffer_ab_alias(backing)
}

pub fn buffer_byte_offset(buf: usize) -> u32 {
    super::super::view::byte_offset_of(buf)
}

/// Allocate a buffer with the given capacity.
///
/// EVERY buffer is a GC-heap (old-arena) object with a real GcHeader (2026-07-09 audit).
/// The old arena is the right space: buffers are non-movable (raw data pointers are handed
/// to FFI/tokio), and dead buffer runs are reclaimed by full-cycle whole-block resets plus
/// the post-trace registry pruning below. Inline bytes count toward `arena_total_bytes`;
/// a native backing is accounted as external side memory. Both press for collections.
pub fn buffer_alloc(capacity: u32) -> *mut BufferHeader {
    let ptr = super::super::store::store_alloc(
        crate::gc::GC_TYPE_BUFFER,
        capacity,
        super::super::store::Init::Uninit,
    );
    unsafe {
        (*ptr).length = 0;
    }
    ptr
}

/// The one birth of a byte cell in this process's heap. The cell stays at the
/// returned address (`codegen_abi::BYTE_CELLS_MOVE`): it is not young.
pub(crate) fn alloc_cell(payload: usize, brand: u8) -> *mut u8 {
    let ptr = crate::arena::arena_alloc_gc_old(payload, 8, brand);
    debug_assert!(
        !crate::arena::pointer_in_nursery(ptr as usize),
        "a byte cell is born where a minor collection could move it"
    );
    ptr
}

pub(crate) fn alloc_inline(brand: u8, capacity: u32, length: u32) -> *mut BufferHeader {
    let ptr = alloc_cell(buffer_payload_size(capacity as usize), brand) as *mut BufferHeader;
    unsafe {
        (*ptr).length = length;
        (*ptr).capacity = capacity;
        (*ptr).link = 0;
    }
    ptr
}

/// Allocate a Buffer-shaped GC wrapper over native-owned memory.
///
/// The header and native data pointer live in Perry's old arena. The byte span
/// is owned by the caller, or released by the supplied Node-API finalizer.
/// A borrowed span must outlive the returned JS value.
/// Fresh allocations start with no foreign-data bit, so recycled addresses
/// cannot inherit a previous owner's native pointer.
#[cfg(test)]
pub(crate) fn buffer_alloc_foreign(data: *mut u8, length: u32) -> *mut BufferHeader {
    super::super::store::store_alloc(
        crate::gc::GC_TYPE_BUFFER,
        length,
        super::super::store::Init::Foreign(data),
    )
}

pub(crate) fn alloc_foreign(brand: u8, data: *mut u8, length: u32) -> *mut BufferHeader {
    super::super::bytes::assert_allocation_allowed();
    // RULE 3: this wrapper is reached from `extern "C"` Node-API entry points
    // where a JS throw has nowhere to land, so the over-range span is clamped
    // rather than refused — the policy `webassembly_memory.rs` already applies
    // to a wasm memory wider than an `i32` byte count (the excess stays
    // invisible to JS instead of wrapping the header). Every caller rejects
    // an over-range length first (`node_api_host::buffers::checked_length`,
    // `bun_ffi::memory`, `webassembly`), so the clamp is a backstop and the
    // debug assertion inside it is what tells us if a new caller skips one.
    let length = crate::object::shape_rule3::clamp_plus_four_word(
        "BufferHeader::capacity (foreign span)",
        length,
    );
    let ptr = alloc_cell(std::mem::size_of::<ForeignBuffer>(), brand) as *mut ForeignBuffer;
    unsafe {
        let gc = (ptr as *mut u8).sub(crate::gc::GC_HEADER_SIZE) as *mut crate::gc::GcHeader;
        (*gc)._reserved |= crate::gc::GC_BUFFER_FOREIGN_DATA;
        (*ptr).header.length = length;
        (*ptr).header.capacity = length;
        (*ptr).header.link = 0;
        (*ptr).data = data;
        #[cfg(feature = "native-host-objects")]
        std::ptr::write(&mut (*ptr).native_detach_key, None);
        // GC_STORE_AUDIT(POINTER_FREE): Only ForeignBuffer.owned is initialized to Option::None; no child edge is installed by this write.
        std::ptr::write(&mut (*ptr).owned, None);
        {
            (*ptr).finalizer = None;
        }
    }
    register_buffer(ptr.cast());
    if crate::hot_diag::receiver_repr_on() {
        crate::hot_diag::receiver_repr_note_constructed(
            crate::hot_diag::ReceiverReprFamily::ExternalBuffer,
        );
    }
    ptr.cast()
}

/// Allocate native backing from birth, so ordinary ArrayBuffer transfer moves
/// the original byte pointer. The wrapper alone lives in the old arena.
pub(crate) fn buffer_alloc_owned(capacity: u32, length: u32) -> *mut BufferHeader {
    // NativeArena has explicit Native provenance, even for small reservations.
    let capacity = crate::object::shape_rule3::checked_plus_four_word(
        capacity,
        b"Array buffer allocation failed",
    );
    assert!(length <= capacity);
    super::super::store::store_alloc(
        crate::gc::GC_TYPE_BUFFER,
        length,
        super::super::store::Init::AdoptBacking(super::super::backing::Backing::zeroed(capacity)),
    )
}

pub(crate) fn buffer_adopt_backing(
    backing: super::super::backing::Backing,
    length: u32,
) -> *mut BufferHeader {
    super::super::store::store_alloc(
        crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER,
        length,
        super::super::store::Init::AdoptBacking(backing),
    )
}

pub(crate) fn alloc_backing(
    brand: u8,
    backing: super::super::backing::Backing,
    length: u32,
) -> *mut BufferHeader {
    assert!(length <= backing.capacity());
    let accounted = backing.accounted_capacity();
    let ptr = alloc_foreign(brand, backing.data(), length);
    unsafe { install_backing(ptr, backing) };
    note_array_buffer_backing(brand, accounted, 0);
    crate::gc::gc_note_external_side_alloc(accounted);
    // Scan targets: the birth is complete (`ptr` is an initialized cell that
    // owns `backing`, held in this frame), so it may serve what is owed.
    crate::gc::external_birth_point();
    ptr
}

unsafe fn install_backing(ptr: *mut BufferHeader, backing: super::super::backing::Backing) {
    let cell = ptr as *mut ForeignBuffer;
    (*cell).header.capacity = backing.capacity();
    (*cell).data = backing.data();
    (*cell).owned = Some(backing);
}

/// Move the native bytes `source` owns to a fresh ArrayBuffer cell of the same
/// byte length, or `None`, changing nothing, when they cannot leave `source`:
/// inline, borrowed from an addon, or pinned. The caller roots `source` and
/// detaches it before anything else can read it.
///
/// The new cell exists before the bytes leave `source`, so a cell owns them
/// whenever an allocation can throw. They stay accounted from their first
/// owner: counting each move as an allocation and a release would make moving
/// one large buffer in a loop force full collections.
pub(crate) fn move_owned_backing(source: usize) -> Option<*mut BufferHeader> {
    if !has_owned_backing(source) || super::super::bytes::has_pins(source) {
        return None;
    }
    let fresh = super::super::store::store_alloc(
        GC_TYPE_BUFFER_ARRAY_BUFFER,
        0,
        super::super::store::Init::Foreign(std::ptr::null_mut()),
    );
    let backing = release_owned_backing(source)?;
    unsafe {
        install_backing(fresh, backing);
        (*fresh).length = super::super::store::owner_byte_length(source) as u32;
    }
    Some(fresh)
}

/// Whether this foreign-shaped cell owns bytes whose release Perry controls.
pub(crate) fn has_owned_backing(addr: usize) -> bool {
    is_foreign_backed_buffer(addr) && unsafe { (*(addr as *const ForeignBuffer)).owned.is_some() }
}

pub(crate) fn take_owned_backing(addr: usize) -> Option<super::super::backing::Backing> {
    let backing = release_owned_backing(addr)?;
    let brand = unsafe { (*((addr - GC_HEADER_SIZE) as *const GcHeader)).obj_type };
    note_array_buffer_backing(brand, 0, backing.accounted_capacity());
    crate::gc::gc_note_external_side_free(backing.accounted_capacity());
    Some(backing)
}

/// The bytes `addr` owns, leaving the cell without any. The accounting is the
/// caller's.
fn release_owned_backing(addr: usize) -> Option<super::super::backing::Backing> {
    #[cfg(test)]
    let defer = !super::super::bytes::sabotage("detach_free")
        && !super::super::bytes::sabotage("arena_free");
    #[cfg(not(test))]
    let defer = true;
    if !is_foreign_backed_buffer(addr) || (defer && super::super::bytes::has_pins(addr)) {
        return None;
    }
    unsafe {
        let cell = addr as *mut ForeignBuffer;
        let backing = (*cell).owned.take();
        if backing.is_some() {
            (*cell).data = std::ptr::null_mut();
        }
        backing
    }
}

/// TLS destruction cannot consult ownership tables or GC accounting. Both
/// the normal finalizer and this path take the same in-cell owner exactly once.
pub(crate) unsafe fn drop_owned_backing_at_thread_exit(header: *mut crate::gc::GcHeader) {
    if crate::gc::is_byte_family_type((*header).obj_type)
        && !crate::gc::is_byte_view_type((*header).obj_type)
        && (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        && (*header)._reserved & crate::gc::GC_BUFFER_FOREIGN_DATA != 0
    {
        let cell = header.cast::<u8>().add(crate::gc::GC_HEADER_SIZE) as *mut ForeignBuffer;
        drop((*cell).owned.take());
        #[cfg(feature = "native-host-objects")]
        drop((*cell).native_detach_key.take());
    }
}

/// Foreign bytes remain owned by the caller. The data pointer is a raw native
/// address, never a GC edge; Buffer's collector descriptor traces no byte slots.
#[repr(C)]
struct ForeignBuffer {
    header: BufferHeader,
    data: *mut u8,
    owned: Option<super::super::backing::Backing>,
    finalizer: Option<OwedFinalizer>,
    #[cfg(feature = "native-host-objects")]
    native_detach_key: Option<Vec<u16>>,
}

/// A Node-API finalizer and the foreign bytes it releases. The bytes count as
/// external memory until the finalizer is queued. A detach leaves them with the
/// addon and empties the cell's length, so their number is kept here.
struct OwedFinalizer {
    record: crate::node_api_host::FinalizerRecord,
    bytes: usize,
}

crate::perry_thread_local! {
    /// Foreign-backed buffers on this thread that hold a pending Node-API
    /// finalizer: the native resources shutdown must release. Not a brand (the
    /// cell's header says it is foreign-backed); an inventory of owed native
    /// work, entered when a finalizer is attached and left when it runs.
    static FOREIGN_FINALIZER_OWNERS: RefCell<crate::fast_hash::PtrHashSet<usize>> =
        RefCell::new(crate::fast_hash::new_ptr_hash_set());
}

pub(crate) fn set_foreign_finalizer(
    buffer: *mut BufferHeader,
    finalizer: Option<crate::node_api_host::FinalizerRecord>,
) {
    assert!(is_foreign_backed_buffer(buffer as usize));
    let owed = finalizer.is_some();
    // Native callback/data/module identities are POD, never GC edges.
    let bytes = unsafe { (*buffer).length } as usize;
    unsafe {
        (*(buffer as *mut ForeignBuffer)).finalizer =
            finalizer.map(|record| OwedFinalizer { record, bytes });
    }
    FOREIGN_FINALIZER_OWNERS.with(|owners| {
        let mut owners = owners.borrow_mut();
        if owed {
            owners.insert(buffer as usize);
        } else {
            owners.remove(&(buffer as usize));
        }
    });
    if owed {
        crate::gc::gc_note_external_side_alloc(bytes);
    }
}

fn enqueue_foreign_finalizer(addr: usize) {
    if is_foreign_backed_buffer(addr)
        && let Some(finalizer) = unsafe { (*(addr as *mut ForeignBuffer)).finalizer.take() }
    {
        crate::gc::gc_note_external_side_free(finalizer.bytes);
        crate::native_finalizer_hook::enqueue(finalizer.record);
    }
    FOREIGN_FINALIZER_OWNERS.with(|owners| {
        owners.borrow_mut().remove(&addr);
    });
}

/// Node-API shutdown releases live native resources before unloading addons.
/// Finalizer state itself lives only in the cell. Taking it also prevents a
/// later sweep running it twice.
pub(crate) fn enqueue_all_foreign_finalizers() {
    let owners: Vec<usize> =
        FOREIGN_FINALIZER_OWNERS.with(|owners| owners.borrow().iter().copied().collect());
    for addr in owners {
        enqueue_foreign_finalizer(addr);
    }
}

pub(crate) fn is_foreign_backed_buffer(addr: usize) -> bool {
    // This public-address probe must prove ownership before reading the header.
    // SAB is a buffer too, but cannot have this per-heap foreign-data layout.
    unsafe { crate::value::addr_class::try_read_tracked_gc_header(addr) }.is_some_and(|header| {
        let header = unsafe { header.as_ref() };
        crate::gc::is_byte_family_type(header.obj_type)
            && !crate::gc::is_byte_view_type(header.obj_type)
            && header._reserved & crate::gc::GC_BUFFER_FOREIGN_DATA != 0
    })
}

/// Drop every attribute-table entry keyed by a dead buffer cell's address and
/// run a foreign-backed buffer's finalizer. The `ByteStore` finalize
/// hook calls this for every buffer-family cell the sweep frees (#10694). The brand
/// itself needs no pruning: it is the dead cell's type byte, and the next
/// tenant of the address writes its own. Without this the attribute entries
/// would leak and a recycled address would inherit them (the #6080 ABA class).
pub(crate) fn finalize_collected_dead_buffer(addr: usize) {
    // A view, and a cell with its bytes inline, own nothing outside the heap,
    // and only a foreign-backed cell can have a finalizer (`set_foreign_finalizer`).
    let header = unsafe { &*super::super::store::header(addr) };
    if crate::gc::is_byte_view_type(header.obj_type)
        || header._reserved & crate::gc::GC_BUFFER_FOREIGN_DATA == 0
    {
        return;
    }
    drop(take_owned_backing(addr));
    #[cfg(feature = "native-host-objects")]
    if is_foreign_backed_buffer(addr) {
        unsafe { drop((*(addr as *mut ForeignBuffer)).native_detach_key.take()) };
    }
    enqueue_foreign_finalizer(addr);
}

/// Get the canonical data pointer for a buffer or shared view.
pub fn buffer_data(buf: *const BufferHeader) -> *const u8 {
    unsafe { super::super::store::data(buf as usize) }
}

/// Get the mutable data pointer for a buffer
pub fn buffer_data_mut(buf: *mut BufferHeader) -> *mut u8 {
    unsafe { super::super::store::data(buf as usize) }
}

/// Test-only recreation of the deleted byte-moving attach transition.
#[cfg(test)]
pub(crate) unsafe fn externalize_on_attach_for_test(addr: usize) {
    if super::super::store::is_view(addr) || is_foreign_backed_buffer(addr) {
        return;
    }
    let h = super::super::store::header(addr);
    assert!((*h).size as usize >= crate::gc::GC_HEADER_SIZE + std::mem::size_of::<ForeignBuffer>());
    let old = &*(addr as *const BufferHeader);
    let header = BufferHeader {
        length: old.length,
        capacity: old.capacity,
        link: old.link,
    };
    let backing = super::super::backing::Backing::copy(
        super::super::store::owner_data(addr),
        header.capacity,
    );
    let data = backing.data();
    // GC_STORE_AUDIT(INIT): cfg(test) sabotage externalizes a test Buffer under bag_ensure GcSuppressScope (store.rs83-86). Header.link is preserved, native Backing copy supplies data/owned, finalizer=None; no new managed child. Whole-cell replacement preserves existing bag edge rather than inventing one.
    std::ptr::write(
        addr as *mut ForeignBuffer,
        ForeignBuffer {
            header,
            data,
            owned: Some(backing),
            finalizer: None,
            #[cfg(feature = "native-host-objects")]
            native_detach_key: None,
        },
    );
    (*h)._reserved |= crate::codegen_abi::BYTES_OUT_OF_LINE;
}

// Native detach metadata belongs to the actual byte owner, not its address.
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_detach_key_present(owner: usize) -> bool {
    is_foreign_backed_buffer(owner)
        && unsafe {
            (*(owner as *const ForeignBuffer))
                .native_detach_key
                .is_some()
        }
}
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_detach_key_matches(owner: usize, key: Option<&[u16]>) -> bool {
    if !is_foreign_backed_buffer(owner) {
        return false;
    }
    unsafe {
        (*(owner as *const ForeignBuffer))
            .native_detach_key
            .as_deref()
            == key
    }
}
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_set_detach_key(owner: usize, key: Vec<u16>) -> bool {
    if !is_foreign_backed_buffer(owner) {
        return false;
    }
    unsafe {
        (*(owner as *mut ForeignBuffer)).native_detach_key = Some(key);
    }
    true
}
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_replace_backing(
    owner: usize,
    backing: super::super::backing::Backing,
) -> Option<super::super::backing::Backing> {
    assert!(is_foreign_backed_buffer(owner));
    assert!(!super::super::bytes::has_pins(owner));
    let capacity = backing.capacity();
    let accounted = backing.accounted_capacity();
    let old = unsafe {
        let cell = &mut *(owner as *mut ForeignBuffer);
        cell.data = backing.data();
        cell.header.capacity = capacity;
        cell.owned.replace(backing)
    };
    let brand = unsafe { (*((owner - GC_HEADER_SIZE) as *const GcHeader)).obj_type };
    note_array_buffer_backing(
        brand,
        accounted,
        old.as_ref().map_or(0, |old| old.accounted_capacity()),
    );
    if let Some(ref old) = old {
        crate::gc::gc_note_external_side_free(old.accounted_capacity());
    }
    crate::gc::gc_note_external_side_alloc(accounted);
    old
}
