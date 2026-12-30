//! One landing pad per collecting call, before the statepoint rewrite.
//!
//! `rewrite-statepoints-for-gc` relocates the live roots on the unwind edge of
//! every `invoke`, so it needs a pad with that one predecessor. For a shared
//! pad it splits the edges off one at a time, and each split leaves the other
//! edges in a new block below the last one: `n` calls in one `try` (an async
//! body is one) end in a chain of `n` blocks, each with a phi per live root,
//! and take time quadratic in `n` with a dominator tree `n` deep.
//!
//! Here every collecting `invoke` gets its own pad that branches to the shared
//! handler. The rewrite then finds nothing to split, and the roots merge once.

use inkwell::module::Module;
use llvm_sys::debuginfo::{LLVMInstructionGetDebugLoc, LLVMInstructionSetDebugLoc};
use llvm_sys::{core::*, prelude::*};
use std::collections::HashMap;

pub(super) fn separate(module: &Module<'_>) {
    for function in module.get_functions() {
        use inkwell::values::AsValueRef;
        if !super::inline_frames::has_stack_maps(function.as_value_ref()) {
            continue;
        }
        for block in function.get_basic_blocks() {
            // SAFETY: the block belongs to the live module, and no other
            // reference into it is held while it is edited.
            unsafe { separate_edges(block.as_mut_ptr()) };
        }
    }
}

unsafe fn separate_edges(handler: LLVMBasicBlockRef) {
    unsafe {
        let mut phis = Vec::new();
        let mut landing = LLVMGetFirstInstruction(handler);
        while !landing.is_null() && !LLVMIsAPHINode(landing).is_null() {
            phis.push(landing);
            landing = LLVMGetNextInstruction(landing);
        }
        // Perry's handlers never read the token. A pad that is read would need
        // it merged, and tokens have no phi.
        if landing.is_null()
            || LLVMIsALandingPadInst(landing).is_null()
            || !LLVMGetFirstUse(landing).is_null()
        {
            return;
        }
        let mut invokes = Vec::new();
        let mut next = LLVMGetFirstUse(LLVMBasicBlockAsValue(handler));
        while !next.is_null() {
            let user = LLVMGetUser(next);
            if !LLVMIsAInvokeInst(user).is_null() {
                invokes.push(user);
            }
            next = LLVMGetNextUse(next);
        }
        let collects = |&invoke: &LLVMValueRef| super::inline_frames::may_record(invoke);
        if invokes.len() < 2 || !invokes.iter().any(collects) {
            return;
        }
        // The use list runs from the last call to the first.
        invokes.reverse();

        let ctx = LLVMGetModuleContext(LLVMGetGlobalParent(LLVMGetBasicBlockParent(handler)));
        let builder = LLVMCreateBuilderInContext(ctx);
        // The calls that record no roots need no pad of their own.
        let mut leaves = None;
        let mut pads = Vec::new();
        let mut pad_of = HashMap::new();
        for invoke in invokes {
            let new_pad = || {
                let pad = LLVMInsertBasicBlockInContext(ctx, handler, c"eh.edge".as_ptr());
                LLVMPositionBuilderAtEnd(builder, pad);
                LLVMInsertIntoBuilder(builder, LLVMInstructionClone(landing));
                let jump = LLVMBuildBr(builder, handler);
                LLVMInstructionSetDebugLoc(jump, LLVMInstructionGetDebugLoc(landing));
                pad
            };
            let pad = if collects(&invoke) {
                let pad = new_pad();
                pads.push(pad);
                pad
            } else {
                *leaves.get_or_insert_with(new_pad)
            };
            pad_of.insert(LLVMGetInstructionParent(invoke), pad);
            LLVMSetUnwindDest(invoke, pad);
        }
        pads.extend(leaves);

        for phi in phis {
            let ty = LLVMTypeOf(phi);
            let mut value_of = HashMap::new();
            let mut leaf_values = Vec::new();
            for index in 0..LLVMCountIncoming(phi) {
                let from = LLVMGetIncomingBlock(phi, index);
                let value = LLVMGetIncomingValue(phi, index);
                let pad = pad_of[&from];
                if Some(pad) == leaves {
                    leaf_values.push((value, from));
                } else {
                    value_of.insert(pad, value);
                }
            }
            if let Some(pad) = leaves {
                LLVMPositionBuilderBefore(builder, LLVMGetFirstInstruction(pad));
                value_of.insert(pad, phi_of(builder, ty, &leaf_values));
            }
            let merged: Vec<_> = pads.iter().map(|&pad| (value_of[&pad], pad)).collect();
            LLVMPositionBuilderBefore(builder, phi);
            let replacement = phi_of(builder, ty, &merged);
            LLVMReplaceAllUsesWith(phi, replacement);
            LLVMInstructionEraseFromParent(phi);
        }
        LLVMInstructionEraseFromParent(landing);
        LLVMDisposeBuilder(builder);
    }
}

unsafe fn phi_of(
    builder: LLVMBuilderRef,
    ty: LLVMTypeRef,
    incoming: &[(LLVMValueRef, LLVMBasicBlockRef)],
) -> LLVMValueRef {
    unsafe {
        let phi = LLVMBuildPhi(builder, ty, c"".as_ptr());
        let (mut values, mut blocks): (Vec<_>, Vec<_>) = incoming.iter().copied().unzip();
        LLVMAddIncoming(
            phi,
            values.as_mut_ptr(),
            blocks.as_mut_ptr(),
            incoming.len() as u32,
        );
        phi
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    /// `calls` collecting calls and two that never collect in one `try`, with
    /// a heap root and a number for the handler.
    fn one_try(calls: usize) -> String {
        let mut ir = String::from(
            "declare void @collects()\n\
             declare void @leaf() \"gc-leaf-function\"\n\
             declare i32 @personality(...)\n\
             define i64 @probe(ptr addrspace(1) %root) gc \"statepoint-example\" \
             personality ptr @personality {\n\
             entry:\n  br label %b0\n",
        );
        for at in 0..calls + 2 {
            let callee = if at < calls { "collects" } else { "leaf" };
            writeln!(
                ir,
                "b{at}:\n  invoke void @{callee}() to label %b{} unwind label %handler",
                at + 1
            )
            .unwrap();
        }
        writeln!(ir, "b{}:\n  ret i64 0\nhandler:", calls + 2).unwrap();
        let from: Vec<_> = (0..calls + 2)
            .map(|at| format!("[ {at}, %b{at} ]"))
            .collect();
        writeln!(
            ir,
            "  %at = phi i64 {}\n  %pad = landingpad token cleanup\n  \
             %bits = ptrtoint ptr addrspace(1) %root to i64\n  \
             %sum = add i64 %at, %bits\n  ret i64 %sum\n}}",
            from.join(", ")
        )
        .unwrap();
        ir
    }

    fn rewritten(calls: usize) -> String {
        let target = crate::codegen::default_target_triple();
        crate::inprocess::rewritten_ir_for_tests(&one_try(calls), &target, "-O2").expect("rewrite")
    }

    #[test]
    fn the_calls_of_one_try_merge_their_roots_once() {
        for calls in [2, 40] {
            let ir = rewritten(calls);
            assert_eq!(
                ir.matches("phi ptr addrspace(1)").count(),
                1,
                "one merge of the root for {calls} calls\n{ir}"
            );
            assert_eq!(
                ir.matches("= landingpad").count(),
                calls + 1,
                "a pad per collecting call and one for the others\n{ir}"
            );
        }
    }

    #[test]
    fn the_handler_reads_the_value_of_the_call_that_threw() {
        let ir = rewritten(3);
        let block = |name: &str| {
            let start = ir.find(&format!("\n{name}:")).expect(name);
            ir[start + 1..].split("\n\n").next().unwrap().to_string()
        };
        // The pad each call unwinds to, and the number merged from that pad.
        for at in 0..5 {
            let call = block(&format!("b{at}"));
            let pad = call.split("unwind label %").nth(1).expect("an invoke");
            let pad = pad.split_whitespace().next().unwrap();
            let merged = if at < 3 { block("handler") } else { block(pad) };
            let from = if at < 3 {
                pad.to_string()
            } else {
                format!("b{at}")
            };
            assert!(
                merged.contains(&format!("[ {at}, %{from} ]")),
                "call {at} through {pad}\n{ir}"
            );
        }
    }
}
