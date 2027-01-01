//! Cross-module `Expr::ExternFuncRef` calls: built-in externs, Perry dispatch
//! tables, V8 fallback bridges, and generic `perry_fn_<src>__<name>` calls.

use super::builtin_table_gate::callee_is_from_perry_module;
use crate::expr::record_value::ValueRecord;
use crate::native_value::rep::BufferViewShape;
use anyhow::{Result, anyhow};
use perry_api_manifest::{
    NativeAbiType, NativeHandleAbi, NativeHandleOwnership, NativeHandleThreadAffinity, NativePodAbi,
};
use perry_hir::Expr;
use perry_hir::types::Type as HirType;

use crate::expr::{FnCtx, lower_expr, nanbox_string_inline};
use crate::nanbox::{POINTER_MASK_I64, double_literal};
use crate::native_value::{
    AliasState, BoundsState, BufferAccessMode, BufferElem, BufferIndexUnit, LoweredValue,
    MaterializationReason, NativeAbiDirection, NativeAbiTypeRecord, NativeRep, PodLayoutManifest,
    PodRecordViewManifest, SemanticKind, layout_for_manifest_pod, layout_runtime_id,
    llvm_type_for_native_rep, materialize_js_value, materialize_native_handle_to_js_value,
    materialize_promise_boundary_to_js_value, record_runtime_native_handle_box_transition,
};
use crate::type_analysis::{is_array_expr, is_array_type, is_string_expr};
use crate::types::{DOUBLE, F32, I1, I8, I16, I32, I64, PTR, VOID};

use super::{
    lower_perry_ui_table_call, perry_background_table_lookup, perry_system_table_lookup,
    perry_updater_table_lookup, try_rewrite_perry_tui_jsx_intrinsic,
};

mod pod_params;
pub(super) use pod_params::{lower_manifest_pod_param, lower_manifest_pod_view_param};

/// The heap value a parameter of a declared native function takes as a pointer.
#[derive(Clone, Copy, PartialEq)]
enum PointerForm {
    Text,
    Array,
}

/// The type the declaration gives the argument at `idx`.
fn declared_type(params: &[HirType], idx: usize) -> Option<&HirType> {
    match params.last() {
        Some(HirType::Generic { base, type_args })
            if base == perry_hir::types::REST_PARAMETER && idx + 1 >= params.len() =>
        {
            type_args.first()
        }
        _ => params.get(idx),
    }
}

/// What a parameter declared as `ty` takes, also when it may be left out.
fn declared_form(ty: &HirType) -> Option<PointerForm> {
    match ty {
        HirType::String | HirType::StringLiteral(_) => Some(PointerForm::Text),
        HirType::Union(members) => {
            let mut present = members
                .iter()
                .filter(|m| !matches!(m, HirType::Void | HirType::Null))
                .map(declared_form);
            let form = present.next()??;
            present.all(|other| other == Some(form)).then_some(form)
        }
        _ => is_array_type(ty).then_some(PointerForm::Array),
    }
}

fn record_native_abi_param(
    ctx: &mut FnCtx<'_>,
    descriptor: &NativeAbiType,
    js_argument_index: usize,
    abi_slot_index: usize,
    lowered: &LoweredValue,
    runtime_guard: Option<(&'static str, &'static str)>,
    note: impl Into<String>,
) {
    let mut abi_record = NativeAbiTypeRecord::new(
        descriptor,
        NativeAbiDirection::Param,
        Some(js_argument_index),
        abi_slot_index,
    );
    if let Some((helper, requirement)) = runtime_guard {
        abi_record = abi_record.with_runtime_guard(helper, requirement);
    }
    ctx.record_lowered_value_with_native_abi(
        "NativeLibraryParam",
        format!("native_library.param.{}", descriptor.canonical_kind()),
        lowered,
        abi_record,
        vec![note.into()],
    );
}

fn record_native_abi_return(
    ctx: &mut FnCtx<'_>,
    descriptor: &NativeAbiType,
    lowered: &LoweredValue,
    name: &str,
) {
    ctx.record_lowered_value_with_native_abi(
        "NativeLibraryReturn",
        format!("native_library.raw_{}", descriptor.canonical_kind()),
        lowered,
        NativeAbiTypeRecord::new(descriptor, NativeAbiDirection::Return, None, 0),
        vec![format!("runtime={}", name)],
    );
}

fn materialize_checked_integer_return(
    ctx: &mut FnCtx<'_>,
    raw: &str,
    helper: &'static str,
    descriptor: &NativeAbiType,
) -> String {
    let value = ctx.block().call(DOUBLE, helper, &[(I64, raw)]);
    let lowered = LoweredValue::js_value(value.clone());
    ctx.record_lowered_value(
        "NativeLibraryReturnMaterialize",
        None,
        "native_library.checked_integer_return",
        &lowered,
        ValueRecord {
            bounds_state: None,
            alias_state: None,
            materialization_reason: Some(MaterializationReason::ReturnAbi),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("descriptor={}", descriptor.canonical_kind()),
                format!("guard={helper}"),
                "requirement=exact_js_safe_integer".to_string(),
            ],
        },
    );
    value
}

/// The runtime guards of a `buffer+len` span, `(data pointer, byte length)`.
pub(crate) fn buffer_span_helpers(descriptor: &NativeAbiType) -> (&'static str, &'static str) {
    match descriptor {
        NativeAbiType::BufferAndLen { nullable: true } => (
            "js_native_abi_check_nullable_buffer_data_ptr",
            "js_native_abi_check_nullable_buffer_byte_len",
        ),
        _ => (
            "js_native_abi_check_buffer_data_ptr",
            "js_native_abi_check_buffer_byte_len",
        ),
    }
}

/// A typed array for a native file: its first element and its length.
pub(super) fn lower_number_array_param(
    ctx: &mut FnCtx<'_>,
    descriptor: &NativeAbiType,
    js_argument_index: usize,
    abi_slot_index: usize,
    val: &str,
    lowered: &mut Vec<String>,
    arg_types: &mut Vec<crate::types::LlvmType>,
) {
    let NativeAbiType::NumberArray { kind, nullable } = descriptor else {
        unreachable!("the caller matched a number array")
    };
    let kind = kind.to_string();
    let nullable = if *nullable { "1" } else { "0" };
    // One question to the runtime: it proves the array only once.
    let length_slot = ctx.func.alloca_entry(I32);
    let first = ctx.block().call(
        I64,
        "js_native_number_array",
        &[
            (DOUBLE, val),
            (I32, &kind),
            (I32, nullable),
            (PTR, &length_slot),
        ],
    );
    let length = ctx.block().load(I32, &length_slot);
    record_native_abi_param(
        ctx,
        descriptor,
        js_argument_index,
        abi_slot_index,
        &LoweredValue::native_handle(first.clone()),
        Some(("js_native_number_array", "typed_array_class")),
        "number_array.data",
    );
    record_native_abi_param(
        ctx,
        descriptor,
        js_argument_index,
        abi_slot_index + 1,
        &LoweredValue::u32(length.clone()),
        Some(("js_native_number_array", "typed_array_class")),
        "number_array.length",
    );
    lowered.push(first);
    arg_types.push(I64);
    lowered.push(length);
    arg_types.push(I32);
}

pub(super) fn lower_buffer_and_len_param(
    ctx: &mut FnCtx<'_>,
    descriptor: &NativeAbiType,
    js_argument_index: usize,
    abi_slot_index: usize,
    val: &str,
    lowered: &mut Vec<String>,
    arg_types: &mut Vec<crate::types::LlvmType>,
) {
    let (data_helper, len_helper) = buffer_span_helpers(descriptor);
    let blk = ctx.block();
    let data_ptr = blk.call(PTR, data_helper, &[(DOUBLE, val)]);
    let byte_len = blk.call(I64, len_helper, &[(DOUBLE, val)]);
    let ptr_value = LoweredValue::buffer_view(
        data_ptr.clone(),
        byte_len.clone(),
        BufferViewShape {
            elem: BufferElem::U8,
            element_width_bytes: 1,
            index_unit: BufferIndexUnit::Byte,
            view_byte_offset: None,
            length_offset_from_data: 0,
            bounds: BoundsState::Unknown,
            alias: AliasState::Unknown,
        },
    );
    record_native_abi_param(
        ctx,
        descriptor,
        js_argument_index,
        abi_slot_index,
        &ptr_value,
        Some((data_helper, "registered_buffer_span_data")),
        "buffer+len.data_ptr",
    );
    let len_value = LoweredValue::usize(byte_len.clone());
    record_native_abi_param(
        ctx,
        descriptor,
        js_argument_index,
        abi_slot_index + 1,
        &len_value,
        Some((len_helper, "registered_buffer_span_byte_len")),
        "buffer+len.byte_len",
    );
    lowered.push(data_ptr);
    arg_types.push(PTR);
    lowered.push(byte_len);
    arg_types.push(I64);
}

fn i64_literal_from_u64(value: u64) -> String {
    (value as i64).to_string()
}

fn handle_ownership_code(ownership: NativeHandleOwnership) -> &'static str {
    match ownership {
        NativeHandleOwnership::Borrowed => "1",
        NativeHandleOwnership::Owned => "2",
    }
}

fn handle_thread_code(thread: NativeHandleThreadAffinity) -> &'static str {
    match thread {
        NativeHandleThreadAffinity::Any => "0",
        NativeHandleThreadAffinity::Main => "1",
        NativeHandleThreadAffinity::Creator => "2",
    }
}

fn handle_debug_name_global(ctx: &mut FnCtx<'_>, handle: &NativeHandleAbi) -> (String, String) {
    let idx = ctx.strings.intern(&handle.debug_name);
    let entry = ctx.strings.entry(idx);
    (
        format!("@{}", entry.bytes_global),
        entry.byte_len.to_string(),
    )
}

/// An argument's place in the call and in the ABI.
#[derive(Clone, Copy)]
pub(crate) struct ArgIndex {
    pub(crate) js_argument_index: usize,
    pub(crate) abi_slot_index: usize,
}

fn lower_native_handle_param(
    ctx: &mut FnCtx<'_>,
    descriptor: &NativeAbiType,
    handle: &NativeHandleAbi,
    ArgIndex {
        js_argument_index,
        abi_slot_index,
    }: ArgIndex,
    val: &str,
    lowered: &mut Vec<String>,
    arg_types: &mut Vec<crate::types::LlvmType>,
) {
    let type_id = i64_literal_from_u64(handle.type_id());
    let nullable = if handle.nullable { "1" } else { "0" };
    let ownership = handle_ownership_code(handle.ownership);
    let thread = handle_thread_code(handle.thread);
    let raw = ctx.block().call(
        I64,
        "js_native_handle_unwrap",
        &[
            (DOUBLE, val),
            (I64, &type_id),
            (I32, nullable),
            (I32, ownership),
            (I32, thread),
        ],
    );
    let native = LoweredValue::native_handle(raw.clone());
    record_native_abi_param(
        ctx,
        descriptor,
        js_argument_index,
        abi_slot_index,
        &native,
        Some(("js_native_handle_unwrap", "native_handle_contract")),
        "native_handle.unwrap",
    );
    lowered.push(raw);
    arg_types.push(I64);
}

fn materialize_native_handle_return(
    ctx: &mut FnCtx<'_>,
    raw: &str,
    handle: &NativeHandleAbi,
) -> String {
    let type_id = i64_literal_from_u64(handle.type_id());
    let nullable = if handle.nullable { "1" } else { "0" };
    let thread = handle_thread_code(handle.thread);
    let (debug_name_global, debug_name_len) = handle_debug_name_global(ctx, handle);
    let boxed = match handle.ownership {
        NativeHandleOwnership::Owned => {
            let finalizer = handle
                .finalizer
                .as_ref()
                .map(|symbol| {
                    ctx.pending_declares
                        .push((symbol.clone(), VOID, vec![PTR, PTR]));
                    format!("@{symbol}")
                })
                .unwrap_or_else(|| "null".to_string());
            ctx.block().call(
                DOUBLE,
                "js_native_handle_new_owned",
                &[
                    (I64, raw),
                    (I64, &type_id),
                    (I32, nullable),
                    (I32, thread),
                    (PTR, &finalizer),
                    (PTR, &debug_name_global),
                    (I64, &debug_name_len),
                ],
            )
        }
        NativeHandleOwnership::Borrowed => ctx.block().call(
            DOUBLE,
            "js_native_handle_new_borrowed",
            &[
                (I64, raw),
                (I64, &type_id),
                (I32, nullable),
                (I32, thread),
                (PTR, &debug_name_global),
                (I64, &debug_name_len),
            ],
        ),
    };
    record_runtime_native_handle_box_transition(ctx, &boxed, MaterializationReason::ReturnAbi);
    boxed
}

/// `val` for a native function that decodes the word itself: a package may carry
/// a `perry-ffi` that does not know a growing string, so it gets the heap form.
fn flat_string_argument(ctx: &mut FnCtx<'_>, val: &str) -> String {
    use crate::expr::nanbox_inline::emit_is_growing_string;
    let bits = ctx.block().bitcast_double_to_i64(val);
    let growing = emit_is_growing_string(ctx.block(), &bits);
    let flat_idx = ctx.new_cold_block("native.arg.growing");
    let done_idx = ctx.new_block("native.arg.done");
    let (flat_l, done_l) = (ctx.block_label(flat_idx), ctx.block_label(done_idx));
    let entry = ctx.block().label.clone();
    ctx.block().cond_br(&growing, &flat_l, &done_l);
    ctx.current_block = flat_idx;
    let header = ctx.block().call(I64, "js_ffi_arg_ptr", &[(DOUBLE, val)]);
    let flat = crate::expr::nanbox_string_inline(ctx.block(), &header);
    ctx.block().br(&done_l);
    ctx.current_block = done_idx;
    ctx.block().phi(DOUBLE, &[(val, &entry), (&flat, &flat_l)])
}

/// The 64 bits of a `bigint` parameter, by `helper` of the runtime.
/// The `i32` constant for `val`, when it is the literal of a whole number from
/// `min` to `max`: what the runtime's check would answer, known now. Any other
/// literal keeps the check, which throws.
fn whole_constant(val: &str, min: i64, max: i64) -> Option<String> {
    let number: f64 = val.parse().ok()?;
    let whole = number as i64;
    (whole as f64 == number && (min..=max).contains(&whole)).then(|| (whole as i32).to_string())
}

fn lower_bigint_param(
    ctx: &mut FnCtx<'_>,
    descriptor: &NativeAbiType,
    js_argument_index: usize,
    abi_slot_index: usize,
    check: (&'static str, &'static str),
    val: &str,
) -> String {
    let raw = ctx.block().call(I64, check.0, &[(DOUBLE, val)]);
    let native = match descriptor {
        NativeAbiType::BigI64 => LoweredValue::i64(raw.clone()),
        _ => LoweredValue::u64(raw.clone()),
    };
    record_native_abi_param(
        ctx,
        descriptor,
        js_argument_index,
        abi_slot_index,
        &native,
        Some(check),
        "bigint.checked",
    );
    raw
}

pub(super) fn lower_manifest_param(
    ctx: &mut FnCtx<'_>,
    descriptor: &NativeAbiType,
    ArgIndex {
        js_argument_index,
        abi_slot_index,
    }: ArgIndex,
    val: &str,
    coerced_ptr: Option<&str>,
    lowered: &mut Vec<String>,
    arg_types: &mut Vec<crate::types::LlvmType>,
) {
    match descriptor {
        NativeAbiType::JsValue | NativeAbiType::F64 | NativeAbiType::OptionalF64 => {
            let (raw, native, guard, note) = match descriptor {
                NativeAbiType::JsValue => {
                    let val = flat_string_argument(ctx, val);
                    (
                        val.clone(),
                        LoweredValue::js_value(val),
                        None,
                        "direct.double",
                    )
                }
                // `number?`: the number, or the `undefined` bits.
                NativeAbiType::OptionalF64 => {
                    let raw = ctx.block().call(
                        DOUBLE,
                        "js_native_abi_check_optional_f64",
                        &[(DOUBLE, val)],
                    );
                    (
                        raw.clone(),
                        LoweredValue::f64(raw),
                        Some(("js_native_abi_check_optional_f64", "number_or_undefined")),
                        "f64.checked_optional_number",
                    )
                }
                _ => {
                    let raw = ctx
                        .block()
                        .call(DOUBLE, "js_native_abi_check_f64", &[(DOUBLE, val)]);
                    (
                        raw.clone(),
                        LoweredValue::f64(raw),
                        Some(("js_native_abi_check_f64", "number")),
                        "f64.checked_number",
                    )
                }
            };
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                guard,
                note,
            );
            lowered.push(raw);
            arg_types.push(DOUBLE);
        }
        NativeAbiType::String => {
            // `coerced_ptr` is the rooted result of the coercion pass (#11830);
            // only a string literal is still checked here.
            let blk = ctx.block();
            let raw_ptr = match coerced_ptr {
                Some(ptr) => ptr.to_string(),
                None => blk.call(I64, "js_native_abi_check_string_ptr", &[(DOUBLE, val)]),
            };
            let ptr_val = blk.inttoptr(I64, &raw_ptr);
            let native = LoweredValue::native_handle(raw_ptr);
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_string_ptr", "string")),
                "string.checked_pointer",
            );
            lowered.push(ptr_val);
            arg_types.push(PTR);
        }
        NativeAbiType::Json => {
            // #5626: the JS argument (object/array/primitive) is serialized to
            // a JSON string at the call site, then passed through the same
            // single `string` ABI slot as `NativeAbiType::String`. The native
            // side receives a `*const StringHeader` and `serde_json`-decodes it.
            // `type_hint` 0 == TYPE_UNKNOWN (let the runtime classify the value).
            let blk = ctx.block();
            let raw_ptr = match coerced_ptr {
                Some(ptr) => ptr.to_string(),
                None => blk.call(I64, "js_json_stringify", &[(DOUBLE, val), (I32, "0")]),
            };
            let ptr_val = blk.inttoptr(I64, &raw_ptr);
            let native = LoweredValue::native_handle(raw_ptr);
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_json_stringify", "json_serialized_string")),
                "json.stringified_pointer",
            );
            lowered.push(ptr_val);
            arg_types.push(PTR);
        }
        NativeAbiType::Bool => {
            let raw = ctx.block().call(I32, "js_is_truthy", &[(DOUBLE, val)]);
            let native = LoweredValue::i32(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_is_truthy", "truthiness_coercion")),
                "bool.truthy_i32",
            );
            lowered.push(raw);
            arg_types.push(I32);
        }
        NativeAbiType::I8 => {
            let raw = ctx
                .block()
                .call(I8, "js_native_abi_check_i8", &[(DOUBLE, val)]);
            let native = LoweredValue::i8(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_i8", "int8_range")),
                "i8.checked",
            );
            lowered.push(raw);
            arg_types.push(I8);
        }
        NativeAbiType::I16 => {
            let raw = ctx
                .block()
                .call(I16, "js_native_abi_check_i16", &[(DOUBLE, val)]);
            let native = LoweredValue::i16(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_i16", "int16_range")),
                "i16.checked",
            );
            lowered.push(raw);
            arg_types.push(I16);
        }
        NativeAbiType::I32 => {
            let raw = match whole_constant(val, i32::MIN.into(), i32::MAX.into()) {
                Some(constant) => constant,
                None => ctx
                    .block()
                    .call(I32, "js_native_abi_check_i32", &[(DOUBLE, val)]),
            };
            let native = LoweredValue::i32(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_i32", "int32_range")),
                "i32.checked",
            );
            lowered.push(raw);
            arg_types.push(I32);
        }
        NativeAbiType::I64 | NativeAbiType::I64String => {
            let raw = ctx
                .block()
                .call(I64, "js_native_abi_check_i64", &[(DOUBLE, val)]);
            let native = LoweredValue::i64(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_i64", "safe_integer_i64")),
                "i64.checked",
            );
            lowered.push(raw);
            arg_types.push(I64);
        }
        NativeAbiType::U8 => {
            let raw = ctx
                .block()
                .call(I8, "js_native_abi_check_u8", &[(DOUBLE, val)]);
            let native = LoweredValue::u8(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_u8", "uint8_range")),
                "u8.checked",
            );
            lowered.push(raw);
            arg_types.push(I8);
        }
        NativeAbiType::U16 => {
            let raw = ctx
                .block()
                .call(I16, "js_native_abi_check_u16", &[(DOUBLE, val)]);
            let native = LoweredValue::u16(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_u16", "uint16_range")),
                "u16.checked",
            );
            lowered.push(raw);
            arg_types.push(I16);
        }
        NativeAbiType::U32 | NativeAbiType::BufferLen => {
            let raw = match whole_constant(val, u32::MIN.into(), u32::MAX.into()) {
                Some(constant) => constant,
                None => ctx
                    .block()
                    .call(I32, "js_native_abi_check_u32", &[(DOUBLE, val)]),
            };
            let native = if matches!(descriptor, NativeAbiType::BufferLen) {
                LoweredValue::buffer_len(raw.clone())
            } else {
                LoweredValue::u32(raw.clone())
            };
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_u32", "uint32_range")),
                "u32.checked",
            );
            lowered.push(raw);
            arg_types.push(I32);
        }
        NativeAbiType::U64 | NativeAbiType::USize => {
            let helper = if matches!(descriptor, NativeAbiType::USize) {
                "js_native_abi_check_usize"
            } else {
                "js_native_abi_check_u64"
            };
            let raw = ctx.block().call(I64, helper, &[(DOUBLE, val)]);
            let native = if matches!(descriptor, NativeAbiType::USize) {
                LoweredValue::usize(raw.clone())
            } else {
                LoweredValue::u64(raw.clone())
            };
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some((helper, "safe_unsigned_integer")),
                "u64.checked",
            );
            lowered.push(raw);
            arg_types.push(I64);
        }
        NativeAbiType::BigU64 | NativeAbiType::BigI64 => {
            let is_signed = matches!(descriptor, NativeAbiType::BigI64);
            let (helper, range) = match is_signed {
                true => ("js_native_abi_check_bigint_i64", "bigint_i64_range"),
                false => ("js_native_abi_check_bigint_u64", "bigint_u64_range"),
            };
            let raw = lower_bigint_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                (helper, range),
                val,
            );
            lowered.push(raw);
            arg_types.push(I64);
        }
        NativeAbiType::ISize => {
            let raw = ctx
                .block()
                .call(I64, "js_native_abi_check_isize", &[(DOUBLE, val)]);
            let native = LoweredValue::isize(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_isize", "safe_integer_isize")),
                "isize.checked",
            );
            lowered.push(raw);
            arg_types.push(I64);
        }
        NativeAbiType::F32 => {
            let raw = ctx
                .block()
                .call(F32, "js_native_abi_check_f32", &[(DOUBLE, val)]);
            let native = LoweredValue::f32(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_f32", "number_f32_range")),
                "f32.checked",
            );
            lowered.push(raw);
            arg_types.push(F32);
        }
        NativeAbiType::Ptr => {
            let raw = ctx
                .block()
                .call(I64, "js_native_abi_check_ptr", &[(DOUBLE, val)]);
            let native = LoweredValue::native_handle(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_ptr", "pointer_payload")),
                "ptr.checked_unbox",
            );
            lowered.push(raw);
            arg_types.push(I64);
        }
        NativeAbiType::Handle(handle) => {
            lower_native_handle_param(
                ctx,
                descriptor,
                handle,
                ArgIndex {
                    js_argument_index,
                    abi_slot_index,
                },
                val,
                lowered,
                arg_types,
            );
        }
        NativeAbiType::NativeObject(class) => {
            let type_id = i64_literal_from_u64(class.type_id());
            let nullable = if class.nullable { "1" } else { "0" };
            let raw = ctx.block().call(
                I64,
                "js_native_object_address",
                &[(DOUBLE, val), (I64, &type_id), (I32, nullable)],
            );
            let native = LoweredValue::native_handle(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_object_address", "native_handle_contract")),
                "native_object.address",
            );
            lowered.push(raw);
            arg_types.push(I64);
        }
        NativeAbiType::NumberArray { .. } => {
            lower_number_array_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                val,
                lowered,
                arg_types,
            );
        }
        NativeAbiType::Promise(_) => {
            let raw = ctx
                .block()
                .call(I64, "js_native_abi_check_promise", &[(DOUBLE, val)]);
            let native = LoweredValue::promise_boundary(raw.clone());
            record_native_abi_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                &native,
                Some(("js_native_abi_check_promise", "promise_object")),
                "promise_boundary.checked_unbox",
            );
            lowered.push(raw);
            arg_types.push(I64);
        }
        // `bytes` passes the strict `buffer+len` window; it differs in what
        // the callee may do with it (read only), not in the lowering.
        NativeAbiType::BufferAndLen { .. } | NativeAbiType::Bytes => {
            lower_buffer_and_len_param(
                ctx,
                descriptor,
                js_argument_index,
                abi_slot_index,
                val,
                lowered,
                arg_types,
            );
        }
        NativeAbiType::Pod(_) | NativeAbiType::PodAndCount(_) | NativeAbiType::HandleId => {
            unreachable!("POD ABI params are lowered before JSValue materialization")
        }
        NativeAbiType::Void => {
            lowered.push(val.to_string());
            arg_types.push(DOUBLE);
        }
    }
}

pub fn try_lower_extern_func_call(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    // Cross-module function call via ExternFuncRef. The HIR carries the
    // function name; we look up the source module's prefix in
    // `import_function_prefixes` (built by the CLI from hir.imports) and
    // generate `perry_fn_<source_prefix>__<name>`. The function is
    // declared in the OTHER module's compilation; here we just emit a
    // direct LLVM call to its scoped name and the system linker
    // resolves the symbol when the .o files are linked together.
    let Expr::ExternFuncRef {
        name,
        param_types: ext_param_types,
        return_type: ext_return_type,
    } = callee
    else {
        return Ok(None);
    };
    // Issue #5621: ergonomic camelCase native-library exports. When a
    // `perry.nativeLibrary` package exposes a spec-faithful camelCase
    // binding (`requestAdapter`) over a snake_case `js_<pkg>_*` FFI symbol
    // (`js_webgpu_request_adapter`), the CLI driver records the
    // binding → symbol mapping in `ffi_aliases`. Rewrite `name` to the
    // manifest symbol up front so every `ffi_signatures` lookup below hits
    // and codegen emits the call (and `declare`) against the real FFI
    // symbol — instead of routing through the package's throwing TS
    // wrapper body or a bare extern to the alias. Exact-match raw exports
    // (`@perryts/storekit`) carry no alias and pass through unchanged.
    let aliased_symbol = ctx.ffi_aliases.get(name).cloned();
    let name: &String = aliased_symbol.as_ref().unwrap_or(name);
    if let Some(import) = crate::web_ffi::parse_alias(name) {
        return super::web_ffi::lower(ctx, import, args, ext_return_type).map(Some);
    }
    // Issue #1317: when `name` is bound to a named import from a Node
    // submodule Perry recognizes but doesn't yet back with a real impl
    // (`node:timers/promises`, `node:readline/promises`,
    // `node:stream/promises`, `node:stream/consumers`, `node:sys`), the
    // shadowing import collides with global names like `setTimeout`/
    // `setInterval`/`setImmediate`. Without this guard, e.g.
    // `import { setTimeout } from "node:timers/promises";
    //  await setTimeout(1, { a: 1 }, { ref: false })`
    // would lower to the global `setTimeout(fn, delay, ...args)` fast
    // path below — handing `1` to `js_set_timeout_callback_args` as if
    // it were a callback handle and segfaulting on the next dispatch.
    // Skip the fast-path table so the call falls through to the regular
    // closure-dispatch lowering, which invokes the named-import
    // singleton's thunk (raising the "not yet implemented" error).
    if ctx.import_function_node_submodule.contains_key(name) {
        return Ok(None);
    }
    // Timers (`setTimeout`/`setInterval`/`setImmediate` and their `clear*`
    // siblings) live in `extern_timers.rs`. Split out under #7210, when the GC
    // rooting fix for their trailing-argument staging buffers pushed this file
    // over the 2000-line cap (`scripts/check/check_file_size.sh`). Dispatched HERE,
    // immediately above the match, because they were its first arms: arm order
    // is observable (`"setTimeout" if args.len() == 1` must still beat the
    // generic consumer-prefix path at the bottom), and every guard they carry
    // is on `args.len()`, so a non-matching timer name or arity falls through
    // to exactly the arm it fell through to before.
    if let Some(v) = super::extern_timers::try_lower_extern_timer_call(ctx, name.as_str(), args)? {
        return Ok(Some(v));
    }
    // A program's import or native library symbol of one of these names is called.
    let builtin = !ctx.has_imported_extern_binding(name) && !ctx.ffi_signatures.contains_key(name);
    // The builtins answered here take no argument, but the program's are still evaluated.
    if builtin
        && matches!(
            name.as_str(),
            "gc" | "getAppVersion" | "getAppBuildNumber" | "getBundleId"
        )
    {
        for arg in args {
            lower_expr(ctx, arg)?;
        }
    }
    match name.as_str() {
        "gc" if builtin => {
            ctx.block().call_void("js_gc_collect", &[]);
            return Ok(Some(double_literal(f64::from_bits(
                crate::nanbox::TAG_UNDEFINED,
            ))));
        }
        "getAppVersion" if builtin => {
            let version = ctx.app_metadata.version.clone();
            let idx = ctx.strings.intern(&version);
            let handle_global = format!("@{}", ctx.strings.entry(idx).handle_global);
            return Ok(Some(ctx.block().load(DOUBLE, &handle_global)));
        }
        "getAppBuildNumber" if builtin => {
            return Ok(Some(double_literal(ctx.app_metadata.build_number as f64)));
        }
        "getBundleId" if builtin => {
            let bundle_id = ctx.app_metadata.bundle_id.clone();
            let idx = ctx.strings.intern(&bundle_id);
            let handle_global = format!("@{}", ctx.strings.entry(idx).handle_global);
            return Ok(Some(ctx.block().load(DOUBLE, &handle_global)));
        }
        // JSX runtime calls: `jsx(type, props)` and `jsxs(type, props)`.
        // The HIR lowers <div>…</div> to ExternFuncRef { name: "jsx" } and
        // <div><a/><b/></div> (multiple children) to "jsxs".  The first arg
        // is the element type (a string literal for HTML tags, or a NaN-boxed
        // function/class reference for components); the second arg is a
        // NaN-boxed props object (or TAG_NULL).  Both are passed as DOUBLE so
        // the ABI is uniform regardless of whether the type arg is a string or
        // a component reference — avoiding the PTR vs DOUBLE divergence that
        // the generic ExternFuncRef path would otherwise produce for string
        // literals.  The runtime adapter `js_jsx`/`js_jsxs` handles Perry's
        // built-in TSX path: intrinsic HTML-style tags render to boxed HTML,
        // fragments render their children, and function components are called
        // with the props object.
        //
        // perry/tui JSX intrinsic rewriter (#689). When the first arg
        // is `ExternFuncRef { name: "__perry_jsx_intrinsic::<mod>::<method>__" }`
        // (the HIR's marker for `<Box>` / `<Text>` resolved against a
        // native module — see `crates/perry-hir/src/jsx.rs`), bypass
        // the runtime `js_jsx` adapter entirely and route the call
        // through `lower_native_method_call` so the JSX form lowers
        // to the same widget builder the function-call form would.
        // Today this covers Box + Text from `perry/tui`; other
        // intrinsics (Spacer / Input / Spinner / List / Select /
        // ProgressBar / Table / Tabs / TextArea) are listed as follow-up
        // scope in #689 and continue to fall through to `js_jsx`; the runtime
        // returns `undefined` for those unrecognised intrinsic sentinels until
        // the rewriter is extended.
        "jsx" | "jsxs" if !ctx.has_imported_extern_binding(name) => {
            if let Some(call) = try_rewrite_perry_tui_jsx_intrinsic(ctx, name == "jsxs", args)? {
                return Ok(Some(call));
            }
            let runtime_fn = if name == "jsx" { "js_jsx" } else { "js_jsxs" };
            // #11789 sweep: the element type is held while the props object
            // (whose children are calls) is lowered.
            let (lowered, group) = super::lower_call_args_rooted(ctx, args)?;
            let arg_slices: Vec<(crate::types::LlvmType, &str)> =
                lowered.iter().map(|s| (DOUBLE, s.as_str())).collect();
            let result = ctx.block().call(DOUBLE, runtime_fn, &arg_slices);
            group.release(ctx);
            return Ok(Some(result));
        }
        _ => {}
    }
    // Issue #841: direct call against a named import from one of the
    // five recognized Node submodules (`import { pipeline } from
    // "node:stream/promises"; pipeline()`). The HIR registers
    // `pipeline` as an imported func; without this routing the
    // catch-all below tries to emit a bare LLVM call to `@pipeline`
    // and the linker errors with `Undefined symbols: _pipeline`.
    //
    // Route to the value-form singleton getter and then dispatch
    // through the closure-call machinery — the singleton's thunk
    // throws an "is not yet implemented" Error. Real impls are
    // tracked separately under #793.
    if let Some((submod_key, exported_name)) = ctx.import_function_node_submodule.get(name).cloned()
    {
        if let Some(export) = crate::native_export_value::prepare_submodule(
            ctx.strings,
            &submod_key,
            &exported_name,
            false,
        ) {
            return Ok(Some(crate::native_export_value::call(ctx, export, args)?));
        }
        // #11789 sweep: each argument is held across the ones after it, and
        // across `js_node_submodule_export_as_function`'s allocation below.
        let (lowered_args, args_group) = super::lower_call_args_rooted(ctx, args)?;
        let submod_label = crate::expr::emit_string_literal_global(ctx, &submod_key);
        let name_label = crate::expr::emit_string_literal_global(ctx, &exported_name);
        let submod_len = submod_key.len();
        let name_len = exported_name.len();
        ctx.pending_declares.push((
            "js_node_submodule_export_as_function".to_string(),
            DOUBLE,
            vec![PTR, I32, PTR, I32],
        ));
        let blk = ctx.block();
        let closure_value = blk.call(
            DOUBLE,
            "js_node_submodule_export_as_function",
            &[
                (PTR, &submod_label),
                (I32, &submod_len.to_string()),
                (PTR, &name_label),
                (I32, &name_len.to_string()),
            ],
        );
        // Drive through the closure-call machinery and preserve the user's
        // arguments. The original #841 surface-only fix discarded args because
        // all known submodule thunks threw/no-op'd. `node:diagnostics_channel`
        // now implements real `channel(name)`, `subscribe(name, cb)`, etc., so
        // named imports must receive their actual argument list.
        let blk = ctx.block();
        let closure_bits = blk.bitcast_double_to_i64(&closure_value);
        let closure_handle = blk.and(I64, &closure_bits, POINTER_MASK_I64);
        // #10420: no 16-argument truncation — wider calls take the array path.
        let result = super::emit_closure_handle_call(ctx, &closure_handle, &lowered_args);
        args_group.release(ctx);
        return Ok(Some(result));
    }
    // perry/system dispatch: map JS names (isDarkMode, getDeviceIdiom,
    // keychainSave, etc.) to their perry_system_* / perry_* C symbols.
    // These arrive as ExternFuncRef because perry/system imports aren't
    // lowered to NativeMethodCall in the HIR.
    //
    // Issue #6087: gated on the *import source*, not the bare name — see
    // `callee_is_from_perry_module`.
    if callee_is_from_perry_module(ctx, name, "perry/system")
        && let Some(sig) = perry_system_table_lookup(name)
    {
        return Ok(Some(lower_perry_ui_table_call(ctx, sig, args)?));
    }
    // perry/updater dispatch: same shape as perry/system. Imports from
    // `perry/updater` arrive as ExternFuncRef; route by name to the
    // perry_updater_* runtime symbols in `perry-updater`.
    if callee_is_from_perry_module(ctx, name, "perry/updater")
        && let Some(sig) = perry_updater_table_lookup(name)
    {
        return Ok(Some(lower_perry_ui_table_call(ctx, sig, args)?));
    }
    // perry/background dispatch (issue #538): registerTask / schedule /
    // cancel from `perry/background`. Backed by perry_background_* in
    // libperry_ui_*.a (real impls on iOS + Android, no-op stubs
    // elsewhere). Same calling convention as perry/system.
    if callee_is_from_perry_module(ctx, name, "perry/background")
        && let Some(sig) = perry_background_table_lookup(name)
    {
        return Ok(Some(lower_perry_ui_table_call(ctx, sig, args)?));
    }
    // Built-in runtime extern functions (`js_weakmap_set`,
    // `js_regexp_exec`, etc.) that start with `js_` are resolved
    // directly against the runtime library — bypass the import-
    // map lookup and emit a direct LLVM call with an f64/f64 ABI.
    // (The declarations are added centrally in runtime_decls.rs.)
    //
    // External `perry.nativeLibrary` packages commonly export their
    // symbols with the same `js_*` prefix. If the manifest declares
    // this name, let the native-library path below emit the call and
    // declaration from `ffi_signatures` instead of treating it as a
    // runtime builtin.
    if name.starts_with("js_") && !ctx.ffi_signatures.contains_key(name) {
        // #11789 sweep: argument `i` is held across arguments `i+1..`.
        let (lowered, group) = super::lower_call_args_rooted(ctx, args)?;
        let arg_slices: Vec<(crate::types::LlvmType, &str)> =
            lowered.iter().map(|s| (DOUBLE, s.as_str())).collect();
        let result = ctx.block().call(DOUBLE, name, &arg_slices);
        group.release(ctx);
        return Ok(Some(result));
    }
    // Issue #692: default-import call against an unresolved module.
    // `import sanitizeHtml from "sanitize-html"` (when sanitize-html
    // didn't resolve to a NativeCompiled module / perry-stdlib
    // binding) lowers `sanitizeHtml(x)` to `Call { callee:
    // ExternFuncRef { name: "default" } }` — the HIR's
    // register_imported_func uses the literal `"default"` as the
    // exported-name marker for default imports (lower.rs:3727).
    // Without a source_prefix, the catch-all below emitted a direct
    // LLVM call to the bare symbol `default`, and the system linker
    // failed with `undefined reference to 'default'`. Route to the
    // runtime stub instead: lower args for side effects (so closure
    // collection / string interning still happens), then call
    // `js_unresolved_default_call` which returns NaN-boxed undefined
    // and prints a one-shot diagnostic at runtime. The program now
    // links; the user gets a clear runtime signal rather than a
    // cryptic linker error.
    if name == "default" && !ctx.import_function_prefixes.contains_key(name) {
        for a in args {
            let _ = lower_expr(ctx, a)?;
        }
        return Ok(Some(ctx.block().call(
            DOUBLE,
            "js_unresolved_default_call",
            &[],
        )));
    }
    // Native library functions (bloom_draw_rect, bloom_init_window,
    // etc.) that aren't in the import map — emit a direct call so
    // the linker resolves them against the linked native .a library.
    //
    // #1110 (follow-up to #1085): a symbol declared in the source
    // package's `perry.nativeLibrary.functions` manifest is always
    // resolved against the linked static library, never via the
    // `perry_fn_<src>__<name>` wrapper (the source `.ts` is ambient
    // and emits no wrapper). Force the FFI-manifest path whenever
    // `ffi_signatures` knows the name, even if some other code path
    // accidentally registered an entry in `import_function_prefixes`
    // (re-export chains, namespace re-exports, etc. — anything that
    // doesn't go through the #1085 per-specifier skip ends up there).
    let force_ffi_path = ctx.ffi_signatures.contains_key(name);
    let prefix_lookup = if force_ffi_path {
        None
    } else {
        ctx.import_function_prefixes.get(name).cloned()
    };
    let Some(source_prefix) = prefix_lookup else {
        // Determine per-arg types: string args need to be unboxed
        // to raw `*const u8` pointers and passed as `ptr` so the
        // ARM64 ABI puts them in x-registers (not d-registers).
        // Without this, bloom_draw_text(text, x, y, ...) passes
        // the NaN-boxed string in d0 but the native function reads
        // x0 as a *const u8 → SIGSEGV.
        // Extern C functions use the platform C ABI. Perry stores
        // all values as `double`, but native C/Rust functions may
        // take a mix of i64 (pointers/handles) and f64 (floats).
        //
        // The LLVM IR declaration type determines ARM64 register
        // placement: i64 → x-register, double → d-register.
        //
        // When the FFI manifest (`ffi_signatures`) declares a param
        // as `"i64"`, lower it via `fptosi` to put the value in an
        // x-register. This is required for handle-typed params like
        // `view: *mut EditorView` — without it the C ABI reads a
        // garbage value out of x0/x1 since Perry put the handle in
        // d-registers.
        let manifest_sig = ctx.ffi_signatures.get(name).cloned();
        if manifest_sig.is_none()
            && let Some(row) = super::ui_tables::declared_runtime_symbol_lookup(name)
        {
            let padded = super::ui_tables::pad_declared_call(row, args);
            let result = lower_perry_ui_table_call(ctx, row, padded.as_deref().unwrap_or(args))?;
            return Ok(Some(match row.ret {
                perry_dispatch::ReturnKind::Void => {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                }
                _ => result,
            }));
        }
        // The declaration decides the ABI form of a text or an array. The
        // argument's proven type cannot: it differs between the bodies one
        // function compiles to.
        let forms: Vec<Option<PointerForm>> = args
            .iter()
            .enumerate()
            .map(|(idx, arg)| {
                let declared = declared_type(ext_param_types, idx).and_then(declared_form);
                declared.or_else(|| {
                    if is_string_expr(ctx, arg) {
                        Some(PointerForm::Text)
                    } else {
                        is_array_expr(ctx, arg).then_some(PointerForm::Array)
                    }
                })
            })
            .collect();
        let mut lowered: Vec<String> = Vec::with_capacity(args.len());
        let mut arg_types: Vec<crate::types::LlvmType> = Vec::with_capacity(args.len());
        let mut abi_slot_index = 0usize;

        // #11789 sweep: an argument's ABI form is a RAW pointer into a movable
        // heap object (a string's bytes, an array's element data), so
        // converting it where it is lowered froze the pre-move address while
        // the later arguments ran — `bloom_draw_text(String(x), work())`.
        // Phase 1 evaluates the arguments in order and roots every plain one
        // across the arguments after it (a pod parameter copies into its own
        // stack temporary, so it is complete when lowered). Phase 2 re-reads
        // the roots below the last argument and only then converts, so the
        // raw forms are made from post-relocation addresses and nothing
        // collects between a conversion and the call.
        enum StagedArg {
            Pod(Vec<String>, Vec<crate::types::LlvmType>),
            Plain(usize),
        }
        enum Coercion {
            CheckString,
            Json,
            Unified,
            Array,
        }
        let coercions: Vec<Option<Coercion>> = args
            .iter()
            .enumerate()
            .map(|(idx, a)| {
                let array = forms[idx] == Some(PointerForm::Array);
                if matches!(a, Expr::String(_)) && !array {
                    return None;
                }
                match manifest_sig.as_ref().and_then(|(p, _)| p.get(idx)) {
                    Some(NativeAbiType::String) => Some(Coercion::CheckString),
                    Some(NativeAbiType::Json) => Some(Coercion::Json),
                    Some(_) => None,
                    None => forms[idx].map(|form| match form {
                        PointerForm::Text => Coercion::Unified,
                        PointerForm::Array => Coercion::Array,
                    }),
                }
            })
            .collect();
        let mut arg_group = crate::rooting::open_rooted_group(args.len());
        let mut staged: Vec<(StagedArg, usize)> = Vec::with_capacity(args.len());
        for (idx, a) in args.iter().enumerate() {
            let manifest_kind: Option<&NativeAbiType> =
                manifest_sig.as_ref().and_then(|(p, _)| p.get(idx));
            if let Some(descriptor @ NativeAbiType::Pod(pod)) = manifest_kind {
                let mut pod_lowered = Vec::new();
                let mut pod_types = Vec::new();
                lower_manifest_pod_param(
                    ctx,
                    descriptor,
                    pod,
                    ArgIndex {
                        js_argument_index: idx,
                        abi_slot_index,
                    },
                    a,
                    &mut pod_lowered,
                    &mut pod_types,
                )?;
                staged.push((StagedArg::Pod(pod_lowered, pod_types), abi_slot_index));
                abi_slot_index += descriptor.abi_slot_count();
                continue;
            }
            if let Some(descriptor @ NativeAbiType::PodAndCount(pod)) = manifest_kind {
                let mut pod_lowered = Vec::new();
                let mut pod_types = Vec::new();
                lower_manifest_pod_view_param(
                    ctx,
                    descriptor,
                    pod,
                    ArgIndex {
                        js_argument_index: idx,
                        abi_slot_index,
                    },
                    a,
                    &mut pod_lowered,
                    &mut pod_types,
                )?;
                staged.push((StagedArg::Pod(pod_lowered, pod_types), abi_slot_index));
                abi_slot_index += descriptor.abi_slot_count();
                continue;
            }
            // `f(BigInt(x))`: the conversion is made where it stands and gives
            // the 64 bits the callee takes; no BigInt is born for them.
            if let (Some(descriptor), Expr::BigIntCoerce(number)) = (manifest_kind, a)
                && let Some(check) = match descriptor {
                    NativeAbiType::BigI64 => {
                        Some(("js_native_abi_to_bigint_i64", "bigint_i64_range"))
                    }
                    NativeAbiType::BigU64 => {
                        Some(("js_native_abi_to_bigint_u64", "bigint_u64_range"))
                    }
                    _ => None,
                }
            {
                let number = lower_expr(ctx, number)?;
                let bits = lower_bigint_param(ctx, descriptor, idx, abi_slot_index, check, &number);
                staged.push((StagedArg::Pod(vec![bits], vec![I64]), abi_slot_index));
                abi_slot_index += descriptor.abi_slot_count();
                continue;
            }
            let collects = coercions[idx + 1..].iter().any(|c| c.is_some())
                || crate::rooting::any_operand_may_collect(ctx, args[idx + 1..].iter());
            let root = arg_group.lower(ctx, a, collects)?;
            staged.push((StagedArg::Plain(root), abi_slot_index));
            abi_slot_index += manifest_kind.map_or(1, |d| d.abi_slot_count());
        }
        // #11830: the conversion window. A `string` / `json` parameter's raw
        // pointer comes from a call that allocates and, for `json`, runs a
        // user `toJSON`; taking each pointer in order stranded every earlier
        // one. Each such argument is converted, in order, into its own rooted
        // slot, and the pointers are read back in the pass below, after the
        // last conversion. A string literal is already a heap string.
        // A native library may create a native handle in any call, and no
        // effects table speaks for its symbols: the release point stands here,
        // before the arguments take their raw forms.
        ctx.block().native_entry();
        let mut pending = coercions.iter().filter(|c| c.is_some()).count();
        let mut coerced: Vec<Option<crate::rooting::EmittedValue>> = Vec::with_capacity(args.len());
        for (stage, coercion) in staged.iter().zip(coercions.iter()) {
            coerced.push(match (stage, coercion) {
                ((StagedArg::Plain(root), _), Some(coercion)) => {
                    pending -= 1;
                    let (callee, flag) = match coercion {
                        Coercion::CheckString => ("js_native_abi_check_string_ptr", None),
                        Coercion::Json => ("js_json_stringify", Some("0")),
                        Coercion::Unified => ("js_get_string_pointer_unified", None),
                        Coercion::Array => ("js_native_declared_array", None),
                    };
                    Some(arg_group.coerce_to_ptr(ctx, *root, pending > 0, |ctx, v| {
                        let blk = ctx.block();
                        match flag {
                            Some(f) => blk.call(I64, callee, &[(DOUBLE, v), (I32, f)]),
                            None => blk.call(I64, callee, &[(DOUBLE, v)]),
                        }
                    })?)
                }
                _ => None,
            });
        }
        abi_slot_index = 0;
        for (idx, ((stage, slot_index), coerced)) in staged.into_iter().zip(coerced).enumerate() {
            let manifest_kind: Option<&NativeAbiType> =
                manifest_sig.as_ref().and_then(|(p, _)| p.get(idx));
            let root = match stage {
                StagedArg::Pod(pod_lowered, pod_types) => {
                    lowered.extend(pod_lowered);
                    arg_types.extend(pod_types);
                    abi_slot_index = slot_index + manifest_kind.map_or(1, |d| d.abi_slot_count());
                    continue;
                }
                StagedArg::Plain(root) => root,
            };
            let coerced_ptr = coerced.map(|e| arg_group.reread_emitted(ctx, e));
            let val = match coerced_ptr {
                Some(_) => String::new(),
                None => arg_group.reread(ctx, root)?,
            };
            if let Some(descriptor) = manifest_kind {
                lower_manifest_param(
                    ctx,
                    descriptor,
                    ArgIndex {
                        js_argument_index: idx,
                        abi_slot_index: slot_index,
                    },
                    &val,
                    coerced_ptr.as_deref(),
                    &mut lowered,
                    &mut arg_types,
                );
                abi_slot_index = slot_index + descriptor.abi_slot_count();
            } else if forms[idx] == Some(PointerForm::Text) {
                let blk = ctx.block();
                let raw_ptr = match coerced_ptr {
                    Some(ptr) => ptr,
                    None => blk.call(I64, "js_get_string_pointer_unified", &[(DOUBLE, &val)]),
                };
                let ptr_val = blk.inttoptr(I64, &raw_ptr);
                lowered.push(ptr_val);
                arg_types.push(PTR);
                abi_slot_index = slot_index + 1;
            } else if let Some(array) = coerced_ptr {
                // The first element, taken after the last step that collects.
                let data = "js_native_declared_array_data";
                lowered.push(ctx.block().call(PTR, data, &[(I64, &array)]));
                arg_types.push(PTR);
                abi_slot_index = slot_index + 1;
            } else {
                lowered.push(val);
                arg_types.push(DOUBLE);
                abi_slot_index = slot_index + 1;
            }
        }
        // Every root has been re-read and converted; nothing below collects
        // before the call, so the scope ends here.
        arg_group.release(ctx);

        // Issue #5812 item 4 — pad omitted trailing manifest params with
        // defined null/zero sentinels so the emitted call/declaration has
        // the same ABI slot count the native function reads (otherwise it
        // reads an uninitialized register — the win64 `read_string` crash).
        // See `omitted_native_params::pad_omitted_native_params`.
        if let Some((manifest_params, _)) = manifest_sig.as_ref() {
            super::omitted_native_params::pad_omitted_native_params(
                ctx,
                manifest_params,
                args.len(),
                abi_slot_index,
                &mut lowered,
                &mut arg_types,
            )?;
        }

        let arg_slices: Vec<(crate::types::LlvmType, &str)> = arg_types
            .iter()
            .zip(lowered.iter())
            .map(|(t, v)| (*t, v.as_str()))
            .collect();
        // Determine return type.
        //
        // Manifest `returns` field takes precedence over HIR heuristics:
        //
        //   "string" / "ptr"  → PTR return (*const u8 / *const StringHeader);
        //                       ptrtoint + NaN-box STRING_TAG. Use when the
        //                       Rust function is declared `-> *const u8`.
        //   "i64_str"         → I64 return (raw integer that IS a *StringHeader
        //                       address). NaN-box directly with STRING_TAG; no
        //                       sitofp. Use when the Rust function is declared
        //                       `-> i64` but the value is a string pointer.
        //   "i64"             → I64 return; sitofp → JS number. Use for opaque
        //                       handles / integers (`*mut View`, counts, etc.).
        //   "u32" / "u64" /
        //   "usize" / "f32"  → native scalar ABI return; explicitly
        //                       materialized to a JS number at this boundary.
        //   "buffer_len"      → u32 BufferHeader.length return.
        //   "handle"          → I64 opaque handle; NaN-box via POINTER_TAG.
        //   "promise"         → I64 Promise handle; NaN-box via POINTER_TAG
        //                       with a promise-boundary transition record.
        //   "void"            → no return value.
        //   (absent)          → fall back to HIR ExternFuncRef.return_type and
        //                       the name-pattern heuristic below.
        let has_string_args = arg_types.contains(&PTR);
        let manifest_ret: Option<&NativeAbiType> = manifest_sig.as_ref().map(|(_, r)| r);
        // "i64_str": explicit opt-in for FFI functions that return a raw i64
        // which is actually a *StringHeader pointer — distinct from "string"
        // (which declares the function as returning `ptr` in LLVM IR) and
        // from "i64" (which sitofp-converts the integer to a JS number).
        let returns_i64_str = matches!(manifest_ret, Some(NativeAbiType::I64String));
        let returns_string = matches!(
            manifest_ret,
            Some(NativeAbiType::String | NativeAbiType::Ptr)
        ) || matches!(ext_return_type, HirType::String)
            || (manifest_ret.is_none()
                && has_string_args
                && (name.contains("read_file")
                    || name.contains("clipboard_text")
                    || name.contains("file_dialog")));
        let returns_void = matches!(manifest_ret, Some(NativeAbiType::Void))
            || (manifest_ret.is_none() && matches!(ext_return_type, HirType::Void));
        let returns_i8 = matches!(manifest_ret, Some(NativeAbiType::I8 | NativeAbiType::U8));
        let returns_i16 = matches!(manifest_ret, Some(NativeAbiType::I16 | NativeAbiType::U16));
        let returns_i32 = matches!(manifest_ret, Some(NativeAbiType::I32 | NativeAbiType::Bool));
        let returns_i64 = matches!(manifest_ret, Some(NativeAbiType::I64));
        let returns_u32 = matches!(manifest_ret, Some(NativeAbiType::U32));
        let returns_u64 = matches!(manifest_ret, Some(NativeAbiType::U64));
        let returns_usize = matches!(manifest_ret, Some(NativeAbiType::USize));
        let returns_isize = matches!(manifest_ret, Some(NativeAbiType::ISize));
        let returns_f32 = matches!(manifest_ret, Some(NativeAbiType::F32));
        let returns_buffer_len = matches!(manifest_ret, Some(NativeAbiType::BufferLen));
        let returns_handle = matches!(manifest_ret, Some(NativeAbiType::Handle(_)));
        let returns_promise = matches!(manifest_ret, Some(NativeAbiType::Promise(_)));
        if returns_void {
            ctx.pending_declares
                .push((name.clone(), crate::types::VOID, arg_types));
            ctx.block().call_void(name, &arg_slices);
            return Ok(Some(double_literal(f64::from_bits(
                crate::nanbox::TAG_UNDEFINED,
            ))));
        } else if let Some(descriptor @ (NativeAbiType::BigU64 | NativeAbiType::BigI64)) =
            manifest_ret
        {
            ctx.pending_declares.push((name.clone(), I64, arg_types));
            let raw = ctx.block().call(I64, name, &arg_slices);
            let (birth, lowered) = match descriptor {
                NativeAbiType::BigI64 => ("js_bigint_from_i64", LoweredValue::i64(raw.clone())),
                _ => ("js_bigint_from_u64", LoweredValue::u64(raw.clone())),
            };
            record_native_abi_return(ctx, descriptor, &lowered, name);
            let big = ctx.block().call(I64, birth, &[(I64, &raw)]);
            return Ok(Some(crate::expr::nanbox_inline::nanbox_bigint_inline(
                ctx.block(),
                &big,
            )));
        } else if let Some(descriptor @ NativeAbiType::NativeObject(class)) = manifest_ret {
            ctx.pending_declares.push((name.clone(), I64, arg_types));
            let raw = ctx.block().call(I64, name, &arg_slices);
            let lowered = LoweredValue::native_handle(raw.clone());
            record_native_abi_return(ctx, descriptor, &lowered, name);
            let type_id = i64_literal_from_u64(class.type_id());
            let (class_name, class_name_len) = handle_debug_name_global(ctx, class);
            return Ok(Some(ctx.block().call(
                DOUBLE,
                "js_native_object_handle",
                &[
                    (I64, &raw),
                    (I64, &type_id),
                    (PTR, &class_name),
                    (I64, &class_name_len),
                ],
            )));
        } else if returns_i64_str {
            // C function returns a raw i64 that is a *StringHeader address.
            // Declare as I64 (matching the C ABI — x0 on ARM64, rax on
            // x86_64), call it, and NaN-box the result directly with
            // STRING_TAG. No sitofp (which would corrupt the pointer
            // bits) and no ptrtoint (already an integer, not a ptr).
            ctx.pending_declares.push((name.clone(), I64, arg_types));
            let raw = ctx.block().call(I64, name, &arg_slices);
            if let Some(descriptor) = manifest_ret {
                let lowered = LoweredValue::native_handle(raw.clone());
                record_native_abi_return(ctx, descriptor, &lowered, name);
            }
            let blk = ctx.block();
            return Ok(Some(nanbox_string_inline(blk, &raw)));
        } else if returns_string {
            ctx.pending_declares.push((name.clone(), PTR, arg_types));
            let raw_ptr = ctx.block().call(PTR, name, &arg_slices);
            // Convert raw *const u8 back to a NaN-boxed string.
            let blk = ctx.block();
            let ptr_i64 = blk.ptrtoint(&raw_ptr, I64);
            if let Some(descriptor) = manifest_ret {
                let lowered = LoweredValue::native_handle(ptr_i64.clone());
                record_native_abi_return(ctx, descriptor, &lowered, name);
            }
            let boxed = nanbox_string_inline(ctx.block(), &ptr_i64);
            return Ok(Some(boxed));
        } else if returns_i8 {
            ctx.pending_declares.push((name.clone(), I8, arg_types));
            let raw = ctx.block().call(I8, name, &arg_slices);
            let lowered = if matches!(manifest_ret, Some(NativeAbiType::U8)) {
                LoweredValue::u8(raw.clone())
            } else {
                LoweredValue::i8(raw.clone())
            };
            if let Some(descriptor) = manifest_ret {
                record_native_abi_return(ctx, descriptor, &lowered, name);
            }
            return Ok(Some(materialize_js_value(
                ctx,
                lowered,
                MaterializationReason::ReturnAbi,
            )));
        } else if returns_i16 {
            ctx.pending_declares.push((name.clone(), I16, arg_types));
            let raw = ctx.block().call(I16, name, &arg_slices);
            let lowered = if matches!(manifest_ret, Some(NativeAbiType::U16)) {
                LoweredValue::u16(raw.clone())
            } else {
                LoweredValue::i16(raw.clone())
            };
            if let Some(descriptor) = manifest_ret {
                record_native_abi_return(ctx, descriptor, &lowered, name);
            }
            return Ok(Some(materialize_js_value(
                ctx,
                lowered,
                MaterializationReason::ReturnAbi,
            )));
        } else if returns_i32 {
            ctx.pending_declares.push((name.clone(), I32, arg_types));
            let raw = ctx.block().call(I32, name, &arg_slices);
            let lowered = LoweredValue::i32(raw.clone());
            if let Some(descriptor) = manifest_ret {
                record_native_abi_return(ctx, descriptor, &lowered, name);
            }
            if matches!(manifest_ret, Some(NativeAbiType::Bool)) {
                let is_true = ctx.block().icmp_ne(I32, &raw, "0");
                let bits = ctx.block().select(
                    I1,
                    &is_true,
                    I64,
                    crate::nanbox::TAG_TRUE_I64,
                    crate::nanbox::TAG_FALSE_I64,
                );
                return Ok(Some(ctx.block().bitcast_i64_to_double(&bits)));
            }
            return Ok(Some(materialize_js_value(
                ctx,
                lowered,
                MaterializationReason::ReturnAbi,
            )));
        } else if returns_i64 || returns_isize {
            // Reject native results outside JavaScript's exact integer range.
            ctx.pending_declares.push((name.clone(), I64, arg_types));
            let raw = ctx.block().call(I64, name, &arg_slices);
            let lowered = if returns_isize {
                LoweredValue::isize(raw.clone())
            } else {
                LoweredValue::i64(raw.clone())
            };
            if let Some(descriptor) = manifest_ret {
                record_native_abi_return(ctx, descriptor, &lowered, name);
                return Ok(Some(materialize_checked_integer_return(
                    ctx,
                    &raw,
                    "js_native_abi_materialize_i64",
                    descriptor,
                )));
            }
            unreachable!("i64 return routing requires a manifest descriptor");
        } else if returns_u32 || returns_buffer_len {
            ctx.pending_declares.push((name.clone(), I32, arg_types));
            let raw = ctx.block().call(I32, name, &arg_slices);
            let lowered = if returns_buffer_len {
                LoweredValue::buffer_len(raw.clone())
            } else {
                LoweredValue::u32(raw.clone())
            };
            if let Some(descriptor) = manifest_ret {
                record_native_abi_return(ctx, descriptor, &lowered, name);
            }
            return Ok(Some(materialize_js_value(
                ctx,
                lowered,
                MaterializationReason::ReturnAbi,
            )));
        } else if returns_u64 || returns_usize {
            ctx.pending_declares.push((name.clone(), I64, arg_types));
            let raw = ctx.block().call(I64, name, &arg_slices);
            let lowered = if returns_usize {
                LoweredValue::usize(raw.clone())
            } else {
                LoweredValue::u64(raw.clone())
            };
            if let Some(descriptor) = manifest_ret {
                record_native_abi_return(ctx, descriptor, &lowered, name);
                return Ok(Some(materialize_checked_integer_return(
                    ctx,
                    &raw,
                    "js_native_abi_materialize_u64",
                    descriptor,
                )));
            }
            unreachable!("u64 return routing requires a manifest descriptor");
        } else if returns_f32 {
            ctx.pending_declares.push((name.clone(), F32, arg_types));
            let raw = ctx.block().call(F32, name, &arg_slices);
            // #10779: a C `float` return is raw native bits; an f32 NaN
            // widens KEEPING its payload (0x7FFFFFFF -> a forged
            // StringHeader*). Canonicalise before `materialize_js_value`.
            let raw = crate::expr::nanbox_inline::canonicalize_lane_f32(ctx.block(), &raw);
            let lowered = LoweredValue::f32(raw.clone());
            if let Some(descriptor) = manifest_ret {
                record_native_abi_return(ctx, descriptor, &lowered, name);
            }
            return Ok(Some(materialize_js_value(
                ctx,
                lowered,
                MaterializationReason::ReturnAbi,
            )));
        } else if returns_handle {
            ctx.pending_declares.push((name.clone(), I64, arg_types));
            let raw = ctx.block().call(I64, name, &arg_slices);
            let lowered = LoweredValue::native_handle(raw.clone());
            if let Some(descriptor) = manifest_ret {
                record_native_abi_return(ctx, descriptor, &lowered, name);
            }
            if let Some(NativeAbiType::Handle(handle)) = manifest_ret {
                return Ok(Some(materialize_native_handle_return(ctx, &raw, handle)));
            }
            return Ok(Some(materialize_native_handle_to_js_value(
                ctx,
                lowered,
                MaterializationReason::ReturnAbi,
            )));
        } else if returns_promise {
            ctx.pending_declares.push((name.clone(), I64, arg_types));
            let raw = ctx.block().call(I64, name, &arg_slices);
            let lowered = LoweredValue::promise_boundary(raw.clone());
            if let Some(descriptor) = manifest_ret {
                record_native_abi_return(ctx, descriptor, &lowered, name);
            }
            let value = materialize_promise_boundary_to_js_value(
                ctx,
                lowered,
                MaterializationReason::ReturnAbi,
            );
            // `rejects: "error"`: the runtime checks the reason where the
            // promise is rejected.
            if matches!(manifest_ret, Some(NativeAbiType::Promise(abi))
                if abi.rejects == perry_api_manifest::NativePromiseRejects::Error)
            {
                let function = crate::expr::emit_string_literal_global(ctx, name);
                ctx.block().call_void(
                    "js_native_abi_promise_rejects_error",
                    &[
                        (DOUBLE, &value),
                        (PTR, &function),
                        (I64, &name.len().to_string()),
                    ],
                );
            }
            return Ok(Some(value));
        } else {
            // Native library functions (Bloom, etc.) return f64 in
            // the d0 register — they use the Perry double-based ABI,
            // not a C integer ABI. Declare as DOUBLE and use the
            // return value directly (no sitofp needed).
            ctx.pending_declares.push((name.clone(), DOUBLE, arg_types));
            let raw = ctx.block().call(DOUBLE, name, &arg_slices);
            // #10779: this arm serves BOTH a C `double` return (raw native
            // bits) and Perry's own double ABI (already a NaN box, whose tags
            // canonicalising would destroy). Gate strictly on the manifest
            // saying `F64`; `JsValue` or no descriptor is left untouched.
            let is_native_f64 = matches!(manifest_ret, Some(NativeAbiType::F64));
            let raw = if is_native_f64 {
                crate::expr::nanbox_inline::canonicalize_lane_f64(ctx.block(), &raw)
            } else {
                raw
            };
            if let Some(descriptor) = manifest_ret {
                let lowered = if matches!(descriptor, NativeAbiType::JsValue | NativeAbiType::Bytes)
                {
                    LoweredValue::js_value(raw.clone())
                } else {
                    LoweredValue::f64(raw.clone())
                };
                record_native_abi_return(ctx, descriptor, &lowered, name);
            }
            // `bytes`: the program gets a fresh copy of the library's
            // `Uint8Array`; any other value throws a TypeError.
            if matches!(manifest_ret, Some(NativeAbiType::Bytes)) {
                return Ok(Some(ctx.block().call(
                    DOUBLE,
                    "js_native_abi_bytes_result",
                    &[(DOUBLE, &raw)],
                )));
            }
            return Ok(Some(raw));
        }
    };
    // Issue #678 followup: if the consumer-visible name resolves to a
    // V8-fallback module, there is no `perry_fn_<src>__<name>` symbol
    // (the origin was demoted to V8 and never emitted a native one).
    // Route the call through the runtime V8 bridge.
    if let Some(specifier) = ctx.import_function_v8_specifiers.get(name).cloned() {
        // #11789 sweep: argument `i` is held across arguments `i+1..`.
        let (lowered, group) = super::lower_call_args_rooted(ctx, args)?;
        let result = crate::expr::emit_v8_export_call(ctx, &specifier, name, &lowered);
        group.release(ctx);
        return Ok(Some(result));
    }
    // Issue #678: re-export rename (`export { default as render } from
    // './render.js'`) means the origin module emits the symbol under
    // the *origin* name (`default`), not the consumer-visible name
    // (`render`). Look up the actual origin suffix before forming the
    // extern.
    let origin_suffix = crate::expr::import_origin_suffix(ctx.import_function_origin_names, name);
    let fname = crate::symbol_names::function(&source_prefix, origin_suffix);
    // The module records the symbol for a `declare` line once the function
    // borrow is released, deduplicated by name.
    let callee = super::imported_call::ImportedCallee::named(ctx, name, fname);
    super::imported_call::lower_imported_call(ctx, &callee, None, args).map(Some)
}
