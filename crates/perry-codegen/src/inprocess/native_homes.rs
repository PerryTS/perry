//! Native statepoint homes (#12023).
//!
//! Retain managed alloca contents until final emission, then merge their
//! storage into one frame range. LLVM 22 records gc-live allocas directly;
//! ordinary IR optimization removes entries without gc.relocate users, so
//! publication must follow that optimization. Volatile accesses preserve
//! collector writes and entry initialization in the intervening pipeline.
use super::*;
use llvm_sys::{core::*, prelude::*, LLVMOpcode, LLVMTypeKind};

/// Client-owned statepoint ID: upper word identifies a native root range;
/// lower word is its length in eight-byte GC words, derived from the LLVM
/// alloca's allocated type. The stack-map location remains the authority for
/// its address. No runtime registration or side table is involved.
use crate::gc_map::HOME_RANGE_ID;

// Short live ranges are cheaper as ordinary SSA statepoint roots. A native
// home amortizes its volatile stores/reloads over a longer collecting span.
// This selects a location within statepoints, never another rooting backend.
pub(super) const HOME_CALL_SPAN: usize = 64;

// A fixed number of long-lived SSA roots has linear relocation cost too:
// at most this many roots per collecting call. Let LLVM keep small root sets
// in registers rather than giving each one a permanent volatile frame home.
pub(super) const SMALL_HOME_SET: usize = 8;

pub(super) fn retain(module: &inkwell::module::Module<'_>) {
    for function in module.get_functions() {
        let (_, sites) = rs4gc_preflight_factors(function);
        let slow_arms = split_slow_arms(function);
        if sites < HOME_CALL_SPAN && slow_arms.is_empty() {
            // Explicit compiler-owned ranges are already homes, independent
            // of the SSA lifetime heuristic. Coalesce them before LLVM walks
            // the function once per alloca.
            merge_before_optimization(module, function);
            continue;
        }
        // Representation choice only: a root that is read after multiple
        // intervening calls benefits from a stable home. Short lifetimes keep
        // ordinary SSA statepoints. Both are lowered by this one backend.
        // A root read after the slow arm of a split site also keeps its home:
        // the rejoin merges its unrelocated fast-path value with the slow
        // statepoint's relocation, which statepoint lowering cannot keep in
        // one frame slot, so every later slow arm would copy each such root
        // into fresh slots and back. The home is that single slot.
        // Loads in collecting loop components also retain their home. One
        // linear CFG walk covers loop carries without per-root dataflow.
        // Source-order
        // spans need not be precise CFG liveness: a false positive
        // merely retains a home; a false negative remains fully rooted SSA.
        let mut slots = std::collections::HashMap::new();
        for bb in function.get_basic_blocks() {
            let mut next = bb.get_first_instruction();
            while let Some(inst) = next {
                next = inst.get_next_instruction();
                if inst.get_opcode() == inkwell::values::InstructionOpcode::Alloca
                    && matches!(inst.get_allocated_type(),
                        Ok(inkwell::types::BasicTypeEnum::PointerType(ptr))
                        if ptr.get_address_space() == inkwell::AddressSpace::from(1u16))
                {
                    slots.insert(inst.as_value_ref(), 0usize);
                }
            }
        }
        let mut retained = std::collections::HashSet::new();
        let (collecting_loops, cyclic_blocks, block_ranks) =
            collecting_loop_blocks(function, &slow_arms);
        let mut store_blocks = std::collections::HashMap::new();
        let mut ordinal = 0usize;
        let mut slow_ordinal = 0usize;
        let mut stored_at_slow = std::collections::HashMap::new();
        let mut last_access = std::collections::HashMap::new();
        for bb in function.get_basic_blocks() {
            let mut next = bb.get_first_instruction();
            while let Some(inst) = next {
                next = inst.get_next_instruction();
                unsafe {
                    match inst.get_opcode() {
                        inkwell::values::InstructionOpcode::Store => {
                            let slot = LLVMGetOperand(inst.as_value_ref(), 1);
                            if slots.contains_key(&slot) {
                                record_home_access(
                                    slot,
                                    inst.as_value_ref(),
                                    &mut last_access,
                                    &block_ranks,
                                );
                            }
                            if let Some(last) = slots.get_mut(&slot) {
                                *last = ordinal;
                                stored_at_slow.insert(slot, slow_ordinal);
                                store_blocks
                                    .insert(slot, LLVMGetInstructionParent(inst.as_value_ref()));
                            }
                        }
                        inkwell::values::InstructionOpcode::Load => {
                            let slot = LLVMGetOperand(inst.as_value_ref(), 0);
                            if slots.contains_key(&slot) {
                                record_home_access(
                                    slot,
                                    inst.as_value_ref(),
                                    &mut last_access,
                                    &block_ranks,
                                );
                                let block = LLVMGetInstructionParent(inst.as_value_ref());
                                if collecting_loops.contains(&block)
                                    && store_blocks
                                        .get(&slot)
                                        .is_some_and(|stored| !collecting_loops.contains(stored))
                                {
                                    retained.insert(slot);
                                }
                            }
                            if slots
                                .get(&slot)
                                .is_some_and(|last| ordinal.saturating_sub(*last) >= HOME_CALL_SPAN)
                            {
                                retained.insert(slot);
                            }
                            if stored_at_slow
                                .get(&slot)
                                .is_some_and(|stored| slow_ordinal > *stored)
                            {
                                retained.insert(slot);
                            }
                        }
                        _ => {}
                    }
                }
                let collects = rs4gc_call_may_collect(inst);
                ordinal += usize::from(collects);
                slow_ordinal += usize::from(collects && slow_arms.contains(&bb.as_mut_ptr()));
            }
        }
        if retained.len() <= SMALL_HOME_SET {
            merge_before_optimization(module, function);
            continue;
        }
        for slot in retained {
            unsafe {
                let context = LLVMGetModuleContext(module.as_mut_ptr());
                let kind =
                    LLVMGetMDKindIDInContext(context, b"perry.native.home".as_ptr().cast(), 17);
                let node = LLVMMDNodeInContext2(context, std::ptr::null_mut(), 0);
                LLVMSetMetadata(slot, kind, LLVMMetadataAsValue(context, node));
                // The greatest CFG component rank containing an access has
                // no path back to another accessing component. If its block
                // is acyclic, its last access releases the memory root.
                // Loaded SSA results remain rooted normally by RS4GC.
                let last = last_access[&slot];
                let already_cleared = LLVMGetInstructionOpcode(last) == LLVMOpcode::LLVMStore
                    && !LLVMIsAConstantPointerNull(LLVMGetOperand(last, 0)).is_null();
                if !already_cleared
                    && home_address_is_private(slot)
                    && !cyclic_blocks.contains(&LLVMGetInstructionParent(last))
                {
                    let builder = LLVMCreateBuilderInContext(context);
                    LLVMPositionBuilderBefore(builder, LLVMGetNextInstruction(last));
                    let clear = LLVMBuildStore(
                        builder,
                        LLVMConstNull(LLVMPointerTypeInContext(context, 1)),
                        slot,
                    );
                    LLVMSetVolatile(clear, 1);
                    LLVMDisposeBuilder(builder);
                }
                erase_overwritten_null_stores(slot);
                let mut use_ = LLVMGetFirstUse(slot);
                while !use_.is_null() {
                    let user = LLVMGetUser(use_);
                    match LLVMGetInstructionOpcode(user) {
                        LLVMOpcode::LLVMLoad | LLVMOpcode::LLVMStore => LLVMSetVolatile(user, 1),
                        _ => panic!("native managed home has an unsupported address use"),
                    }
                    use_ = LLVMGetNextUse(use_);
                }
            }
        }
        merge_before_optimization(module, function);
    }
}

/// Slow arms of split sites: `br (icmp (call leaf)), M, S` where the arm
/// starting at S runs through single-predecessor blocks (an invoke continues
/// at its normal destination) back to M and makes a collecting call. The fast
/// path is the leaf call's direct edge to M. Only the IR shape decides.
fn split_slow_arms(
    function: inkwell::values::FunctionValue<'_>,
) -> std::collections::HashSet<LLVMBasicBlockRef> {
    let mut arms = std::collections::HashSet::new();
    for head in function.get_basic_blocks() {
        let Some(term) = head.get_terminator() else {
            continue;
        };
        unsafe {
            let term = term.as_value_ref();
            if !super::branch::is_cond_br(term) || !branches_on_leaf_call(LLVMGetCondition(term)) {
                continue;
            }
            for (start, merge) in [(0, 1), (1, 0)] {
                let merge = LLVMGetSuccessor(term, merge);
                let mut block = LLVMGetSuccessor(term, start);
                let mut chain = Vec::new();
                let mut collects = false;
                while block != merge && !chain.contains(&block) && single_predecessor(block) {
                    chain.push(block);
                    let mut inst = LLVMGetFirstInstruction(block);
                    while !inst.is_null() {
                        collects |=
                            rs4gc_call_may_collect(inkwell::values::InstructionValue::new(inst));
                        inst = LLVMGetNextInstruction(inst);
                    }
                    let next = LLVMGetBasicBlockTerminator(block);
                    block = if super::branch::is_uncond_br(next) {
                        LLVMGetSuccessor(next, 0)
                    } else if LLVMGetInstructionOpcode(next) == LLVMOpcode::LLVMInvoke {
                        LLVMGetNormalDest(next)
                    } else {
                        break;
                    };
                }
                if block == merge && collects {
                    arms.extend(chain);
                }
            }
        }
    }
    arms
}

/// The fast attempt: a compare of a non-intrinsic call that cannot collect.
unsafe fn branches_on_leaf_call(condition: LLVMValueRef) -> bool {
    unsafe {
        if LLVMIsAICmpInst(condition).is_null() {
            return false;
        }
        (0..2).any(|i| {
            let operand = LLVMGetOperand(condition, i);
            if LLVMIsACallInst(operand).is_null() {
                return false;
            }
            let callee = LLVMGetCalledValue(operand);
            !LLVMIsAFunction(callee).is_null()
                && LLVMGetIntrinsicID(callee) == 0
                && !rs4gc_call_may_collect(inkwell::values::InstructionValue::new(operand))
        })
    }
}

unsafe fn single_predecessor(block: LLVMBasicBlockRef) -> bool {
    unsafe {
        let mut edges = 0;
        let mut use_ = LLVMGetFirstUse(LLVMBasicBlockAsValue(block));
        while !use_.is_null() {
            let user = LLVMGetUser(use_);
            if LLVMIsAInstruction(user).is_null()
                || LLVMGetBasicBlockTerminator(LLVMGetInstructionParent(user)) != user
            {
                return false;
            }
            edges += 1;
            use_ = LLVMGetNextUse(use_);
        }
        edges == 1
    }
}

unsafe fn record_home_access(
    slot: LLVMValueRef,
    access: LLVMValueRef,
    last: &mut std::collections::HashMap<LLVMValueRef, LLVMValueRef>,
    ranks: &std::collections::HashMap<LLVMBasicBlockRef, usize>,
) {
    unsafe {
        let block = LLVMGetInstructionParent(access);
        if last
            .get(&slot)
            .is_none_or(|previous| ranks[&LLVMGetInstructionParent(*previous)] <= ranks[&block])
        {
            last.insert(slot, access);
        }
    }
}

/// A volatile home keeps every store, so drop a null store that the same
/// block overwrites before any call or read of the home: no collection can
/// observe it, and `publish` zeroes the whole range at entry anyway.
unsafe fn erase_overwritten_null_stores(slot: LLVMValueRef) {
    unsafe {
        let mut dead = Vec::new();
        let mut use_ = LLVMGetFirstUse(slot);
        while !use_.is_null() {
            let user = LLVMGetUser(use_);
            if LLVMGetInstructionOpcode(user) == LLVMOpcode::LLVMStore
                && LLVMGetOperand(user, 1) == slot
                && !LLVMIsAConstantPointerNull(LLVMGetOperand(user, 0)).is_null()
            {
                let mut next = LLVMGetNextInstruction(user);
                while !next.is_null() {
                    let opcode = LLVMGetInstructionOpcode(next);
                    if opcode == LLVMOpcode::LLVMStore && LLVMGetOperand(next, 1) == slot {
                        dead.push(user);
                        break;
                    }
                    let touches = (0..LLVMGetNumOperands(next))
                        .any(|i| LLVMGetOperand(next, i as u32) == slot);
                    if touches
                        || matches!(
                            opcode,
                            LLVMOpcode::LLVMCall | LLVMOpcode::LLVMInvoke | LLVMOpcode::LLVMCallBr
                        )
                    {
                        break;
                    }
                    next = LLVMGetNextInstruction(next);
                }
            }
            use_ = LLVMGetNextUse(use_);
        }
        for store in dead {
            LLVMInstructionEraseFromParent(store);
        }
    }
}

unsafe fn home_address_is_private(slot: LLVMValueRef) -> bool {
    unsafe {
        let mut use_ = LLVMGetFirstUse(slot);
        while !use_.is_null() {
            let user = LLVMGetUser(use_);
            if LLVMIsAInstruction(user).is_null() {
                return false;
            }
            match LLVMGetInstructionOpcode(user) {
                LLVMOpcode::LLVMLoad if LLVMGetOperand(user, 0) == slot => {}
                LLVMOpcode::LLVMStore
                    if LLVMGetOperand(user, 1) == slot && LLVMGetOperand(user, 0) != slot => {}
                _ => return false,
            }
            use_ = LLVMGetNextUse(use_);
        }
        true
    }
}

/// The allocated type is the range's word count, for both scalar homes and
/// compiler-owned records. Every merge and publication uses this same fact.
unsafe fn home_word_count(home: LLVMValueRef) -> Option<u64> {
    unsafe {
        let ty = LLVMGetAllocatedType(home);
        let (element, words) = match LLVMGetTypeKind(ty) {
            LLVMTypeKind::LLVMPointerTypeKind => (ty, 1),
            LLVMTypeKind::LLVMArrayTypeKind => (LLVMGetElementType(ty), LLVMGetArrayLength2(ty)),
            _ => return None,
        };
        (LLVMGetTypeKind(element) == LLVMTypeKind::LLVMPointerTypeKind
            && LLVMGetPointerAddressSpace(element) == 1)
            .then_some(words)
    }
}

// Keep the number of retained allocas constant before optimization too.
// LLVM's TailCallElim walks the entire body once per alloca (#8883); late
// publication alone would leave that walk quadratic. An empty asm use makes
// the aggregate address observable to LLVM, so SROA cannot split it back into
// one alloca per local. It emits no call or runtime rooting operation.
fn merge_before_optimization(
    module: &inkwell::module::Module<'_>,
    function: inkwell::values::FunctionValue<'_>,
) {
    unsafe {
        let context = LLVMGetModuleContext(module.as_mut_ptr());
        let kind = LLVMGetMDKindIDInContext(context, b"perry.native.home".as_ptr().cast(), 17);
        let mut slots = Vec::new();
        for block in function.get_basic_blocks() {
            let mut instruction = block.get_first_instruction();
            while let Some(inst) = instruction {
                instruction = inst.get_next_instruction();
                if inst.get_opcode() == inkwell::values::InstructionOpcode::Alloca
                    && !LLVMGetMetadata(inst.as_value_ref(), kind).is_null()
                {
                    let words = home_word_count(inst.as_value_ref()).expect("managed home type");
                    slots.push((inst.as_value_ref(), words));
                }
            }
        }
        // A single home needs the opaque use as well: SROA would retype it and
        // drop the metadata that makes it a root.
        if slots.is_empty() {
            return;
        }
        let builder = LLVMCreateBuilderInContext(context);
        LLVMPositionBuilderBefore(
            builder,
            LLVMGetFirstInstruction(LLVMGetFirstBasicBlock(function.as_value_ref())),
        );
        let pointer = LLVMPointerTypeInContext(context, 1);
        let array = LLVMArrayType2(pointer, slots.iter().map(|(_, words)| *words).sum());
        let home = LLVMBuildAlloca(builder, array, c"gc.homes.entry".as_ptr());
        LLVMSetAlignment(home, 8);
        let node = LLVMMDNodeInContext2(context, std::ptr::null_mut(), 0);
        LLVMSetMetadata(home, kind, LLVMMetadataAsValue(context, node));
        let mut offset = 0u64;
        for &(slot, words) in &slots {
            let mut indices = [
                LLVMConstInt(LLVMInt32TypeInContext(context), 0, 0),
                LLVMConstInt(LLVMInt64TypeInContext(context), offset, 0),
            ];
            let address = LLVMBuildInBoundsGEP2(
                builder,
                array,
                home,
                indices.as_mut_ptr(),
                2,
                c"gc.home.entry".as_ptr(),
            );
            LLVMReplaceAllUsesWith(slot, address);
            offset += words;
        }
        let mut arguments = [LLVMPointerTypeInContext(context, 0)];
        let signature =
            LLVMFunctionType(LLVMVoidTypeInContext(context), arguments.as_mut_ptr(), 1, 0);
        let constraints = b"r,~{memory}";
        let asm = LLVMGetInlineAsm(
            signature,
            c"".as_ptr(),
            0,
            constraints.as_ptr().cast(),
            constraints.len(),
            1,
            0,
            llvm_sys::LLVMInlineAsmDialect::LLVMInlineAsmDialectATT,
            0,
        );
        let mut operands = [home];
        let escape = LLVMBuildCall2(
            builder,
            signature,
            asm,
            operands.as_mut_ptr(),
            1,
            c"".as_ptr(),
        );
        let leaf = LLVMCreateStringAttribute(
            context,
            b"gc-leaf-function".as_ptr().cast(),
            16,
            c"".as_ptr(),
            0,
        );
        LLVMAddCallSiteAttribute(escape, llvm_sys::LLVMAttributeFunctionIndex, leaf);
        for (slot, _) in slots {
            LLVMInstructionEraseFromParent(slot);
        }
        LLVMDisposeBuilder(builder);
    }
}

// Kosaraju's algorithm visits each block/edge once. A load in a cyclic
// component containing a long collecting span can cross them on a later
// iteration even when source order places the load before either call.
fn collecting_loop_blocks(
    function: inkwell::values::FunctionValue<'_>,
    slow_arms: &std::collections::HashSet<LLVMBasicBlockRef>,
) -> (
    std::collections::HashSet<LLVMBasicBlockRef>,
    std::collections::HashSet<LLVMBasicBlockRef>,
    std::collections::HashMap<LLVMBasicBlockRef, usize>,
) {
    let blocks = function.get_basic_blocks();
    let indices: std::collections::HashMap<_, _> = blocks
        .iter()
        .enumerate()
        .map(|(i, block)| (block.as_mut_ptr(), i))
        .collect();
    let mut edges = vec![Vec::new(); blocks.len()];
    let mut reverse = vec![Vec::new(); blocks.len()];
    let mut calls = vec![0usize; blocks.len()];
    for (i, block) in blocks.iter().enumerate() {
        let mut instruction = block.get_first_instruction();
        while let Some(inst) = instruction {
            calls[i] += usize::from(rs4gc_call_may_collect(inst));
            instruction = inst.get_next_instruction();
        }
        if let Some(term) = block.get_terminator() {
            unsafe {
                for n in 0..LLVMGetNumSuccessors(term.as_value_ref()) {
                    let successor = LLVMGetSuccessor(term.as_value_ref(), n);
                    if let Some(&j) = indices.get(&successor) {
                        edges[i].push(j);
                        reverse[j].push(i);
                    }
                }
            }
        }
    }
    let mut seen = vec![false; blocks.len()];
    let mut order = Vec::with_capacity(blocks.len());
    for start in 0..blocks.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut pending = vec![(start, 0)];
        while let Some((block, next)) = pending.last_mut() {
            if *next == edges[*block].len() {
                order.push(*block);
                pending.pop();
                continue;
            }
            let successor = edges[*block][*next];
            *next += 1;
            if !seen[successor] {
                seen[successor] = true;
                pending.push((successor, 0));
            }
        }
    }
    seen.fill(false);
    let mut retained = std::collections::HashSet::new();
    let mut cyclic_blocks = std::collections::HashSet::new();
    let mut block_ranks = std::collections::HashMap::new();
    for start in order.into_iter().rev() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut pending = vec![start];
        let mut component = Vec::new();
        let mut sites = 0;
        let mut slow = false;
        while let Some(block) = pending.pop() {
            component.push(block);
            sites += calls[block];
            slow |= calls[block] > 0 && slow_arms.contains(&blocks[block].as_mut_ptr());
            for &predecessor in &reverse[block] {
                if !seen[predecessor] {
                    seen[predecessor] = true;
                    pending.push(predecessor);
                }
            }
        }
        // Kosaraju discovers the component DAG in topological order.
        // Every edge between components increases this rank.
        let rank = block_ranks.len();
        for &block in &component {
            block_ranks.insert(blocks[block].as_mut_ptr(), rank);
        }
        let cyclic = component.len() > 1 || edges[start].contains(&start);
        if cyclic {
            cyclic_blocks.extend(component.iter().map(|&i| blocks[i].as_mut_ptr()));
        }
        if cyclic && (sites >= HOME_CALL_SPAN || slow) {
            retained.extend(component.into_iter().map(|i| blocks[i].as_mut_ptr()));
        }
    }
    (retained, cyclic_blocks, block_ranks)
}

/// Publish a single native range on every statepoint. Combining storage late
/// prevents SROA splitting it back into one gc-live operand per local. The
/// range is initialized once at entry, including slots introduced by inlining
/// whose own initialization executes later in the function.
pub(super) fn publish(module: &inkwell::module::Module<'_>) -> Result<()> {
    unsafe {
        let context = LLVMGetModuleContext(module.as_mut_ptr());
        let builder = LLVMCreateBuilderInContext(context);
        let result = publish_with_builder(module, context, builder);
        LLVMDisposeBuilder(builder);
        result
    }
}

unsafe fn publish_with_builder(
    module: &inkwell::module::Module<'_>,
    context: LLVMContextRef,
    builder: LLVMBuilderRef,
) -> Result<()> {
    unsafe {
        let home_kind = LLVMGetMDKindIDInContext(context, b"perry.native.home".as_ptr().cast(), 17);
        for function in module.get_functions() {
            let mut slots = Vec::new();
            let mut points = Vec::new();
            for bb in function.get_basic_blocks() {
                let mut next = bb.get_first_instruction();
                while let Some(inst) = next {
                    next = inst.get_next_instruction();
                    let raw = inst.as_value_ref();
                    match inst.get_opcode() {
                        inkwell::values::InstructionOpcode::Alloca => {
                            if LLVMGetMetadata(raw, home_kind).is_null() {
                                continue;
                            }
                            if let Some(words) = home_word_count(raw) {
                                slots.push((raw, words));
                            }
                        }
                        inkwell::values::InstructionOpcode::Call
                        | inkwell::values::InstructionOpcode::Invoke => {
                            let callee = LLVMGetCalledValue(raw);
                            let mut len = 0;
                            let name = LLVMGetValueName2(callee, &mut len);
                            if !name.is_null()
                                && std::slice::from_raw_parts(name.cast::<u8>(), len)
                                    .starts_with(b"llvm.experimental.gc.statepoint.")
                            {
                                points.push(raw);
                            }
                        }
                        _ => {}
                    }
                }
            }
            if slots.is_empty() || points.is_empty() {
                continue;
            }
            let words: u64 = slots.iter().map(|(_, n)| n).sum();
            let count =
                u32::try_from(words).map_err(|_| anyhow!("native root range exceeds u32 words"))?;
            let pointer = LLVMPointerTypeInContext(context, 1);
            let array = LLVMArrayType2(pointer, words);
            let first = LLVMGetFirstInstruction(LLVMGetFirstBasicBlock(function.as_value_ref()));
            LLVMPositionBuilderBefore(builder, first);
            let home = LLVMBuildAlloca(builder, array, c"gc.homes".as_ptr());
            LLVMSetAlignment(home, 8);
            let mut offset = 0;
            for &(slot, size) in &slots {
                // Inlining may add lifetime markers for an individual home.
                // This storage now lives with the frame range; an interior GEP
                // is not a valid LLVM 22 lifetime operand, and ending the full
                // range at one child's end would invalidate its other homes.
                let mut lifetime_ends = Vec::new();
                let mut use_ = LLVMGetFirstUse(slot);
                while !use_.is_null() {
                    let user = LLVMGetUser(use_);
                    if LLVMGetInstructionOpcode(user) == LLVMOpcode::LLVMCall {
                        let callee = LLVMGetCalledValue(user);
                        let mut length = 0;
                        let name = LLVMGetValueName2(callee, &mut length);
                        if !name.is_null() {
                            let name = std::slice::from_raw_parts(name.cast::<u8>(), length);
                            if name.starts_with(b"llvm.lifetime.") {
                                lifetime_ends.push(user);
                            }
                        }
                    }
                    use_ = LLVMGetNextUse(use_);
                }
                for marker in lifetime_ends {
                    LLVMInstructionEraseFromParent(marker);
                }
                let mut indices = [
                    LLVMConstInt(LLVMInt32TypeInContext(context), 0, 0),
                    LLVMConstInt(LLVMInt64TypeInContext(context), offset, 0),
                ];
                let address = LLVMBuildInBoundsGEP2(
                    builder,
                    array,
                    home,
                    indices.as_mut_ptr(),
                    2,
                    c"gc.home".as_ptr(),
                );
                LLVMReplaceAllUsesWith(slot, address);
                offset += size;
            }
            // The homes are scanned from the first statepoint, including
            // before an inlined scope begins. Zero is an inert root word.
            let zero = LLVMConstInt(LLVMInt8TypeInContext(context), 0, 0);
            let bytes = LLVMConstInt(LLVMInt64TypeInContext(context), words * 8, 0);
            let init = LLVMBuildMemSet(builder, home, zero, bytes, 8);
            LLVMSetOperand(init, 3, LLVMConstInt(LLVMInt1TypeInContext(context), 1, 0));
            for &(slot, _) in &slots {
                LLVMInstructionEraseFromParent(slot);
            }
            for point in points {
                replace_statepoint(builder, context, point, home, count)?;
            }
        }
        Ok(())
    }
}

unsafe fn replace_statepoint(
    builder: LLVMBuilderRef,
    context: LLVMContextRef,
    old: LLVMValueRef,
    home: LLVMValueRef,
    words: u32,
) -> Result<()> {
    unsafe {
        let mut live = Vec::new();
        let mut bundles = Vec::new();
        for index in 0..LLVMGetNumOperandBundles(old) {
            let bundle = LLVMGetOperandBundleAtIndex(old, index);
            let mut len = 0;
            let tag = LLVMGetOperandBundleTag(bundle, &mut len);
            if std::slice::from_raw_parts(tag.cast::<u8>(), len) == b"gc-live" {
                for arg in 0..LLVMGetNumOperandBundleArgs(bundle) {
                    live.push(LLVMGetOperandBundleArgAtIndex(bundle, arg));
                }
                LLVMDisposeOperandBundle(bundle);
            } else {
                bundles.push(bundle);
            }
        }
        // Append: existing gc.relocate indices must continue to refer to the
        // original gc-live values.
        live.push(home);
        bundles.push(LLVMCreateOperandBundle(
            c"gc-live".as_ptr(),
            7,
            live.as_mut_ptr(),
            live.len() as u32,
        ));
        let nargs = LLVMGetNumArgOperands(old);
        let mut args = (0..nargs)
            .map(|i| LLVMGetOperand(old, i))
            .collect::<Vec<_>>();
        // The inline-chain bits the stamping pass set (`inline_frames`) stay:
        // the record reports its home range AND names its chain.
        let chain = crate::gc_map::statepoint_id_chain_bits(LLVMConstIntGetZExtValue(args[0]));
        args[0] = LLVMConstInt(
            LLVMInt64TypeInContext(context),
            HOME_RANGE_ID | chain | u64::from(words),
            0,
        );
        LLVMPositionBuilderBefore(builder, old);
        let new = if LLVMGetInstructionOpcode(old) == LLVMOpcode::LLVMInvoke {
            LLVMBuildInvokeWithOperandBundles(
                builder,
                LLVMGetCalledFunctionType(old),
                LLVMGetCalledValue(old),
                args.as_mut_ptr(),
                nargs,
                LLVMGetNormalDest(old),
                LLVMGetUnwindDest(old),
                bundles.as_mut_ptr(),
                bundles.len() as u32,
                c"".as_ptr(),
            )
        } else {
            LLVMBuildCallWithOperandBundles(
                builder,
                LLVMGetCalledFunctionType(old),
                LLVMGetCalledValue(old),
                args.as_mut_ptr(),
                nargs,
                bundles.as_mut_ptr(),
                bundles.len() as u32,
                c"".as_ptr(),
            )
        };
        LLVMSetInstructionCallConv(new, LLVMGetInstructionCallConv(old));
        for index in std::iter::once(u32::MAX).chain(0..=nargs) {
            let n = LLVMGetCallSiteAttributeCount(old, index);
            let mut attrs = vec![std::ptr::null_mut(); n as usize];
            LLVMGetCallSiteAttributes(old, index, attrs.as_mut_ptr());
            for attr in attrs {
                LLVMAddCallSiteAttribute(new, index, attr);
            }
        }
        let mut n = 0;
        let entries = LLVMInstructionGetAllMetadataOtherThanDebugLoc(old, &mut n);
        for index in 0..n {
            let kind = LLVMValueMetadataEntriesGetKind(entries, index as u32);
            let metadata = LLVMValueMetadataEntriesGetMetadata(entries, index as u32);
            LLVMSetMetadata(new, kind, LLVMMetadataAsValue(context, metadata));
        }
        LLVMDisposeValueMetadataEntries(entries);
        // Debug locations are not included in the enumeration above.
        let debug_kind = LLVMGetMDKindIDInContext(context, c"dbg".as_ptr(), 3);
        let debug = LLVMGetMetadata(old, debug_kind);
        if !debug.is_null() {
            LLVMSetMetadata(new, debug_kind, debug);
        }
        LLVMReplaceAllUsesWith(old, new);
        LLVMInstructionEraseFromParent(old);
        for bundle in bundles {
            LLVMDisposeOperandBundle(bundle);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "native_homes_tests.rs"]
mod tests;
