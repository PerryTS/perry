//! Branch tests that hold across LLVM majors: LLVM 22 has one `br` opcode
//! (`LLVMBr`, conditional or not), LLVM 23 splits it into `LLVMUncondBr` and
//! `LLVMCondBr` and deprecates `LLVMIsConditional`/`LLVMIsABranchInst`.

use llvm_sys::prelude::LLVMValueRef;

/// `inst` is a conditional `br`.
pub(super) unsafe fn is_cond_br(inst: LLVMValueRef) -> bool {
    #[cfg(perry_llvm23)]
    unsafe {
        !llvm_sys::core::LLVMIsACondBrInst(inst).is_null()
    }
    #[cfg(not(perry_llvm23))]
    unsafe {
        !llvm_sys::core::LLVMIsABranchInst(inst).is_null()
            && llvm_sys::core::LLVMIsConditional(inst) != 0
    }
}

/// `inst` is an unconditional `br`.
pub(super) unsafe fn is_uncond_br(inst: LLVMValueRef) -> bool {
    #[cfg(perry_llvm23)]
    unsafe {
        !llvm_sys::core::LLVMIsAUncondBrInst(inst).is_null()
    }
    #[cfg(not(perry_llvm23))]
    unsafe {
        !llvm_sys::core::LLVMIsABranchInst(inst).is_null()
            && llvm_sys::core::LLVMIsConditional(inst) == 0
    }
}

/// `inst` is a `br` of either form.
pub(super) unsafe fn is_br(inst: LLVMValueRef) -> bool {
    unsafe { is_cond_br(inst) || is_uncond_br(inst) }
}
