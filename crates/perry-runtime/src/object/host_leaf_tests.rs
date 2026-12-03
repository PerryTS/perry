use super::*;

#[test]
fn own_symbols_filters_the_host_key_list() {
    on_big_stack(|| unsafe {
        let host = host_object();
        KEYS.with(|mode| mode.set(3));
        let list = crate::symbol::js_object_get_own_property_symbols(f64::from_bits(host))
            as *mut crate::ArrayHeader;
        assert_eq!(crate::array::js_array_length(list), 1);
        assert_eq!(
            crate::array::js_array_get_f64(list, 0).to_bits(),
            crate::value::js_nanbox_pointer(crate::symbol::well_known_symbol("iterator") as i64)
                .to_bits()
        );
    });
}

#[test]
fn pooling_a_dynamic_host_atom_retains_only_the_program_name() {
    on_big_stack(|| unsafe {
        host_object();
        let name = b"hostPooledProgramName";
        let dynamic = |text: &[u8]| {
            crate::string::property_atom(crate::string::js_string_from_bytes(
                text.as_ptr(),
                text.len() as u32,
            ))
        };
        let promoted = dynamic(name);
        let weak = dynamic(b"hostDynamicName");
        let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
        assert_eq!(
            crate::string::js_string_pool_atom(name.as_ptr(), name.len() as u32, hash, 0)
                .cast_const(),
            promoted
        );
        let mut roots = Vec::new();
        crate::string::scan_property_atoms(&mut crate::gc::RuntimeRootVisitor::for_copy(
            &mut |v| {
                roots.push((v.to_bits() & POINTER_MASK) as usize);
            },
        ));
        assert!(roots.contains(&(promoted as usize)));
        assert!(!roots.contains(&(weak as usize)));
    });
}

extern "C" fn body(_: *const crate::closure::ClosureHeader, _: crate::closure::JsThis) -> f64 {
    0.0
}
fn info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(body, 0; with_declared(0))
}
extern "C" fn identify(bits: u64) -> bool {
    unsafe { (*((bits & POINTER_MASK) as *const crate::closure::ClosureHeader)).info == info() }
}
unsafe extern "C" fn construct(
    _: u64,
    args: *const f64,
    count: usize,
    new_target: u64,
) -> HostObjectResult {
    if count == 0 {
        returned(new_target)
    } else if count == 2 {
        HostObjectResult {
            status: 1,
            reserved: 0,
            bits: (*args).to_bits(),
        }
    } else {
        returned((*args).to_bits())
    }
}

#[test]
fn browser_constructor_receives_arguments_and_the_explicit_new_target() {
    on_big_stack(|| unsafe {
        host_object();
        use crate::object::global_this::browser_constructor::perry_host_browser_constructor_install_v1 as install;
        assert!(!install(Some(identify), None));
        assert!(install(Some(identify), Some(construct)));
        assert!(install(Some(identify), Some(construct)));
        let closure =
            || crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(info(), 2) as i64);
        let function = closure();
        let argument = 23.0;
        assert_eq!(
            crate::object::js_new_function_construct(function, &argument, 1),
            argument
        );
        let thrown = [71.0, 0.0];
        let result = crate::exception::js_call_catching(|| {
            crate::object::js_new_function_construct(function, thrown.as_ptr(), thrown.len())
        });
        assert_eq!(result, Err(71.0));
        let target = closure();
        assert_eq!(
            crate::object::js_new_function_construct_with_new_target(
                function,
                std::ptr::null(),
                0,
                target
            )
            .to_bits(),
            target.to_bits()
        );
    });
}

#[test]
fn replacing_host_error_properties_retires_the_hidden_edges() {
    on_big_stack(|| unsafe {
        host_object();
        let text = crate::string::js_string_from_bytes(b"message".as_ptr(), 7);
        let error = crate::error::js_error_new_with_message(text);
        let address = error as usize;
        let kind = crate::object::exotic_expando::ExoticKind::Error;
        crate::object::exotic_expando::value_store(kind, address, "message", 2.0_f64.to_bits());
        assert!((*error).message.is_null());
        assert_eq!(
            crate::object::exotic_expando::value_lookup(kind, address, "message"),
            Some(2.0_f64.to_bits())
        );
        crate::error::js_error_delete_builtin_own_property(error, "stack");
        assert!((*error).frames.is_null());
        let keys = crate::object::exotic_expando::exotic_own_keys(kind, address, false);
        assert!(keys.contains(&String::from("message")));
        assert!(!keys.contains(&String::from("stack")));
    });
}
