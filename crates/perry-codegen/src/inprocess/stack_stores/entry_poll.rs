//! Where a collection starts on wasm: in compiled code, never in a function of
//! the runtime.
//!
//! The scan reads what compiled code stored in its frame, and handle scopes. A
//! local of a runtime function is out of its sight, so a collection inside an
//! allocation the runtime makes could free what that function holds. The
//! runtime therefore only notes there that a collection is due
//! (`gc::policy::owe_to_compiled_code`), and compiled code starts it, where
//! every value it needs is stored:
//!
//! - at the poll of a loop that allocates (`stmt::loops::safepoint`);
//! - at its own refill of an allocation window (`js_inline_arena_slow_alloc`);
//! - at the entry of a function that calls the runtime: this pass.
//!
//! Why these are enough: what a program allocates between two of them is one
//! run through straight-line code and the runtime calls in it. A program that
//! runs for longer repeats code, by a loop, which polls, or by entering a
//! function again, from compiled code (recursion) or from the runtime (a
//! callback). A function that calls neither the runtime nor through a value
//! allocates nothing the refill does not see, and needs no poll.

use super::*;

/// The runtime's word that a collection is due (`gc::poll_arm`).
const ARMED: &std::ffi::CStr = c"PERRY_GC_POLL_ARMED";
const POLL: &std::ffi::CStr = c"js_gc_loop_safepoint";
/// The refill, which starts a due collection itself.
const REFILL: &str = "js_inline_arena_slow_alloc";
/// `wasm32::abi_adapt` calls a runtime function `f` through `<ADAPTER>f.<n>`.
const ADAPTER: &str = "__perry_wabi.";

/// Whether `call` runs a function that may allocate without a compiled point.
unsafe fn enters_the_runtime(call: LLVMValueRef) -> bool {
    unsafe {
        if !may_collect(call) {
            return false;
        }
        let Some(name) = callee_name(call) else {
            return true; // through a value: it may be a function of the runtime
        };
        let (runtime, name) = match name.strip_prefix(ADAPTER) {
            Some(adapted) => (true, adapted.rsplit_once('.').map_or(adapted, |(f, _)| f)),
            None => (holds_operands(call), name.as_str()),
        };
        runtime && name != REFILL && name.as_bytes() != POLL.to_bytes()
    }
}

/// `function` starts with the poll, if it calls the runtime.
pub(super) unsafe fn insert(module: LLVMModuleRef, function: LLVMValueRef) {
    unsafe {
        let blocks = blocks_of(function);
        // An adapter is a part of the call its caller makes.
        if name_of(function).starts_with(ADAPTER)
            || !blocks
                .iter()
                .flat_map(|&b| insts_of(b))
                .any(|i| enters_the_runtime(i))
        {
            return;
        }
        let context = LLVMGetModuleContext(module);
        let int = LLVMInt32TypeInContext(context);
        let mut armed = LLVMGetNamedGlobal(module, ARMED.as_ptr());
        if armed.is_null() {
            armed = LLVMAddGlobal(module, int, ARMED.as_ptr());
        }
        let ty = LLVMFunctionType(LLVMVoidTypeInContext(context), std::ptr::null_mut(), 0, 0);
        let mut poll = LLVMGetNamedFunction(module, POLL.as_ptr());
        if poll.is_null() {
            poll = LLVMAddFunction(module, POLL.as_ptr(), ty);
        }

        let body = blocks[0];
        let entry = LLVMInsertBasicBlockInContext(context, body, c"gcpoll.entry".as_ptr());
        let due = LLVMInsertBasicBlockInContext(context, body, c"gcpoll.due".as_ptr());
        let builder = LLVMCreateBuilderInContext(context);
        LLVMPositionBuilderAtEnd(builder, entry);
        // A frame slot is static only in the entry block.
        for inst in insts_of(body) {
            if LLVMGetInstructionOpcode(inst) == LLVMOpcode::LLVMAlloca
                && LLVMIsConstant(LLVMGetOperand(inst, 0)) != 0
            {
                LLVMInstructionRemoveFromParent(inst);
                LLVMInsertIntoBuilder(builder, inst);
            }
        }
        let word = LLVMBuildLoad2(builder, int, armed, c"".as_ptr());
        LLVMSetVolatile(word, 1);
        LLVMSetAlignment(word, 4);
        let none = LLVMConstInt(int, 0, 0);
        let is_due = LLVMBuildICmp(
            builder,
            llvm_sys::LLVMIntPredicate::LLVMIntNE,
            word,
            none,
            c"".as_ptr(),
        );
        LLVMBuildCondBr(builder, is_due, due, body);
        LLVMPositionBuilderAtEnd(builder, due);
        LLVMBuildCall2(builder, ty, poll, std::ptr::null_mut(), 0, c"".as_ptr());
        LLVMBuildBr(builder, body);
        LLVMDisposeBuilder(builder);
    }
}
