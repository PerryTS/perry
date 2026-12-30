use super::*;
use crate::object::shapes::LayoutFacts;
use crate::object::shapes::layout_registration::DeclaredFacts;
use crate::object::shapes::layout_registration::DeclaredRow;

/// The startup registrar of a runtime with no compiled entry (Rust tests).
#[cfg(test)]
pub(crate) fn register_static_layouts() {
    // SAFETY: a bound layout image names its program's table.
    register_static_layouts_in(unsafe { &*super::super::class_image::layout_image().program });
}

/// [`register_static_layouts`] for `program`, the bound image's table the
/// caller already holds (`js_shape_run_static_seed`).
#[inline(always)]
pub(crate) fn register_static_layouts_in(program: &crate::codegen_abi::PerryProgramTableV1) {
    // A lazy image span publishes at its rows' first touch, never here; a
    // program with one takes the walk around it, a program without walks
    // exactly as before.
    if program.lazy_count != 0 {
        return unsafe { register_around_lazy_span(program) };
    }
    unsafe {
        for (index, desc) in image_layouts().enumerate() {
            if !register_static_row(index, desc) {
                break;
            }
        }
    }
}

/// The startup walk of an image with a lazy span. The span is one contiguous
/// run of the section, so the walk goes around it and no row pays a test.
#[cold]
#[optimize(size)]
#[inline(never)]
unsafe fn register_around_lazy_span(program: &crate::codegen_abi::PerryProgramTableV1) {
    let (start, end) = layout_bounds();
    let (lazy_start, lazy_end) = super::lazy_image::section_span(program, start, end);
    let size = std::mem::size_of::<PerryLayoutDesc>();
    for (index, desc) in records::<PerryLayoutDesc>((start, lazy_start)).enumerate() {
        if !register_static_row(index, desc) {
            return;
        }
    }
    if lazy_end != end {
        // Rows after the span keep their section index.
        let after = (lazy_end - start) / size;
        for (index, desc) in records::<PerryLayoutDesc>((lazy_end, end)).enumerate() {
            if !register_static_row(after + index, desc) {
                return;
            }
        }
    }
}

#[cfg(any(test, debug_assertions))]
crate::perry_thread_local! {
    /// Rows the startup walk visited in this agent (debug and test builds
    /// only): a complete band visits none.
    pub(crate) static STARTUP_WALK_ROWS: std::cell::Cell<u32> =
        const { std::cell::Cell::new(0) };
}

/// R-STATIC-BAND S4.1 (R-BAND-COMPLETE), verify mode: the startup walk was
/// skipped, so every row it would visit must be one it leaves unchanged: a
/// row it skips, a function constructor (startup hands it no prototype), or
/// one whose identity cell already names an installed record (a band
/// descriptor row, a seed-published identity).
#[cold]
#[inline(never)]
pub(crate) fn verify_skipped_walk() {
    let mut rows = 0u32;
    unsafe {
        for (index, desc) in image_layouts().enumerate() {
            if walk_skips_row(desc) {
                continue;
            }
            if layout_id_of_index(index as u32).is_none() {
                break;
            }
            rows += 1;
            if !walk_leaves_row(desc) {
                super::super::canonical_keys::broken_seed_image(&format!(
                    "a complete band left section row {index} (word {:#x}) to the startup walk",
                    (*desc).layout_id
                ));
            }
        }
    }
    eprintln!("perry-static-band: walk skipped ({rows} rows already installed)");
}

/// The rows [`register_static_row`] passes over before drawing an id.
#[inline(always)]
unsafe fn walk_skips_row(desc: *const PerryLayoutDesc) -> bool {
    (*desc).family == SENTINEL_FAMILY
        || (*desc).keys.is_null() && (*desc).key_count != 0
        || (*desc).layout_id == 0
        // WRT step 2: a runtime layout or a module namespace draws its id
        // and installs its shape at its first birth
        // ([`layout_word_for_birth`], [`register_namespace_layout`]);
        // startup installs the program's own layouts only. The id cell is
        // process-wide, so every agent still sees one id per layout.
        || (*desc).variant == crate::codegen_abi::LAYOUT_VARIANT_NAMESPACE
        || is_runtime_layout_word((*desc).layout_id)
}

/// A row [`register_bound`] returns from unchanged at startup.
pub(crate) unsafe fn walk_leaves_row(desc: *const PerryLayoutDesc) -> bool {
    use std::sync::atomic::Ordering;
    if (*desc).variant == crate::codegen_abi::LAYOUT_VARIANT_FUNCTION_CONSTRUCTOR {
        return true;
    }
    let id = (*desc).shape_id.load(Ordering::Acquire);
    id != 0
        && (binding_symbol_keys(&*desc) != 0
            || super::super::shapes::shape_descriptor_by_id(ShapeId(id)).is_some())
}

/// One static row at startup; false stops the walk (no ids left).
#[inline(always)]
unsafe fn register_static_row(index: usize, desc: *mut PerryLayoutDesc) -> bool {
    #[cfg(any(test, debug_assertions))]
    STARTUP_WALK_ROWS.with(|rows| rows.set(rows.get() + 1));
    if walk_skips_row(desc) {
        return true;
    }
    let Some(id) = layout_id_of_index(index as u32) else {
        return false;
    };
    let _ = register_one(desc, id);
    true
}

/// Is `word` a runtime layout's (`runtime_layout!`: the ABI's native rows,
/// and in perry-runtime's tests the test band)? Generated code never names
/// such a descriptor, so every object carrying one is born by a runtime
/// funnel ([`layout_word_for_birth`]), which draws its id and installs its
/// shape at the first birth.
#[inline]
pub(super) fn is_runtime_layout_word(word: u32) -> bool {
    word & crate::codegen_abi::LAYOUT_TAG != 0
        // Row bits = physical row - LAYOUT_ROW_BIAS; the family words (top row
        // bits, physical rows 0..9) are no runtime layouts.
        && LayoutWord(word).row_bits()
            < super::super::runtime_layouts::RUNTIME_LAYOUT_ROWS - crate::codegen_abi::LAYOUT_ROW_BIAS
}

/// The registered word of `desc` for a birth in this agent. A runtime
/// layout's shape is installed by its first birth here; every other
/// registered layout was installed at startup.
#[inline]
pub(crate) unsafe fn layout_word_for_birth(desc: *const PerryLayoutDesc) -> Option<u32> {
    let id = registered_layout_id(load_layout_id(desc))?;
    if is_runtime_layout_word(id)
        && !super::super::shapes::shape_record_for_runtime_layout_word(LayoutWord(id))
    {
        install_runtime_layout(desc)?;
    }
    Some(id)
}

/// [`layout_word_for_birth`] without the install: the registered word of
/// `desc` when this agent can stamp it now, `None` when a runtime layout's
/// shape is not installed here yet (its next general birth installs it).
#[inline]
pub(crate) unsafe fn layout_word_if_installed(desc: *const PerryLayoutDesc) -> Option<u32> {
    let id = registered_layout_id(load_layout_id(desc))?;
    (!is_runtime_layout_word(id)
        || super::super::shapes::shape_record_for_runtime_layout_word(LayoutWord(id)))
    .then_some(id)
}

/// Is runtime layout `word`'s shape installed in this agent? A runtime
/// layout's descriptor carries exactly its declared word (`runtime_layout!`
/// `WORD`, whose row the macro asserts), and its first birth here installs
/// the shape only after registering it, so an installed shape is the whole
/// proof that a birth may stamp `word`: no descriptor read is needed.
#[inline(always)]
pub(crate) fn runtime_layout_installed(word: u32) -> bool {
    super::super::shapes::shape_record_for_runtime_layout_word(LayoutWord(word))
}

#[cold]
#[inline(never)]
unsafe fn install_runtime_layout(desc: *const PerryLayoutDesc) -> Option<()> {
    // A runtime layout is its own emitted symbol with no position, so it
    // requests no id: it draws one at its first install (§2.4a decision 1).
    let id = register_bound(desc, 0, &[], None, false);
    (id != 0 && super::super::shapes::shape_record_for_word(LayoutWord(id)).is_some()).then_some(())
}

#[cfg(any(test, debug_assertions))]
crate::perry_thread_local! {
    /// Runtime layouts whose shape this agent installed (debug and test
    /// builds only): startup installs none.
    pub(crate) static RUNTIME_LAYOUT_INSTALLS: std::cell::Cell<u32> =
        const { std::cell::Cell::new(0) };
}

/// What [`register_bound`] does with a descriptor that passed validation.
/// The installed layout of module namespace descriptor `desc`, installing
/// its key list and shape under the id startup reserved on the first birth
/// in this agent; `None` when this runtime cannot represent it.
pub(crate) unsafe fn register_namespace_layout(desc: *const PerryLayoutDesc) -> Option<u32> {
    let id = register_one(desc, 0);
    (id != 0).then_some(id)
}

/// The shape kind a descriptor's `kind` code declares, among the ordinary
/// kinds the registrar represents: `Ordinary`, and for a runtime prototype
/// whose stores must reach their funnel, `OrdinaryUnmarked` or
/// `CallableOrdinary`.
pub(super) fn declared_kind(code: u8) -> Option<super::super::shapes::ShapeObjectKind> {
    use super::super::shapes::ShapeObjectKind::{
        Arguments, ArgumentsStrict, CallableOrdinary, Ordinary, OrdinaryUnmarked,
    };
    // An arguments layout (kinds 13/14) is a runtime layout born by its own
    // funnel (`alloc_arguments_layout`); its record carries the kind.
    [
        Ordinary,
        OrdinaryUnmarked,
        CallableOrdinary,
        Arguments,
        ArgumentsStrict,
    ]
    .into_iter()
    .find(|k| k.code() == code as u64)
}

/// Register one descriptor under `requested`; the id it resolved to, or 0
/// when this runtime cannot represent it yet (a descriptor prototype, a
/// non-ordinary kind, slots that are not a permutation of the key positions,
/// a key that is not an atom). The key sequence is the enumeration order;
/// each key's slot is its storage.
pub(crate) unsafe fn register_one(desc: *const PerryLayoutDesc, requested: u32) -> u32 {
    register_one_bound(desc, requested, &[])
}

/// The module-local symbol keys (`ATOM_KIND_BINDING_SYMBOL`) of a
/// descriptor's key sequence.
pub(super) unsafe fn binding_symbol_keys(d: &PerryLayoutDesc) -> usize {
    if d.key_count == 0 {
        return 0;
    }
    std::slice::from_raw_parts(d.keys, d.key_count as usize)
        .iter()
        .filter(|k| (*k.atom).kind == crate::codegen_abi::ATOM_KIND_BINDING_SYMBOL)
        .count()
}

/// The key word of key `key` of a descriptor: a string's, a symbol atom's
/// symbol, or for the `j`-th module-local symbol key, `bound[j]` (`j` counts
/// those keys before it, `next` the running count).
pub(crate) unsafe fn layout_key_word(key: &PerryLayoutKey, bound: &[u64], next: &mut usize) -> u64 {
    if (*key.atom).kind == crate::codegen_abi::ATOM_KIND_BINDING_SYMBOL {
        let word = bound[*next];
        *next += 1;
        return word;
    }
    match atom_symbol(key.atom) {
        // The key word a symbol data property stores.
        Some(symbol) => crate::value::POINTER_TAG | symbol as u64,
        None => crate::value::JSValue::string_ptr((*key.atom).string.cast_mut()).bits(),
    }
}

/// [`register_one`] for a descriptor with module-local symbol keys: `bound`
/// holds their key words, in key order. Without them (startup) the id is
/// only reserved: the word names it, but no shape is installed until the
/// prototype's bind hands the symbols (`perry_bind_family_prototype`), so no
/// object carries the id before then.
pub(crate) unsafe fn register_one_bound(
    desc: *const PerryLayoutDesc,
    requested: u32,
    bound: &[u64],
) -> u32 {
    register_bound(desc, requested, bound, None, false)
}

/// An ordinary function's layout, with the actual prototype serial carried
/// by its ordinary shape record. The existing identity word roots its link.
pub(crate) unsafe fn register_function_layout(
    desc: *const PerryLayoutDesc,
    requested: u32,
    bound: &[u64],
    proto_id: u64,
) -> u32 {
    register_bound(desc, requested, bound, Some(proto_id), false)
}

/// A lazy image row at its first touch: its identity band follows its kind.
#[cfg(test)]
pub(super) unsafe fn register_lazy_row(desc: *const PerryLayoutDesc) -> u32 {
    register_bound(desc, 0, &[], None, true)
}

pub(super) unsafe fn register_bound(
    desc: *const PerryLayoutDesc,
    requested: u32,
    bound: &[u64],
    function_proto: Option<u64>,
    lazy: bool,
) -> u32 {
    use std::sync::atomic::Ordering;
    let word = &(*desc).shape_id;
    let function = (*desc).variant == crate::codegen_abi::LAYOUT_VARIANT_FUNCTION_CONSTRUCTOR;
    if function && function_proto.is_none() {
        return 0;
    }
    let existing = if function {
        None
    } else {
        Some(word.load(Ordering::Acquire)).filter(|&id| id != 0)
    };
    let local = binding_symbol_keys(&*desc);
    if let Some(id) = existing
        && ((local != 0 && bound.is_empty())
            || super::super::shapes::shape_descriptor_by_id(ShapeId(id)).is_some())
    {
        return (*desc).layout_id;
    }
    if local != 0 && !bound.is_empty() && bound.len() != local {
        return 0;
    }
    let d = &*desc;
    let (kind, function_summary) = match declared_kind(d.kind) {
        Some(kind) => (kind, 0),
        None if !lazy => return 0,
        None => match super::lazy_image::receiver_kind(desc) {
            Some(kind) => (kind, crate::closure::shape::function_shape_summary(kind)),
            None => return 0,
        },
    };
    if existing.is_none() && !function && requested >= super::super::shapes::STATIC_SHAPE_ID_END {
        return 0;
    }
    let all_keys: &[PerryLayoutKey] = if d.key_count == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(d.keys, d.key_count as usize)
    };
    // An optional key (a class family's late key, case 2c, or a runtime
    // layout's optional member) is in the birth key list with
    // `key_attrs::ENTRY_OPTIONAL`: absent while its slot holds the hole
    // (`key_view`).
    let keys = all_keys;
    // Names, hashes and attribute bytes already live in the binary.
    // Validate the fixed ABI without rebuilding transient name/attribute
    // vectors or revalidating each image string as UTF-8 at agent startup.
    let mapped = keys
        .iter()
        .enumerate()
        .any(|(i, key)| key.slot as usize != i);
    if mapped {
        // A permutation keeps the next position free as the next key's slot.
        let mut taken = vec![false; keys.len()];
        for key in keys {
            let slot = key.slot as usize;
            if slot >= keys.len() || taken[slot] {
                return 0;
            }
            taken[slot] = true;
        }
    }
    for key in keys {
        if key.slot >= d.slot_count {
            return 0;
        }
        match (*key.atom).kind {
            crate::codegen_abi::ATOM_KIND_STRING if !(*key.atom).string.is_null() => {}
            crate::codegen_abi::ATOM_KIND_WELL_KNOWN_SYMBOL
                if ((*key.atom).index as usize) < crate::codegen_abi::WELL_KNOWN_SYMBOLS.len() => {}
            crate::codegen_abi::ATOM_KIND_IMAGE_SYMBOL
                if !(*key.atom).string.is_null()
                    && crate::value::addr_class::realm::is_image_object(
                        (*key.atom).string as usize,
                    ) => {}
            // A symbol of node's own library the runtime binds
            // (`runtime_layouts::runtime_symbol_of_atom`).
            crate::codegen_abi::ATOM_KIND_PROGRAM_SYMBOL
                if super::super::runtime_layouts::runtime_symbol_of_atom(key.atom).is_some() => {}
            // A registered symbol (`Symbol.for(desc)`) the program names.
            crate::codegen_abi::ATOM_KIND_REGISTERED_SYMBOL if !(*key.atom).string.is_null() => {}
            // A module-local symbol: a prototype image's, bound at its bind.
            crate::codegen_abi::ATOM_KIND_BINDING_SYMBOL
                if d.variant == PROTOTYPE_IMAGE_VARIANT
                    || d.variant == crate::codegen_abi::LAYOUT_VARIANT_FUNCTION_CONSTRUCTOR => {}
            _ => return 0,
        }
    }
    // Case 2c: a class family's instances have the class's prototype, and
    // its id is its descriptor record's, unless the descriptor names the
    // instances' prototype itself: `%Object.prototype%` (3, `exports`) or
    // null (1, `require.cache`). The shape's identity is the one record of
    // that link.
    let class_family = d.class_id != 0;
    let proto_id = match d.proto.addr() {
        3 => super::super::shapes::PROTO_ID_DEFAULT,
        1 => super::super::shapes::PROTO_ID_NULL,
        _ if class_family => super::super::shapes::class_proto_id(d.class_id),
        0 => super::super::shapes::PROTO_ID_DEFAULT,
        2 if d.variant == crate::codegen_abi::LAYOUT_VARIANT_FUNCTION_CONSTRUCTOR => {
            match function_proto {
                Some(id) if id != 0 => id,
                _ => return 0,
            }
        }
        fam if fam >= LAYOUT_PROTO_TAG_END => proto_family_serial(d.proto),
        _ => return 0,
    };
    if local != 0 && bound.is_empty() {
        // Reserve the id the registration would take; the bind installs it.
        let proposed = if proto_id == super::super::shapes::PROTO_ID_DEFAULT
            || d.variant == crate::codegen_abi::LAYOUT_VARIANT_FUNCTION_CONSTRUCTOR
        {
            requested
        } else {
            super::super::shapes::allocate_declared_layout_id(proto_id).0
        };
        return match word.compare_exchange(0, proposed, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => (*desc).layout_id,
            Err(_) => (*desc).layout_id,
        };
    }
    #[cfg(any(test, debug_assertions))]
    if is_runtime_layout_word(d.layout_id) {
        RUNTIME_LAYOUT_INSTALLS.with(|n| n.set(n.get() + 1));
    }
    let key_count = keys.len() as u32;
    let slot_count = d.slot_count;
    let rep = d.rep;
    let integrity = d.integrity as u16;
    // Compatibility key arrays are owned by the one authoritative shape
    // record, and are shared by the canonical key trie when names/attrs agree.
    let _no_gc = crate::gc::GcSuppressScope::new();
    // The canonical handle's view: the list and its trie node, which the
    // shape record carries (CKI S1).
    let list_keys = if key_count == 0 {
        super::super::ObjectKeys::NONE
    } else if super::super::image_keys::prepare(keys, d.image_keys) {
        super::super::canonical_keys::static_seed::link_image_list(
            &super::super::canonical_keys::SharedLayout::shape_cache_entry(),
            keys,
            d.image_keys,
        )
        .expect("descriptor image list agrees with its keys and attributes")
        .view()
    } else if let Some(canonical) = (!function)
        .then(|| {
            super::super::canonical_keys::from_static_layout(
                &super::super::canonical_keys::SharedLayout::shape_cache_entry(),
                keys,
                mapped,
            )
        })
        .flatten()
    {
        canonical.view()
    } else {
        let list = super::super::key_attrs::alloc_canonical_key_list(
            key_count,
            true,
            mapped || keys.iter().any(|key| key.attrs != 0),
        );
        let values = crate::array::array_elements_ptr(list);
        let attributes = super::super::key_attrs::keys_attrs(list);
        let mut next = 0;
        for (i, key) in keys.iter().enumerate() {
            // GC_STORE_AUDIT(INIT): unpublished list, under suppression.
            *values.add(i) = if function && (*key.atom).kind == crate::codegen_abi::ATOM_KIND_STRING
            {
                let atom = crate::string::property_atom((*key.atom).string);
                crate::value::JSValue::string_ptr(atom.cast_mut()).bits()
            } else {
                layout_key_word(key, bound, &mut next)
            };
            if !attributes.is_null() {
                super::super::key_attrs::attrs_write(attributes, i as u32, key.attrs, &*key.atom);
                if mapped {
                    super::super::key_attrs::attrs_write_slot(attributes, i as u32, key.slot);
                }
            }
        }
        (*list).length = key_count;
        super::super::canonical_keys::canonicalize_owned(
            &super::super::canonical_keys::SharedLayout::shape_cache_entry(),
            list,
            key_count,
        )
        .view()
    };
    let list = list_keys.arr();
    let summary = super::super::key_attrs::keys_summary(list, key_count) | function_summary;
    // A carried prototype layout is a marked prototype's: its own semantic
    // generation, shared with no other layout.
    let image = d.variant == PROTOTYPE_IMAGE_VARIANT;
    let generation = if image {
        super::super::shapes::fresh_semantic_generation()
    } else {
        0
    };
    if function {
        let word = super::super::shapes::publish_shape_result(
            super::super::shapes::shape_descriptor_intern_with_rep(
                list_keys,
                LayoutFacts {
                    logical_key_count: key_count,
                    live_inline_slot_count: slot_count,
                    semantic_generation: generation,
                    object_kind: kind,
                    hole_count: 0,
                    proto_id,
                },
                summary,
                rep,
                &[],
                None,
                integrity,
            ),
        );
        // A per-evaluation record is NOT an external carrier: the objects born
        // on it (and the prototype they name) keep it live, and it retires
        // with the last of them. The caller holds GC suppression from here to
        // the birth's stamp (function_family_birth::allocate_layout).
        return word.0;
    }
    let proposed = if let Some(id) = existing {
        id
    } else if is_runtime_layout_word(d.layout_id) {
        super::super::shapes::allocate_declared_layout_id(proto_id).0
    } else if lazy {
        super::super::shapes::allocate_declared_layout_for_kind(proto_id, kind).0
    } else if function {
        super::super::shapes::allocate_declared_layout_id(proto_id).0
    } else if proto_id == super::super::shapes::PROTO_ID_DEFAULT
        // A class family keeps its section-ordered identity: a class
        // identity is implied, which a plain id carries. A family linked to
        // null (`require.cache`) names the null identity, which only a
        // null-kind id carries: it takes an allocated one, beside the
        // null-kind word the codegen gave its descriptor.
        || (class_family && proto_id != super::super::shapes::PROTO_ID_NULL)
        || d.variant == crate::codegen_abi::LAYOUT_VARIANT_FUNCTION_CONSTRUCTOR
    {
        requested
    } else {
        super::super::shapes::allocate_declared_layout_id(proto_id).0
    };
    let id = if let Some(id) = existing {
        id
    } else {
        match word.compare_exchange(0, proposed, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => proposed,
            Err(other) => {
                assert!(
                    super::super::shapes::is_shape_id(other),
                    "descriptor identity cell holds a ShapeId"
                );
                other
            }
        }
    };
    install_desc_record(
        desc,
        id,
        list_keys,
        key_count,
        RecordFacts {
            kind,
            proto_id,
            summary,
            generation,
        },
    );
    (*desc).layout_id
}

/// The facts of the record besides its key list.
struct RecordFacts {
    kind: super::super::shapes::ShapeObjectKind,
    proto_id: u64,
    summary: u8,
    generation: u64,
}

/// The record of `desc` under `id` (unless one is present) and its carrier
/// note: the computed walk's and a band descriptor row's one install.
unsafe fn install_desc_record(
    desc: *const PerryLayoutDesc,
    id: u32,
    list_keys: super::super::ObjectKeys,
    key_count: u32,
    RecordFacts {
        kind,
        proto_id,
        summary,
        generation,
    }: RecordFacts,
) {
    if super::super::shapes::shape_descriptor_by_id(ShapeId(id)).is_none() {
        super::super::shapes::install_declared_layout(
            ShapeId(id),
            LayoutWord((*desc).layout_id),
            family_desc_index_plus_one(desc),
            list_keys,
            DeclaredFacts {
                key_count,
                slot_count: (*desc).slot_count,
                kind,
                proto_id,
                summary,
                rep: (*desc).rep,
                integrity: (*desc).integrity as u16,
            },
            generation,
        );
    }
    super::super::shapes::note_external_shape_carrier(
        super::super::shapes::shape_descriptor_for_word(LayoutWord((*desc).layout_id)),
    );
}

/// The family descriptor index (plus one) a descriptor's record carries: a
/// class or literal-birth family's section index, else 0.
unsafe fn family_desc_index_plus_one(desc: *const PerryLayoutDesc) -> u32 {
    if (*desc).class_id != 0 || literal_birth::contains(desc) {
        descriptor_index(desc).map_or(0, |i| i + 1)
    } else {
        0
    }
}

/// The prototype identity of a startup descriptor whose id is its section
/// position (`requested`): `%Object.prototype%` (tag 3 or 0), null (tag 1),
/// or a class family's class prototype. `None` for every other link (a
/// prototype family, a function constructor, a null-linked class family:
/// those draw or allocate their id).
fn requested_proto_id(d: &PerryLayoutDesc) -> Option<u64> {
    match crate::codegen_abi::section_proto_link(d.proto.addr(), d.class_id != 0)? {
        crate::codegen_abi::SectionProtoLink::Default => {
            Some(super::super::shapes::PROTO_ID_DEFAULT)
        }
        crate::codegen_abi::SectionProtoLink::Class => {
            Some(super::super::shapes::class_proto_id(d.class_id))
                .filter(|&id| id != super::super::shapes::PROTO_ID_NULL)
        }
    }
}

/// R-STATIC-BAND S3 (R-DESC-ROW): install the startup descriptors that are
/// rows of the primary's adopted band: each row's key list is its band node
/// (published here, as the walk's link would publish it), its identity its
/// section position. A row whose descriptor is not a plain startup row with
/// a section-position identity is left to the walk, which computes it as
/// before; every installed row returns early in the walk. Returns the rows
/// installed. Under `PERRY_SEED_IMAGE_VERIFY` each installed row's list is
/// linked again by the computed rule, which must reach the row's node.
///
/// # Safety
/// `band` is this agent's adopted band; called before the walk.
pub(crate) unsafe fn birth_band_desc_rows(
    program: &crate::codegen_abi::PerryProgramTableV1,
    band: &crate::codegen_abi::PerryStaticBandV1,
) -> u32 {
    if program.lazy_count != 0 || band.desc_row_count == 0 {
        return 0;
    }
    let (start, end) = layout_bounds();
    let size = std::mem::size_of::<PerryLayoutDesc>();
    let verify = super::super::canonical_keys::seed_image_verifies();
    let mut born = 0;
    let mut copied_rows = 0;
    // R-ROW-IMAGE: the rows' records the driver wrote whole; a vacant one
    // (no present flag) is derived as before.
    let images = band.desc_records();
    for (i, row) in band.desc_rows().iter().enumerate() {
        let image = images
            .and_then(|images| images.get(i))
            .filter(|image| image.flags_and_kind & 1 != 0);
        let addr = row.desc as usize;
        if addr < start || addr >= end || !(addr - start).is_multiple_of(size) {
            continue;
        }
        let desc = row.desc as *mut PerryLayoutDesc;
        let Some(copied) = birth_desc_row(desc, ((addr - start) / size) as u32, row, image) else {
            continue;
        };
        born += 1;
        if verify && copied {
            if let Some(what) = super::super::shapes::born_declared_row_differs(
                LayoutWord((*desc).layout_id),
                row.facts,
            ) {
                super::super::canonical_keys::broken_seed_image(&format!(
                    "a band descriptor row's record differs from the computed one: {what}"
                ));
            }
            copied_rows += 1;
        }
        if verify {
            let d = &*desc;
            let keys = std::slice::from_raw_parts(d.keys, d.key_count as usize);
            let _no_gc = crate::gc::GcSuppressScope::new();
            let linked = super::super::canonical_keys::static_seed::link_image_list(
                &super::super::canonical_keys::SharedLayout::shape_cache_entry(),
                keys,
                d.image_keys,
            )
            .map(|keys| keys.node());
            if linked != Some(row.node) {
                super::super::canonical_keys::broken_seed_image(&format!(
                    "a band descriptor row's node {} is not its computed link's {linked:?}",
                    row.node
                ));
            }
        }
    }
    if verify {
        eprintln!(
            "perry-static-band: descriptor rows verified ({} rows, {born} installed from the band, {copied_rows} records copied from their rows)",
            band.desc_row_count
        );
    }
    born
}

/// One band descriptor row (see [`birth_band_desc_rows`]); `None` leaves it
/// to the walk, with nothing changed. `Some(true)`: its record was copied
/// from the row (R-STATIC-BAND S4.4, R-RECORD-IMAGE: the row carries its
/// finished facts and the record is `Ordinary`, generation 0, no integrity);
/// `Some(false)`: computed from its list.
unsafe fn birth_desc_row(
    desc: *mut PerryLayoutDesc,
    index: u32,
    row: &crate::codegen_abi::PerryBandDescRowV1,
    image: Option<&perry_abi::shape_record::PerryShapeRecordV1>,
) -> Option<bool> {
    let node = row.node;
    use std::sync::atomic::Ordering;
    let d = &*desc;
    if d.family == SENTINEL_FAMILY
        || d.keys.is_null()
        || d.key_count == 0
        || d.layout_id == 0
        || d.variant != 0
        || is_runtime_layout_word(d.layout_id)
        || d.image_keys.is_null()
    {
        return None;
    }
    let requested = layout_id_of_index(index)?;
    let word = &(*desc).shape_id;
    if requested >= super::super::shapes::STATIC_SHAPE_ID_END || word.load(Ordering::Acquire) != 0 {
        return None;
    }
    let (Some(kind), Some(proto_id)) = (declared_kind(d.kind), requested_proto_id(d)) else {
        return None;
    };
    let keys = std::slice::from_raw_parts(d.keys, d.key_count as usize);
    if !super::super::image_keys::prepare(keys, d.image_keys) {
        return None;
    }
    let key_count = d.key_count;
    let _no_gc = crate::gc::GcSuppressScope::new();
    let list_keys = super::super::canonical_keys::static_seed::band_desc_node_keys(
        node,
        d.image_keys,
        key_count,
    )?;
    let list_keys = list_keys.view();
    if word
        .compare_exchange(0, requested, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return None;
    }
    // R-STATIC-BAND S4.4 (R-RECORD-IMAGE): the row's finished record, copied;
    // a row it does not stand for is computed from its list as before.
    if row.flags & crate::codegen_abi::DESC_ROW_RECORD != 0
        && kind == super::super::shapes::ShapeObjectKind::Ordinary
        && d.integrity == 0
        && super::super::shapes::birth_declared_row(
            ShapeId(requested),
            LayoutWord(d.layout_id),
            family_desc_index_plus_one(desc),
            list_keys,
            DeclaredRow {
                key_count,
                slot_count: d.slot_count,
                proto_id,
                rep: d.rep,
            },
            row,
            image,
        )
    {
        return Some(true);
    }
    let summary = super::super::key_attrs::keys_summary(list_keys.arr(), key_count);
    install_desc_record(
        desc,
        requested,
        list_keys,
        key_count,
        RecordFacts {
            kind,
            proto_id,
            summary,
            generation: 0,
        },
    );
    Some(false)
}
