//! Internal Wasm helper functions for NaN-boxed predicates and dynamic `+`.
//!
//! Emits four module-private functions right after `__init_strings`:
//! - `$rt_is_null_or_undefined(x: i64) -> i32`
//! - `$rt_is_truthy(x: i64) -> i32`
//! - `$rt_js_strict_eq(a: i64, b: i64) -> i32`
//! - `$rt_js_add(a: i64, b: i64) -> i64`
//!
//! The three predicates never throw under ECMAScript semantics, so callers omit
//! both argument memory frames and `emit_exception_guard`. `$rt_js_add` takes a
//! native Wasm `f64.add` fast path when both operands are numeric (plain `f64`
//! or `INT32_TAG`) and falls back to `mem_call("js_add", 2)` on the slow path;
//! callers must keep `emit_exception_guard` after calling it.

use super::*;
use wasm_encoder::{BlockType, MemArg};

/// Wasm function indices of the four inline NaN-box helpers.
#[derive(Clone, Copy, Default)]
pub(super) struct InlineOps {
    pub(super) is_null_or_undefined: u32,
    pub(super) is_truthy: u32,
    pub(super) js_strict_eq: u32,
    pub(super) js_add: u32,
}

impl InlineOps {
    pub(super) fn reserve(next_func_idx: &mut u32) -> Self {
        let mut alloc = || {
            let idx = *next_func_idx;
            *next_func_idx += 1;
            idx
        };
        Self {
            is_null_or_undefined: alloc(),
            is_truthy: alloc(),
            js_strict_eq: alloc(),
            js_add: alloc(),
        }
    }
}

impl WasmModuleEmitter {
    /// Register function types for the four inline helpers in `FunctionSection`.
    /// Must match the exact order of `InlineOps::reserve` and `emit_inline_op_functions`.
    pub(super) fn register_inline_op_types(&mut self, func_section: &mut FunctionSection) {
        let t_i64_i32 = self.get_type_idx(vec![ValType::I64], vec![ValType::I32]);
        let t_i64_i64_i32 = self.get_type_idx(vec![ValType::I64, ValType::I64], vec![ValType::I32]);
        let t_i64_i64_i64 = self.get_type_idx(vec![ValType::I64, ValType::I64], vec![ValType::I64]);

        func_section.function(t_i64_i32);
        func_section.function(t_i64_i32);
        func_section.function(t_i64_i64_i32);
        func_section.function(t_i64_i64_i64);
    }

    /// Emit bodies for the four inline helpers into `CodeSection`.
    /// Must match the exact order of `InlineOps::reserve` and `register_inline_op_types`.
    pub(super) fn emit_inline_op_functions(&self, code_section: &mut CodeSection) {
        let rt = self.rt.as_ref().expect("runtime imports initialized");
        let js_add_id = self.string_map.get("js_add").copied().unwrap_or(0);

        code_section.function(&emit_is_null_or_undefined());
        code_section.function(&emit_is_truthy(rt));
        code_section.function(&emit_js_strict_eq(rt));
        code_section.function(&emit_js_add(rt, self.nan_temp_global, js_add_id));
    }
}

fn emit_is_null_or_undefined() -> Function {
    let mut func = Function::new(vec![]);
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
    func.instruction(&Instruction::I64Sub);
    func.instruction(&Instruction::I64Const(1));
    func.instruction(&Instruction::I64LeU);
    func.instruction(&Instruction::End);
    func
}

fn emit_is_truthy(rt: &RuntimeImports) -> Function {
    // param 0: value (i64); local 1: high 16-bit tag (i32); local 2: float value (f64)
    let mut func = Function::new(vec![(1, ValType::I32), (1, ValType::F64)]);

    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::I64Const(48));
    func.instruction(&Instruction::I64ShrU);
    func.instruction(&Instruction::I32WrapI64);
    func.instruction(&Instruction::LocalTee(1));

    // Plain f64 when (tag - 0x7FFC) u> 3: maps +0, -0, and ±NaN to 0; non-zero and ±Inf to 1.
    func.instruction(&Instruction::I32Const(SPECIAL_TAG as i32));
    func.instruction(&Instruction::I32Sub);
    func.instruction(&Instruction::I32Const(3));
    func.instruction(&Instruction::I32GtU);
    func.instruction(&Instruction::If(BlockType::Empty));
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::F64ReinterpretI64);
    func.instruction(&Instruction::LocalTee(2));
    func.instruction(&f64_const(0.0));
    func.instruction(&Instruction::F64Lt);
    func.instruction(&Instruction::LocalGet(2));
    func.instruction(&f64_const(0.0));
    func.instruction(&Instruction::F64Gt);
    func.instruction(&Instruction::I32Or);
    func.instruction(&Instruction::Return);
    func.instruction(&Instruction::End);

    // 0x7FFC special values: only TAG_TRUE is truthy.
    func.instruction(&Instruction::LocalGet(1));
    func.instruction(&Instruction::I32Const(SPECIAL_TAG as i32));
    func.instruction(&Instruction::I32Eq);
    func.instruction(&Instruction::If(BlockType::Empty));
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::I64Const(TAG_TRUE as i64));
    func.instruction(&Instruction::I64Eq);
    func.instruction(&Instruction::Return);
    func.instruction(&Instruction::End);

    // 0x7FFE INT32_TAG: truthy iff the 32-bit payload is non-zero.
    func.instruction(&Instruction::LocalGet(1));
    func.instruction(&Instruction::I32Const(INT32_TAG as i32));
    func.instruction(&Instruction::I32Eq);
    func.instruction(&Instruction::If(BlockType::Empty));
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::I32WrapI64);
    func.instruction(&Instruction::I32Const(0));
    func.instruction(&Instruction::I32Ne);
    func.instruction(&Instruction::Return);
    func.instruction(&Instruction::End);

    // 0x7FFF STRING_TAG: truthy iff string length > 0.
    func.instruction(&Instruction::LocalGet(1));
    func.instruction(&Instruction::I32Const(STRING_TAG as i32));
    func.instruction(&Instruction::I32Eq);
    func.instruction(&Instruction::If(BlockType::Empty));
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::I32WrapI64);
    func.instruction(&Instruction::Call(rt.str_nonempty));
    func.instruction(&Instruction::Return);
    func.instruction(&Instruction::End);

    // 0x7FFD POINTER_TAG: delegate to JS so 0n and IsHTMLDDA (document.all) are falsy.
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::I32WrapI64);
    func.instruction(&Instruction::Call(rt.handle_is_truthy));
    func.instruction(&Instruction::End);
    func
}

fn emit_js_strict_eq(rt: &RuntimeImports) -> Function {
    // params 0, 1: lhs, rhs (i64); locals 2, 3: tag_lhs, tag_rhs (i32)
    let mut func = Function::new(vec![(2, ValType::I32)]);

    // Normalize INT32_TAG (0x7FFE) to plain f64 so INT32_TAG(0) === -0.0 evaluates to 1.
    for (val_local, tag_local) in [(0u32, 2u32), (1u32, 3u32)] {
        func.instruction(&Instruction::LocalGet(val_local));
        func.instruction(&Instruction::I64Const(48));
        func.instruction(&Instruction::I64ShrU);
        func.instruction(&Instruction::I32WrapI64);
        func.instruction(&Instruction::LocalTee(tag_local));
        func.instruction(&Instruction::I32Const(INT32_TAG as i32));
        func.instruction(&Instruction::I32Eq);
        func.instruction(&Instruction::If(BlockType::Empty));
        func.instruction(&Instruction::LocalGet(val_local));
        func.instruction(&Instruction::I32WrapI64);
        func.instruction(&Instruction::F64ConvertI32S);
        func.instruction(&Instruction::I64ReinterpretF64);
        func.instruction(&Instruction::LocalSet(val_local));
        // 0 lies outside 0x7FFC..=0x7FFF, marking this normalized operand as plain f64.
        func.instruction(&Instruction::I32Const(0));
        func.instruction(&Instruction::LocalSet(tag_local));
        func.instruction(&Instruction::End);
    }

    // Both plain f64: IEEE-754 f64.eq handles +0 === -0 (1) and NaN === NaN (0).
    func.instruction(&Instruction::LocalGet(2));
    func.instruction(&Instruction::I32Const(SPECIAL_TAG as i32));
    func.instruction(&Instruction::I32Sub);
    func.instruction(&Instruction::I32Const(3));
    func.instruction(&Instruction::I32GtU);
    func.instruction(&Instruction::LocalGet(3));
    func.instruction(&Instruction::I32Const(SPECIAL_TAG as i32));
    func.instruction(&Instruction::I32Sub);
    func.instruction(&Instruction::I32Const(3));
    func.instruction(&Instruction::I32GtU);
    func.instruction(&Instruction::I32And);
    func.instruction(&Instruction::If(BlockType::Empty));
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::F64ReinterpretI64);
    func.instruction(&Instruction::LocalGet(1));
    func.instruction(&Instruction::F64ReinterpretI64);
    func.instruction(&Instruction::F64Eq);
    func.instruction(&Instruction::Return);
    func.instruction(&Instruction::End);

    // Distinct tags (including one f64 vs one tagged value) are never strictly equal.
    func.instruction(&Instruction::LocalGet(2));
    func.instruction(&Instruction::LocalGet(3));
    func.instruction(&Instruction::I32Ne);
    func.instruction(&Instruction::If(BlockType::Empty));
    func.instruction(&Instruction::I32Const(0));
    func.instruction(&Instruction::Return);
    func.instruction(&Instruction::End);

    // 0x7FFC special tag: compare exact bit patterns.
    func.instruction(&Instruction::LocalGet(2));
    func.instruction(&Instruction::I32Const(SPECIAL_TAG as i32));
    func.instruction(&Instruction::I32Eq);
    func.instruction(&Instruction::If(BlockType::Empty));
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::LocalGet(1));
    func.instruction(&Instruction::I64Eq);
    func.instruction(&Instruction::Return);
    func.instruction(&Instruction::End);

    // Identical STRING_TAG or POINTER_TAG IDs are always strictly equal.
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::LocalGet(1));
    func.instruction(&Instruction::I64Eq);
    func.instruction(&Instruction::If(BlockType::Empty));
    func.instruction(&Instruction::I32Const(1));
    func.instruction(&Instruction::Return);
    func.instruction(&Instruction::End);

    // 0x7FFF STRING_TAG with distinct IDs: compare string contents.
    func.instruction(&Instruction::LocalGet(2));
    func.instruction(&Instruction::I32Const(STRING_TAG as i32));
    func.instruction(&Instruction::I32Eq);
    func.instruction(&Instruction::If(BlockType::Empty));
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::I32WrapI64);
    func.instruction(&Instruction::LocalGet(1));
    func.instruction(&Instruction::I32WrapI64);
    func.instruction(&Instruction::Call(rt.str_eq_id));
    func.instruction(&Instruction::Return);
    func.instruction(&Instruction::End);

    // 0x7FFD POINTER_TAG with distinct IDs: compare JS values (e.g. equal BigInts).
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::I32WrapI64);
    func.instruction(&Instruction::LocalGet(1));
    func.instruction(&Instruction::I32WrapI64);
    func.instruction(&Instruction::Call(rt.handle_strict_eq));
    func.instruction(&Instruction::End);
    func
}

fn emit_js_add(rt: &RuntimeImports, stack_ptr: u32, js_add_id: u32) -> Function {
    // params 0, 1: lhs, rhs (i64)
    // locals 2, 3, 4: tag_lhs, tag_rhs, base_addr (i32); local 5: result (i64)
    let mut func = Function::new(vec![(3, ValType::I32), (1, ValType::I64)]);

    // Fast path when both operands are numeric (plain f64 or INT32_TAG).
    for (val_local, tag_local) in [(0u32, 2u32), (1u32, 3u32)] {
        func.instruction(&Instruction::LocalGet(val_local));
        func.instruction(&Instruction::I64Const(48));
        func.instruction(&Instruction::I64ShrU);
        func.instruction(&Instruction::I32WrapI64);
        func.instruction(&Instruction::LocalTee(tag_local));
        func.instruction(&Instruction::I32Const(SPECIAL_TAG as i32));
        func.instruction(&Instruction::I32Sub);
        func.instruction(&Instruction::I32Const(3));
        func.instruction(&Instruction::I32GtU);
        func.instruction(&Instruction::LocalGet(tag_local));
        func.instruction(&Instruction::I32Const(INT32_TAG as i32));
        func.instruction(&Instruction::I32Eq);
        func.instruction(&Instruction::I32Or);
    }
    func.instruction(&Instruction::I32And);
    func.instruction(&Instruction::If(BlockType::Empty));
    for (val_local, tag_local) in [(0u32, 2u32), (1u32, 3u32)] {
        func.instruction(&Instruction::LocalGet(tag_local));
        func.instruction(&Instruction::I32Const(INT32_TAG as i32));
        func.instruction(&Instruction::I32Eq);
        func.instruction(&Instruction::If(BlockType::Result(ValType::F64)));
        func.instruction(&Instruction::LocalGet(val_local));
        func.instruction(&Instruction::I32WrapI64);
        func.instruction(&Instruction::F64ConvertI32S);
        func.instruction(&Instruction::Else);
        func.instruction(&Instruction::LocalGet(val_local));
        func.instruction(&Instruction::F64ReinterpretI64);
        func.instruction(&Instruction::End);
    }
    func.instruction(&Instruction::F64Add);
    func.instruction(&Instruction::I64ReinterpretF64);
    func.instruction(&Instruction::Return);
    func.instruction(&Instruction::End);

    // Slow path: call mem_call("js_add", 2) through a 2-slot frame on nan_temp_global.
    func.instruction(&Instruction::GlobalGet(stack_ptr));
    func.instruction(&Instruction::LocalTee(4));
    func.instruction(&Instruction::I32Const(16));
    func.instruction(&Instruction::I32Add);
    func.instruction(&Instruction::GlobalSet(stack_ptr));

    func.instruction(&Instruction::LocalGet(4));
    func.instruction(&Instruction::LocalGet(0));
    func.instruction(&Instruction::I64Store(MemArg {
        offset: 0,
        align: 3,
        memory_index: 0,
    }));
    func.instruction(&Instruction::LocalGet(4));
    func.instruction(&Instruction::LocalGet(1));
    func.instruction(&Instruction::I64Store(MemArg {
        offset: 8,
        align: 3,
        memory_index: 0,
    }));

    func.instruction(&f64_const(js_add_id as f64));
    func.instruction(&f64_const(2.0));
    func.instruction(&Instruction::LocalGet(4));
    func.instruction(&Instruction::Call(rt.mem_call));
    func.instruction(&Instruction::Drop);

    func.instruction(&Instruction::LocalGet(4));
    func.instruction(&Instruction::I64Load(MemArg {
        offset: 0,
        align: 3,
        memory_index: 0,
    }));
    func.instruction(&Instruction::LocalSet(5));

    func.instruction(&Instruction::LocalGet(4));
    func.instruction(&Instruction::GlobalSet(stack_ptr));

    // Callers emit `emit_exception_guard` right after calling `$rt_js_add`,
    // unwinding any outer arg frames before propagating slow-path exceptions.
    func.instruction(&Instruction::LocalGet(5));
    func.instruction(&Instruction::End);
    func
}
