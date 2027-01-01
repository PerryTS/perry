//! ECMAScript Arguments objects, born on the two arguments layouts
//! (`runtime_layouts::ARGUMENTS` kind 13, `ARGUMENTS_STRICT` kind 14).
//!
//! Slot 0 is `length`, 1 `callee` (the function, or the %ThrowTypeError%
//! accessor pair for kind 14), 2 @@iterator (%Array.prototype.values%). The
//! elements follow inline from slot 3 and are not keys: their count is the
//! GcHeader size word (`subclass_elements::ElementsView`). Mapped vs unmapped
//! is no state: an element word that points at a `GC_TYPE_BOX` is a mapped
//! parameter cell, read and written through. Named keys added later never take
//! an inline slot (`layout_desc::route_family_add`, `object_inline_capacity`).

use super::descriptors::{build_accessor_descriptor, build_data_descriptor};
use super::*;
use crate::codegen_abi::LayoutWord;

// The owner of the two arguments layouts: a per-call birth site, no realm
// cell. A program with a function that synthesizes `arguments` reaches it
// (perry-hir realm_reach::scan_lowered), and with it both descriptors and the
// value slot 2 holds.
crate::realm_decl! { "%ArgumentsBirth%", kind = birth_site, births = [Array.prototype.values]; }

use crate::array::subclass_elements::ARGUMENTS_ELEMENTS_OFFSET;

/// What an arguments object's kind says about it: 13 (sloppy, `callee` the
/// function) or 14 (strict, `callee` the %ThrowTypeError% pair). `obj` is
/// valid until the next collection point; callers re-derive after anything
/// that can allocate.
#[derive(Clone, Copy)]
struct ArgumentsState {
    obj: *mut ObjectHeader,
    strict: bool,
}

impl ArgumentsState {
    fn restricted_callee(self) -> bool {
        self.strict
    }

    /// The number of inline elements (from the GcHeader size word).
    unsafe fn element_count(self) -> u32 {
        let gc = crate::gc::header_from_trusted_user_ptr(self.obj.cast());
        arguments_element_count((*gc).size)
    }

    /// Element `index`'s word, when `index` is inside the inline elements.
    unsafe fn element_slot(self, index: u32) -> Option<*mut u64> {
        (index < self.element_count()).then(|| {
            ((self.obj as usize + ARGUMENTS_ELEMENTS_OFFSET) as *mut u64).add(index as usize)
        })
    }

    /// The cell parameter `index` still aliases, if any: the box word in
    /// whichever slot holds property `index` (its element word, or the slot
    /// of own key `index` once a define moved it there). Never allocates.
    unsafe fn mapped_box(self, index: u32) -> Option<*mut crate::r#box::Box> {
        match self.element_slot(index) {
            Some(slot) if *slot != crate::value::TAG_HOLE => box_of_word(*slot),
            _ => box_of_word(key_word(self.obj, own_index_key(self.obj, index)?)),
        }
    }

    /// Break index `index`'s alias: the slot that holds the cell keeps the
    /// cell's current value. Never allocates.
    unsafe fn unmap(self, index: u32) {
        if let Some(slot) = self.element_slot(index)
            && *slot != crate::value::TAG_HOLE
        {
            if let Some(cell) = box_of_word(*slot) {
                store_element_word(self.obj, slot, held_cell_value(cell));
            }
            return;
        }
        let Some(position) = own_index_key(self.obj, index) else {
            return;
        };
        if let Some(cell) = box_of_word(key_word(self.obj, position)) {
            set_key_word(self.obj, position, held_cell_value(cell));
        }
    }
}

/// The value of a mapped parameter's cell, for a slot that keeps it after the
/// alias ends. The cell is the parameter's binding, which a self-append grows
/// in place; this read is the runtime's, not a compiled read of the binding,
/// so it marks a sole-owned string held the way that read would.
unsafe fn held_cell_value(cell: *mut crate::r#box::Box) -> u64 {
    let bits = crate::r#box::js_box_get(cell).to_bits();
    crate::string::addref_heap_string_bits(bits);
    bits
}

/// The key-list position of `obj`'s own named key `index` (a canonical index
/// string), if it has one. Never allocates on the GC heap.
unsafe fn own_index_key(obj: *const ObjectHeader, index: u32) -> Option<u32> {
    let keys_view = crate::object::object_keys(obj);
    let count = keys_view.count();
    if count == 0 {
        return None;
    }
    let keys = keys_view.arr();
    let name = index.to_string();
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    (0..count).find(|&i| {
        let key_val = crate::array::js_array_get(keys, i);
        crate::string::js_string_key_bytes(key_val, &mut sso).is_some_and(|b| b == name.as_bytes())
    })
}

/// The storage word of the key at key-list `position` of `obj`. Never allocates.
unsafe fn key_word(obj: *const ObjectHeader, position: u32) -> u64 {
    crate::object::field_get_set::js_object_get_key_field(obj, position).bits()
}

/// Store the storage word of the key at key-list `position` of `obj`. Never
/// allocates.
unsafe fn set_key_word(obj: *mut ObjectHeader, position: u32, bits: u64) {
    crate::object::field_get_set::store_object_key_field(
        obj,
        crate::object::object_keys(obj).arr(),
        position,
        JSValue::from_bits(bits),
    );
}

/// `defineProperty`'s own-slot store of `value` into a slot of `obj` that
/// holds `current`: when `obj` is an arguments object and `current` is a
/// parameter cell, the value goes into the cell and the slot keeps it
/// (Set(map, P, V)); `true` then. Never allocates.
pub(crate) unsafe fn arguments_store_through_cell(
    obj: *const ObjectHeader,
    current: u64,
    value: f64,
) -> bool {
    if arguments_state(obj).is_none() {
        return false;
    }
    match box_of_word(current) {
        Some(cell) => {
            crate::r#box::js_box_set(cell, value);
            true
        }
        None => false,
    }
}

/// `Object.freeze` of an arguments object: every element gets
/// `writable: false`, which unmaps it (it keeps the cell's value). Never
/// allocates.
pub(crate) unsafe fn arguments_object_unmap_all(obj: *mut ObjectHeader) {
    let Some(state) = arguments_state(obj) else {
        return;
    };
    for index in 0..state.element_count() {
        state.unmap(index);
    }
}

/// Inline element count of an arguments object of GcHeader size `gc_size`.
#[inline]
fn arguments_element_count(gc_size: u32) -> u32 {
    ((gc_size as usize - crate::gc::GC_HEADER_SIZE).saturating_sub(ARGUMENTS_ELEMENTS_OFFSET) / 8)
        as u32
}

/// The parameter cell an element word names, if it is one (a box pointer is
/// never a JS value).
#[inline]
unsafe fn box_of_word(word: u64) -> Option<*mut crate::r#box::Box> {
    if (word >> 48) != 0x7FFD {
        return None;
    }
    let cell = (word & crate::value::POINTER_MASK) as usize;
    crate::value::addr_class::try_read_gc_header(cell)
        .filter(|h| h.obj_type == crate::gc::GC_TYPE_BOX)
        .map(|_| cell as *mut crate::r#box::Box)
}

/// Store an element word of a live arguments object. Never allocates.
#[inline]
unsafe fn store_element_word(obj: *mut ObjectHeader, slot: *mut u64, bits: u64) {
    // GC_STORE_AUDIT(BARRIERED): element word of a live object; the slot barrier follows.
    crate::gc::satb_pre_store(slot as *const u64);
    slot.write(bits);
    crate::gc::runtime_write_barrier_slot(obj as usize, slot as usize, bits);
}

/// Element `index`'s value when it is a present inline element (a mapped
/// element reads its cell). Never allocates.
unsafe fn present_element(state: ArgumentsState, index: u32) -> Option<f64> {
    let word = *state.element_slot(index)?;
    if word == crate::value::TAG_HOLE {
        return None;
    }
    Some(match box_of_word(word) {
        Some(cell) => crate::r#box::js_box_get(cell),
        None => f64::from_bits(word),
    })
}

/// `[[Set]]` of a present inline element (through its cell when mapped).
/// `false` when `index` is not one, or the object is frozen: the caller's
/// general path answers. Never allocates.
unsafe fn write_present_element(obj: *mut ObjectHeader, index: u32, value: f64) -> bool {
    let Some(state) = arguments_state(obj) else {
        return false;
    };
    let Some(slot) = state.element_slot(index) else {
        return false;
    };
    let word = *slot;
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if word == crate::value::TAG_HOLE || (*gc)._reserved & crate::gc::OBJ_FLAG_FROZEN != 0 {
        return false;
    }
    match box_of_word(word) {
        Some(cell) => crate::r#box::js_box_set(cell, value),
        None => store_element_word(obj, slot, value.to_bits()),
    }
    true
}

/// `obj`'s arguments state, from its kind. Never allocates.
/// `obj` may be any pointer a probe was handed: a non-object, a handle, or an
/// ordinary object without the arguments identity all answer `None`.
///
/// # Safety
/// `obj` is a live heap address or arbitrary non-pointer bits (the
/// `try_read_gc_header` contract).
#[inline]
unsafe fn arguments_state(obj: *const ObjectHeader) -> Option<ArgumentsState> {
    let header = crate::value::addr_class::try_read_gc_header(obj as usize)?;
    if crate::gc_type_is_not_object!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    if header._reserved & crate::gc::OBJ_FLAG_ARGUMENTS == 0 {
        return None;
    }
    arguments_state_of_flagged(obj)
}

/// [`arguments_state`] for an object whose caller already read a live,
/// unforwarded object header carrying `OBJ_FLAG_ARGUMENTS`. Its birth word
/// names the kind; only an object that left it asks its shape record.
#[inline]
unsafe fn arguments_state_of_flagged(obj: *const ObjectHeader) -> Option<ArgumentsState> {
    let strict = match birth_word_strict((*obj).parent_class_id) {
        Some(strict) => strict,
        None => arguments_kind_of_record(obj)?,
    };
    Some(ArgumentsState {
        obj: obj as *mut ObjectHeader,
        strict,
    })
}

/// The kind (`Some(strict)`) a RAW header word names when it is one of the
/// two arguments birth words, `None` for every other word.
///
/// The birth stamps exactly its kind's constant word (`alloc_arguments_layout`).
/// An added key installs an overflow, which sets the shadow bit
/// (`overflow::shadowed`), and a delete, a redefinition or a prototype edit
/// restamps another word. So the raw word equal to a birth word is the whole
/// proof of the exact birth layout with no overflow: `length`, `callee` and
/// @@iterator own data in slots 0..2, the inline elements after them.
#[inline(always)]
fn birth_word_strict(word: u32) -> Option<bool> {
    if word == crate::object::runtime_layouts::ARGUMENTS::WORD {
        Some(false)
    } else if word == crate::object::runtime_layouts::ARGUMENTS_STRICT::WORD {
        Some(true)
    } else {
        None
    }
}

/// The kind of a flagged object off its birth word (a key deleted or
/// redefined, an overflow installed, a prototype edited): its shape record's.
#[cold]
#[inline(never)]
unsafe fn arguments_kind_of_record(obj: *const ObjectHeader) -> Option<bool> {
    let record = crate::object::shapes::shape_record_for_word(LayoutWord((*obj).shape_word()))?;
    if record.kind_is(crate::object::shapes::ShapeObjectKind::Arguments) {
        Some(false)
    } else if record.kind_is(crate::object::shapes::ShapeObjectKind::ArgumentsStrict) {
        Some(true)
    } else {
        None
    }
}

/// The descriptor an arguments object of this kind is born on.
fn arguments_desc(strict: bool) -> *const crate::object::layout_desc::PerryLayoutDesc {
    if strict {
        crate::object::runtime_layouts::ARGUMENTS_STRICT::desc()
    } else {
        crate::object::runtime_layouts::ARGUMENTS::desc()
    }
}

#[cfg(test)]
pub(crate) fn test_clear_arguments_object_roots() {
    crate::array::note_realm_restricted_callee_pair(0);
}

/// The realm's restricted-`callee` accessor pair (a realm intrinsic, built
/// with the first strict arguments object). A pair is immutable once built
/// (`accessor_pair::pair_new` is its only writer) and `callee` is
/// non-configurable, so one pair serves every strict arguments object.
fn restricted_callee_pair() -> *mut ArrayHeader {
    let cached = crate::array::realm_restricted_callee_pair_addr();
    if cached != 0 {
        return cached as *mut ArrayHeader;
    }
    let thrower = thrower_closure_value();
    let pair = unsafe {
        super::accessor_pair::pair_new(super::accessor_pair::pair_from(&AccessorDescriptor {
            get: thrower.to_bits(),
            set: thrower.to_bits(),
        }))
    };
    // GC_STORE_AUDIT(ROOT): the realm-intrinsic scanner rewrites this cell.
    crate::array::note_realm_restricted_callee_pair(pair as usize);
    pair
}

/// Test-only: the box parameter `index` of `obj` aliases.
#[cfg(test)]
pub(crate) fn test_arguments_mapped_box(obj: *const ObjectHeader, index: u32) -> Option<usize> {
    unsafe { arguments_state(obj).and_then(|state| state.mapped_box(index)) }
        .map(|cell| cell as usize)
}

/// Test-only: the mapping array a sloppy mapped object's tail points at.
#[cfg(test)]
pub(crate) fn test_arguments_mapping_array(obj: *const ObjectHeader) -> Option<usize> {
    let state = unsafe { arguments_state(obj) }?;
    (0..unsafe { state.element_count() })
        .any(|i| unsafe { state.mapped_box(i) }.is_some())
        .then_some(obj as usize)
}

fn key_name(key: *const crate::StringHeader) -> Option<String> {
    if key.is_null() || (key as usize) < 0x10000 {
        return None;
    }
    unsafe {
        let name_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let name_len = (*key).byte_len as usize;
        std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len))
            .ok()
            .map(|s| s.to_string())
    }
}

fn intern_key(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

extern "C" fn arguments_throw_type_error(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    super::throw_object_type_error(super::global_this::RESTRICTED_ACCESS);
}

pub(super) const THROWER_FROZEN_FLAGS: u16 =
    crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND;

pub(super) fn thrower_closure_value() -> f64 {
    let closure = crate::closure::js_closure_alloc_singleton(
        crate::fn_info!(#[realm("%ThrowTypeError%", integrity = frozen, effects = { returns(never) }, spec = {name = ""}, emit = metadata(realm_thrower_public))] export crate::object::arguments::arguments_throw_type_error, 0; with_name("get arguments"), with_declared(0)),
    );
    // #10509: configure the per-thread singleton once, not per strict call.
    // The frozen bits are the last step below and live in the closure's own
    // header; every side table the earlier steps write (closure props,
    // descriptor attrs, builtin-closure metadata) is rekeyed when the closure
    // moves, so a set bit means the whole configuration is still in place.
    if !closure.is_null()
        && unsafe { crate::value::addr_class::try_read_tracked_gc_header(closure as usize) }
            .is_some_and(|gc| unsafe {
                (*gc.as_ptr())._reserved & THROWER_FROZEN_FLAGS == THROWER_FROZEN_FLAGS
            })
    {
        return crate::value::js_nanbox_pointer(closure as i64);
    }
    super::native_module::set_bound_native_closure_name(closure, realm_thrower_public!(name));
    super::native_module::set_builtin_closure_length(closure as usize, 0);
    super::native_module::set_builtin_closure_non_constructable(closure as usize);
    let frozen = PropertyAttrs::new(false, false, false);
    set_property_attrs(closure as usize, "name".to_string(), frozen);
    set_property_attrs(closure as usize, "length".to_string(), frozen);
    if !closure.is_null() {
        unsafe {
            if let Some(gc) = crate::value::addr_class::try_read_tracked_gc_header(closure as usize)
            {
                (*gc.as_ptr())._reserved |= THROWER_FROZEN_FLAGS;
            }
        }
    }
    crate::value::js_nanbox_pointer(closure as i64)
}

/// The attribute entry of a mapped/sloppy arguments object's `length` and
/// `callee`: `{ writable: true, enumerable: false, configurable: true }`.
#[unsafe(no_mangle)]
pub extern "C" fn js_arguments_object_alloc(
    raw_args: f64,
    callee: f64,
    restricted_callee: i32,
) -> *mut ObjectHeader {
    arguments_object_alloc(raw_args, callee, restricted_callee != 0, 0)
}

/// A sloppy MAPPED arguments object (#11506): [`js_arguments_object_alloc`]
/// with an unrestricted `callee`, plus room for `mapped_count` parameter
/// aliases, which the prologue then fills with
/// [`js_arguments_object_map_index`]. CreateMappedArgumentsObject maps only
/// the indices the call actually passed (`index < len`), so the room is
/// `min(mapped_count, len)`.
///
/// The room is allocated HERE and never in `map_index`: the prologue holds
/// the object in a bare register across its `map_index` calls, so those
/// calls must not be able to collect.
#[unsafe(no_mangle)]
pub extern "C" fn js_arguments_object_alloc_mapped(
    raw_args: f64,
    callee: f64,
    mapped_count: u32,
) -> *mut ObjectHeader {
    arguments_object_alloc(raw_args, callee, false, mapped_count)
}

fn arguments_object_alloc(
    raw_args: f64,
    callee: f64,
    restricted_callee: bool,
    mapped_count: u32,
) -> *mut ObjectHeader {
    // R-ARGS-BIRTH: the call's own plain dense bundle, born young, is stores only.
    if let Some(obj) = unsafe { arguments_birth_from_bundle(raw_args, callee, restricted_callee) } {
        return obj;
    }
    arguments_object_alloc_general(raw_args, callee, restricted_callee, mapped_count)
}

/// R-ARGS-BIRTH, the input half: `raw_args` is an honest pointer to a plain
/// dense Array (its header read once, as every honest value read does), so
/// its first `length` element words are the values and no read can run code.
/// An arguments object passed in is no Array (`GC_TYPE_OBJECT`) and takes the
/// general path, as does every other input. Never collects.
///
/// # Safety
/// `raw_args` is the synthetic parameter's value at body entry.
#[inline(always)]
pub(super) unsafe fn arguments_birth_from_bundle(
    raw_args: f64,
    callee: f64,
    restricted_callee: bool,
) -> Option<*mut ObjectHeader> {
    let header = crate::value::addr_class::pointer_value_header(raw_args.to_bits())?;
    let arr = (raw_args.to_bits() & crate::value::POINTER_MASK) as *const ArrayHeader;
    let len = plain_dense_elements_of(arr, header)?;
    arguments_birth_young(
        len,
        callee,
        restricted_callee,
        crate::array::array_elements_ptr(arr) as *const u64,
    )
}

/// R-ARGS-BIRTH: an arguments object of `len` elements on the young bump arm
/// is fixed by its kind's descriptor (header image and `_reserved` facts, the
/// constant birth word, the three named slots); only `length`, `callee` and
/// the element words vary. Nothing collects between the bump and the last
/// store, so no value needs a handle and the newborn is young (no old-gen
/// carrier, no remembered-set rebuild). `None` where any precondition the
/// general birth would establish is missing: the realm intrinsics a newborn
/// names are not built, the kind's layout is not installed in this agent
/// yet, or the bump arm refuses.
///
/// # Safety
/// `elements` points at `len` plain value words that stay valid while
/// nothing collects.
#[inline(always)]
unsafe fn arguments_birth_young(
    len: u32,
    callee: f64,
    restricted_callee: bool,
    elements: *const u64,
) -> Option<*mut ObjectHeader> {
    // Far below the bump arm's size cap: the image's size word cannot wrap.
    if len > 1024 {
        return None;
    }
    let values = crate::array::realm_array_values_addr_inline();
    let callee_bits = if restricted_callee {
        crate::array::realm_restricted_callee_pair_addr() as u64
    } else {
        callee.to_bits()
    };
    if values == 0 || callee_bits == 0 {
        return None;
    }
    // R-ARGS-CONST: the word and the facts are constants of the kind's
    // declaration; the one per-agent question is whether its shape is
    // installed here (the general birth installs it).
    let (desc, word, facts) = if restricted_callee {
        (
            crate::object::runtime_layouts::ARGUMENTS_STRICT::desc(),
            crate::object::runtime_layouts::ARGUMENTS_STRICT::WORD,
            crate::object::runtime_layouts::ARGUMENTS_STRICT::BIRTH_FACTS,
        )
    } else {
        (
            crate::object::runtime_layouts::ARGUMENTS::desc(),
            crate::object::runtime_layouts::ARGUMENTS::WORD,
            crate::object::runtime_layouts::ARGUMENTS::BIRTH_FACTS,
        )
    };
    if !crate::object::layout_desc::runtime_layout_installed(word) {
        return None;
    }
    debug_assert_eq!(
        crate::object::layout_desc::layout_word_if_installed(desc),
        Some(word)
    );
    debug_assert_eq!(
        crate::object::layout_desc::layout_birth_facts(&*desc),
        facts,
        "a runtime layout's birth facts are its declaration's"
    );
    let slots = 3 + len;
    let mut image = std::mem::transmute::<u64, crate::gc::GcHeader>(
        crate::object::layout_desc::layout_gc_header_word(slots),
    );
    image._reserved = facts | crate::gc::OBJ_FLAG_ARGUMENTS;
    let image = std::mem::transmute::<crate::gc::GcHeader, u64>(image);
    let obj = crate::arena::try_bump_young_object(image).cast::<ObjectHeader>();
    if obj.is_null() {
        return None;
    }
    // GC_STORE_AUDIT(INIT): unpublished young newborn; every slot is written
    // below and nothing can collect until the return.
    std::ptr::write(
        obj,
        ObjectHeader {
            class_id: (*desc).class_id,
            parent_class_id: word,
            meta: std::ptr::null_mut(),
            #[cfg(target_pointer_width = "32")]
            _slot_alignment_padding: 0,
        },
    );
    let fields = crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj));
    // GC_STORE_AUDIT(INIT): slots of the unpublished young newborn above; nothing can collect or trace it before the return.
    fields.write((len as f64).to_bits());
    fields.add(1).write(if restricted_callee {
        crate::value::js_nanbox_pointer(callee_bits as i64).to_bits()
    } else {
        callee_bits
    });
    // GC_STORE_AUDIT(INIT): same unpublished young newborn; no collection runs before the return.
    fields
        .add(2)
        .write(crate::value::js_nanbox_pointer(values as i64).to_bits());
    std::ptr::copy_nonoverlapping(elements, fields.add(3), len as usize);
    debug_assert!(!crate::arena::pointer_in_old_gen(obj as usize));
    debug_assert_eq!(
        birth_word_strict((*obj).parent_class_id),
        Some(restricted_callee),
        "an arguments object is born on its kind's birth word"
    );
    Some(obj)
}

/// The complete birth: any input, any arena arm (can collect).
#[inline(never)]
pub(super) fn arguments_object_alloc_general(
    raw_args: f64,
    callee: f64,
    restricted_callee: bool,
    mapped_count: u32,
) -> *mut ObjectHeader {
    let addr = crate::value::js_nanbox_get_pointer(raw_args) as *const ObjectHeader;
    if is_arguments_object(addr) {
        // The immutable body info selected exactly this birth ABI. Its object
        // is already rooted in the synthetic parameter slot at body entry.
        return addr as *mut ObjectHeader;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_ptr = crate::array::clean_arr_ptr(
        crate::value::js_nanbox_get_pointer(raw_args) as *const ArrayHeader
    );

    // A plain dense input (no hole, no element descriptor: the call's own
    // bundle) cannot run code on a read, so its elements are copied once,
    // straight into the newborn's slots, after the last allocation. The
    // resolved Array is what stays rooted (a stale forwarded word is not).
    if !arr_ptr.is_null()
        && let Some(len) = unsafe { plain_dense_elements(arr_ptr) }
    {
        let array = scope.root_raw_mut_ptr(arr_ptr as *mut ArrayHeader);
        return arguments_object_birth(
            len,
            callee,
            restricted_callee,
            mapped_count,
            ArgumentsSource::Array(&array),
        );
    }
    let len = if arr_ptr.is_null() {
        0
    } else {
        crate::array::js_array_length(arr_ptr)
    };
    let raw_args = scope.root_nanbox_f64(raw_args);
    let callee = scope.root_nanbox_f64(callee);
    // Snapshot before birth: even a descriptor-bearing input Array can run
    // getters. Every earlier value remains rooted across the next read.
    let values: crate::gc::RootedSlice = (0..len)
        .map(|i| {
            let arr = crate::array::clean_arr_ptr(crate::value::js_nanbox_get_pointer(
                raw_args.get_nanbox_f64(),
            ) as *const ArrayHeader);
            scope.root_nanbox_f64(f64::from_bits(crate::array::js_array_get(arr, i).bits()))
        })
        .collect();
    arguments_object_alloc_rooted(
        &values,
        callee.get_nanbox_f64(),
        restricted_callee,
        mapped_count,
    )
}

/// Birth straight from the caller's rooted values; no rest Array.
pub(crate) fn arguments_object_alloc_rooted(
    values: &[crate::gc::RuntimeHandle<'_>],
    callee: f64,
    restricted_callee: bool,
    mapped_count: u32,
) -> *mut ObjectHeader {
    let len = u32::try_from(values.len()).expect("arguments length fits u32");
    arguments_object_birth(
        len,
        callee,
        restricted_callee,
        mapped_count,
        ArgumentsSource::Handles(values),
    )
}

/// Where a newborn arguments object's element values are read from, once,
/// after its last allocation.
#[derive(Clone, Copy)]
enum ArgumentsSource<'a, 'h> {
    /// The caller's rooted values.
    Handles(&'a [crate::gc::RuntimeHandle<'h>]),
    /// A rooted plain dense Array (`plain_dense_elements`): its first `len`
    /// element words are the values.
    Array(&'a crate::gc::RuntimeHandle<'h>),
}

/// `arr` (a resolved Array) holds plain element words only: no element
/// descriptor and no hole, so reading them raw is exactly `[[Get]]` and no
/// read can run code or allocate. Answers its length then.
unsafe fn plain_dense_elements(arr: *const ArrayHeader) -> Option<u32> {
    let header = crate::value::addr_class::try_read_gc_header(arr as usize)?;
    plain_dense_elements_of(arr, header)
}

/// [`plain_dense_elements`] with `arr`'s header already read.
#[inline(always)]
unsafe fn plain_dense_elements_of(
    arr: *const ArrayHeader,
    header: &crate::gc::GcHeader,
) -> Option<u32> {
    let len = (*arr).length;
    if crate::gc_type_is_not_array!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || len > (*arr).capacity
        || crate::array::array_has_element_descriptors_resolved(arr)
    {
        return None;
    }
    let elements = crate::array::array_elements_ptr(arr) as *const u64;
    (0..len as usize)
        .all(|i| *elements.add(i) != crate::value::TAG_HOLE)
        .then_some(len)
}

fn arguments_object_birth(
    len: u32,
    callee: f64,
    restricted_callee: bool,
    _mapped_count: u32,
    source: ArgumentsSource<'_, '_>,
) -> *mut ObjectHeader {
    // The two realm intrinsics a newborn names (slot 2's value, and the strict
    // `callee` pair) are built before the allocation if they are not yet; both
    // are realm roots the collector rewrites, so they are READ after it and
    // need no handle of their own. The only value held across the allocation
    // is the sloppy `callee`.
    if crate::array::realm_array_values_unbuilt() {
        // Array's birth builds it (a lazy family: the realm alone does not).
        crate::array::intrinsic_prototype_addr(crate::object::BuiltinConstructorIdentity::Array);
    }
    if restricted_callee {
        let _ = restricted_callee_pair();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let callee = (!restricted_callee).then(|| scope.root_nanbox_f64(callee));
    let slots = 3 + len as usize;
    // The one allocation: the three named slots and the `len` elements, on the
    // kind's layout (header and descriptor flag from the descriptor). Every
    // slot is written below before anything can collect.
    let obj = unsafe {
        crate::object::layout_desc::alloc_arguments_layout(arguments_desc(restricted_callee), slots)
    };
    unsafe {
        let header = crate::gc::header_from_trusted_user_ptr(obj.cast()).cast_mut();
        (*header)._reserved |= crate::gc::OBJ_FLAG_ARGUMENTS;
        let fields = crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj));
        let callee_bits = match &callee {
            Some(callee) => callee.get_nanbox_f64().to_bits(),
            None => crate::value::js_nanbox_pointer(
                crate::array::realm_restricted_callee_pair_addr() as i64,
            )
            .to_bits(),
        };
        let values = crate::array::realm_array_values_addr();
        // GC_STORE_AUDIT(INIT): newborn slots; rooted values; stores cannot collect.
        fields.write((len as f64).to_bits());
        fields.add(1).write(callee_bits);
        fields.add(2).write(if values == 0 {
            crate::value::TAG_UNDEFINED
        } else {
            crate::value::js_nanbox_pointer(values as i64).to_bits()
        });
        let elements = fields.add(3);
        match source {
            ArgumentsSource::Handles(values) => {
                for (i, value) in values.iter().enumerate() {
                    // GC_STORE_AUDIT(INIT): rooted values; stores cannot collect.
                    elements.add(i).write(value.get_nanbox_f64().to_bits());
                }
            }
            ArgumentsSource::Array(array) => {
                // GC_STORE_AUDIT(INIT): the rooted Array's plain element words
                // (checked before birth; nothing ran since); stores cannot collect.
                array.with_mut_ptr::<ArrayHeader, _>(|arr| {
                    std::ptr::copy_nonoverlapping(
                        crate::array::array_elements_ptr(arr) as *const u64,
                        elements,
                        len as usize,
                    )
                });
            }
        }
        crate::object::rebuild_object_field_layout(obj, slots);
        debug_assert_eq!(
            birth_word_strict((*obj).parent_class_id),
            Some(restricted_callee),
            "an arguments object is born on its kind's birth word"
        );
    }
    obj
}

/// #10509: `arguments[key]` in a function whose Arguments object codegen
/// elided (`perry-codegen` `codegen/arguments.rs`, `ArgumentsElision::Reads`).
///
/// `raw_args` is the marked Array the caller bundled — the exact input
/// [`js_arguments_object_alloc`] would have copied. An own element (a
/// canonical array index below the bundle's length) reads through the same
/// `clean_arr_ptr` / `js_array_length` / `js_array_get` sequence that alloc
/// uses, so it is the value the object's field would have held. Every other
/// key — `"callee"`, a symbol, a string, a fractional, negative or
/// out-of-range number, an INT32-tagged value, or a hole element — answers
/// `TAG_HOLE`, which no JS read produces, and the caller takes
/// [`js_arguments_bundle_get_slow`]. Cannot allocate, throw, or run user code.
#[unsafe(no_mangle)]
pub extern "C" fn js_arguments_bundle_index_get(raw_args: f64, key: f64) -> f64 {
    let not_own_element = f64::from_bits(crate::value::TAG_HOLE);
    // Only an exact non-negative integer below 2^32 - 1 is an array index. A
    // NaN-boxed key is a NaN, so it fails the range test; -0 names index 0.
    if !(key >= 0.0 && key < u32::MAX as f64) {
        return not_own_element;
    }
    let index = key as u32;
    if index as f64 != key {
        return not_own_element;
    }
    let raw = crate::value::js_nanbox_get_pointer(raw_args) as *const ArrayHeader;
    // Admit the snapshot once. Re-entering clean_arr_ptr and then
    // array_receiver_gc_tag repeated ownership classification for every
    // read, even though both establish the same live Array header fact.
    // Forwarded or descriptor-bearing inputs keep the complete getter below.
    unsafe {
        if let Some(header) = crate::value::addr_class::try_read_gc_header(raw as usize)
            && crate::gc_type_is_array!(header.obj_type)
            && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
            && !crate::array::array_has_element_descriptors_resolved(raw)
            && (*raw).length <= (*raw).capacity
            && (*raw).capacity as usize <= crate::array::array_physical_capacity(raw)
        {
            if index >= (*raw).length {
                return not_own_element;
            }
            return *(crate::array::array_elements_ptr(raw) as *const f64).add(index as usize);
        }
    }
    let arr = crate::array::clean_arr_ptr(raw);
    if arr.is_null() {
        return not_own_element;
    }
    if index >= crate::array::js_array_length(arr) {
        return not_own_element;
    }
    f64::from_bits(crate::array::js_array_get(arr, index).bits())
}

/// #10509: the cold half of [`js_arguments_bundle_index_get`]. Builds the
/// Arguments object the prologue would have built (`callee_wrapper`, when
/// non-null, is the info of the function whose singleton closure is `callee`) and
/// performs an ordinary `obj[key]` on it, so a non-element key sees the real
/// object's `callee`, `length`, `Symbol.iterator` and `Object.prototype`
/// surface. The object is not kept: codegen only takes this path for a
/// function that never observes the object's identity.
#[unsafe(no_mangle)]
pub extern "C" fn js_arguments_bundle_get_slow(
    raw_args: f64,
    key: f64,
    callee: f64,
    callee_wrapper: *const crate::closure::JsFunctionInfo,
    restricted_callee: i32,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let raw_args = scope.root_nanbox_f64(raw_args);
    let key = scope.root_nanbox_f64(key);
    let callee = if callee_wrapper.is_null() {
        callee
    } else {
        let closure = crate::closure::js_closure_alloc_singleton(callee_wrapper);
        crate::value::js_nanbox_pointer(closure as i64)
    };
    let obj = js_arguments_object_alloc(raw_args.get_nanbox_f64(), callee, restricted_callee);
    crate::value::js_dyn_index_get(
        crate::value::js_nanbox_pointer(obj as i64),
        key.get_nanbox_f64(),
    )
}

/// R-ARGV: write the element count of an argument bundle and its first `width`
/// elements, `undefined` past the end, to the words at `out`.
///
/// # Safety
/// `out` has room for `1 + width` words. The words are not roots: the emitted
/// adapter passes them to the body, which copies them on entry.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_arguments_bundle_values(raw_args: f64, width: u32, out: *mut f64) {
    let raw = crate::value::js_nanbox_get_pointer(raw_args) as *const ArrayHeader;
    // The length read is the last step that can collect; the elements are
    // read from the array it leaves behind.
    let length = crate::array::js_array_length(raw);
    let arr = crate::array::clean_arr_ptr(raw);
    // GC_STORE_AUDIT(STACK): `out` is the adapter's own frame.
    out.write(f64::from(length));
    for i in 0..width {
        let value = if i < length {
            f64::from_bits(crate::array::js_array_get(arr, i).bits())
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        };
        // GC_STORE_AUDIT(STACK): `out` is the adapter's own frame.
        out.add(i as usize + 1).write(value);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arguments_object_map_index(
    obj: *mut ObjectHeader,
    index: u32,
    box_ptr: *mut crate::r#box::Box,
) {
    if obj.is_null() || box_ptr.is_null() {
        return;
    }
    // Never allocates: the prologue holds `obj` in a bare register across
    // these calls. Only an index the call passed (inside the inline elements)
    // is mapped (CreateMappedArgumentsObject); the element word becomes the
    // parameter's cell, a traced pointer edge stored with the slot barrier.
    unsafe {
        let Some(state) = arguments_state(obj) else {
            return;
        };
        if state.strict {
            return;
        }
        let Some(slot) = state.element_slot(index) else {
            return;
        };
        if *slot == crate::value::TAG_HOLE {
            return;
        }
        let bits = crate::value::POINTER_TAG | (box_ptr as u64 & crate::value::POINTER_MASK);
        store_element_word(obj, slot, bits);
    }
}

pub(crate) fn is_arguments_object(obj: *const ObjectHeader) -> bool {
    if obj.is_null() {
        return false;
    }
    let found = unsafe { arguments_state(obj) }.is_some();
    // The private identity must also revoke ordinary shape-keyed read proofs.
    debug_assert!(
        !found
            || unsafe {
                crate::object::proto_validity::object_is_exotic_read_receiver(obj as usize)
            },
        "arguments identity did not revoke ordinary read proofs"
    );
    found
}

/// The birth word of an arguments object's meta record as (length, birth
/// LayoutWord), or `None` when the object has no record.
#[cfg(test)]
pub(crate) unsafe fn test_arguments_birth_word(obj: *const ObjectHeader) -> Option<(u32, u32)> {
    let state = arguments_state(obj)?;
    Some((state.element_count(), (*obj).shape_word()))
}

/// The inline element count of an arguments object on its exact birth
/// layout ([`birth_word_strict`]), `None` otherwise. The birth word proves
/// all indexed properties remain own data slots. Value stores do not weaken
/// it; added keys, deletes, descriptors and prototype edits do.
///
/// # Safety
/// As [`arguments_state`].
unsafe fn born_arguments_len(obj: *const ObjectHeader) -> Option<u32> {
    let header = crate::value::addr_class::try_read_gc_header(obj as usize)?;
    if crate::gc_type_is_not_object!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || header._reserved & crate::gc::OBJ_FLAG_ARGUMENTS == 0
    {
        return None;
    }
    birth_word_strict((*obj).parent_class_id)?;
    Some(arguments_element_count(header.size))
}

/// `obj[index]` in line for an object on an exact birth word
/// ([`birth_word_strict`]): the element word itself when `index` is below the
/// element count of `gc_size` (the GcHeader size the caller already read) and
/// the word is a plain value (neither the hole nor a pointer, which may be a
/// parameter cell). `None` sends every other case to
/// [`arguments_object_index_of_flagged`]. Reads only.
///
/// # Safety
/// As [`arguments_object_index_of_flagged`]; `gc_size` is `obj`'s header size.
#[inline(always)]
pub(crate) unsafe fn arguments_born_plain_element(
    obj: *const ObjectHeader,
    gc_size: u32,
    index: u32,
) -> Option<f64> {
    birth_word_strict((*obj).parent_class_id)?;
    if index >= arguments_element_count(gc_size) {
        return None;
    }
    let word = *((obj as usize + ARGUMENTS_ELEMENTS_OFFSET) as *const u64).add(index as usize);
    (word != crate::value::TAG_HOLE && (word >> 48) != 0x7FFD).then_some(f64::from_bits(word))
}

/// `obj[index]` read by the element path from the object's word alone: the
/// caller holds a live, unforwarded object header with `OBJ_FLAG_ARGUMENTS`.
/// Answers an element the exact birth layout still proves own data (mapped
/// indices read their cell); every other index is the caller's general path.
/// Never allocates, throws or runs user code.
#[inline]
pub(crate) unsafe fn arguments_object_index_of_flagged(
    obj: *const ObjectHeader,
    index: u32,
) -> Option<f64> {
    present_element(arguments_state_of_flagged(obj)?, index)
}

/// `arguments.length` from its fixed slot while the object keeps its exact
/// birth layout (own data `length` in named slot 0); `None` otherwise.
///
/// # Safety
/// `obj` is a live, unforwarded ordinary object whose shape record has an
/// arguments kind (the `length` probe's receiver).
#[inline]
pub(crate) unsafe fn arguments_born_length(obj: *const ObjectHeader) -> Option<f64> {
    birth_word_strict((*obj).parent_class_id)?;
    Some(born_arguments_length_value(obj))
}

/// Named slot 0 (`length`) of an arguments object on its birth layout: the
/// first slot behind the header, at the offset the codegen read arm bakes in.
unsafe fn born_arguments_length_value(obj: *const ObjectHeader) -> f64 {
    *((obj as usize + crate::codegen_abi::ARGUMENTS_LENGTH_OFFSET) as *const f64)
}
const _: () =
    assert!(crate::codegen_abi::ARGUMENTS_LENGTH_OFFSET == core::mem::size_of::<ObjectHeader>());

/// Borrow the caller's unchanged list after the exact layout proof. A mapped
/// list must read its cells instead. The borrower enters the callee before
/// anything can collect, and call dispatch roots/spills every supplied value
/// before its first allocation.
pub(crate) unsafe fn arguments_object_born_slice<'a>(
    obj: *const ObjectHeader,
) -> Option<&'a [f64]> {
    let born_len = born_arguments_len(obj)?;
    let length = born_arguments_length_value(obj);
    if !length.is_finite() || length < 0.0 || length > born_len as f64 {
        return None;
    }
    let n = length.floor() as usize;
    let elements = (obj as usize + ARGUMENTS_ELEMENTS_OFFSET) as *const u64;
    for i in 0..n {
        let word = *elements.add(i);
        if word == crate::value::TAG_HOLE || box_of_word(word).is_some() {
            return None;
        }
    }
    Some(std::slice::from_raw_parts(elements.cast::<f64>(), n))
}

pub(crate) unsafe fn arguments_object_get_index(
    obj: *const ObjectHeader,
    index: u32,
) -> Option<f64> {
    if !is_arguments_object(obj) {
        return None;
    }
    if let Some(value) = arguments_state(obj).and_then(|state| present_element(state, index)) {
        return Some(value);
    }
    // Interning the key allocates, and `obj` is dereferenced after it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_const_ptr(obj);
    let key = intern_key(&index.to_string());
    Some(obj_h.with_const_ptr(|obj| js_object_get_field_by_name_f64(obj, key)))
}

pub(crate) unsafe fn arguments_object_set_index(
    obj: *mut ObjectHeader,
    index: u32,
    value: f64,
    strict: i32,
) -> Option<f64> {
    if !is_arguments_object(obj) {
        return None;
    }
    if write_present_element(obj, index, value) {
        return Some(value);
    }
    // Interning the key allocates; `obj` and `value` are used after it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_mut_ptr(obj);
    let value_h = scope.root_nanbox_f64(value);
    crate::gc::collection_point("arguments.index_key");
    let key = intern_key(&index.to_string());
    if obj_h.with_mut_ptr(|obj| arguments_object_set_field(obj, key, value_h.get_nanbox_f64())) {
        return Some(value_h.get_nanbox_f64());
    }
    // Interning the key can move both operands. Only non-arguments receivers
    // can decline the store and let the caller reuse its original operands.
    let target =
        obj_h.with_const_ptr(|p: *const ObjectHeader| crate::value::js_nanbox_pointer(p as i64));
    Some(crate::proxy::js_put_value_set(
        target,
        crate::value::js_nanbox_string(key as i64),
        value_h.get_nanbox_f64(),
        target,
        strict,
    ))
}

pub(crate) fn arguments_object_to_string_tag(value: f64) -> Option<f64> {
    let ptr = crate::value::js_nanbox_get_pointer(value) as *const ObjectHeader;
    if !is_arguments_object(ptr) {
        return None;
    }
    let bytes = b"[object Arguments]";
    let s = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    Some(crate::value::js_nanbox_string(s as i64))
}

pub(crate) unsafe fn arguments_object_get_field(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    let name = key_name(key)?;
    let state = arguments_state(obj)?;
    let mapped_box = super::canonical_array_index(&name).and_then(|idx| {
        if super::own_key_present(obj as *mut ObjectHeader, key) {
            state.mapped_box(idx)
        } else {
            None
        }
    });

    if name == "callee" && state.restricted_callee() {
        arguments_throw_type_error(std::ptr::null(), crate::closure::JsThis::UNDEFINED);
    }
    if let Some(box_ptr) = mapped_box {
        let value = crate::r#box::js_box_get(box_ptr);
        return Some(JSValue::from_bits(value.to_bits()));
    }
    if super::own_key_present(obj as *mut ObjectHeader, key) {
        if let Some(acc) = get_accessor_descriptor(obj as usize, &name) {
            if acc.get != 0 {
                let closure =
                    (acc.get & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
                if !closure.is_null() {
                    // An accessor on the arguments object runs with it as
                    // `this`, or with the object that inherits from it.
                    let this = crate::closure::JsThis::from_f64(
                        super::field_get_set::accessor_receiver_or(
                            crate::value::js_nanbox_pointer(obj as i64),
                        ),
                    );
                    let value = crate::closure::js_closure_call0(closure, this);
                    return Some(JSValue::from_bits(value.to_bits()));
                }
            }
            return Some(JSValue::undefined());
        }
        return Some(read_ordinary_own_value(obj, key));
    }
    None
}

pub(crate) unsafe fn arguments_object_set_field(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) -> bool {
    let Some(name) = key_name(key) else {
        return false;
    };
    let Some(state) = arguments_state(obj) else {
        return false;
    };
    let mapped_box = super::canonical_array_index(&name).and_then(|idx| {
        if super::own_key_present(obj, key) {
            state.mapped_box(idx)
        } else {
            None
        }
    });

    if let Some(index) = super::canonical_array_index(&name)
        && write_present_element(obj, index, value)
    {
        return true;
    }
    if name == "callee" && state.restricted_callee() {
        arguments_throw_type_error(std::ptr::null(), crate::closure::JsThis::UNDEFINED);
    }
    if !super::own_key_present(obj, key) {
        return false;
    }
    if let Some(acc) = get_accessor_descriptor(obj as usize, &name) {
        if acc.set != 0 {
            let closure =
                (acc.set & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
            if !closure.is_null() {
                let this =
                    crate::closure::JsThis::from_f64(crate::value::js_nanbox_pointer(obj as i64));
                crate::closure::js_closure_call1(closure, this, value);
            }
        }
        return true;
    }
    if let Some(attrs) = get_property_attrs(obj as usize, &name)
        && !attrs.writable()
    {
        crate::error::throw_immutable_write(0, &name);
    }
    // A mapped key's slot holds the cell: the write goes into the cell.
    match mapped_box {
        Some(cell) => crate::r#box::js_box_set(cell, value),
        None => write_ordinary_own_value(obj, key, value),
    }
    true
}

pub(crate) unsafe fn arguments_object_before_delete(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<i32> {
    let name = key_name(key)?;
    let state = arguments_state(obj)?;
    if name == "callee" && state.restricted_callee() {
        return Some(0);
    }
    if let Some(index) = super::canonical_array_index(&name) {
        // An element is deleted where it lives (`overflow::delete`'s miss),
        // which drops its cell word, and a refused delete keeps its mapping.
        if state
            .element_slot(index)
            .is_some_and(|slot| *slot != crate::value::TAG_HOLE)
        {
            return None;
        }
        if get_property_attrs(obj as usize, &name).is_none_or(|attrs| attrs.configurable()) {
            state.unmap(index);
        }
    }
    None
}

pub(crate) unsafe fn arguments_object_after_define(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    descriptor: &super::object_ops::DescView<'_>,
) {
    let Some(name) = key_name(key) else {
        return;
    };
    let Some(index) = super::canonical_array_index(&name) else {
        return;
    };
    let Some(state) = arguments_state(obj) else {
        return;
    };
    let Some(box_ptr) = state.mapped_box(index) else {
        return;
    };
    if descriptor.has_named(b"value") {
        crate::r#box::js_box_set(
            box_ptr,
            f64::from_bits(descriptor.read_named(b"value").bits()),
        );
    }
    if descriptor.has_named(b"get")
        || descriptor.has_named(b"set")
        || descriptor.flag(b"writable") == Some(false)
    {
        state.unmap(index);
    }
}

pub(crate) unsafe fn arguments_object_descriptor(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<f64> {
    let name = key_name(key)?;
    let restricted_callee = arguments_state(obj)?.restricted_callee();
    if let Some(view) = crate::array::subclass_elements::own_elements(obj as usize)
        && let Some(elements_key) = crate::array::subclass_elements::key_of_header(key)
            .filter(|k| view.admits(*k) && !view.keyed(*k))
    {
        return Some(
            crate::array::subclass_elements::own_property_descriptor(view, elements_key)
                .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED)),
        );
    }
    if !super::own_key_present(obj, key) {
        return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
    }
    if name == "callee" && restricted_callee {
        let thrower = thrower_closure_value();
        return Some(build_accessor_descriptor(thrower, thrower, false, false));
    }
    if let Some(acc) = get_accessor_descriptor(obj as usize, &name) {
        let get = if acc.get != 0 {
            f64::from_bits(acc.get)
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        };
        let set = if acc.set != 0 {
            f64::from_bits(acc.set)
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        };
        let attrs =
            get_property_attrs(obj as usize, &name).unwrap_or(PropertyAttrs::new(true, true, true));
        return Some(build_accessor_descriptor(
            get,
            set,
            attrs.enumerable(),
            attrs.configurable(),
        ));
    }
    let value = if let Some(index) = super::canonical_array_index(&name) {
        arguments_state(obj)
            .and_then(|state| state.mapped_box(index))
            .map(crate::r#box::js_box_get)
            .unwrap_or_else(|| f64::from_bits(read_ordinary_own_value(obj, key).bits()))
    } else {
        f64::from_bits(read_ordinary_own_value(obj, key).bits())
    };
    let attrs =
        get_property_attrs(obj as usize, &name).unwrap_or(PropertyAttrs::new(true, true, true));
    Some(build_data_descriptor(
        value,
        attrs.writable(),
        attrs.enumerable(),
        attrs.configurable(),
    ))
}

pub(crate) unsafe fn arguments_object_to_vec(
    obj: *const ObjectHeader,
) -> Option<crate::gc::HeldValues> {
    if !is_arguments_object(obj) {
        return None;
    }
    if let Some(born_len) = born_arguments_len(obj) {
        let value = born_arguments_length_value(obj);
        // Slot VALUE still matters: writing a string length need not change
        // the shape. Non-numbers keep ToLength's full coercion semantics.
        if JSValue::from_bits(value.to_bits()).is_number() {
            let len = if value.is_finite() && value > 0.0 {
                value.floor().min(u32::MAX as f64) as u32
            } else {
                0
            };
            if len <= born_len && !value.is_infinite() {
                let state = arguments_state(obj)?;
                let values: Option<crate::gc::HeldValues> =
                    (0..len).map(|i| present_element(state, i)).collect();
                if let Some(values) = values {
                    return Some(values);
                }
            }
        }
    }
    Some(super::global_this::generic_array_like_to_vec(
        crate::value::js_nanbox_pointer(obj as i64),
    ))
}

/// Typed lowering's fast arm. The selected method VALUE (a `call`/`apply`
/// lookup always reads one) must be the intrinsic apply at this call; an
/// override returns
/// the internal miss value and codegen invokes that already-selected value
/// through its ordinary site.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_arguments_forward_apply(
    method: f64,
    target: f64,
    receiver: f64,
    args: f64,
) -> f64 {
    let bits = method.to_bits();
    if bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG {
        let address = (bits & crate::value::POINTER_MASK) as usize;
        if crate::closure::is_closure_ptr(address)
            && let Some(info) =
                crate::closure::closure_info(address as *const crate::closure::ClosureHeader)
            && info.code == super::global_this::function_prototype_apply_thunk as *const u8
        {
            let pair = [receiver, args];
            if let Some(value) = unsafe {
                super::native_call_method::run_function_intrinsic(target, "apply", pair.as_ptr(), 2)
            } {
                return value;
            }
        }
    }
    f64::from_bits(crate::value::TAG_HOLE)
}

/// Typed `f.call(x, ...arguments)`: reuse the selected method value for its
/// cold dispatch. Only the intrinsic call body and the
/// exact unchanged Arguments layout and intrinsic iterator step admit the
/// borrowed-list arm. The existing iterator owner shape proves the step.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C-unwind" fn js_arguments_call_spread(
    method: f64,
    target: f64,
    method_id: i64,
    receiver: f64,
    args: f64,
) -> f64 {
    let bits = method.to_bits();
    let obj = crate::value::js_nanbox_get_pointer(args) as *const ObjectHeader;
    let intrinsic = bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && crate::closure::is_closure_ptr((bits & crate::value::POINTER_MASK) as usize)
        && crate::closure::closure_info(
            (bits & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader,
        )
        .is_some_and(|info| {
            info.code == super::global_this::js_function_prototype_call_body as *const u8
        });
    let next_owner = super::iterator_prototypes::array_iterator_prototype_addr();
    if intrinsic
        && is_arguments_object(obj)
        && arguments_object_born_slice(obj).is_some()
        && arguments_iterator_is_intrinsic(obj)
        && next_owner != 0
        && super::iterator_prototypes::array_iterator_next_is_intrinsic(
            next_owner as *const ObjectHeader,
        )
    {
        // `call` and `apply` enter the same target with the same receiver.
        let pair = [receiver, args];
        if let Some(result) =
            super::native_call_method::run_function_intrinsic(target, "apply", pair.as_ptr(), 2)
        {
            return result;
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let method = scope.root_nanbox_f64(method);
    let target = scope.root_nanbox_f64(target);
    let receiver = scope.root_nanbox_f64(receiver);
    let args = scope.root_nanbox_f64(args);
    let mut values = crate::gc::RootedSlice::new();
    values.push(receiver);
    let symbol = crate::symbol::well_known_symbol("iterator");
    let own_iterator = crate::symbol::js_object_has_own_symbol_property(
        args.get_nanbox_f64(),
        crate::value::js_nanbox_pointer(symbol as i64),
    );
    // Ask the actual iterator method on mutated arguments (including a user
    // iterator getter) before falling back to their intrinsic array iterator.
    let iter =
        crate::symbol::get_iterator_from_method(args.get_nanbox_f64()).unwrap_or_else(|| {
            if own_iterator {
                super::throw_object_type_error(b"Arguments iterator is not callable");
            }
            crate::symbol::js_get_iterator(args.get_nanbox_f64())
        });
    let iter = scope.root_nanbox_f64(iter);
    let next = scope.root_nanbox_f64(crate::array::js_iterator_next_method(iter.get_nanbox_f64()));
    loop {
        let mut value = f64::from_bits(crate::value::TAG_UNDEFINED);
        if crate::array::js_iterator_step(iter.get_nanbox_f64(), next.get_nanbox_f64(), &mut value)
            != 0
        {
            break;
        }
        values.push(scope.root_nanbox_f64(value));
    }
    let values = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&values);
    super::method_call::js_method_call_split(
        method.get_nanbox_f64(),
        0,
        target.get_nanbox_f64(),
        method_id,
        values.as_ptr(),
        values.len(),
    )
}

/// G8: typed `f.call(x, ...arguments)` in a function whose Arguments object
/// codegen elided (perry-codegen `codegen/arguments.rs`): `bundle` is the
/// caller's private argument Array, holding exactly the values the object
/// would hold. Spreading the object walks its own @@iterator
/// (%Array.prototype.values% from birth), so with `%ArrayIteratorPrototype%.next`
/// the builtin the spread list is the bundle's elements, and the intrinsic
/// `call` enters the target as `apply(x, bundle)` does. Any other method or
/// a patched `next` gets the object the binding stands for, rebuilt here, on
/// [`js_arguments_call_spread`]'s complete path.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C-unwind" fn js_arguments_bundle_call_spread(
    method: f64,
    target: f64,
    method_id: i64,
    receiver: f64,
    bundle: f64,
) -> f64 {
    let bits = method.to_bits();
    let intrinsic = bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && crate::closure::is_closure_ptr((bits & crate::value::POINTER_MASK) as usize)
        && crate::closure::closure_info(
            (bits & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader,
        )
        .is_some_and(|info| {
            info.code == super::global_this::js_function_prototype_call_body as *const u8
        });
    if intrinsic && crate::array::intrinsic_array_like_iteration(true) {
        let pair = [receiver, bundle];
        if let Some(result) =
            super::native_call_method::run_function_intrinsic(target, "apply", pair.as_ptr(), 2)
        {
            return result;
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let method = scope.root_nanbox_f64(method);
    let target = scope.root_nanbox_f64(target);
    let receiver = scope.root_nanbox_f64(receiver);
    let obj = js_arguments_object_alloc(bundle, f64::from_bits(crate::value::TAG_UNDEFINED), 0);
    js_arguments_call_spread(
        method.get_nanbox_f64(),
        target.get_nanbox_f64(),
        method_id,
        receiver.get_nanbox_f64(),
        crate::value::js_nanbox_pointer(obj as i64),
    )
}

/// Exact shape admits the length SLOT; a mutated or mistyped receiver keeps
/// the ordinary Get. Return the JS value, rather than a ToLength conversion.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_arguments_length_value(args: f64) -> f64 {
    let obj = crate::value::js_nanbox_get_pointer(args) as *const ObjectHeader;
    if unsafe { born_arguments_len(obj) }.is_some() {
        let value = unsafe { born_arguments_length_value(obj) };
        if value.to_bits() != crate::value::TAG_HOLE {
            return value;
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = scope.root_nanbox_f64(args);
    let key = intern_key("length");
    crate::value::js_dyn_index_get(
        args.get_nanbox_f64(),
        crate::value::js_nanbox_string(key as i64),
    )
}

/// Live `length` read used by the Arguments Array iterator.
pub(crate) unsafe fn arguments_object_length(obj: *const ObjectHeader) -> u32 {
    if !is_arguments_object(obj) {
        return 0;
    }
    let value = js_arguments_length_value(crate::value::js_nanbox_pointer(obj as i64));
    let value = if JSValue::from_bits(value.to_bits()).is_number() {
        value
    } else {
        crate::builtins::js_number_coerce(value)
    };
    if !value.is_nan() && value > 0.0 {
        value.floor().min(u32::MAX as f64) as u32
    } else {
        0
    }
}

/// Live indexed read used by the Arguments Array iterator.
pub(crate) unsafe fn arguments_object_index_value(obj: *const ObjectHeader, index: u32) -> f64 {
    if !is_arguments_object(obj) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    arguments_object_get_index(obj, index)
        .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
}

pub(crate) unsafe fn arguments_object_to_array(
    obj: *const ObjectHeader,
) -> Option<*mut ArrayHeader> {
    if !is_arguments_object(obj) {
        return None;
    }
    // Every read below interns its key and may run an accessor, so the source
    // and the result are rooted, and each value lands in the result before
    // the next allocation. The result is born with room for every element, so
    // no push grows it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_const_ptr(obj);
    let len = obj_h.with_const_ptr(|obj| arguments_object_length(obj));
    let out = scope.root_raw_mut_ptr(crate::array::js_array_alloc(len));
    for i in 0..len {
        let value = obj_h.with_const_ptr(|obj| arguments_object_index_value(obj, i));
        let next = out.with_mut_ptr(|arr| crate::array::js_array_push_f64(arr, value));
        out.set_raw_mut_ptr(next);
    }
    Some(out.with_mut_ptr(|arr: *mut ArrayHeader| arr))
}

/// The call-argument drain of `f(...x)`: the one spread path
/// ([`crate::array::spread_values`], GetIterator semantics: a non-iterable
/// operand throws). A proven dense array is returned as is (its readers copy
/// the elements).
#[unsafe(no_mangle)]
pub extern "C" fn js_array_like_to_array(value: f64) -> *mut ArrayHeader {
    if crate::value::addr_class::pointer_value_header(value.to_bits())
        .is_some_and(|header| crate::gc_type_is_array!(header.obj_type))
        && let Some(arr) = crate::array::plain_call_spread_source(value)
    {
        return arr as *mut ArrayHeader;
    }
    if JSValue::from_bits(value.to_bits()).is_pointer()
        && crate::array::js_array_is_array(value).to_bits() == crate::value::TAG_TRUE
        && let Some(arr) = crate::array::dense_spread_source(value)
    {
        return arr as *mut ArrayHeader;
    }
    crate::array::spread_values(value)
}

unsafe fn read_ordinary_own_value(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> JSValue {
    let keys_view = crate::object::object_keys(obj);
    let keys = keys_view.arr();
    let key_count = keys_view.count() as usize;
    for i in 0..key_count {
        let key_val = crate::array::js_array_get(keys, i as u32);
        if crate::string::js_string_key_matches(key_val, key) {
            return crate::object::field_get_set::js_object_get_key_field(obj, i as u32);
        }
    }
    JSValue::undefined()
}

unsafe fn write_ordinary_own_value(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) {
    let keys_view = crate::object::object_keys(obj);
    let keys = keys_view.arr();
    let key_count = keys_view.count() as usize;
    for i in 0..key_count {
        let key_val = crate::array::js_array_get(keys, i as u32);
        if crate::string::js_string_key_matches(key_val, key) {
            crate::object::field_get_set::store_object_key_field(
                obj,
                keys,
                i as u32,
                JSValue::from_bits(value.to_bits()),
            );
            return;
        }
    }
}

/// Is `GetMethod(obj, @@iterator)` still the %Array.prototype.values% the
/// arguments object was born with? The birth word proves the own data
/// property is in slot 2 (a delete or an accessor leaves the word), the slot
/// says whether a store replaced its value. `false` means: read the member.
///
/// # Safety
/// `obj` is a live arguments object ([`is_arguments_object`]).
pub(crate) unsafe fn arguments_iterate_as_born(obj: *const ObjectHeader) -> bool {
    birth_word_strict((*obj).parent_class_id).is_some() && arguments_iterator_is_intrinsic(obj)
}

/// Slot 2 (@@iterator) still holds %Array.prototype.values%.
unsafe fn arguments_iterator_is_intrinsic(obj: *const ObjectHeader) -> bool {
    let word =
        *crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj as *mut ObjectHeader)).add(2);
    let raw = crate::value::js_nanbox_get_pointer(f64::from_bits(word))
        as *const crate::closure::ClosureHeader;
    JSValue::from_bits(word).is_pointer()
        && crate::closure::closure_info(raw).is_some_and(|info| {
            info.code == crate::object::array_prototype_values_thunk as *const u8
        })
}

/// `defineProperty` of a present inline element `index`. A plain data define
/// (no accessor half, no attribute set to false) stays an element: its value
/// is written through (the cell of a mapped element: the mapping stays) and
/// the define is done (`true`). Any other define first applies the value to a
/// mapped cell (Set(map, P, V)), then moves the element out of the inline
/// elements into an ordinary own data property `index` (W E C, unmapped) that
/// the caller's define then edits (`None`). Not an element: `None`. An element
/// of a sealed or frozen object is not configurable (and not writable when
/// frozen): `Some(false)` rejects a define that would change that.
pub(crate) unsafe fn arguments_define_element(
    receiver: &crate::gc::RuntimeHandle<'_>,
    key: &crate::gc::RuntimeHandle<'_>,
    descriptor: &super::object_ops::DescView<'_>,
) -> Option<bool> {
    let bits = receiver.get_nanbox_u64();
    if !JSValue::from_bits(bits).is_pointer() {
        return None;
    }
    let obj = crate::value::js_nanbox_get_pointer(f64::from_bits(bits)) as *mut ObjectHeader;
    let state = arguments_state(obj)?;
    // The key is decoded only for an arguments receiver (its birth flag).
    let crate::array::subclass_elements::ElementsKey::Index(index) =
        crate::array::subclass_elements::key_of_value(key.get_nanbox_f64())?
    else {
        return None;
    };
    let current = present_element(state, index)?;
    let flags = (*crate::gc::header_from_trusted_user_ptr(obj.cast()))._reserved;
    let frozen = flags & crate::gc::OBJ_FLAG_FROZEN != 0;
    let sealed = frozen || flags & crate::gc::OBJ_FLAG_SEALED != 0;
    if sealed {
        let allowed = super::object_ops::nonconfigurable_redefine_allowed(
            PropertyAttrs::new(!frozen, true, false),
            None,
            current,
            descriptor,
        );
        if !allowed || frozen {
            return Some(allowed);
        }
    }
    // The comparison above can collect.
    let obj = crate::value::js_nanbox_get_pointer(f64::from_bits(receiver.get_nanbox_u64()))
        as *mut ObjectHeader;
    let slot = arguments_state(obj)?.element_slot(index)?;
    let word = *slot;
    let value = descriptor
        .has_named(b"value")
        .then(|| f64::from_bits(descriptor.read_named(b"value").bits()));
    let data_keeps_map = !descriptor.has_named(b"get")
        && !descriptor.has_named(b"set")
        && descriptor.flag(b"writable") != Some(false);
    let plain = !descriptor.has_named(b"get")
        && !descriptor.has_named(b"set")
        && descriptor.flag(b"writable") != Some(false)
        && (sealed
            || descriptor.flag(b"enumerable") != Some(false)
                && descriptor.flag(b"configurable") != Some(false));
    let cell = box_of_word(word);
    if plain {
        if let Some(value) = value {
            match cell {
                Some(cell) => crate::r#box::js_box_set(cell, value),
                None => store_element_word(obj, slot, value.to_bits()),
            }
        }
        return Some(true);
    }
    let current = match cell {
        Some(cell) => {
            if let Some(value) = value {
                crate::r#box::js_box_set(cell, value);
            }
            crate::r#box::js_box_get(cell)
        }
        None => f64::from_bits(word),
    };
    // The property leaves the elements whole: the element word becomes the
    // hole, and key `index` takes the box word when a data define keeps
    // `writable` (the alias holds, wherever the property lives), else the
    // value.
    // SATB: the element word (the value, or a mapped parameter's box) leaves the elements; log it first.
    crate::gc::satb_pre_store(slot as *const u64);
    // GC_STORE_AUDIT(POINTER_FREE): TAG_HOLE is a non-pointer sentinel.
    slot.write(crate::value::TAG_HOLE);
    let scope = crate::gc::RuntimeHandleScope::new();
    let key_value = scope.root_nanbox_f64(if cell.is_some() && data_keeps_map {
        f64::from_bits(word)
    } else {
        current
    });
    let key = intern_key(&index.to_string());
    let obj = crate::value::js_nanbox_get_pointer(f64::from_bits(receiver.get_nanbox_u64()))
        as *mut ObjectHeader;
    // A sealed object takes no new key by a store.
    super::object_ops::define_property_force_store_value(obj, key, key_value.get_nanbox_f64());
    None
}
