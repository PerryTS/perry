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
pub(super) fn apply(module: &Module<'_>, polls: bool) -> Result<usize> {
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
    if polls && !marked.is_empty() && module.get_global_metadata_size("perry.no_workers") == 0 {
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
    shape: Shape,
}

enum Shape {
    /// The `ret` follows the call, after dead stores and the frame pop.
    Direct {
        dead_stores: Vec<LLVMValueRef>,
        pop: Option<FramePop>,
    },
    /// Branches lead through blocks of phis to the `ret`, `first` being the
    /// call block's successor.
    Branch {
        dead_stores: Vec<LLVMValueRef>,
        first: LLVMBasicBlockRef,
        pop: Option<FramePop>,
    },
}

/// A shadow frame's pop before its `ret`: the handle load and the call.
#[derive(Clone, Copy)]
struct FramePop {
    load: LLVMValueRef,
    pop: LLVMValueRef,
}

unsafe fn apply_function(f: LLVMValueRef) -> Vec<LLVMValueRef> {
    let mut sites = Vec::new();
    unsafe {
        let mut block = LLVMGetFirstBasicBlock(f);
        while !block.is_null() {
            let mut inst = LLVMGetFirstInstruction(block);
            while !inst.is_null() {
                if calls_js_body(f, inst) {
                    if let Some(shape) = returned(inst) {
                        sites.push(Site { call: inst, shape });
                    }
                }
                inst = LLVMGetNextInstruction(inst);
            }
            block = LLVMGetNextBasicBlock(block);
        }
        // Every `ret` of a function with a shadow frame pops it, so either
        // all sites pop or none does; only then may its slots be bound into
        // the frame, which the pop releases before the jump.
        let popped = sites.iter().all(|site| site.pops());
        if sites.is_empty() || frame_escapes(f, popped) {
            return Vec::new();
        }
        let ctx = LLVMGetModuleContext(LLVMGetGlobalParent(f));
        let builder = LLVMCreateBuilderInContext(ctx);
        for site in &sites {
            let direct = match site.shape {
                Shape::Direct {
                    ref dead_stores,
                    pop,
                } => {
                    dead_stores
                        .iter()
                        .for_each(|&s| LLVMInstructionEraseFromParent(s));
                    if let Some(pop) = pop {
                        // The frame ends before the jump: nothing of it is
                        // read after the call, and the callee roots its own
                        // arguments before it can collect.
                        LLVMInstructionRemoveFromParent(pop.load);
                        LLVMInstructionRemoveFromParent(pop.pop);
                        LLVMPositionBuilderBefore(builder, site.call);
                        LLVMInsertIntoBuilder(builder, pop.load);
                        LLVMInsertIntoBuilder(builder, pop.pop);
                    }
                    true
                }
                Shape::Branch {
                    ref dead_stores,
                    first,
                    pop: Some(pop),
                } => {
                    dead_stores
                        .iter()
                        .for_each(|&s| LLVMInstructionEraseFromParent(s));
                    return_here(builder, site.call, first, Some(pop));
                    true
                }
                Shape::Branch { pop: None, .. } => false,
            };
            let equal =
                LLVMGlobalGetValueType(LLVMGetCalledValue(site.call)) == LLVMGlobalGetValueType(f);
            let kind = if direct && equal {
                LLVMTailCallKind::LLVMTailCallKindMustTail
            } else {
                LLVMTailCallKind::LLVMTailCallKindTail
            };
            LLVMSetTailCallKind(site.call, kind);
            add_gc_leaf(ctx, site.call);
        }
        LLVMDisposeBuilder(builder);
    }
    sites.into_iter().map(|site| site.call).collect()
}

impl Site {
    fn pops(&self) -> bool {
        match self.shape {
            Shape::Direct { pop, .. } | Shape::Branch { pop, .. } => pop.is_some(),
        }
    }
}

/// Return right after each `tail` call that the optimizer merged into a
/// shared `ret`. CodeGenPrepare does this only for targets that implement
/// `mayBeEmittedAsTailCall`, which WebAssembly does not, and its backend
/// emits `return_call` only for a call directly before its `ret`.
pub(super) fn return_in_place(module: &Module<'_>) {
    unsafe {
        let builder = LLVMCreateBuilderInContext(LLVMGetModuleContext(module.as_mut_ptr()));
        let mut f = LLVMGetFirstFunction(module.as_mut_ptr());
        while !f.is_null() {
            if LLVMIsDeclaration(f) == 0
                && has_fn_string_attr(f, crate::function::PROPER_TAIL_CALLS_ATTR)
            {
                for (call, first) in merged_tail_calls(f) {
                    return_here(builder, call, first, None);
                }
            }
            f = LLVMGetNextFunction(f);
        }
        LLVMDisposeBuilder(builder);
    }
}

unsafe fn merged_tail_calls(f: LLVMValueRef) -> Vec<(LLVMValueRef, LLVMBasicBlockRef)> {
    let mut found = Vec::new();
    unsafe {
        let mut block = LLVMGetFirstBasicBlock(f);
        while !block.is_null() {
            let mut inst = LLVMGetFirstInstruction(block);
            while !inst.is_null() {
                if !LLVMIsACallInst(inst).is_null()
                    && LLVMGetTailCallKind(inst) == LLVMTailCallKind::LLVMTailCallKindTail
                    && calls_js_body(f, inst)
                {
                    if let Some(Shape::Branch {
                        dead_stores,
                        first,
                        pop: None,
                    }) = returned(inst)
                    {
                        if dead_stores.is_empty() {
                            found.push((inst, first));
                        }
                    }
                }
                inst = LLVMGetNextInstruction(inst);
            }
            block = LLVMGetNextBasicBlock(block);
        }
    }
    found
}

/// Give the call's block its own copy of the frame pop and `ret`, in place
/// of the branch toward the shared ones, so the pop can precede the call.
unsafe fn return_here(
    builder: LLVMBuilderRef,
    call: LLVMValueRef,
    first: LLVMBasicBlockRef,
    pop: Option<FramePop>,
) {
    unsafe {
        let block = LLVMGetInstructionParent(call);
        LLVMInstructionEraseFromParent(LLVMGetBasicBlockTerminator(block));
        drop_incoming(first, block);
        if let Some(pop) = pop {
            LLVMPositionBuilderBefore(builder, call);
            let load = LLVMInstructionClone(pop.load);
            LLVMInsertIntoBuilder(builder, load);
            let popped = LLVMInstructionClone(pop.pop);
            LLVMSetOperand(popped, 0, load);
            LLVMInsertIntoBuilder(builder, popped);
        }
        LLVMPositionBuilderAtEnd(builder, block);
        if LLVMGetTypeKind(LLVMTypeOf(call)) == llvm_sys::LLVMTypeKind::LLVMVoidTypeKind {
            LLVMBuildRetVoid(builder);
        } else {
            LLVMBuildRet(builder, call);
        }
    }
}

/// Remove `pred`'s entries from `block`'s phis. A phi left with none (the
/// block is now unreachable) is replaced by poison.
unsafe fn drop_incoming(block: LLVMBasicBlockRef, pred: LLVMBasicBlockRef) {
    unsafe {
        let ctx = LLVMGetTypeContext(LLVMTypeOf(LLVMBasicBlockAsValue(block)));
        let builder = LLVMCreateBuilderInContext(ctx);
        let mut phi = LLVMGetFirstInstruction(block);
        while !LLVMIsAPHINode(phi).is_null() {
            let next = LLVMGetNextInstruction(phi);
            let ty = LLVMTypeOf(phi);
            let kept: Vec<_> = (0..LLVMCountIncoming(phi))
                .filter(|&i| LLVMGetIncomingBlock(phi, i) != pred)
                .map(|i| (LLVMGetIncomingValue(phi, i), LLVMGetIncomingBlock(phi, i)))
                .collect();
            let replacement = if kept.is_empty() {
                LLVMGetPoison(ty)
            } else {
                LLVMPositionBuilderBefore(builder, phi);
                let new = LLVMBuildPhi(builder, ty, c"".as_ptr());
                let (mut values, mut blocks): (Vec<_>, Vec<_>) = kept.into_iter().unzip();
                LLVMAddIncoming(
                    new,
                    values.as_mut_ptr(),
                    blocks.as_mut_ptr(),
                    values.len() as u32,
                );
                new
            };
            LLVMReplaceAllUsesWith(phi, replacement);
            LLVMInstructionEraseFromParent(phi);
            phi = next;
        }
        LLVMDisposeBuilder(builder);
    }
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
/// it but stores into stack slots and the pop of its shadow frame.
unsafe fn returned(call: LLVMValueRef) -> Option<Shape> {
    unsafe {
        let returns = |ret: LLVMValueRef, value: LLVMValueRef| {
            !LLVMIsAReturnInst(ret).is_null()
                && (LLVMGetNumOperands(ret) == 0 || LLVMGetOperand(ret, 0) == value)
        };
        let mut dead_stores = Vec::new();
        let mut next = LLVMGetNextInstruction(call);
        let mut slot_sets = false;
        loop {
            let slot_set = calls_named(next, b"js_shadow_slot_set");
            let store = !LLVMIsAStoreInst(next).is_null()
                && !LLVMIsAAllocaInst(LLVMGetOperand(next, 1)).is_null();
            if !(store || slot_set) {
                break;
            }
            slot_sets |= slot_set;
            dead_stores.push(next);
            next = LLVMGetNextInstruction(next);
        }
        let (pop, after) = frame_pop(next);
        if returns(after, call) {
            // A shadow slot write is dead only once its frame is popped.
            if slot_sets && pop.is_none() {
                return None;
            }
            return Some(Shape::Direct { dead_stores, pop });
        }
        let mut from = LLVMGetInstructionParent(call);
        let mut value = call;
        let mut first = None;
        // Bounded: a cycle of such blocks never returns.
        for _ in 0..8 {
            if LLVMIsABranchInst(next).is_null() || LLVMIsConditional(next) != 0 {
                return None;
            }
            let to = LLVMValueAsBasicBlock(LLVMGetOperand(next, 0));
            first.get_or_insert(to);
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
            let (pop, after) = frame_pop(next);
            if returns(after, value) {
                if slot_sets && pop.is_none() {
                    return None;
                }
                return Some(Shape::Branch {
                    dead_stores,
                    first: first?,
                    pop,
                });
            }
            from = to;
        }
        None
    }
}

/// `%h = load i64, ptr %slot` and `call void @..shadow_frame_pop(i64 %h)` at
/// `at`, and the instruction after them; else `None` and `at` itself.
unsafe fn frame_pop(at: LLVMValueRef) -> (Option<FramePop>, LLVMValueRef) {
    unsafe {
        if LLVMIsALoadInst(at).is_null() || LLVMIsAAllocaInst(LLVMGetOperand(at, 0)).is_null() {
            return (None, at);
        }
        let pop = LLVMGetNextInstruction(at);
        if !(calls_named(pop, b"js_shadow_frame_pop")
            || calls_named(pop, b"__perry_shadow_frame_pop"))
            || LLVMGetOperand(pop, 0) != at
        {
            return (None, at);
        }
        (
            Some(FramePop { load: at, pop }),
            LLVMGetNextInstruction(pop),
        )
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
unsafe fn frame_escapes(f: LLVMValueRef, popped: bool) -> bool {
    unsafe {
        let mut block = LLVMGetFirstBasicBlock(f);
        while !block.is_null() {
            let mut inst = LLVMGetFirstInstruction(block);
            while !inst.is_null() {
                if !LLVMIsAAllocaInst(inst).is_null() && address_escapes(inst, popped) {
                    return true;
                }
                inst = LLVMGetNextInstruction(inst);
            }
            block = LLVMGetNextBasicBlock(block);
        }
        false
    }
}

unsafe fn address_escapes(address: LLVMValueRef, popped: bool) -> bool {
    unsafe {
        let mut use_ = LLVMGetFirstUse(address);
        while !use_.is_null() {
            let user = LLVMGetUser(use_);
            // A load from the slot, a store into it (not of it), or an
            // address inside it that is itself contained.
            let contained = !LLVMIsALoadInst(user).is_null()
                || (!LLVMIsAStoreInst(user).is_null() && LLVMGetOperand(user, 0) != address)
                || (!LLVMIsAGetElementPtrInst(user).is_null() && !address_escapes(user, popped))
                || lent_for_the_call(user, address)
                || (popped && bound_into_frame(user, address));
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

/// `user` binds `address` into the function's own shadow frame.
unsafe fn bound_into_frame(user: LLVMValueRef, address: LLVMValueRef) -> bool {
    unsafe { calls_named(user, b"js_shadow_slot_bind") && LLVMGetCalledValue(user) != address }
}

/// `inst` is a direct call to the function `name`.
unsafe fn calls_named(inst: LLVMValueRef, name: &[u8]) -> bool {
    unsafe {
        if inst.is_null() || LLVMIsACallInst(inst).is_null() {
            return false;
        }
        let callee = LLVMGetCalledValue(inst);
        if LLVMIsAFunction(callee).is_null() {
            return false;
        }
        let mut len = 0;
        let found = LLVMGetValueName2(callee, &mut len);
        std::slice::from_raw_parts(found.cast::<u8>(), len) == name
    }
}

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
        // wasm32 calls a helper through its `__perry_wabi.<helper>.<n>`
        // adapter (`wasm32::abi_adapt`), which passes pointers through.
        let helper = name
            .strip_prefix(b"__perry_wabi.")
            .and_then(|n| n.iter().rposition(|&b| b == b'.').map(|dot| &n[..dot]))
            .unwrap_or(name);
        name.starts_with(b"llvm.lifetime.")
            || BORROWING_HELPERS.iter().any(|h| h.as_bytes() == helper)
    }
}

#[cfg(test)]
mod tests;
