//! Lazy ordinary function prototypes retain their function's allocation realm.
//! Only a native code pointer is retained here; all JS edges use current bags.
use super::{host_objects::HostObjectResult, ObjectHeader};
use crate::gc::RuntimeHandleScope;
use std::sync::atomic::{AtomicPtr, Ordering};

type Allocator = extern "C" fn(u64) -> HostObjectResult;
static ALLOCATOR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_ordinary_prototype_allocator_install_v1(provider: Allocator) -> bool {
    let code = provider as *mut ();
    ALLOCATOR
        .compare_exchange(
            std::ptr::null_mut(),
            code,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
        || ALLOCATOR.load(Ordering::Acquire) == code
}

/// The C++ caller holds immutable metadata and overrides only allocation capture.
/// This continuation does not fetch a prototype, invoke author code or recurse.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_ordinary_prototype_allocate_direct_v1() -> HostObjectResult {
    super::global_this::host_core_intrinsics::completion(
        super::global_this::host_core_intrinsics::protected(|| {
            assert!(
                crate::gc::host_active(),
                "Native ordinary prototype birth requires HostGC"
            );
            crate::value::js_nanbox_pointer(
                super::alloc_basic::object_alloc_ordinary_null_proto(0) as i64
            )
        }),
    )
}

fn object_pointer(value: f64) -> Option<*mut ObjectHeader> {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::gc::host_owns_payload(raw) {
        return None;
    }
    let header = crate::gc::host_header(raw)?;
    let header = unsafe { header.as_ref() };
    if header.obj_type != crate::gc::GC_TYPE_OBJECT
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || (header.size as usize) < crate::gc::GC_HEADER_SIZE + std::mem::size_of::<ObjectHeader>()
    {
        return None;
    }
    Some(raw as *mut ObjectHeader)
}

/// Called only by current function-prototype lowering, after callability checks.
/// Existing own data, accessor and deleted states are never rematerialized.
pub(crate) fn ensure(function: f64) -> *mut ObjectHeader {
    let bits = function.to_bits();
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG
        || !crate::gc::host_owns_payload(raw)
        || !crate::closure::is_closure_ptr(raw)
    {
        super::throw_object_type_error(b"Ordinary prototype requires an owned native closure");
    }
    if crate::closure::closure_is_key_deleted(raw, "prototype")
        || super::descriptor_state::get_accessor_descriptor(raw, "prototype").is_some()
    {
        return std::ptr::null_mut();
    }
    if let Some(value) = crate::closure::closure_get_own_dynamic_prop(raw, "prototype") {
        return object_pointer(value).unwrap_or(std::ptr::null_mut());
    }
    // Only ordinary current-main constructible closures receive this lazy slot.
    // Existing explicit slots above remain authoritative even on other callables.
    if super::host_functions::perry_host_direct_function_constructibility_v1(bits) != 1 {
        return std::ptr::null_mut();
    }
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(function);
    let parent = super::global_this::host_core_intrinsics::intrinsic_default_prototype(
        function.get_nanbox_f64(),
        0,
    )
    .unwrap_or_else(|| {
        super::throw_object_type_error(b"Function lacks native creation-realm Object prototype")
    });
    let parent = scope.root_nanbox_f64(parent);
    let code = ALLOCATOR.load(Ordering::Acquire);
    assert!(
        !code.is_null(),
        "Native ordinary prototype allocator is not installed"
    );
    let provider: Allocator = unsafe { std::mem::transmute(code) };
    let result = provider(function.get_nanbox_u64() & crate::value::POINTER_MASK);
    assert_eq!(
        result.reserved, 0,
        "Invalid native ordinary prototype completion"
    );
    let returned = match result.status {
        0 => f64::from_bits(result.bits),
        1 => crate::exception::throw_open(f64::from_bits(result.bits)),
        _ => panic!("Invalid native ordinary prototype completion status"),
    };
    let prototype = scope.root_nanbox_f64(returned);
    let ptr = object_pointer(prototype.get_nanbox_f64()).unwrap_or_else(|| {
        super::throw_object_type_error(
            b"Native ordinary prototype allocation did not return an owned object",
        )
    });
    assert!(
        super::host_objects::perry_host_object_is_ordinary_v1(prototype.get_nanbox_u64()),
        "Native ordinary prototype allocator returned an exotic object"
    );
    // A born null link is a shape fact: the cell reads null, and the static
    // prototype is that null identity (`Some(TAG_NULL)`), not "no link".
    assert!(
        unsafe { super::shapes::cell_prototype_is_null(ptr as usize) }
            && super::prototype_chain::object_static_prototype(ptr as usize)
                == Some(crate::value::TAG_NULL),
        "Native ordinary prototype must be born with null prototype"
    );
    super::prototype_chain::object_set_static_prototype(ptr as usize, parent.get_nanbox_u64());
    super::global_this::host_core_intrinsics::define_data(
        prototype.get_nanbox_u64(),
        "constructor",
        function.get_nanbox_u64(),
        true,
        false,
        true,
    );
    let owner = (function.get_nanbox_u64() & crate::value::POINTER_MASK) as usize;
    crate::closure::closure_set_dynamic_prop(owner, "prototype", prototype.get_nanbox_f64());
    super::set_builtin_property_attrs(
        (function.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        "prototype".to_string(),
        super::PropertyAttrs::new(true, false, false),
    );
    object_pointer(prototype.get_nanbox_f64()).expect("Rooted ordinary prototype lost ownership")
}
