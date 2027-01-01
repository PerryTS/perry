//! References of compiled code on the linear-memory stack (wasm).
//!
//! A wasm local is outside the memory, so the collector's scan cannot read it.
//! This pass gives a function a small area in its frame and writes into it,
//! before every call that may run a collection, each value that is used after
//! the call and may name a heap object. The scan then reads the area like any
//! native frame. It is the whole of the compiler's root bookkeeping on wasm.
//!
//! The operands of such a call are stored too when the callee is not compiled
//! code ([`holds_operands`]): a runtime function keeps its parameters in wasm
//! locals, which nothing reads. So every argument of a runtime function is
//! rooted until it returns. A compiled callee is a function this pass went
//! over: its own frame has the parameters it still needs at each of its calls.
//!
//! Why it is complete: it runs on the module after the optimizer, so the
//! values it sees live across a call are the ones the backend keeps across it.
//! The backend derives others from them (an address moved behind the call), but
//! what it derives from is stored. A value in an `alloca` is in linear memory
//! already: the backend gives an `alloca` a frame address, never a local.
//!
//! Why the stores stay: they are volatile, and no pass that removes or moves
//! stores between memory and locals runs behind this one.
//!
//! What may name an object is decided by exclusion ([`references`]): a value
//! is left out only when it is computed from numbers. What may collect as well
//! ([`may_collect`]): a call is left out only with the `gc-leaf-function` mark
//! that the effects table of the linked runtime gives it.
//!
//! A slot is zero at every such call unless a live value owns it, so neither
//! the last value of a slot nor what an earlier frame left there keeps an
//! object. Frames left by a throw or a tail call are below the stack pointer,
//! where the scan does not read. Values: `plan.rs` says which goes where.
//! Where a collection starts: `entry_poll.rs`, only in compiled code.

use inkwell::module::Module;
use inkwell::values::AsValueRef;
use llvm_sys::core::*;
use llvm_sys::prelude::*;
use llvm_sys::target::{LLVMABISizeOfType, LLVMGetModuleDataLayout, LLVMTargetDataRef};
use llvm_sys::{
    LLVMAttributeFunctionIndex, LLVMGEPFlagInBounds, LLVMGEPFlagNUW, LLVMLinkage, LLVMOpcode,
    LLVMTypeKind,
};
use std::collections::HashMap;

mod entry_poll;
mod plan;

const LEAF: &str = "gc-leaf-function";

/// This many cleared slots in a row are one `memset`.
const FILL_FROM: usize = 4;

/// Gives every function of `module` that calls the runtime its entry poll. The
/// poll is one more call the stores have to serve: before [`apply`].
pub(super) fn poll_at_entries(module: &Module<'_>) {
    for function in module.get_functions() {
        let function = function.as_value_ref();
        // SAFETY: `module` is live, and only blocks of `function` are added.
        unsafe {
            if LLVMCountBasicBlocks(function) != 0 {
                entry_poll::insert(module.as_mut_ptr(), function);
            }
        }
    }
}

/// Adds the stores to every function of `module`; returns how many functions
/// got an area.
pub(super) fn apply(module: &Module<'_>) -> usize {
    let mut changed = 0;
    // SAFETY: every value below is reached from the live `module`, and only
    // stores, their operands and one `alloca` are added while it is walked.
    unsafe {
        let layout = LLVMGetModuleDataLayout(module.as_mut_ptr());
        for function in module.get_functions() {
            let function = function.as_value_ref();
            if LLVMCountBasicBlocks(function) != 0
                && LLVMGetLinkage(function) != LLVMLinkage::LLVMAvailableExternallyLinkage
            {
                changed += usize::from(store_in(function, layout));
            }
        }
    }
    changed
}

pub(super) unsafe fn blocks_of(function: LLVMValueRef) -> Vec<LLVMBasicBlockRef> {
    let mut all = Vec::new();
    unsafe {
        let mut block = LLVMGetFirstBasicBlock(function);
        while !block.is_null() {
            all.push(block);
            block = LLVMGetNextBasicBlock(block);
        }
    }
    all
}

pub(super) unsafe fn insts_of(block: LLVMBasicBlockRef) -> Vec<LLVMValueRef> {
    let mut all = Vec::new();
    unsafe {
        let mut inst = LLVMGetFirstInstruction(block);
        while !inst.is_null() {
            all.push(inst);
            inst = LLVMGetNextInstruction(inst);
        }
    }
    all
}

pub(super) unsafe fn name_of(function: LLVMValueRef) -> String {
    unsafe {
        let mut len = 0;
        let name = LLVMGetValueName2(function, &mut len);
        let bytes = std::slice::from_raw_parts(name.cast::<u8>(), len);
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// The name of the function `call` calls directly.
unsafe fn callee_name(call: LLVMValueRef) -> Option<String> {
    unsafe {
        let callee = LLVMIsAFunction(LLVMGetCalledValue(call));
        (!callee.is_null()).then(|| name_of(callee))
    }
}

/// Whether the collector may run before `inst` is done.
pub(super) unsafe fn may_collect(inst: LLVMValueRef) -> bool {
    unsafe {
        if !matches!(
            LLVMGetInstructionOpcode(inst),
            LLVMOpcode::LLVMCall | LLVMOpcode::LLVMInvoke | LLVMOpcode::LLVMCallBr
        ) {
            return false;
        }
        let (name, len) = (LEAF.as_ptr().cast(), LEAF.len() as u32);
        let at = LLVMAttributeFunctionIndex;
        if !LLVMGetCallSiteStringAttribute(inst, at, name, len).is_null() {
            return false;
        }
        let callee = LLVMGetCalledValue(inst);
        if !LLVMIsAInlineAsm(callee).is_null() {
            return false;
        }
        let callee = LLVMIsAFunction(callee);
        callee.is_null()
            || (LLVMGetIntrinsicID(callee) == 0
                && LLVMGetStringAttributeAtIndex(callee, at, name, len).is_null())
    }
}

/// Prefixes of the functions other compiled modules define.
const COMPILED: [&str; 3] = ["perry_fn_", "perry_method_", "perry_closure_"];

/// Whether the caller of the collecting call `call` must keep the operands
/// visible while it runs. Only a callee known to be compiled code does that
/// itself; one called through a value may be a function of the runtime.
unsafe fn holds_operands(call: LLVMValueRef) -> bool {
    unsafe {
        let callee = LLVMIsAFunction(LLVMGetCalledValue(call));
        callee.is_null()
            || (LLVMCountBasicBlocks(callee) == 0
                && !callee_name(call).is_some_and(|n| COMPILED.iter().any(|p| n.starts_with(p))))
    }
}

/// Whether a value of type `ty` has room for an address or a boxed value.
unsafe fn holds_a_word(ty: LLVMTypeRef) -> bool {
    use LLVMTypeKind::*;
    unsafe {
        match LLVMGetTypeKind(ty) {
            LLVMIntegerTypeKind => LLVMGetIntTypeWidth(ty) >= 32,
            LLVMVoidTypeKind | LLVMHalfTypeKind | LLVMBFloatTypeKind | LLVMFloatTypeKind
            | LLVMLabelTypeKind | LLVMMetadataTypeKind | LLVMTokenTypeKind => false,
            LLVMVectorTypeKind | LLVMArrayTypeKind => holds_a_word(LLVMGetElementType(ty)),
            LLVMStructTypeKind => (0..LLVMCountStructElementTypes(ty))
                .any(|i| holds_a_word(LLVMStructGetTypeAtIndex(ty, i))),
            _ => true,
        }
    }
}

/// How an instruction's result comes to name an object.
#[derive(PartialEq)]
pub(super) enum Origin {
    /// It cannot: a number, a stack address.
    Never,
    /// If an operand does.
    Operands,
    /// It may, whatever the operands are.
    Unknown,
}

/// Intrinsics that compute a number from numbers.
const NUMERIC: [&str; 22] = [
    "sqrt",
    "floor",
    "ceil",
    "trunc",
    "rint",
    "nearbyint",
    "round",
    "roundeven",
    "fabs",
    "copysign",
    "minnum",
    "maxnum",
    "minimum",
    "maximum",
    "fma",
    "fmuladd",
    "sin",
    "cos",
    "ctpop",
    "ctlz",
    "cttz",
    "exp",
];

/// No heap address is below this, so a value that is needs no store.
const LOWEST_ADDRESS: u64 = 1 << 16;

pub(super) unsafe fn constant(value: LLVMValueRef) -> Option<u64> {
    unsafe {
        let value = LLVMIsAConstantInt(value);
        (!value.is_null() && LLVMGetIntTypeWidth(LLVMTypeOf(value)) <= 64)
            .then(|| LLVMConstIntGetZExtValue(value))
    }
}

pub(super) unsafe fn origin(inst: LLVMValueRef) -> Origin {
    use LLVMOpcode::*;
    unsafe {
        match LLVMGetInstructionOpcode(inst) {
            LLVMAlloca | LLVMFAdd | LLVMFSub | LLVMFMul | LLVMFDiv | LLVMFRem | LLVMFNeg
            | LLVMSIToFP | LLVMUIToFP | LLVMFPExt | LLVMFPTrunc | LLVMFPToSI | LLVMFPToUI
            | LLVMMul | LLVMUDiv | LLVMSDiv | LLVMURem | LLVMSRem => Origin::Never,
            LLVMAnd
                if (0..2).any(|i| {
                    constant(LLVMGetOperand(inst, i)).is_some_and(|c| c < LOWEST_ADDRESS)
                }) =>
            {
                Origin::Never
            }
            // The tag of a box.
            LLVMLShr
                if LLVMGetIntTypeWidth(LLVMTypeOf(inst)) == 64
                    && constant(LLVMGetOperand(inst, 1)).is_some_and(|c| c >= 48) =>
            {
                Origin::Never
            }
            LLVMPHI | LLVMSelect | LLVMAdd | LLVMSub | LLVMAnd | LLVMOr | LLVMXor | LLVMShl
            | LLVMLShr | LLVMAShr | LLVMTrunc | LLVMZExt | LLVMSExt | LLVMPtrToInt
            | LLVMIntToPtr | LLVMBitCast | LLVMGetElementPtr | LLVMFreeze | LLVMInsertValue
            | LLVMExtractValue | LLVMInsertElement | LLVMExtractElement | LLVMShuffleVector => {
                Origin::Operands
            }
            LLVMCall => {
                let numeric = callee_name(inst).is_some_and(|name| {
                    let mut parts = name.split('.');
                    parts.next() == Some("llvm")
                        && parts.next().is_some_and(|op| NUMERIC.contains(&op))
                });
                if numeric {
                    Origin::Never
                } else {
                    Origin::Unknown
                }
            }
            _ => Origin::Unknown,
        }
    }
}

/// The parameters and results that may name a heap object, in order.
unsafe fn references(function: LLVMValueRef, insts: &[Vec<LLVMValueRef>]) -> Vec<LLVMValueRef> {
    unsafe {
        let mut is: HashMap<LLVMValueRef, ()> = HashMap::new();
        let mut work = Vec::new();
        // The results that follow an operand, by operand.
        let mut follows: HashMap<LLVMValueRef, Vec<LLVMValueRef>> = HashMap::new();
        let params: Vec<_> = (0..LLVMCountParams(function))
            .map(|i| LLVMGetParam(function, i))
            .filter(|&p| holds_a_word(LLVMTypeOf(p)))
            .collect();
        work.extend(params.iter().copied());
        let wide: Vec<_> = insts
            .iter()
            .flatten()
            .copied()
            .filter(|&i| holds_a_word(LLVMTypeOf(i)))
            .collect();
        for &inst in &wide {
            match origin(inst) {
                Origin::Never => {}
                Origin::Unknown => work.push(inst),
                Origin::Operands => {
                    for i in 0..LLVMGetNumOperands(inst) as u32 {
                        let operand = LLVMGetOperand(inst, i);
                        if !LLVMIsAInstruction(operand).is_null()
                            || !LLVMIsAArgument(operand).is_null()
                        {
                            follows.entry(operand).or_default().push(inst);
                        }
                    }
                }
            }
        }
        while let Some(value) = work.pop() {
            if is.insert(value, ()).is_none()
                && let Some(results) = follows.get(&value)
            {
                work.extend(results.iter().copied());
            }
        }
        params
            .into_iter()
            .chain(wide)
            .filter(|v| is.contains_key(v))
            .collect()
    }
}

unsafe fn store_in(function: LLVMValueRef, layout: LLVMTargetDataRef) -> bool {
    unsafe {
        let blocks = blocks_of(function);
        let insts: Vec<_> = blocks.iter().map(|&b| insts_of(b)).collect();
        if !insts.iter().flatten().any(|&i| may_collect(i)) {
            return false;
        }
        let values = references(function, &insts);
        let number: HashMap<_, _> = (0u32..).zip(&values).map(|(n, &v)| (v, n)).collect();
        let place: HashMap<_, _> = (0u32..).zip(&blocks).map(|(n, &b)| (b, n)).collect();

        let mut body = plan::Body {
            blocks: blocks.iter().map(|_| plan::Block::default()).collect(),
            params: (0..LLVMCountParams(function))
                .filter_map(|i| number.get(&LLVMGetParam(function, i)).copied())
                .collect(),
            width: values
                .iter()
                .map(|&v| LLVMABISizeOfType(layout, LLVMTypeOf(v)).div_ceil(8) as u32)
                .collect(),
        };
        // Phis lead their block, so an index in the plan is behind them.
        let mut first = vec![0usize; blocks.len()];
        for (b, all) in insts.iter().enumerate() {
            for &inst in all {
                let def = number.get(&inst).copied();
                if LLVMGetInstructionOpcode(inst) == LLVMOpcode::LLVMPHI {
                    first[b] += 1;
                    body.blocks[b].phis.extend(def);
                    for i in 0..LLVMCountIncoming(inst) {
                        if let Some(&v) = number.get(&LLVMGetIncomingValue(inst, i)) {
                            let from = place[&LLVMGetIncomingBlock(inst, i)];
                            body.blocks[from as usize].edge_uses.push(v);
                        }
                    }
                    continue;
                }
                let uses = (0..LLVMGetNumOperands(inst) as u32)
                    .filter_map(|i| number.get(&LLVMGetOperand(inst, i)).copied())
                    .collect();
                let collects = may_collect(inst);
                body.blocks[b].insts.push(plan::Inst {
                    def,
                    uses,
                    collects,
                    holds: collects && holds_operands(inst),
                });
            }
            let end = LLVMGetBasicBlockTerminator(blocks[b]);
            body.blocks[b].succs = (0..LLVMGetNumSuccessors(end))
                .map(|i| place[&LLVMGetSuccessor(end, i)])
                .collect();
        }

        let plan = plan::plan(&body);
        if plan.slots == 0 {
            return false;
        }
        let context = LLVMGetTypeContext(LLVMTypeOf(function));
        let builder = LLVMCreateBuilderInContext(context);
        let word = LLVMInt64TypeInContext(context);
        let index = LLVMInt32TypeInContext(context);
        LLVMPositionBuilderBefore(builder, insts[0][0]);
        let area = LLVMBuildAlloca(
            builder,
            LLVMArrayType2(word, plan.slots.into()),
            c"gc.stack".as_ptr(),
        );
        LLVMSetAlignment(area, 8);
        let slot = |s: u32| {
            LLVMBuildGEPWithNoWrapFlags(
                builder,
                word,
                area,
                [LLVMConstInt(index, s.into(), 0)].as_mut_ptr(),
                1,
                c"".as_ptr(),
                LLVMGEPFlagInBounds | LLVMGEPFlagNUW,
            )
        };
        let store = |value: LLVMValueRef, at: u32| {
            let store = LLVMBuildStore(builder, value, slot(at));
            LLVMSetVolatile(store, 1);
            LLVMSetAlignment(store, 8);
        };
        for site in &plan.sites {
            let block = site.block as usize;
            LLVMPositionBuilderBefore(builder, insts[block][first[block] + site.inst as usize]);
            for &(value, at) in &site.stores {
                let value = values[value as usize];
                // An address fills its slot, so that nothing older stays in it.
                let value = match LLVMGetTypeKind(LLVMTypeOf(value)) {
                    LLVMTypeKind::LLVMPointerTypeKind => {
                        LLVMBuildPtrToInt(builder, value, word, c"".as_ptr())
                    }
                    LLVMTypeKind::LLVMIntegerTypeKind
                        if LLVMGetIntTypeWidth(LLVMTypeOf(value)) < 64 =>
                    {
                        LLVMBuildZExt(builder, value, word, c"".as_ptr())
                    }
                    _ => value,
                };
                store(value, at);
            }
            let zero = LLVMConstInt(word, 0, 0);
            for run in site.clears.chunk_by(|a, b| a + 1 == *b) {
                if run.len() < FILL_FROM {
                    run.iter().for_each(|&s| store(zero, s));
                    continue;
                }
                let byte = LLVMConstInt(LLVMInt8TypeInContext(context), 0, 0);
                let len = LLVMConstInt(index, run.len() as u64 * 8, 0);
                let fill = LLVMBuildMemSet(builder, slot(run[0]), byte, len, 8);
                // Its last argument: volatile.
                LLVMSetOperand(fill, 3, LLVMConstInt(LLVMInt1TypeInContext(context), 1, 0));
            }
        }
        LLVMDisposeBuilder(builder);
        true
    }
}

#[cfg(test)]
#[path = "stack_stores/tests.rs"]
mod tests;
