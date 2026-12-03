//! Native Date ordinary properties use actual owned metadata and realm links.
use crate::gc::RuntimeHandleScope;
use crate::value::{TAG_NULL, TAG_UNDEFINED};
pub(crate) fn owned(value: f64) -> Option<usize> {
    let bits = value.to_bits();
    if !crate::gc::host_active() || bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    let header = crate::gc::host_header(raw)?;
    let header = unsafe { header.as_ref() };
    (header.obj_type == crate::gc::GC_TYPE_DATE_CELL
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        && header.size as usize
            >= crate::gc::GC_HEADER_SIZE + std::mem::size_of::<crate::date::DateCell>())
    .then_some(raw)
}
pub(crate) fn prototype_of(value: f64) -> Option<f64> {
    let raw = owned(value)?;
    crate::object::prototype_chain::object_static_prototype(raw)
        .map(f64::from_bits)
        .or_else(|| {
            crate::object::global_this::host_core_intrinsics::intrinsic_default_prototype(value, 3)
        })
}
pub(crate) fn get_property(target: f64, key: f64, receiver: f64) -> Option<f64> {
    owned(target)?;
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let receiver = scope.root_nanbox_f64(receiver);
    if let Some(property) = unsafe {
        crate::object::descriptors::own_property(target.get_nanbox_f64(), key.get_nanbox_f64())
    } {
        let (value, flags) = unsafe { property.value_and_flags() };
        if flags & crate::object::key_attrs::ENTRY_ACCESSOR == 0 {
            return Some(f64::from_bits(value));
        }
        return Some(if value == 0 || value == TAG_UNDEFINED {
            f64::from_bits(TAG_UNDEFINED)
        } else {
            f64::from_bits(
                unsafe { crate::object::invoke_accessor_getter(value, receiver.get_nanbox_f64()) }
                    .bits(),
            )
        });
    }
    let prototype = prototype_of(target.get_nanbox_f64()).unwrap_or_else(|| {
        crate::object::throw_object_type_error(b"Date lacks its creation-realm prototype")
    });
    if prototype.to_bits() == TAG_NULL {
        return Some(f64::from_bits(TAG_UNDEFINED));
    }
    let prototype = scope.root_nanbox_f64(prototype);
    Some(crate::proxy::js_reflect_get_with_explicit_receiver(
        prototype.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    ))
}
pub(crate) fn property(target: f64, name: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(
        crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32) as i64,
    ));
    get_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        target.get_nanbox_f64(),
    )
    .expect("native Date Get")
}
