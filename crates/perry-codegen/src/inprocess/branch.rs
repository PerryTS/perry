//! Branch tests. LLVM 23 splits the `br` opcode into `LLVMUncondBr` and
//! `LLVMCondBr` and deprecates `LLVMIsConditional`/`LLVMIsABranchInst`.

use llvm_sys::prelude::LLVMValueRef;

/// `inst` is a conditional `br`.
pub(super) unsafe fn is_cond_br(inst: LLVMValueRef) -> bool {
    unsafe { !llvm_sys::core::LLVMIsACondBrInst(inst).is_null() }
}

/// `inst` is an unconditional `br`.
pub(super) unsafe fn is_uncond_br(inst: LLVMValueRef) -> bool {
    unsafe { !llvm_sys::core::LLVMIsAUncondBrInst(inst).is_null() }
}

/// `inst` is a `br` of either form.
pub(super) unsafe fn is_br(inst: LLVMValueRef) -> bool {
    unsafe { is_cond_br(inst) || is_uncond_br(inst) }
}
