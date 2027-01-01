//! Host closures whose Web IDL construct operation differs from their call body.
use crate::gc::{GcHeader, RuntimeHandleScope};
use crate::object::host_objects::{HostObjectResult, root_native_callback_value};
use std::sync::OnceLock;

type Identify = extern "C" fn(u64) -> bool;
type Construct = unsafe extern "C" fn(u64, *const f64, usize, u64) -> HostObjectResult;
static PROVIDER: OnceLock<(Identify, Construct)> = OnceLock::new();

/// Both process-lifetime callbacks are published together at realm setup.
/// The identity callback inspects the target without running JS or collecting.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_browser_constructor_install_v1(
    identify: Option<Identify>,
    construct: Option<Construct>,
) -> bool {
    let (Some(identify), Some(construct)) = (identify, construct) else {
        return false;
    };
    let pair = PROVIDER.get_or_init(|| (identify, construct));
    std::ptr::fn_addr_eq(pair.0, identify) && std::ptr::fn_addr_eq(pair.1, construct)
}

/// Caller has proved that target is an exact host-owned payload.
pub(super) unsafe fn try_construct(
    target: f64,
    arguments: *const f64,
    count: usize,
    new_target: f64,
) -> Option<f64> {
    let &(identify, construct) = PROVIDER.get()?;
    let bits = target.to_bits();
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    let header = &*((raw - crate::gc::GC_HEADER_SIZE) as *const GcHeader);
    if header.obj_type != crate::gc::GC_TYPE_CLOSURE
        || (header.size as usize)
            < crate::gc::GC_HEADER_SIZE
                + size_of::<crate::closure::ClosureHeader>()
                + 2 * size_of::<f64>()
        || !identify(bits)
    {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let new_target = scope.root_nanbox_f64(new_target);
    let input = if count == 0 {
        &[]
    } else {
        assert!(!arguments.is_null());
        std::slice::from_raw_parts(arguments, count)
    };
    let roots = scope.root_nanbox_f64_slice(input);
    if !crate::object::class_registry::js_value_is_constructor(new_target.get_nanbox_f64()) {
        crate::object::throw_object_type_error(b"Native browser newTarget is not a constructor");
    }
    let converted: crate::gc::RootedSlice<'_> = roots
        .iter()
        .map(|v| root_native_callback_value(&scope, v.get_nanbox_f64()))
        .collect();
    let values = RuntimeHandleScope::refreshed_nanbox_f64_slice(&converted);
    let result = construct(
        target.get_nanbox_u64(),
        values.as_ptr(),
        values.len(),
        new_target.get_nanbox_u64(),
    );
    assert_eq!(result.reserved, 0);
    match result.status {
        0 => Some(f64::from_bits(result.bits)),
        1 => crate::exception::throw_open(f64::from_bits(result.bits)),
        2 => None,
        _ => panic!("invalid browser constructor completion"),
    }
}
