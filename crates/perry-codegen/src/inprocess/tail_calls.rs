//! Proper tail calls between JS bodies (#10073).
//!
//! `rewrite-statepoints-for-gc` turns every collecting call into a
//! `gc.statepoint`, and the backend never lowers a statepoint as a tail call,
//! so `return f(x)` kept the caller's frame and mutual recursion overflowed
//! the stack. A call whose result is returned directly needs no stack-map
//! record: nothing of the caller is live after it. Before the rewrite, such a
//! call to another JS body with the caller's convention becomes
//! `"gc-leaf-function"`, which the rewrite leaves alone, and `musttail` when
//! the `ret` follows it with an equal prototype (the backend must emit a
//! jump), else `tail` (it may; CodeGenPrepare copies a `ret` reached through
//! a branch and a phi back into the call's block). A `tail` call the backend
//! keeps as a call leaves a frame with no stack-map record; the collector
//! steps over it by its unwind row, and it holds nothing live.
//!
//! Stores into stack slots between the call and the `ret` (root slots being
//! cleared) are dead: the frame ends there. They are deleted before a `ret`.
//!
//! Only a caller with `"perry-proper-tail-calls"` (`--platform bun`) is
//! considered: Node keeps every frame, so its stack overflows and `.stack`
//! traces are the ones a Node program observes. A function codegen marks
//! `"disable-tail-calls"` (`LlFunction::disable_tail_calls`, `--debug-symbols`)
//! never carries the attribute.
//!
//! A caller whose stack slots escape (any use of an `alloca` other than a
//! load from it, a store into it, or an argument of a helper that only
//! borrows it for the call, [`BORROWING_HELPERS`]) keeps its calls: the
//! callee could reach the freed frame.

use anyhow::{anyhow, Result};
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::Module;
use inkwell::values::AsValueRef;
use llvm_sys::core::*;
use llvm_sys::prelude::*;
use llvm_sys::{LLVMAttributeFunctionIndex, LLVMTailCallKind};

const GC_LEAF: &str = "gc-leaf-function";

/// Returns the number of calls marked.
pub(super) fn apply(module: &Module<'_>) -> Result<usize> {
    let mut marked = Vec::new();
    unsafe {
        let mut f = LLVMGetFirstFunction(module.as_mut_ptr());
        while !f.is_null() {
            if LLVMIsDeclaration(f) == 0
                && has_fn_string_attr(f, crate::function::PROPER_TAIL_CALLS_ATTR)
            {
                marked.extend(apply_function(f));
            }
            f = LLVMGetNextFunction(f);
        }
    }
    // A cycle of jumps has no back-edge for the loop interrupt polls and no
    // longer reaches the stack limit, so each jump polls: `worker.terminate()`
    // must still stop it. Not needed where no Worker can exist (`loop_interrupt`).
    if !marked.is_empty() && module.get_global_metadata_size("perry.no_workers") == 0 {
        insert_polls(module, &marked)?;
    }
    Ok(marked.len())
}

/// The loop interrupt poll body, inlined before each marked call.
fn insert_polls(module: &Module<'_>, calls: &[LLVMValueRef]) -> Result<()> {
    let ir = super::loop_interrupt::POLL_IR
        .to_str()
        .expect("poll IR is UTF-8")
        .replace(
            "define void @gc.safepoint_poll()",
            "define void @perry.tail_call_poll() alwaysinline",
        );
    let buffer = MemoryBuffer::create_from_memory_range_copy(ir.as_bytes(), "perry_tail_call_poll");
    let poll = module
        .get_context()
        .create_module_from_ir(buffer)
        .map_err(|e| anyhow!("tail call poll IR: {e}"))?;
    poll.set_triple(&module.get_triple());
    poll.set_data_layout(&module.get_data_layout());
    module
        .link_in_module(poll)
        .map_err(|e| anyhow!("linking the tail call poll: {e}"))?;
    let poll = module
        .get_function("perry.tail_call_poll")
        .ok_or_else(|| anyhow!("the tail call poll did not survive the module link"))?
        .as_value_ref();
    unsafe {
        let ctx = LLVMGetModuleContext(module.as_mut_ptr());
        let builder = LLVMCreateBuilderInContext(ctx);
        for &call in calls {
            LLVMPositionBuilderBefore(builder, call);
            let site = LLVMBuildCall2(
                builder,
                LLVMGlobalGetValueType(poll),
                poll,
                std::ptr::null_mut(),
                0,
                c"".as_ptr(),
            );
            add_gc_leaf(ctx, site);
        }
        LLVMDisposeBuilder(builder);
        // External only through the link, which drops an unreferenced local.
        LLVMSetLinkage(poll, llvm_sys::LLVMLinkage::LLVMInternalLinkage);
    }
    Ok(())
}

unsafe fn add_gc_leaf(ctx: LLVMContextRef, call: LLVMValueRef) {
    unsafe {
        let leaf = LLVMCreateStringAttribute(
            ctx,
            GC_LEAF.as_ptr().cast(),
            GC_LEAF.len() as u32,
            std::ptr::null(),
            0,
        );
        LLVMAddCallSiteAttribute(call, LLVMAttributeFunctionIndex, leaf);
    }
}

struct Site {
    call: LLVMValueRef,
    /// Dead stores between the call and a `ret` that follows them.
    dead_stores: Option<Vec<LLVMValueRef>>,
}

unsafe fn apply_function(f: LLVMValueRef) -> Vec<LLVMValueRef> {
    let mut sites = Vec::new();
    unsafe {
        let mut block = LLVMGetFirstBasicBlock(f);
        while !block.is_null() {
            let mut inst = LLVMGetFirstInstruction(block);
            while !inst.is_null() {
                if calls_js_body(f, inst) {
                    if let Some(dead_stores) = returned(inst) {
                        sites.push(Site {
                            call: inst,
                            dead_stores,
                        });
                    }
                }
                inst = LLVMGetNextInstruction(inst);
            }
            block = LLVMGetNextBasicBlock(block);
        }
        if sites.is_empty() || frame_escapes(f) {
            return Vec::new();
        }
        let ctx = LLVMGetModuleContext(LLVMGetGlobalParent(f));
        for site in &sites {
            let equal =
                LLVMGlobalGetValueType(LLVMGetCalledValue(site.call)) == LLVMGlobalGetValueType(f);
            let kind = match &site.dead_stores {
                Some(stores) => {
                    for &store in stores {
                        LLVMInstructionEraseFromParent(store);
                    }
                    if equal {
                        LLVMTailCallKind::LLVMTailCallKindMustTail
                    } else {
                        LLVMTailCallKind::LLVMTailCallKindTail
                    }
                }
                None => LLVMTailCallKind::LLVMTailCallKindTail,
            };
            LLVMSetTailCallKind(site.call, kind);
            add_gc_leaf(ctx, site.call);
        }
    }
    sites.into_iter().map(|site| site.call).collect()
}

/// A call to a JS body with the caller's convention.
unsafe fn calls_js_body(f: LLVMValueRef, call: LLVMValueRef) -> bool {
    unsafe {
        if LLVMIsACallInst(call).is_null()
            || LLVMGetNumOperandBundles(call) != 0
            || LLVMGetTailCallKind(call) == LLVMTailCallKind::LLVMTailCallKindMustTail
        {
            return false;
        }
        let callee = LLVMGetCalledValue(call);
        !callee.is_null()
            && !LLVMIsAFunction(callee).is_null()
            && LLVMGetIntrinsicID(callee) == 0
            && is_js_body(callee)
            && LLVMIsFunctionVarArg(LLVMGlobalGetValueType(f)) == 0
            && LLVMIsFunctionVarArg(LLVMGlobalGetValueType(callee)) == 0
            && LLVMGetFunctionCallConv(callee) == LLVMGetFunctionCallConv(f)
            && LLVMGetInstructionCallConv(call) == LLVMGetFunctionCallConv(f)
    }
}

/// Whether the caller returns `call`'s result and nothing else happens after
/// it but stores into stack slots: `Some(Some(stores))` when a `ret` follows
/// them, `Some(None)` when branches lead through blocks of phis to a `ret`.
unsafe fn returned(call: LLVMValueRef) -> Option<Option<Vec<LLVMValueRef>>> {
    unsafe {
        let returns = |ret: LLVMValueRef, value: LLVMValueRef| {
            !LLVMIsAReturnInst(ret).is_null()
                && (LLVMGetNumOperands(ret) == 0 || LLVMGetOperand(ret, 0) == value)
        };
        let mut stores = Vec::new();
        let mut next = LLVMGetNextInstruction(call);
        while !LLVMIsAStoreInst(next).is_null()
            && !LLVMIsAAllocaInst(LLVMGetOperand(next, 1)).is_null()
        {
            stores.push(next);
            next = LLVMGetNextInstruction(next);
        }
        if returns(next, call) {
            return Some(Some(stores));
        }
        let mut from = LLVMGetInstructionParent(call);
        let mut value = call;
        // Bounded: a cycle of such blocks never returns.
        for _ in 0..8 {
            if LLVMIsABranchInst(next).is_null() || LLVMIsConditional(next) != 0 {
                return None;
            }
            let to = LLVMValueAsBasicBlock(LLVMGetOperand(next, 0));
            let mut carried = std::ptr::null_mut();
            next = LLVMGetFirstInstruction(to);
            while !LLVMIsAPHINode(next).is_null() {
                for i in 0..LLVMCountIncoming(next) {
                    if LLVMGetIncomingBlock(next, i) == from
                        && LLVMGetIncomingValue(next, i) == value
                    {
                        carried = next;
                    }
                }
                next = LLVMGetNextInstruction(next);
            }
            if !carried.is_null() {
                value = carried;
            }
            if returns(next, value) {
                return Some(None);
            }
            from = to;
        }
        None
    }
}

/// A JS body: defined here with `"perry-js-frame"`, or another module's
/// `perry_fn_*` symbol.
unsafe fn is_js_body(callee: LLVMValueRef) -> bool {
    unsafe {
        if LLVMIsDeclaration(callee) != 0 {
            let mut len = 0;
            let name = LLVMGetValueName2(callee, &mut len);
            let name = std::slice::from_raw_parts(name.cast::<u8>(), len);
            return name.starts_with(b"perry_fn_");
        }
        has_fn_string_attr(callee, crate::function::JS_FRAME_ATTR)
    }
}

unsafe fn has_fn_string_attr(f: LLVMValueRef, key: &str) -> bool {
    unsafe {
        !LLVMGetStringAttributeAtIndex(
            f,
            LLVMAttributeFunctionIndex,
            key.as_ptr().cast(),
            key.len() as u32,
        )
        .is_null()
    }
}

/// Whether any stack slot's address leaves the frame.
unsafe fn frame_escapes(f: LLVMValueRef) -> bool {
    unsafe {
        let mut block = LLVMGetFirstBasicBlock(f);
        while !block.is_null() {
            let mut inst = LLVMGetFirstInstruction(block);
            while !inst.is_null() {
                if !LLVMIsAAllocaInst(inst).is_null() && address_escapes(inst) {
                    return true;
                }
                inst = LLVMGetNextInstruction(inst);
            }
            block = LLVMGetNextBasicBlock(block);
        }
        false
    }
}

unsafe fn address_escapes(address: LLVMValueRef) -> bool {
    unsafe {
        let mut use_ = LLVMGetFirstUse(address);
        while !use_.is_null() {
            let user = LLVMGetUser(use_);
            // A load from the slot, a store into it (not of it), or an
            // address inside it that is itself contained.
            let contained = !LLVMIsALoadInst(user).is_null()
                || (!LLVMIsAStoreInst(user).is_null() && LLVMGetOperand(user, 0) != address)
                || (!LLVMIsAGetElementPtrInst(user).is_null() && !address_escapes(user))
                || lent_for_the_call(user, address);
            if !contained {
                return true;
            }
            use_ = LLVMGetNextUse(use_);
        }
        false
    }
}

/// Runtime helpers that use a stack-slot argument only until they return:
/// an out-parameter written or an argument array read, never stored. Audited
/// against their definitions in `perry-runtime`; a helper joins this list
/// only with that audit.
const BORROWING_HELPERS: &[&str] = &[
    // `own_out` is written before return (`object/own_override.rs`).
    "js_array_push_f64_spec_or_method",
    // `keys_slot` and `values` are read and rooted in a handle scope
    // (`object/literal_constructor.rs`).
    "js_literal_shape_initialize",
];

/// `user` is a call that passes `address` as an argument to a helper that
/// borrows it, or a lifetime marker.
unsafe fn lent_for_the_call(user: LLVMValueRef, address: LLVMValueRef) -> bool {
    unsafe {
        if LLVMIsACallInst(user).is_null() {
            return false;
        }
        let callee = LLVMGetCalledValue(user);
        if callee == address || LLVMIsAFunction(callee).is_null() {
            return false;
        }
        let mut len = 0;
        let name = LLVMGetValueName2(callee, &mut len);
        let name = std::slice::from_raw_parts(name.cast::<u8>(), len);
        name.starts_with(b"llvm.lifetime.")
            || BORROWING_HELPERS.iter().any(|h| h.as_bytes() == name)
    }
}

#[cfg(test)]
mod tests;
