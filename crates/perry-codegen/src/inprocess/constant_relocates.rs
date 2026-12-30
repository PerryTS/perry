//! A root whose value is a constant is not relocated.
//!
//! The collector moves heap objects, never an immediate such as `undefined`,
//! so `gc.relocate` of a constant is that constant. The fold is needed for
//! correctness: statepoint lowering (LLVM 22 and 23) exports a live value that
//! lowers to a constant from the invoke's block AFTER the call, so a landing
//! pad that reads it finds a register no one wrote. That happens once one
//! invoke passes the constant to the next as its relocation:
//! `let r; try { a(); r = b(); } catch {} return r`.
use llvm_sys::{core::*, prelude::*};

unsafe fn is_relocate(inst: LLVMValueRef) -> bool {
    unsafe {
        if LLVMIsACallInst(inst).is_null() {
            return false;
        }
        let callee = LLVMGetCalledValue(inst);
        let mut len = 0usize;
        let name = LLVMGetValueName2(callee, &mut len);
        !name.is_null()
            && std::slice::from_raw_parts(name.cast::<u8>(), len)
                .starts_with(b"llvm.experimental.gc.relocate.")
    }
}

/// The statepoint a relocation belongs to: its token, or for the token of a
/// landing pad the invoke that unwinds to that block (the rewrite gives every
/// invoke statepoint a pad of its own).
unsafe fn statepoint_of(token: LLVMValueRef) -> Option<LLVMValueRef> {
    unsafe {
        if LLVMIsALandingPadInst(token).is_null() {
            return (!LLVMIsACallInst(token).is_null() || !LLVMIsAInvokeInst(token).is_null())
                .then_some(token);
        }
        let pad = LLVMGetInstructionParent(token);
        let mut next = LLVMGetFirstUse(LLVMBasicBlockAsValue(pad));
        while !next.is_null() {
            let user = LLVMGetUser(next);
            if !LLVMIsAInvokeInst(user).is_null() && LLVMGetUnwindDest(user) == pad {
                return Some(user);
            }
            next = LLVMGetNextUse(next);
        }
        None
    }
}

/// Call `each` with every live value of `statepoint` (none for another call).
///
/// # Safety
/// `statepoint` is a live call or invoke.
pub(super) unsafe fn each_gc_live(statepoint: LLVMValueRef, mut each: impl FnMut(LLVMValueRef)) {
    unsafe {
        for bundle in 0..LLVMGetNumOperandBundles(statepoint) {
            let bundle = LLVMGetOperandBundleAtIndex(statepoint, bundle);
            let mut len = 0usize;
            let tag = LLVMGetOperandBundleTag(bundle, &mut len);
            if std::slice::from_raw_parts(tag.cast::<u8>(), len) == b"gc-live" {
                for index in 0..LLVMGetNumOperandBundleArgs(bundle) {
                    each(LLVMGetOperandBundleArgAtIndex(bundle, index));
                }
            }
            LLVMDisposeOperandBundle(bundle);
        }
    }
}

unsafe fn gc_live_operand(statepoint: LLVMValueRef, index: u32) -> Option<LLVMValueRef> {
    let mut found = None;
    let mut at = 0;
    // SAFETY: the caller's statepoint.
    unsafe {
        each_gc_live(statepoint, |value| {
            if at == index {
                found = Some(value);
            }
            at += 1;
        });
    }
    found
}

/// Replace every `gc.relocate` of a constant by the constant. A relocation can
/// be the live value of the next statepoint, so this repeats until none folds.
pub(super) fn fold(module: &inkwell::module::Module<'_>) {
    use inkwell::values::AsValueRef;
    let mut relocates = Vec::new();
    for function in module.get_functions() {
        for bb in function.get_basic_blocks() {
            for inst in bb.get_instructions() {
                let raw = inst.as_value_ref();
                if inst.get_opcode() == inkwell::values::InstructionOpcode::Call
                    && unsafe { is_relocate(raw) }
                {
                    relocates.push(raw);
                }
            }
        }
    }
    loop {
        let before = relocates.len();
        relocates.retain(|&relocate| unsafe {
            let derived = LLVMConstIntGetZExtValue(LLVMGetOperand(relocate, 2)) as u32;
            let Some(value) = statepoint_of(LLVMGetOperand(relocate, 0))
                .and_then(|statepoint| gc_live_operand(statepoint, derived))
                .filter(|&value| LLVMIsConstant(value) != 0)
            else {
                return true;
            };
            LLVMReplaceAllUsesWith(relocate, value);
            LLVMInstructionEraseFromParent(relocate);
            false
        });
        if relocates.len() == before {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    /// Two invokes in one `try` with a constant and a heap root live across
    /// both, as the statepoint rewrite leaves them.
    const IR: &str = r#"
declare i64 @a()
declare i32 @perry_eh_personality(...)

define ptr addrspace(1) @probe(ptr addrspace(1) %heap, i1 %which) gc "statepoint-example" personality ptr @perry_eh_personality {
entry:
  %undef = call ptr addrspace(1) asm "", "=r,0"(i64 9222246136947933185) nounwind "gc-leaf-function"
  %x = invoke i64 @a() to label %second unwind label %pad
second:
  %y = invoke i64 @a() to label %done unwind label %pad
done:
  ret ptr addrspace(1) null
pad:
  %landing = landingpad token cleanup
  %r = select i1 %which, ptr addrspace(1) %undef, ptr addrspace(1) %heap
  ret ptr addrspace(1) %r
}
"#;

    #[test]
    fn a_constant_root_is_not_relocated_and_a_heap_root_is() {
        let target = crate::codegen::default_target_triple();
        let rewritten = crate::inprocess::statepoint_rewritten_ir(IR, &target, "constant_root")
            .expect("rewrite");
        let context = inkwell::context::Context::create();
        let module =
            crate::inprocess::parse_ir_text(&context, &rewritten, "constant_root").expect("parse");
        let relocates = |ir: &str| {
            ir.matches("call coldcc ptr addrspace(1) @llvm.experimental.gc.relocate")
                .count()
        };
        let before = relocates(&rewritten);
        super::fold(&module);
        module.verify().expect("valid module");
        let after = module.print_to_string().to_string();
        // One chain of relocations per root, on the normal and unwind edges.
        assert!(before >= 6 && before % 2 == 0, "{rewritten}");
        assert_eq!(relocates(&after), before / 2, "{after}");
        assert!(
            after
                .lines()
                .filter(|line| line.contains("gc.relocate") && line.contains(" = "))
                .all(|line| !line.contains("inttoptr")),
            "{after}"
        );
    }
}
