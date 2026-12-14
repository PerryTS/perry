//! Browser-visible ordinary wrappers with one private, already-traced metadata
//! bag. No named hidden keys, new object header, native JS root map or GC kind.
use super::{common::private_slot, owned_resource};
use crate::object::owned_state_bag;
use crate::{gc::RuntimeHandleScope, native_handle::NativeHandleHeader, object::ObjectHeader};
const FAMILY: u32 = 6;
const CELL: u32 = 0;
const EXPORTS: u32 = 1;
const BUFFER: u32 = 2;
const LENGTH: u32 = FAMILY + 1;
const GENERATION_LOW: u32 = 3;
const GENERATION_HIGH: u32 = 4;
const BUFFER_HELPER: u32 = 5;
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Family {
    Module = 0,
    Instance = 1,
    Memory = 2,
    Table = 3,
    Global = 4,
}
impl Family {
    fn engine_kind(self) -> owned_resource::Kind {
        match self {
            Self::Module => owned_resource::Kind::Module,
            Self::Instance => owned_resource::Kind::Instance,
            _ => owned_resource::Kind::External,
        }
    }
}
fn fail() -> ! {
    crate::object::throw_object_type_error(b"Incompatible WebAssembly receiver")
}
unsafe fn state(raw: *mut ObjectHeader) -> *mut crate::array::ArrayHeader {
    let slot = owned_state_bag::NATIVE_WASM_WRAPPER;
    let bag = owned_state_bag::bag(raw as usize, false, slot);
    let bits = private_slot(bag, slot).to_bits();
    let value = crate::JSValue::from_bits(bits);
    if value.is_pointer() {
        value.as_pointer::<crate::array::ArrayHeader>().cast_mut()
    } else {
        std::ptr::null_mut()
    }
}
/// The only writer of this family's scalar private brand and metadata bag.
/// Existing ordinary own-property storage and prototype algorithms stay intact.
pub(crate) unsafe fn new(family: Family, cell: *mut NativeHandleHeader, prototype: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let cell = scope.root_raw_mut_ptr(cell);
    let prototype = scope.root_nanbox_f64(prototype);
    let (actual, handle) = cell.with_mut_ptr(|c| owned_resource::native_resource(c));
    assert!(actual == family.engine_kind() && !handle.is_null());
    let _atomic = crate::gc::GcSuppressScope::new();
    let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
    let bag = scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(LENGTH));
    let cell_value =
        cell.with_mut_ptr::<NativeHandleHeader, _>(|c| crate::value::js_nanbox_pointer(c as i64));
    bag.with_mut_ptr(|b| crate::array::js_array_set_f64(b, CELL, cell_value));
    bag.with_mut_ptr(|b| crate::array::js_array_set_f64(b, FAMILY, family as u8 as f64));
    let bag_value = bag.with_mut_ptr::<crate::array::ArrayHeader, _>(|b| {
        crate::value::js_nanbox_pointer(b as i64)
    });
    object.with_mut_ptr::<ObjectHeader, _>(|raw| {
        owned_state_bag::store(
            raw as usize,
            owned_state_bag::NATIVE_WASM_WRAPPER,
            bag_value,
        )
    });
    object.with_mut_ptr::<ObjectHeader, _>(|raw| {
        crate::object::prototype_chain::object_set_static_prototype(
            raw as usize,
            prototype.get_nanbox_u64(),
        )
    });
    object.with_mut_ptr::<ObjectHeader, _>(|raw| crate::value::js_nanbox_pointer(raw as i64))
}
/// Check allocation provenance before any payload/header read. Prototype and
/// authored properties never establish a brand; proxies are not unwrapped.
pub(crate) unsafe fn cell(value: f64, family: Family) -> *mut NativeHandleHeader {
    let Some(bag) = wrapper_state(value) else {
        fail()
    };
    if private_slot(bag, FAMILY) != family as u8 as f64 {
        fail()
    }
    let bits = private_slot(bag, CELL).to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        fail()
    }
    let cell = (bits & crate::value::POINTER_MASK) as *mut NativeHandleHeader;
    if owned_resource::current_generation(cell).is_none() {
        fail()
    }
    let (kind, handle) = owned_resource::native_resource(cell);
    if kind != family.engine_kind() || handle.is_null() {
        fail()
    }
    cell
}
pub(crate) unsafe fn exports(value: f64) -> f64 {
    cell(value, Family::Instance);
    private_slot(
        state(crate::JSValue::from_bits(value.to_bits()).as_pointer::<ObjectHeader>() as *mut _),
        EXPORTS,
    )
}
pub(crate) unsafe fn set_exports(value: f64, exports: f64) {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let exports = scope.root_nanbox_f64(exports);
    cell(value.get_nanbox_f64(), Family::Instance);
    crate::array::js_array_set_f64(
        state(
            crate::JSValue::from_bits(value.get_nanbox_u64()).as_pointer::<ObjectHeader>()
                as *mut _,
        ),
        EXPORTS,
        exports.get_nanbox_f64(),
    );
}
pub(crate) unsafe fn buffer(value: f64) -> f64 {
    cell(value, Family::Memory);
    private_slot(
        state(crate::JSValue::from_bits(value.to_bits()).as_pointer::<ObjectHeader>() as *mut _),
        BUFFER,
    )
}
pub(crate) unsafe fn set_buffer(value: f64, buffer: f64) {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let buffer = scope.root_nanbox_f64(buffer);
    cell(value.get_nanbox_f64(), Family::Memory);
    crate::array::js_array_set_f64(
        state(
            crate::JSValue::from_bits(value.get_nanbox_u64()).as_pointer::<ObjectHeader>()
                as *mut _,
        ),
        BUFFER,
        buffer.get_nanbox_f64(),
    );
}

unsafe fn wrapper_state(value: f64) -> Option<*mut crate::array::ArrayHeader> {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as *const ObjectHeader;
    let header = crate::gc::host_header(raw as usize)?;
    let header = header.as_ref();
    if header.obj_type != crate::gc::GC_TYPE_OBJECT
        || (header.size as usize) < crate::gc::GC_HEADER_SIZE + std::mem::size_of::<ObjectHeader>()
        || (*raw).meta.is_null()
    {
        return None;
    }
    let bag = state(raw.cast_mut());
    (!bag.is_null() && crate::array::js_array_length(bag) == LENGTH).then_some(bag)
}

pub(super) unsafe fn family(value: f64) -> Option<Family> {
    Some(match private_slot(wrapper_state(value)?, FAMILY) {
        0.0 => Family::Module,
        1.0 => Family::Instance,
        2.0 => Family::Memory,
        3.0 => Family::Table,
        4.0 => Family::Global,
        _ => return None,
    })
}
pub(super) unsafe fn memory_generation(value: f64) -> Option<u64> {
    cell(value, Family::Memory);
    let bag =
        state(crate::JSValue::from_bits(value.to_bits()).as_pointer::<ObjectHeader>() as *mut _);
    let lo = private_slot(bag, GENERATION_LOW);
    let hi = private_slot(bag, GENERATION_HIGH);
    if lo.to_bits() == crate::value::TAG_UNDEFINED {
        return None;
    }
    Some((lo as u32 as u64) | ((hi as u32 as u64) << 32))
}
pub(super) unsafe fn set_memory_generation(value: f64, generation: u64) {
    cell(value, Family::Memory);
    let bag =
        state(crate::JSValue::from_bits(value.to_bits()).as_pointer::<ObjectHeader>() as *mut _);
    crate::array::js_array_set_f64(bag, GENERATION_LOW, generation as u32 as f64);
    crate::array::js_array_set_f64(bag, GENERATION_HIGH, (generation >> 32) as u32 as f64);
}
pub(super) unsafe fn memory_helper(value: f64) -> f64 {
    cell(value, Family::Memory);
    private_slot(
        state(crate::JSValue::from_bits(value.to_bits()).as_pointer::<ObjectHeader>() as *mut _),
        BUFFER_HELPER,
    )
}
pub(super) unsafe fn set_memory_helper(value: f64, helper: f64) {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let helper = scope.root_nanbox_f64(helper);
    cell(value.get_nanbox_f64(), Family::Memory);
    crate::array::js_array_set_f64(
        state(
            crate::JSValue::from_bits(value.get_nanbox_u64()).as_pointer::<ObjectHeader>()
                as *mut _,
        ),
        BUFFER_HELPER,
        helper.get_nanbox_f64(),
    );
}
