//! A sine or cosine that is live across a statepoint is spilled as a copy.
//!
//! Where a function takes both `llvm.sin` and `llvm.cos` of one operand, a
//! target with `sincos` makes one library call of them that writes its results
//! to memory, and instruction selection passes the address a result is stored
//! to as that call's out pointer. The spill of a `gc-live` value is such a
//! store, but it belongs to the statepoint's own call sequence: with the
//! out pointer taken from it the selection of the function crashes (LLVM 22
//! and 23, Linux on x86-64 and AArch64):
//! `Math.sin(x) + (console.log("m"), Math.cos(x))`.
//!
//! `llvm.arithmetic.fence` is the identity and emits no instruction. The spill
//! stores the fence's value, so `sincos` writes to a slot of its own and the
//! two calls still become one.
use llvm_sys::{LLVMOpcode, core::*, prelude::*};

/// The sine or cosine `value` is a plain cast of, and the cast that reads it.
unsafe fn cast_of_sine(mut value: LLVMValueRef) -> Option<(LLVMValueRef, LLVMValueRef)> {
    unsafe {
        while !LLVMIsACastInst(value).is_null() || !LLVMIsAFreezeInst(value).is_null() {
            let cast = value;
            value = LLVMGetOperand(cast, 0);
            if LLVMIsACallInst(value).is_null()
                || LLVMGetInstructionOpcode(value) != LLVMOpcode::LLVMCall
            {
                continue;
            }
            let mut len = 0usize;
            let name = LLVMGetValueName2(LLVMGetCalledValue(value), &mut len);
            if name.is_null() {
                return None;
            }
            let name = std::slice::from_raw_parts(name.cast::<u8>(), len);
            return (name.starts_with(b"llvm.sin.") || name.starts_with(b"llvm.cos."))
                .then_some((value, cast));
        }
        None
    }
}

/// Fence every sine and cosine a statepoint of `module` keeps live.
pub(super) fn fence(module: &inkwell::module::Module<'_>) {
    use inkwell::values::AsValueRef;
    let mut found = Vec::new();
    for function in module.get_functions() {
        for bb in function.get_basic_blocks() {
            for inst in bb.get_instructions() {
                let raw = inst.as_value_ref();
                // SAFETY: an instruction of a live module.
                unsafe {
                    if LLVMIsACallInst(raw).is_null() && LLVMIsAInvokeInst(raw).is_null() {
                        continue;
                    }
                    super::constant_relocates::each_gc_live(raw, |value| {
                        found.extend(cast_of_sine(value));
                    });
                }
            }
        }
    }
    if found.is_empty() {
        return;
    }
    let intrinsic = c"llvm.arithmetic.fence";
    // SAFETY: `found` names instructions of this module; none is erased.
    unsafe {
        let module = module.as_mut_ptr();
        let builder = LLVMCreateBuilderInContext(LLVMGetModuleContext(module));
        let id = LLVMLookupIntrinsicID(intrinsic.as_ptr(), intrinsic.to_bytes().len());
        for (sine, cast) in found {
            // Two statepoints may keep one cast live.
            if LLVMGetOperand(cast, 0) != sine {
                continue;
            }
            let mut ty = LLVMTypeOf(sine);
            let callee = LLVMGetIntrinsicDeclaration(module, id, &mut ty, 1);
            LLVMPositionBuilderBefore(builder, LLVMGetNextInstruction(sine));
            let mut operand = sine;
            let fence = LLVMBuildCall2(
                builder,
                LLVMGlobalGetValueType(callee),
                callee,
                &mut operand,
                1,
                c"sine.spill".as_ptr(),
            );
            LLVMSetOperand(cast, 0, fence);
        }
        LLVMDisposeBuilder(builder);
    }
}

#[cfg(test)]
mod tests {
    /// The sine is a root across the call, as in
    /// `Math.sin(x) + (g(), Math.cos(x))`.
    const IR: &str = r#"
declare void @g()
declare double @llvm.sin.f64(double)
declare double @llvm.cos.f64(double)

define double @probe(double %x) gc "statepoint-example" {
  %s = call double @llvm.sin.f64(double %x)
  %bits = bitcast double %s to i64
  %root = call ptr addrspace(1) asm "", "=r,0"(i64 %bits) nounwind "gc-leaf-function"
  call void @g()
  %back = call i64 asm "", "=r,0"(ptr addrspace(1) %root) nounwind "gc-leaf-function"
  %d = bitcast i64 %back to double
  %c = call double @llvm.cos.f64(double %x)
  %r = fadd double %d, %c
  ret double %r
}
"#;

    #[test]
    fn a_sine_live_across_a_call_is_emitted_and_shares_its_call_with_the_cosine() {
        for triple in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
            let asm = crate::inprocess::single_piece(
                crate::inprocess::compile_ll_to_object_inprocess(
                    IR,
                    triple,
                    &["-O2".to_string(), "-S".to_string()],
                    "sine_spill",
                    true,
                )
                .expect("emit"),
            );
            let asm = String::from_utf8(asm).expect("utf-8 assembly");
            assert_eq!(asm.matches("sincos").count(), 1, "{triple}:\n{asm}");
        }
    }
}
