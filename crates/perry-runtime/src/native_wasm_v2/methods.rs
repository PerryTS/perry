//! Actual standard Wasm methods/accessors. Distinct immutable FnInfos keep
//! public native methods authenticated without an arbitrary builtin whitelist.
use super::{
    bridge,
    common::*,
    descriptors as d, ffi, owned_resource as owners,
    surface::{self, Family},
};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::RuntimeHandleScope,
};
pub(super) struct Spec {
    pub name: &'static str,
    pub info: &'static JsFunctionInfo,
    pub length: u32,
    pub id: u8,
}
macro_rules! method{($call:ident,$info:ident,$id:expr,$arity:literal)=>{
 extern "C" fn $call(closure:*const ClosureHeader,this:JsThis,args:*const f64,count:usize)->f64{
  assert!(count==0||!args.is_null());unsafe{run($id,boxed(closure),this.as_f64(),if count==0{&[]}else{std::slice::from_raw_parts(args,count)})}
 }
 const fn $info()->&'static JsFunctionInfo{unsafe{&*crate::fn_info!(native_args $call,$arity;with_declared($arity),with_flags(crate::closure::FN_BUILTIN|crate::closure::FN_STRICT|crate::closure::FN_NON_CONSTRUCTOR))}}
};}
method!(compile, compile_info, 0, 1);
method!(instantiate, instantiate_info, 1, 1);
method!(validate, validate_info, 2, 1);
method!(compile_streaming, compile_streaming_info, 3, 1);
method!(instantiate_streaming, instantiate_streaming_info, 4, 1);
method!(module_exports, module_exports_info, 10, 1);
method!(module_imports, module_imports_info, 11, 1);
method!(custom_sections, custom_sections_info, 12, 2);
method!(instance_exports, instance_exports_info, 20, 0);
method!(memory_buffer, memory_buffer_info, 30, 0);
method!(memory_grow, memory_grow_info, 31, 1);
method!(table_length, table_length_info, 40, 0);
method!(table_get, table_get_info, 41, 1);
method!(table_set, table_set_info, 42, 2);
method!(table_grow, table_grow_info, 43, 1);
method!(global_get, global_get_info, 50, 0);
method!(global_set, global_set_info, 51, 1);
method!(global_value_of, global_value_of_info, 52, 0);
const SPECS: &[Spec] = &[
    Spec {
        name: "compile",
        info: compile_info(),
        length: 1,
        id: 0,
    },
    Spec {
        name: "instantiate",
        info: instantiate_info(),
        length: 1,
        id: 1,
    },
    Spec {
        name: "validate",
        info: validate_info(),
        length: 1,
        id: 2,
    },
    Spec {
        name: "compileStreaming",
        info: compile_streaming_info(),
        length: 1,
        id: 3,
    },
    Spec {
        name: "instantiateStreaming",
        info: instantiate_streaming_info(),
        length: 1,
        id: 4,
    },
    Spec {
        name: "exports",
        info: module_exports_info(),
        length: 1,
        id: 10,
    },
    Spec {
        name: "imports",
        info: module_imports_info(),
        length: 1,
        id: 11,
    },
    Spec {
        name: "customSections",
        info: custom_sections_info(),
        length: 2,
        id: 12,
    },
    Spec {
        name: "get exports",
        info: instance_exports_info(),
        length: 0,
        id: 20,
    },
    Spec {
        name: "get buffer",
        info: memory_buffer_info(),
        length: 0,
        id: 30,
    },
    Spec {
        name: "grow",
        info: memory_grow_info(),
        length: 1,
        id: 31,
    },
    Spec {
        name: "get length",
        info: table_length_info(),
        length: 0,
        id: 40,
    },
    Spec {
        name: "get",
        info: table_get_info(),
        length: 1,
        id: 41,
    },
    Spec {
        name: "set",
        info: table_set_info(),
        length: 2,
        id: 42,
    },
    Spec {
        name: "grow",
        info: table_grow_info(),
        length: 1,
        id: 43,
    },
    Spec {
        name: "get value",
        info: global_get_info(),
        length: 0,
        id: 50,
    },
    Spec {
        name: "set value",
        info: global_set_info(),
        length: 1,
        id: 51,
    },
    Spec {
        name: "valueOf",
        info: global_value_of_info(),
        length: 0,
        id: 52,
    },
];
pub(crate) fn is_info(info: &JsFunctionInfo) -> bool {
    SPECS.iter().any(|s| std::ptr::eq(s.info, info))
}
pub(super) fn spec(id: u8) -> &'static Spec {
    SPECS
        .iter()
        .find(|s| s.id == id)
        .expect("Wasm method declaration")
}
pub(super) unsafe fn run(id: u8, method: f64, receiver: f64, args: &[f64]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let method = scope.root_nanbox_f64(method);
    let receiver = scope.root_nanbox_f64(receiver);
    let args = scope.root_nanbox_f64_slice(args);
    let arg = |i: usize| args.get(i).map_or_else(undefined, |v| v.get_nanbox_f64());
    if matches!(id, 0 | 1 | 3 | 4) {
        return super::async_ops::start(id, method.get_nanbox_f64(), arg(0), arg(1), arg(2));
    }
    if id == 2 {
        let bytes = native_bytes(arg(0));
        return boolean(ffi::perry_wasm_host_validate(bytes.as_ptr(), bytes.len()) != 0);
    }
    if matches!(id, 10 | 11 | 12) {
        return super::metadata::run(id, arg(0), arg(1));
    }
    if id == 20 {
        return surface::exports(receiver.get_nanbox_f64());
    }
    if id == 30 {
        return super::memory_buffer::get(receiver.get_nanbox_f64());
    }
    let family = match id {
        31 => Family::Memory,
        40..=43 => Family::Table,
        50..=52 => Family::Global,
        _ => unreachable!(),
    };
    let cell = scope.root_raw_mut_ptr(surface::cell(receiver.get_nanbox_f64(), family));
    let native = bridge::handle(cell.get_raw_mut_ptr());
    let (mut actual, mut value_type) = (0, 0);
    let mut limits = ffi::Limits {
        initial: 0,
        maximum: 0,
        flags: 0,
        reserved: 0,
    };
    assert_eq!(
        ffi::perry_wasm_host_resource_info_v2(native, &mut actual, &mut value_type, &mut limits),
        1
    );
    assert_eq!(actual, family as u32);
    if id == 40 {
        return address(limits.initial, limits.flags & 2 != 0);
    }
    let address_type = if limits.flags & 2 != 0 {
        d::AddressType::I64
    } else {
        d::AddressType::I32
    };
    let index = if matches!(id, 31 | 41 | 42 | 43) {
        d::to_index(arg(0), address_type)
    } else {
        0
    };
    if id == 51 && limits.flags & 1 == 0 {
        fail(b"WebAssembly.Global is immutable")
    }
    let value = if matches!(id, 42 | 43) {
        let initial = if args.len() < 2 && value_type == 5 {
            f64::from_bits(crate::value::TAG_NULL)
        } else {
            arg(1)
        };
        bridge::encode(initial, value_type)
    } else if id == 51 {
        bridge::encode(arg(0), value_type)
    } else {
        ffi::Value::default()
    };
    let operation = match id {
        31 => 5,
        41 => 2,
        42 => 3,
        43 => 4,
        50 | 52 => 0,
        51 => 1,
        _ => unreachable!(),
    };
    let mut out = ffi::Value::default();
    let mut reason = std::ptr::null_mut();
    let ok =
        ffi::perry_wasm_host_resource_op_v2(native, operation, index, value, &mut out, &mut reason);
    if ok != 1 {
        let message = if reason.is_null() {
            "WebAssembly resource operation failed".to_owned()
        } else {
            let s = std::ffi::CStr::from_ptr(reason)
                .to_string_lossy()
                .into_owned();
            ffi::perry_wasm_host_string_free(reason);
            s
        };
        if matches!(id, 31 | 41 | 42 | 43) {
            range(message.as_bytes())
        }
        fail(message.as_bytes())
    }
    let result = if matches!(id, 31 | 43) {
        address(out.bits, limits.flags & 2 != 0)
    } else if matches!(id, 42 | 51) {
        undefined()
    } else {
        bridge::decode(method.get_nanbox_f64(), out.kind, out.bits)
    };
    let result = scope.root_nanbox_f64(result);
    refresh();
    if id == 31 {
        super::memory_buffer::get(receiver.get_nanbox_f64());
    }
    result.get_nanbox_f64()
}
