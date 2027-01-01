//! Literal-family descriptors are image data, published only at first birth.
//! Both image spans share one checked descriptor index. Header words belong
//! to DPA's whole-image row plan; the agent record owns the descriptor index.
use super::*;

#[used(linker)]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__DATA,__perry_litlay")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perrylit$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_literal_layouts")
)]
static mut SENTINEL: PerryLayoutDesc = PerryLayoutDesc {
    image_keys: std::ptr::null_mut(),
    family: SENTINEL_FAMILY,
    variant: 0,
    kind: 0,
    integrity: 0,
    slot_count: 0,
    layout_id: 0,
    rep: 0,
    proto: LAYOUT_PROTO_OBJECT,
    keys: std::ptr::null(),
    key_count: 0,
    index_mask: 0,
    index: std::ptr::null(),
    class_id: 0,
    parent_class_id: 0,
    methods: std::ptr::null(),
    shape_id: std::sync::atomic::AtomicU32::new(0),
    gc_plan: 0,
    gc_header_word: crate::object::layout_desc::layout_gc_header_word(0),
    chain_image: std::ptr::null(),
    _tail_pad: [0; crate::object::layout_desc::LAYOUT_DESC_TAIL_PAD],
};

// COFF groups `$` sections by their characteristics before sorting the
// suffix, exactly as for `.perrylay` (`layout_desc.rs`). The descriptors in
// `.perrylit$m` are writable, so read-only bounds landed in a SEPARATE
// `.perrylit` output section: the span between them was empty, and the first
// literal birth of any Windows program aborted with "literal birth requires a
// valid literal-section descriptor". Mutable bounds share the descriptors'
// section.
#[cfg(target_os = "windows")]
#[used(linker)]
#[unsafe(link_section = ".perrylit$a")]
static mut START: [u64; 1] = [0];
#[cfg(target_os = "windows")]
#[used(linker)]
#[unsafe(link_section = ".perrylit$z")]
static mut END: [u64; 1] = [0];

#[inline]
fn bounds() -> (usize, usize) {
    std::hint::black_box(std::ptr::addr_of!(SENTINEL) as usize);
    #[cfg(target_vendor = "apple")]
    {
        unsafe extern "C" {
            #[link_name = "\u{1}section$start$__DATA$__perry_litlay"]
            static START: u8;
            #[link_name = "\u{1}section$end$__DATA$__perry_litlay"]
            static END: u8;
        }
        (
            std::ptr::addr_of!(START) as usize,
            std::ptr::addr_of!(END) as usize,
        )
    }
    #[cfg(target_os = "windows")]
    {
        (
            std::ptr::addr_of!(START) as usize + 8,
            std::ptr::addr_of!(END) as usize,
        )
    }
    #[cfg(not(any(target_vendor = "apple", target_os = "windows")))]
    {
        unsafe extern "C" {
            static __start_perry_literal_layouts: u8;
            static __stop_perry_literal_layouts: u8;
        }
        (
            std::ptr::addr_of!(__start_perry_literal_layouts) as usize,
            std::ptr::addr_of!(__stop_perry_literal_layouts) as usize,
        )
    }
}

#[inline]
fn count((start, end): (usize, usize)) -> u32 {
    (end.saturating_sub(start) / std::mem::size_of::<PerryLayoutDesc>()) as u32
}

/// One checked byte-offset decoder for both immutable image spans. The
/// boolean is the selected span's classless-family authority, not object state.
/// Comparing byte offsets avoids dividing linker span lengths on every read.
#[inline]
pub(super) fn descriptor_at(index: u32) -> Option<(*const PerryLayoutDesc, bool)> {
    if index >= LAYOUT_INDEX_LIMIT {
        return None;
    }
    let eager = layout_bounds();
    let bytes = eager.1.saturating_sub(eager.0);
    // LAYOUT_INDEX_LIMIT bounds this multiplication even on 32-bit targets.
    let offset = index as usize * std::mem::size_of::<PerryLayoutDesc>();
    if offset < bytes {
        return Some(((eager.0 + offset) as *const PerryLayoutDesc, false));
    }
    let literal = bounds();
    let offset = offset - bytes;
    let literal_bytes = literal.1.saturating_sub(literal.0);
    if offset >= literal_bytes {
        return None;
    }
    Some(((literal.0 + offset) as *const PerryLayoutDesc, true))
}

/// Generic words need family classification as well as a checked decode.
/// The literal section owns classless identity; eager families are nominal.
#[inline]
pub(super) fn family_at(index: u32) -> Option<*const PerryLayoutDesc> {
    let (desc, literal) = descriptor_at(index)?;
    unsafe { (literal || (*desc).class_id != 0).then_some(desc) }
}

/// Every literal family of the image, born or not.
pub(super) fn families() -> impl Iterator<Item = *const PerryLayoutDesc> {
    let (start, end) = bounds();
    let first = start as *const PerryLayoutDesc;
    (0..count((start, end)) as usize).map(move |i| first.wrapping_add(i))
}

/// Section ownership is the immutable classless-family authority.
#[inline]
pub(super) fn contains(desc: *const PerryLayoutDesc) -> bool {
    let (start, end) = bounds();
    let address = desc as usize;
    address >= start
        && address < end
        && (address - start).is_multiple_of(std::mem::size_of::<PerryLayoutDesc>())
}

#[inline]
pub(super) fn literal_index(desc: *const PerryLayoutDesc) -> Option<u32> {
    let (start, end) = bounds();
    let address = desc as usize;
    let size = std::mem::size_of::<PerryLayoutDesc>();
    if address < start || address >= end || !(address - start).is_multiple_of(size) {
        return None;
    }
    let eager = count(layout_bounds());
    let index = eager + ((address - start) / size) as u32;
    (index < LAYOUT_INDEX_LIMIT).then_some(index)
}

/// Every layout of the linked image, the eager section's and the literals'.
#[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
pub(super) fn image_descriptors() -> impl Iterator<Item = *const PerryLayoutDesc> {
    records::<PerryLayoutDesc>(layout_bounds())
        .chain(records::<PerryLayoutDesc>(bounds()))
        .map(|desc| desc.cast_const())
}

#[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
pub(super) fn check_image_indices() {
    let eager = records::<PerryLayoutDesc>(layout_bounds()).map(|desc| (desc, false));
    let literal = records::<PerryLayoutDesc>(bounds()).map(|desc| (desc, true));
    let mut checked = 0;
    for (desc, expected_literal) in eager.chain(literal) {
        let index = descriptor_index(desc).expect("image descriptor has an index");
        let (decoded, is_literal) = descriptor_at(index).expect("image index decodes");
        assert!(std::ptr::eq(desc, decoded), "descriptor index round trip");
        assert_eq!(is_literal, expected_literal, "section owns the family kind");
        checked += 1;
    }
    eprintln!("wasm layout bounds: {checked} descriptor index round trips passed");
}

/// Check the current agent's authoritative record, even when another agent
/// already published the descriptor's existing image word.
#[inline(never)]
pub(super) unsafe fn registered_for_birth(desc: *const PerryLayoutDesc) -> Option<u32> {
    let current = registered_layout_id(load_layout_id(desc));
    if let Some(id) = current
        && super::super::shapes::shape_record_for_word(LayoutWord(id)).is_some()
    {
        debug_assert!(literal_index(desc).is_some());
        return Some(id);
    }
    first_birth(desc, literal_index(desc)?)
}

/// This path must be absent from startup when none of these literals is born.
/// Registration has the existing suppressed-GC install operation and creates
/// compatibility keys only now; the descriptor and its index stay in the image.
#[inline(never)]
unsafe fn first_birth(desc: *const PerryLayoutDesc, index: u32) -> Option<u32> {
    let d = &*desc;
    if !optional_family::valid_literal(d) || d.family == SENTINEL_FAMILY {
        return None;
    }
    // The immutable word comes from the whole-image DPA ordinal plan. The
    // existing identity allocator and agent Region publish its shape facts.
    let requested = super::super::static_shapes::resolve_layout_fields(
        &d.shape_id,
        LayoutWord(d.layout_id),
        super::super::shapes::PROTO_ID_DEFAULT,
    )
    .identity
    .0;
    debug_assert_eq!(literal_index(desc), Some(index));
    let id = register_one(desc, requested);
    (id != 0 && super::super::shapes::shape_descriptor_for_word(LayoutWord(id)).is_some())
        .then_some(id)
}

/// Birth of a literal-section family. The section owns the schema, while
/// the current agent owns its registered ShapeRecord. Ordinary registered
/// descriptors use perry_alloc_layout and never enter publication here.
///
/// # Safety
/// desc points to this program's immutable literal descriptor image.
#[cfg(not(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_alloc_literal_layout(
    desc: *const PerryLayoutDesc,
) -> *mut ObjectHeader {
    unsafe { perry_alloc_literal_layout_body(desc, None) }
}

/// x86-64 Linux: as `perry_alloc_layout`, the caller's frame reaches only the
/// arena slow path (`gc::roots::walk_origin`).
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_alloc_literal_layout(
    desc: *const PerryLayoutDesc,
) -> *mut ObjectHeader {
    crate::gc::offering_entry_asm!(1, perry_alloc_literal_layout_from)
}

#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
extern "C" fn perry_alloc_literal_layout_from(
    desc: *const PerryLayoutDesc,
    pc: usize,
    sp: usize,
    fp: usize,
) -> *mut ObjectHeader {
    unsafe { perry_alloc_literal_layout_body(desc, Some(crate::gc::WalkOrigin { pc, sp, fp })) }
}

/// [`perry_alloc_literal_layout`] for a caller in the runtime, whose frame is
/// no compiled code's: a collection finds its roots by the ordinary walk.
///
/// # Safety
/// As [`perry_alloc_literal_layout`].
pub(crate) unsafe fn alloc_literal_layout(desc: *const PerryLayoutDesc) -> *mut ObjectHeader {
    unsafe { perry_alloc_literal_layout_body(desc, None) }
}

unsafe fn perry_alloc_literal_layout_body(
    desc: *const PerryLayoutDesc,
    origin: Option<crate::gc::WalkOrigin>,
) -> *mut ObjectHeader {
    #[cfg(test)]
    crate::test_support::bootstrap_test_thread();
    let Some(id) = registered_for_birth(desc) else {
        eprintln!(
            "Perry internal error: literal birth requires a valid literal-section descriptor"
        );
        std::process::abort();
    };
    alloc_layout_object_offering(&*desc, LayoutWord(id), origin)
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PERRY_ALLOC_LITERAL_LAYOUT: unsafe extern "C" fn(
    *const PerryLayoutDesc,
) -> *mut ObjectHeader = perry_alloc_literal_layout;

#[cfg(test)]
mod section_tests {
    use super::*;

    /// The runtime's own sentinel is placed in the literal section, so the
    /// linker span must contain it. On Windows the read-only bounds once
    /// formed their own output section and the span was empty.
    #[test]
    fn the_literal_span_contains_the_runtime_sentinel() {
        let sentinel = std::ptr::addr_of!(SENTINEL);
        let (start, end) = bounds();
        assert!(start < end, "empty literal span {start:#x}..{end:#x}");
        assert!(
            contains(sentinel),
            "sentinel {sentinel:p} outside {start:#x}..{end:#x}"
        );
        assert!(literal_index(sentinel).is_some());
    }
}
