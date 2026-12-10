//! The root box after the statepoint rewrite.
//!
//! Every root store boxes its NaN-boxed bits into the `ptr addrspace(1)` root
//! through an opaque identity (`function::ROOT_BOX`), so that nothing between
//! the front end and `rewrite-statepoints-for-gc` can turn a root back into an
//! integer that crosses a safepoint untracked. Once the rewrite has run, every
//! value live across a safepoint is a `gc.relocate` and the box has no job
//! left; kept, it would read to the optimizer as an unknown memory effect
//! and block folds the plain cast always allowed. This turns each box back
//! into the `inttoptr` it stands for, so the optimizer after the rewrite and
//! the emitted code see the same form as before the box existed.
//!
//! The reload side (`ROOT_RELOAD_LAUNDER`) is NOT lowered: it is what keeps a
//! relocated root from being folded into the next root store after the
//! rewrite (#9499). It reaches the backend as a tied-register identity with
//! no machine instruction.
use llvm_sys::{core::*, prelude::*, LLVMOpcode, LLVMTypeKind};

/// True when `inst` is the root box: a call of the empty `"=r,0"` inline asm
/// that takes one `i64` and returns a `ptr addrspace(1)`.
unsafe fn is_root_box(inst: LLVMValueRef) -> bool {
    unsafe {
        if LLVMGetInstructionOpcode(inst) != LLVMOpcode::LLVMCall {
            return false;
        }
        let ty = LLVMTypeOf(inst);
        if LLVMGetTypeKind(ty) != LLVMTypeKind::LLVMPointerTypeKind
            || LLVMGetPointerAddressSpace(ty) != 1
            || LLVMGetNumArgOperands(inst) != 1
        {
            return false;
        }
        let callee = LLVMGetCalledValue(inst);
        if callee.is_null() || LLVMIsAInlineAsm(callee).is_null() {
            return false;
        }
        let arg = LLVMGetOperand(inst, 0);
        if LLVMGetTypeKind(LLVMTypeOf(arg)) != LLVMTypeKind::LLVMIntegerTypeKind
            || LLVMGetIntTypeWidth(LLVMTypeOf(arg)) != 64
        {
            return false;
        }
        let mut len = 0usize;
        let text = LLVMGetInlineAsmAsmString(callee, &mut len);
        if len != 0 && !text.is_null() {
            return false;
        }
        let mut len = 0usize;
        let constraints = LLVMGetInlineAsmConstraintString(callee, &mut len);
        !constraints.is_null()
            && std::slice::from_raw_parts(constraints.cast::<u8>(), len) == b"=r,0"
    }
}

/// Replace every root box in `module` by `inttoptr`. Returns how many.
pub(super) fn lower(module: &inkwell::module::Module<'_>) -> usize {
    use inkwell::values::AsValueRef;
    let mut boxes = Vec::new();
    for function in module.get_functions() {
        for bb in function.get_basic_blocks() {
            let mut next = bb.get_first_instruction();
            while let Some(inst) = next {
                next = inst.get_next_instruction();
                let raw = inst.as_value_ref();
                if unsafe { is_root_box(raw) } {
                    boxes.push(raw);
                }
            }
        }
    }
    if boxes.is_empty() {
        return 0;
    }
    unsafe {
        let context = LLVMGetModuleContext(module.as_mut_ptr());
        let builder = LLVMCreateBuilderInContext(context);
        for &inst in &boxes {
            let mut len = 0usize;
            let name = LLVMGetValueName2(inst, &mut len);
            let name = std::ffi::CString::new(std::slice::from_raw_parts(name.cast::<u8>(), len))
                .unwrap_or_default();
            LLVMSetValueName2(inst, c"".as_ptr(), 0);
            LLVMPositionBuilderBefore(builder, inst);
            let cast: LLVMValueRef = LLVMBuildIntToPtr(
                builder,
                LLVMGetOperand(inst, 0),
                LLVMTypeOf(inst),
                name.as_ptr(),
            );
            LLVMReplaceAllUsesWith(inst, cast);
            LLVMInstructionEraseFromParent(inst);
        }
        LLVMDisposeBuilder(builder);
    }
    boxes.len()
}

#[cfg(test)]
mod tests {
    use crate::function::{lower_root_boxes_text, root_box_operand, ROOT_BOX};
    use crate::types::{I32, I64, PTR, VOID};

    /// A rooted value live across a collecting call, through the shipping
    /// lowering: front-end text, then the in-process rewrite seam.
    fn rooted_across_a_call() -> String {
        let target = crate::codegen::default_target_triple();
        let mut module = crate::module::LlModule::new(target);
        module.declare_function("js_shadow_slot_bind", VOID, &[I32, PTR]);
        module.declare_function("js_map_alloc", I64, &[I32]);
        let function = module.define_function("box_probe", I64, vec![]);
        function.enable_shadow_frame(0);
        let idx = function.reserve_shadow_slot().expect("native pin reserves a slot");
        let root = function.alloca_entry(I64);
        function.entry_allocas_push_store(I64, "0", &root);
        function.entry_setup_call_void(
            "js_shadow_slot_bind",
            &[(I32, &idx.to_string()), (PTR, &root)],
        );
        let entry = function.create_block("entry");
        let first = entry.call(I64, "js_map_alloc", &[(I32, "0")]);
        entry.store(I64, &first, &root);
        let second = entry.call(I64, "js_map_alloc", &[(I32, "1")]);
        let live = entry.load(I64, &root);
        let acc = entry.xor(I64, &live, &second);
        entry.ret(I64, &acc);
        module.to_ir()
    }

    /// Before the rewrite every root store is the opaque box: no `inttoptr`
    /// of bits feeds an `addrspace(1)` root, so no fold can turn a root back
    /// into an integer. After the rewrite no box is left, the root is the
    /// plain cast again, and the relocation is in place.
    #[test]
    fn root_stores_are_boxed_until_the_rewrite_and_plain_casts_after() {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let ir = rooted_across_a_call();
        let stored: Vec<&str> = ir
            .lines()
            .filter_map(|l| l.trim().strip_prefix("store ptr addrspace(1) "))
            .map(|rest| rest.split_once(", ptr ").unwrap().0.trim())
            .filter(|value| *value != "null")
            .collect();
        assert!(!stored.is_empty(), "the probe must store a root:\n{ir}");
        for value in stored {
            assert!(
                ir.lines()
                    .filter_map(|l| l.trim().split_once(" = "))
                    .any(|(result, rhs)| result == value && root_box_operand(rhs).is_some()),
                "root store of `{value}` must come from the box:\n{ir}"
            );
        }
        assert!(!ir.contains("to ptr addrspace(1)"), "no inttoptr into a root:\n{ir}");
        // Inlined into a `try`, a box that may unwind becomes an `invoke`,
        // which the lowering after the rewrite leaves in place.
        assert!(crate::function::root_box("%s", "%b").contains(" nounwind "));

        let target = crate::codegen::default_target_triple();
        let rewritten = crate::inprocess::statepoint_rewritten_ir(&ir, &target, "box_probe")
            .expect("boxed roots must survive RS4GC");
        assert!(!rewritten.contains(ROOT_BOX), "no box after the rewrite:\n{rewritten}");
        assert!(rewritten.contains("inttoptr i64"), "{rewritten}");
        assert!(rewritten.contains("@llvm.experimental.gc.relocate"), "{rewritten}");
        let layout = rewritten
            .lines()
            .find(|l| l.starts_with("target datalayout"))
            .expect("module states its datalayout");
        assert!(layout.contains("-ni:1"), "GC address space is non-integral: {layout}");
    }

    /// The external `opt` path prints the box with an attribute group; the
    /// text lowering reads that spelling and leaves every other line alone.
    #[test]
    fn text_lowering_reads_the_printed_box() {
        let ir = "  %rs4gc.s3 = call ptr addrspace(1) asm \"\", \"=r,0\"(i64 %rs4gc.b3) #7\n  \
                  %x = tail call ptr addrspace(1) asm \"\", \"=r,0\"(i64 9222527611924643840) #7\n  \
                  %r1.rs4o = call i64 asm \"\", \"=r,0\"(ptr addrspace(1) %p) #7\n";
        let out = lower_root_boxes_text(ir);
        assert!(out.contains("  %rs4gc.s3 = inttoptr i64 %rs4gc.b3 to ptr addrspace(1)\n"), "{out}");
        assert!(out.contains("  %x = inttoptr i64 9222527611924643840 to ptr addrspace(1)\n"), "{out}");
        assert!(out.contains("%r1.rs4o = call i64 asm"), "the launder stays: {out}");
        assert!(!out.contains(ROOT_BOX), "{out}");
    }

    #[test]
    fn gc_address_space_is_declared_non_integral() {
        let x86 = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128";
        assert_eq!(super::super::gc_data_layout(x86), format!("{x86}-ni:1"));
        let wasm = "e-m:e-p:32:32-p10:8:8-p20:8:8-i64:64-i128:128-n32:64-S128-ni:1:10:20";
        assert_eq!(super::super::gc_data_layout(wasm), wasm);
        assert_eq!(super::super::gc_data_layout("e-ni:7"), "e-ni:7:1");
    }
}
