use super::{host_object, on_big_stack, OWNED};
use crate::closure::JsFunctionInfo;
use crate::closure::{ClosureHeader, JsThis};
use crate::codegen_abi::{JsBody0, FN_HAS_SOURCE};
use crate::gc::RuntimeHandleScope;
use crate::object::{
    global_this::host_core_intrinsics, perry_host_function_is_native_intrinsic_v1,
};

const TEXT: &[u8; 30] = b"function kept() { /*source*/ }";

#[repr(C)]
struct CompiledFunction {
    info: JsFunctionInfo,
    text: [u8; TEXT.len()],
}

extern "C" fn kept(_: *const ClosureHeader, _: JsThis) -> f64 {
    42.0
}

static COMPILED: CompiledFunction = CompiledFunction {
    info: {
        let mut info = JsFunctionInfo::of(kept as JsBody0<ClosureHeader>).with_flags(FN_HAS_SOURCE);
        info.versioned_boxed_mask = std::mem::offset_of!(CompiledFunction, text) as u64;
        info.versioned_captures = TEXT.len() as u32;
        info
    },
    text: *TEXT,
};

#[test]
fn native_function_to_string_reads_the_compiled_receivers_record() {
    on_big_stack(|| unsafe {
        crate::gc::initialize_runtime_fixture();
        let roots = RuntimeHandleScope::new();
        let method =
            host_core_intrinsics::perry_host_function_intrinsic_new_v1(3, crate::value::TAG_NULL);
        assert_eq!(method.status, 0);
        let method = roots.root_nanbox_u64(method.bits);

        let target = roots.root_raw_mut_ptr(crate::closure::js_closure_alloc(&COMPILED.info, 0));
        let receiver =
            crate::value::js_nanbox_pointer(target.get_raw_mut_ptr::<ClosureHeader>() as i64);
        let result =
            crate::closure::call_value(method.get_nanbox_f64(), JsThis::from_f64(receiver), &[]);
        assert_eq!(
            crate::string::with_string_value_bytes(result, |bytes| bytes == TEXT),
            Some(true)
        );

        // The fixture owns the two existing closures when the renderer authenticates them.
        host_object();
        let receiver =
            crate::value::js_nanbox_pointer(target.get_raw_mut_ptr::<ClosureHeader>() as i64);
        OWNED.with(|owned| {
            let mut owned = owned.borrow_mut();
            owned.insert((method.get_nanbox_u64() & crate::value::POINTER_MASK) as usize);
            owned.insert((receiver.to_bits() & crate::value::POINTER_MASK) as usize);
        });
        assert!(perry_host_function_is_native_intrinsic_v1(
            method.get_nanbox_u64()
        ));
        assert!(!perry_host_function_is_native_intrinsic_v1(
            receiver.to_bits()
        ));
    });
}
