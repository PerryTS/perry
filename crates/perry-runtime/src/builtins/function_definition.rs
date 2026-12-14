//! Author definitions of compiled bodies (native-browser programs), read in
//! place: function object -> its static `JsFunctionInfo` -> the info's
//! definition tail (perry-abi `FunctionDefinitionRecord`). Codegen emits the
//! tail in the image; nothing is registered, copied or looked up by address.
//! No GC roots: the data is static.
use crate::closure::ClosureHeader;

#[repr(C)]
#[derive(Default, Debug, PartialEq, Eq)]
pub struct PerryFunctionDefinitionV1 {
    pub line: u32,
    pub column: u32,
    pub character_position: u32,
    pub module_len: u32,
    pub name_len: u32,
}

/// Copy out the definition of the function object `function` (a closure
/// payload pointer; a caller unwraps bound functions first). Status:
/// 0 copied, 1 no definition (not a function object, or a body without one),
/// 3 insufficient buffers, 4 invalid output; 2 (ambiguous) cannot occur, as
/// a function's info names exactly one definition. The header is zeroed on 1
/// and 4; on 3 it holds the required lengths and neither buffer is touched.
/// Strings are length-delimited UTF-8 without a terminator.
///
/// # Safety
/// `output` must be writable and aligned. Nonempty output buffers must be
/// writable for their capacities and must not overlap each other or `output`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_function_definition_copy_v2(
    function: *const u8,
    output: *mut PerryFunctionDefinitionV1,
    module: *mut u8,
    module_capacity: u32,
    name: *mut u8,
    name_capacity: u32,
) -> u32 {
    if output.is_null() {
        return 4;
    }
    // GC_STORE_AUDIT(POINTER_FREE): the caller-owned C output struct holds only integer position and length fields.
    unsafe { output.write(PerryFunctionDefinitionV1::default()) };
    let closure = crate::closure::clean_closure_ptr(function as *const ClosureHeader);
    let info = crate::closure::closure_info(closure);
    #[cfg(feature = "native-host-objects")]
    let info = info
        .and_then(|info| crate::object::native_module::host_method::definition_info(closure, info));
    let Some(definition) = info.and_then(|info| info.definition()) else {
        return 1;
    };
    let (module_len, name_len) = (definition.module.len() as u32, definition.name.len() as u32);
    unsafe {
        // GC_STORE_AUDIT(POINTER_FREE): the caller-owned C output struct holds only integer position and length fields.
        output.write(PerryFunctionDefinitionV1 {
            line: definition.line,
            column: definition.column,
            character_position: definition.character_position,
            module_len,
            name_len,
        });
    }
    if module_capacity < module_len || name_capacity < name_len {
        return 3;
    }
    if module.is_null() || (name_len != 0 && name.is_null()) {
        // GC_STORE_AUDIT(POINTER_FREE): the caller-owned C output struct holds only integer position and length fields.
        unsafe { output.write(PerryFunctionDefinitionV1::default()) };
        return 4;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(definition.module.as_ptr(), module, definition.module.len());
        if name_len != 0 {
            std::ptr::copy_nonoverlapping(definition.name.as_ptr(), name, definition.name.len());
        }
    }
    0
}

#[cfg(all(test, feature = "native-host-objects"))]
mod method_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen_abi::{FunctionDefinitionRecord, JsFunctionInfo, FN_COMPILED_BODY};

    #[repr(C)]
    struct Image {
        info: JsFunctionInfo,
        record: FunctionDefinitionRecord,
        module: [u8; 18],
        name: [u8; 11],
    }

    /// An info with a definition tail laid out as codegen emits it.
    pub(super) fn image_info() -> &'static JsFunctionInfo {
        let mut info = unsafe {
            JsFunctionInfo::from_code(crate::closure::body_call::native_noop0 as *const u8, 0)
        }
        .with_definition_offset(std::mem::offset_of!(Image, record) as i32);
        info.flags |= FN_COMPILED_BODY;
        let image = Box::leak(Box::new(Image {
            info,
            record: FunctionDefinitionRecord {
                module_delta: std::mem::offset_of!(Image, module) as i32,
                module_len: 18,
                name_delta: std::mem::offset_of!(Image, name) as i32,
                name_len: 11,
                line: 3,
                column: 8,
                character_position: 42,
            },
            module: *b"definition\xcf\x80\0.js\0\0",
            name: *b"handler\xf0\x9f\x98\x80",
        }));
        &image.info
    }

    #[test]
    fn reads_the_definition_through_the_function_info_with_buffer_bounds() {
        let info = image_info();
        let closure = crate::closure::js_closure_alloc(info, 0) as *const u8;
        let mut header = PerryFunctionDefinitionV1::default();
        let (mut module, mut name) = ([0xa5u8; 40], [0xa5u8; 40]);
        let status = unsafe {
            perry_function_definition_copy_v2(
                closure,
                &mut header,
                module.as_mut_ptr(),
                1,
                name.as_mut_ptr(),
                40,
            )
        };
        assert_eq!(status, 3);
        assert_eq!((module, name), ([0xa5; 40], [0xa5; 40]));
        assert_eq!(
            (header.line, header.column, header.character_position),
            (3, 8, 42)
        );
        assert_eq!((header.module_len, header.name_len), (18, 11));
        let status = unsafe {
            perry_function_definition_copy_v2(
                closure,
                &mut header,
                module.as_mut_ptr(),
                40,
                name.as_mut_ptr(),
                40,
            )
        };
        assert_eq!(status, 0);
        assert_eq!(&module[..18], b"definition\xcf\x80\0.js\0\0");
        assert_eq!(&name[..11], "handler😀".as_bytes());
        assert_eq!(module[18], 0xa5);
    }

    #[test]
    fn a_function_without_a_definition_or_a_non_function_reads_nothing() {
        let plain = crate::fn_info!(crate::closure::body_call::native_noop0, 0);
        let closure = crate::closure::js_closure_alloc(plain, 0) as *const u8;
        let mut header = PerryFunctionDefinitionV1 {
            line: 99,
            ..Default::default()
        };
        for function in [closure, std::ptr::null(), 0x10 as *const u8] {
            let status = unsafe {
                perry_function_definition_copy_v2(
                    function,
                    &mut header,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    0,
                )
            };
            assert_eq!(status, 1);
            assert_eq!(header, PerryFunctionDefinitionV1::default());
        }
        let status = unsafe {
            perry_function_definition_copy_v2(
                closure,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(status, 4);
    }
}
